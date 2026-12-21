//! The layered document format whose files begin `8BPS`, as its publisher's specification describes it: RGB of 8 or
//! 16 bits, its pixel layers with their blend modes, opacity, fill, visibility, clipping, names and masks, as layers
//! of a stack, bottom first; a document of no layers as one layer of its composite.
//!
//! Each section's length is held to what remains, and read within it alone. The header and every layer's edges and
//! channels go through [`PsdLimits`] before anything is allocated, and the channels of all layers together are held
//! to its decompressed bytes. A channel is raw or PackBits-coded, each coded row held to its row's bytes. What the
//! format has that this does not read yet is refused in a sentence rather than passed over: groups, adjustment and
//! other special layers, effects, vector masks, zip-compressed channels, masks turned off or given a density or a
//! feather, blending held to a range of greys, saved selections, and a profile other than sRGB's.
//!
//! Nor is a thing said twice read as either, or a thing named and not there read as nothing: a channel or a block given
//! twice, a mask with no channel, and a block cut short are each refused.
//!
//! A layer says most of what it is in blocks named by a key, and new keys come with new versions of the format. So the
//! rule is a short list of the keys known not to change the picture ([`HARMLESS`]) and of those that do not at the one
//! value they are given ([`NEUTRAL`]); a block by any other key is refused by its name. What the harmless ones say is
//! not kept: a layer's locks and its colour in a list of layers among them. The document's own blocks are passed over,
//! but for layers: they hold what a layer's refused block would point to (patterns, linked files, text) and notes.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Format, Rect, Refusal, identify};
use rocketfactory_formats::limits::{PsdHeader, PsdLimits};
use rocketfactory_formats::{Encoding, embedded_profile};
use rocketfactory_raster::{BlendMode, Format as Words, LayerId, MaskDepth, Stack};

use crate::bytes::{Cursor, Order};
use crate::decode::Decoder;
use crate::error::{corrupt, invalid, not_yet, unread, within};
use crate::{Opened, ReadError, ReadOptions, place};

const PSD: &str = "the layered format";

/// The keys of a layer's blocks that do not change its picture, whatever they say.
pub const HARMLESS: [&[u8; 4]; 7] = [
    b"lnsr", // Where the layer's name came from.
    b"lyid", // The layer's number within the document.
    b"lclr", // The colour the layer has in a list of layers.
    b"lspf", // What of the layer is locked against change.
    b"fxrp", // The point a transform turns about, remembered.
    b"lyvr", // The oldest version of the program that reads the layer whole.
    b"shmd", // Notes other parts of the program keep on the layer.
];

/// The keys of a layer's blocks that say one yes or no, and the byte they say it with that leaves the picture as a
/// stack composites it. The other answer is refused.
pub const NEUTRAL: [(&[u8; 4], u8, &str); 6] = [
    // Knocking out what is beneath the layer: not done.
    (b"knko", 0, "layer that knocks out what is beneath it, by the block"),
    // Layers clipped to this one blended with it first, then together over what is beneath: as the stack does.
    (b"clbl", 1, "layer blended apart from those clipped to it, by the block"),
    // Effects within the layer blended with it as one: there are none, their blocks being refused.
    (b"infx", 0, "layer whose inner effects are blended as one with it, by the block"),
    // The layer's mask, and its vector mask, hiding its effects too: there are none.
    (b"lmgm", 0, "layer whose mask hides its effects, by the block"),
    (b"vmgm", 0, "layer whose vector mask hides its effects, by the block"),
    // The layer's transparency giving it its shape: it does.
    (b"tsly", 1, "layer whose transparency does not shape it, by the block"),
];

/// The layered document `bytes` as a stack.
///
/// # Errors
///
/// [`ReadError::NotAllowed`] for a file that is no layered document, and [`ReadError`]'s others for what it breaks.
pub fn read(bytes: &[u8], options: &ReadOptions) -> Result<Stack, ReadError> {
    read_sized(bytes, options).map(|opened| opened.stack)
}

/// The layered document `bytes` as [`read`] makes it, with its canvas: the header's width and height. A layer may hang
/// over the canvas's edge; the canvas is what the document says it is, not what its layers reach.
///
/// # Errors
///
/// As [`read`].
pub fn read_sized(bytes: &[u8], options: &ReadOptions) -> Result<Opened, ReadError> {
    if identify(bytes).map_err(ReadError::NotAllowed)? != Format::Psd {
        return Err(ReadError::NotAllowed(Refusal::NotAllowed));
    }
    let limits = &options.psd;
    let mut file = Cursor::new(bytes, PSD, Order::Big);
    file.skip(4, "header")?;
    let version = file.u16("header")?;
    file.skip(6, "header")?;
    let header = PsdHeader {
        version,
        channels: file.u16("header")?,
        height: file.u32("header")?,
        width: file.u32("header")?,
        depth: file.u16("header")?,
        mode: file.u16("header")?,
    };
    limits.header(header)?;
    let modes = file.u32("colour mode data's length")?;
    file.skip(u64::from(modes), "colour mode data")?;
    let resources = file.u32("image resources' length")?;
    limits.resources(u64::from(resources))?;
    profile(Cursor::new(file.take(u64::from(resources), "image resources")?, PSD, Order::Big), options.space)?;
    let decoder = Decoder::new(options.space, Encoding::Srgb, u32::from(header.depth));
    let section = file.u32("layer and mask information's length")?;
    let mut info = Cursor::new(file.take(u64::from(section), "layer and mask information")?, PSD, Order::Big);
    let mut stack = Stack::new(Words::F16, options.tile, options.space).with_limits(options.limits);
    let (mut read_any, mut transparency) = (false, false);
    let mut budget = Budget { left: limits.decompressed, room: place::Room(options.stack_bytes) };
    if info.remaining() > 0 {
        let length = info.u32("layer information's length")?;
        let layers = Cursor::new(info.take(u64::from(length), "layer information")?, PSD, Order::Big);
        if length > 0 {
            (read_any, transparency) = layer_info(layers, header, limits, &decoder, &mut stack, &mut budget)?;
        }
        if info.remaining() > 0 {
            let global = info.u32("global mask's length")?;
            info.skip(u64::from(global), "global mask")?;
        }
        while info.remaining() >= 12 {
            let signature = info.tag("tagged block")?;
            if &signature != b"8BIM" && &signature != b"8B64" {
                return corrupt(PSD, "a tagged block has neither signature the format gives one");
            }
            let key = info.tag("tagged block")?;
            let length = info.u32("tagged block's length")?;
            let data = Cursor::new(info.take(u64::from(length), "tagged block")?, PSD, Order::Big);
            // A length is its data's own, and the next block begins on a whole four bytes after it, or two: a block's
            // signature begins with no zero, so what pads to it is told from it.
            info.padding(3);
            match &key {
                b"Lr16" if read_any => return corrupt(PSD, "the document gives its layers twice"),
                b"Lr16" => {
                    let negative;
                    (read_any, negative) = layer_info(data, header, limits, &decoder, &mut stack, &mut budget)?;
                    transparency |= negative;
                }
                b"Lr32" | b"Layr" => return unread(PSD, "block of layers", key),
                // That the composite's fourth channel is its transparency, said apart from the layer count.
                b"Mtrn" | b"Mt16" => transparency = true,
                _ => {}
            }
        }
    }
    if !info.only_zeros() {
        return corrupt(PSD, "the layer and mask information ends within a tagged block");
    }
    let colours = 3 + u16::from(read_any && transparency);
    if header.channels > colours {
        return not_yet(
            PSD,
            "number of channels, some beside its colours and transparency (saved selections or spot colours),",
            header.channels,
        );
    }
    if read_any {
        // The composite is not read where there are layers, but it must be there: a file cut within it is not whole.
        whole(&mut file, header)?;
    } else {
        composite(&mut file, header, &decoder, &mut stack, &mut budget)?;
    }
    Ok(Opened { stack, width: header.width, height: header.height })
}

/// What is left of the decompressed bytes all channels together may take.
struct Budget {
    left: u64,
    /// What is left of the bytes of tiles the stack may take.
    room: place::Room,
}

impl Budget {
    fn spend(&mut self, bytes: u64) -> Result<(), ReadError> {
        match self.left.checked_sub(bytes) {
            Some(left) => {
                self.left = left;
                Ok(())
            }
            None => within("bytes of all channels, decompressed", Some(bytes), self.left).map(|_| ()),
        }
    }
}

/// That the image resources' profile, if any, is sRGB's, the one profile a layered document is read in.
fn profile(mut resources: Cursor<'_>, space: WorkingSpace) -> Result<(), ReadError> {
    while resources.remaining() > 0 {
        let signature = resources.tag("image resource")?;
        if &signature != b"8BIM" {
            return corrupt(PSD, "an image resource lacks its signature");
        }
        let id = resources.u16("image resource's id")?;
        let name = resources.u8("image resource's name")?;
        // The name, a length and its bytes, padded to an even number of bytes in all.
        resources.skip(u64::from(name) + u64::from(name % 2 == 0), "image resource's name")?;
        let length = resources.u32("image resource's length")?;
        let data = resources.take(u64::from(length), "image resource")?;
        resources.skip(u64::from(length % 2).min(resources.remaining() as u64), "image resource's padding")?;
        if id == 1039 {
            let srgb = embedded_profile(space, Encoding::Srgb).map(|p| p.bytes() == data).unwrap_or(false);
            if !srgb {
                return not_yet(PSD, "embedded profile (only sRGB's is known), of bytes", length);
            }
        }
    }
    Ok(())
}

/// One layer's record: where it is, its channels and what it says of itself.
struct Record {
    rect: Rect,
    channels: Vec<(i16, u32)>,
    blend: BlendMode,
    opacity: u8,
    clipped: bool,
    hidden: bool,
    fill: Option<u8>,
    name: String,
    mask: Option<(Rect, bool)>,
}

/// The layer records and their channels, each layer put in the stack as its channels are read; whether any was, and
/// whether the count is negative, which says the composite's fourth channel is its transparency.
fn layer_info(
    mut cursor: Cursor<'_>,
    header: PsdHeader,
    limits: &PsdLimits,
    decoder: &Decoder,
    stack: &mut Stack,
    budget: &mut Budget,
) -> Result<(bool, bool), ReadError> {
    let given = cursor.i16("layer count")?;
    let count = limits.layers(given)?;
    let mut records = crate::error::buffer(count as usize)?;
    for _ in 0..count {
        records.push(record(&mut cursor, header, limits)?);
    }
    for (place, record) in records.iter().enumerate() {
        layer(&mut cursor, place, record, header, decoder, stack, budget)?;
    }
    if !cursor.only_zeros() {
        return corrupt(PSD, "the layer information goes on after its last layer's channels");
    }
    Ok((count > 0, given < 0))
}

fn record(cursor: &mut Cursor<'_>, header: PsdHeader, limits: &PsdLimits) -> Result<Record, ReadError> {
    let edges = [
        cursor.i32("layer's edges")?,
        cursor.i32("layer's edges")?,
        cursor.i32("layer's edges")?,
        cursor.i32("layer's edges")?,
    ];
    let count = cursor.u16("layer's channel count")?;
    limits.layer(edges, count, header.depth)?;
    let [top, left, bottom, right] = edges;
    let mut channels = crate::error::buffer(usize::from(count))?;
    for _ in 0..count {
        channels.push((cursor.i16("channel's id")?, cursor.u32("channel's length")?));
    }
    if &cursor.tag("blend mode's signature")? != b"8BIM" {
        return corrupt(PSD, "a layer's blend mode lacks its signature");
    }
    let blend = blend(cursor.tag("blend mode")?)?;
    let opacity = cursor.u8("opacity")?;
    let clipped = match cursor.u8("clipping")? {
        0 => false,
        1 => true,
        other => return invalid(PSD, "clipping", other),
    };
    let flags = cursor.u8("flags")?;
    // The fifth bit says the layer's pixels have no part in its picture, and the fourth that the fifth means something.
    if flags & 0x18 == 0x18 {
        return not_yet(PSD, "layer's flags (pixels that are not its picture)", flags);
    }
    cursor.skip(1, "filler")?;
    let extra = cursor.u32("extra data's length")?;
    let mut extra = Cursor::new(cursor.take(u64::from(extra), "extra data")?, PSD, Order::Big);
    let mask_length = extra.u32("mask data's length")?;
    let mut mask_data = Cursor::new(extra.take(u64::from(mask_length), "mask data")?, PSD, Order::Big);
    let mask = if mask_length == 0 {
        None
    } else {
        let edges = [
            mask_data.i32("mask's edges")?,
            mask_data.i32("mask's edges")?,
            mask_data.i32("mask's edges")?,
            mask_data.i32("mask's edges")?,
        ];
        let reveals = match mask_data.u8("mask's default colour")? {
            0 => false,
            255 => true,
            other => return invalid(PSD, "mask's default colour", other),
        };
        let mask_flags = mask_data.u8("mask's flags")?;
        for (bits, what) in [
            (0x02, "mask flags (a mask turned off)"),
            (0x10, "mask flags (a mask with a density or a feather)"),
            (0xed, "mask flags"),
        ] {
            if mask_flags & bits != 0 {
                return not_yet(PSD, what, mask_flags);
            }
        }
        // Two bytes pad it; more is a second mask, or what a density or a feather is.
        if mask_length != 20 {
            return not_yet(PSD, "mask data's length (a second mask)", mask_length);
        }
        let [t, l, b, r] = edges;
        if b < t || r < l {
            return invalid(PSD, "mask's far edge, before its near one", b.min(r).unsigned_abs());
        }
        // A mask has edges of its own, held as a layer of one channel's are.
        limits.layer(edges, 1, header.depth)?;
        Some((Rect::new(l, t, r, b), reveals))
    };
    // The greys, of this layer and of what is beneath, between which it shows: black's two bytes and white's, once for
    // all the colours together and once for each. From 0 to 255 is all of them.
    let ranges = extra.u32("blending ranges' length")?;
    let ranges = extra.take(u64::from(ranges), "blending ranges")?;
    if ranges.chunks(4).any(|range| range != [0, 0, 255, 255]) {
        return not_yet(PSD, "blending ranges (a layer shown only over some greys), of bytes", ranges.len() as u64);
    }
    let length = extra.u8("name's length")?;
    let mut pascal = crate::error::text(usize::from(length) * 2)?;
    pascal.extend(extra.take(u64::from(length), "name")?.iter().copied().map(char::from));
    extra.skip(u64::from((4 - (1 + u32::from(length)) % 4) % 4).min(extra.remaining() as u64), "name's padding")?;
    let (mut name, mut fill) = (None, None);
    let mut keys = Vec::new();
    while extra.remaining() >= 12 {
        let signature = extra.tag("tagged block")?;
        if &signature != b"8BIM" && &signature != b"8B64" {
            return corrupt(PSD, "a layer's tagged block has neither signature the format gives one");
        }
        let key = extra.tag("tagged block")?;
        if keys.contains(&key) {
            return corrupt(PSD, "a layer has two tagged blocks of one key, and which of them it means is not said");
        }
        keys.try_reserve(1)?;
        keys.push(key);
        let length = extra.u32("tagged block's length")?;
        let mut data = Cursor::new(extra.take(u64::from(length), "tagged block")?, PSD, Order::Big);
        extra.padding(3);
        match &key {
            b"luni" => {
                let units = data.u32("Unicode name's length")?;
                let raw = data.take(u64::from(units) * 2, "Unicode name")?;
                let words = raw.as_chunks::<2>().0.iter().copied().map(u16::from_be_bytes);
                let mut decoded = String::new();
                for ch in char::decode_utf16(words) {
                    let ch = ch.unwrap_or(char::REPLACEMENT_CHARACTER);
                    decoded.try_reserve(ch.len_utf8())?;
                    decoded.push(ch);
                }
                name = Some(decoded);
            }
            b"iOpa" => fill = Some(data.u8("fill")?),
            // A divider of type 0 divides nothing; the others begin and end a group.
            b"lsct" | b"lsdk" => {
                if data.u32("section divider's type")? != 0 {
                    return unread(PSD, "group, by the block", key);
                }
            }
            // The channels the layer is kept out of: none.
            b"brst" if length == 0 => {}
            b"brst" => return unread(PSD, "layer kept out of some channels, by the block", key),
            b"SoLd" | b"SoLE" | b"PlLd" => return unread(PSD, "smart object, by the block", key),
            b"TySh" | b"tySh" => return unread(PSD, "type layer, by the block", key),
            b"lfx2" | b"lrFX" | b"lmfx" | b"lfxs" => return unread(PSD, "layer with effects, by the block", key),
            b"vmsk" | b"vsms" => return unread(PSD, "layer with a vector mask, by the block", key),
            b"levl" | b"curv" | b"hue2" | b"hue " | b"brit" | b"blnc" | b"blwh" | b"clrL" | b"vibA" | b"expA"
            | b"mixr" | b"selc" | b"nvrt" | b"post" | b"thrs" | b"grdm" | b"phfl" | b"CgEd" | b"SoCo" | b"GdFl"
            | b"PtFl" => return unread(PSD, "layer of an adjustment or a fill, by the block", key),
            known if HARMLESS.contains(&known) => {}
            _ => match NEUTRAL.iter().find(|(known, _, _)| **known == key) {
                Some((_, neutral, what)) => {
                    if data.u8("tagged block")? != *neutral {
                        return unread(PSD, what, key);
                    }
                }
                None => return unread(PSD, "layer's block", key),
            },
        }
    }
    if !extra.only_zeros() {
        return corrupt(PSD, "a layer's extra data ends within a tagged block");
    }
    Ok(Record {
        rect: Rect::new(left, top, right, bottom),
        channels,
        blend,
        opacity,
        clipped,
        hidden: flags & 0x02 != 0,
        fill,
        name: name.unwrap_or(pascal),
        mask,
    })
}

/// The blend mode a key names.
fn blend(key: [u8; 4]) -> Result<BlendMode, ReadError> {
    Ok(match &key {
        b"norm" => BlendMode::Normal,
        b"mul " => BlendMode::Multiply,
        b"scrn" => BlendMode::Screen,
        b"over" => BlendMode::Overlay,
        b"hLit" => BlendMode::HardLight,
        b"sLit" => BlendMode::SoftLight,
        b"dark" => BlendMode::Darken,
        b"lite" => BlendMode::Lighten,
        b"idiv" => BlendMode::ColourBurn,
        b"div " => BlendMode::ColourDodge,
        b"diff" => BlendMode::Difference,
        b"smud" => BlendMode::Exclusion,
        b"hue " => BlendMode::Hue,
        b"sat " => BlendMode::Saturation,
        b"colr" => BlendMode::Colour,
        b"lum " => BlendMode::Luminosity,
        b"lddg" => BlendMode::Add,
        _ => return unread(PSD, "blend mode", key),
    })
}

/// A layer's channels read and the layer put in the stack at `place`.
fn layer(
    cursor: &mut Cursor<'_>,
    place: usize,
    record: &Record,
    header: PsdHeader,
    decoder: &Decoder,
    stack: &mut Stack,
    budget: &mut Budget,
) -> Result<(), ReadError> {
    let bytes = usize::from(header.depth / 8);
    let (mut colour, mut alpha, mut mask) = ([None, None, None], None, None);
    for (i, &(id, length)) in record.channels.iter().enumerate() {
        if record.channels[..i].iter().any(|(before, _)| *before == id) {
            return corrupt(PSD, "a layer lists one of its channels twice");
        }
        let data = cursor.take(u64::from(length), "channel's data")?;
        let rect = match id {
            -2 => record
                .mask
                .map(|(rect, _)| rect)
                .ok_or(ReadError::Corrupt { format: PSD, what: "a layer has a mask's channel and no mask" })?,
            -1..=2 => record.rect,
            -3 => return not_yet(PSD, "channel (a mask of a vector's), by its id,", 3u8),
            other => return not_yet(PSD, "channel (a spot colour's), by its id,", other.unsigned_abs()),
        };
        let size = u64::from(rect.width()) * u64::from(rect.height()) * bytes as u64;
        budget.spend(size)?;
        let samples = channel(data, rect, bytes)?;
        match id {
            -1 => alpha = Some(samples),
            -2 => mask = Some(samples),
            c => colour[c as usize] = Some(samples),
        }
    }
    let [Some(r), Some(g), Some(b)] = colour else {
        return corrupt(PSD, "a layer lacks one of its red, green and blue channels");
    };
    if record.mask.is_some() && mask.is_none() {
        return corrupt(PSD, "a layer has a mask and no mask's channel");
    }
    let id: LayerId = stack.insert(place, &record.name)?;
    if !record.rect.is_empty() {
        budget.room.take(stack.tile_size(), record.rect, 8)?;
        colours(stack, id, record.rect, decoder, bytes, [r, g, b], alpha)?;
    }
    stack.set_blend(id, record.blend)?;
    stack.set_opacity(id, f32::from(record.opacity) / 255.0)?;
    if let Some(fill) = record.fill {
        stack.set_fill(id, f32::from(fill) / 255.0)?;
    }
    stack.set_visible(id, !record.hidden)?;
    if record.clipped {
        stack.set_clipped(id, true)?;
    }
    if let Some((rect, reveals)) = record.mask {
        let depth = if bytes == 1 { MaskDepth::U8 } else { MaskDepth::U16 };
        stack.add_mask(id, depth, reveals)?;
        if let Some(mut values) = mask.filter(|_| !rect.is_empty()) {
            budget.room.take(stack.tile_size(), rect, 2)?;
            let width = rect.width() as usize;
            for band in bands(rect, width * bytes) {
                let data = values.read(width * bytes, band.height() as usize)?;
                place::mask(stack, id, band, |x, y| decoder.fraction(sample(data, y * width + x, bytes)))?;
            }
        }
    }
    Ok(())
}

fn bands(rect: Rect, line: usize) -> impl Iterator<Item = Rect> {
    let rows = place::band_rows(line);
    (rect.y0..rect.y1)
        .step_by(rows)
        .map(move |y| Rect::new(rect.x0, y, rect.x1, y.saturating_add(rows as i32).min(rect.y1)))
}

fn colours(
    stack: &mut Stack,
    id: LayerId,
    rect: Rect,
    decoder: &Decoder,
    bytes: usize,
    [mut red, mut green, mut blue]: [Plane<'_>; 3],
    mut alpha: Option<Plane<'_>>,
) -> Result<(), ReadError> {
    let most = if bytes == 1 { 255 } else { u16::MAX };
    let width = rect.width() as usize;
    let line = width * bytes;
    for band in bands(rect, line) {
        let rows = band.height() as usize;
        let r = red.read(line, rows)?;
        let g = green.read(line, rows)?;
        let b = blue.read(line, rows)?;
        let a = alpha.as_mut().map(|plane| plane.read(line, rows)).transpose()?;
        place::pixels(stack, id, band, |x, y| {
            let s = |plane: &[u8]| sample(plane, y * width + x, bytes);
            decoder.colour([s(r), s(g), s(b), a.map_or(most, s)])
        })?;
    }
    Ok(())
}

/// Both row lengths and samples stay in the file. Only PackBits needs scratch.
struct Plane<'a> {
    counts: Option<Cursor<'a>>,
    data: Cursor<'a>,
    scratch: Vec<u8>,
}

impl Plane<'_> {
    fn read(&mut self, line: usize, rows: usize) -> Result<&[u8], ReadError> {
        let Some(counts) = &mut self.counts else {
            return self.data.take((line * rows) as u64, "channel's data");
        };
        self.scratch.clear();
        for _ in 0..rows {
            let count = u64::from(counts.u16("coded row's length")?);
            PsdLimits::DEFAULT.packed_row(count, line as u64)?;
            let coded = self.data.take(count, "coded row")?;
            self.scratch.try_reserve(line.min(coded.len().saturating_mul(64)))?;
            unpack(coded, line, &mut self.scratch)?;
        }
        Ok(&self.scratch)
    }
}

fn channel(data: &[u8], rect: Rect, bytes: usize) -> Result<Plane<'_>, ReadError> {
    let mut cursor = Cursor::new(data, PSD, Order::Big);
    let compression = cursor.u16("channel's compression")?;
    let counts = if rect.is_empty() {
        None
    } else {
        match compression {
            0 => {
                let size = rect.area() * bytes as u64;
                cursor = Cursor::new(cursor.take(size, "channel's data")?, PSD, Order::Big);
                None
            }
            1 => Some(Cursor::new(cursor.take(u64::from(rect.height()) * 2, "coded row's length")?, PSD, Order::Big)),
            2 | 3 => return not_yet(PSD, "channel compression (zip)", compression),
            other => return invalid(PSD, "channel compression", other),
        }
    };
    Ok(Plane { data: cursor, counts, scratch: Vec::new() })
}

/// The sample at `at` of a plane of `bytes` a sample, big-endian as the format keeps them, widened to 16 bits.
fn sample(plane: &[u8], at: usize, bytes: usize) -> u16 {
    if bytes == 1 { u16::from(plane[at]) } else { u16::from_be_bytes([plane[at * 2], plane[at * 2 + 1]]) }
}

/// Upper bound on available decoded bytes. A band reserves at most this much row by row.
#[must_use]
pub fn unpacked_at_most(size: usize, counts: &[u16], left: usize) -> usize {
    let declared = counts.iter().fold(0usize, |sum, count| sum.saturating_add(usize::from(*count)));
    size.min(declared.min(left).saturating_mul(64))
}

/// A PackBits-coded row of exactly `line` bytes, put at the end of `out`.
fn unpack(mut coded: &[u8], line: usize, out: &mut Vec<u8>) -> Result<(), ReadError> {
    let start = out.len();
    while let Some((&header, rest)) = coded.split_first() {
        coded = rest;
        let made = out.len() - start;
        match header {
            0..=127 => {
                let n = usize::from(header) + 1;
                let Some((run, rest)) = coded.split_at_checked(n) else {
                    return Err(ReadError::Truncated { format: PSD, what: "coded row" });
                };
                if made + n > line {
                    return corrupt(PSD, "a coded row makes more bytes than its row holds");
                }
                out.extend_from_slice(run);
                coded = rest;
            }
            128 => {}
            _ => {
                let n = 257 - usize::from(header);
                let Some((&byte, rest)) = coded.split_first() else {
                    return Err(ReadError::Truncated { format: PSD, what: "coded row" });
                };
                if made + n > line {
                    return corrupt(PSD, "a coded row makes more bytes than its row holds");
                }
                out.extend(std::iter::repeat_n(byte, n));
                coded = rest;
            }
        }
    }
    if out.len() - start != line {
        return corrupt(PSD, "a coded row makes fewer bytes than its row holds");
    }
    Ok(())
}

/// That the composite's bytes are all there, read past and not decoded.
fn whole(file: &mut Cursor<'_>, header: PsdHeader) -> Result<(), ReadError> {
    let line = u64::from(header.width) * u64::from(header.depth / 8);
    let rows = u64::from(header.height) * u64::from(header.channels);
    match file.u16("composite's compression")? {
        0 => file.skip(line * rows, "composite"),
        1 => {
            let mut total = 0u64;
            for _ in 0..rows {
                total += u64::from(file.u16("coded row's length")?);
            }
            file.skip(total, "composite")
        }
        // Its length is in the stream alone, so whether it is all there is not known without inflating it.
        zip @ (2 | 3) => not_yet(PSD, "composite compression (zip)", zip),
        other => invalid(PSD, "composite compression", other),
    }
}

/// The composite, as one layer, for a document of no layers: its red, green and blue, opaque. Nothing in such a document
/// says that a fourth channel is transparency, so one with more channels was refused before this.
fn composite(
    file: &mut Cursor<'_>,
    header: PsdHeader,
    decoder: &Decoder,
    stack: &mut Stack,
    budget: &mut Budget,
) -> Result<(), ReadError> {
    let bytes = usize::from(header.depth / 8);
    let (width, height) = (header.width as usize, header.height as usize);
    let rect = Rect::new(0, 0, header.width as i32, header.height as i32);
    let channels = usize::from(header.channels);
    let line = width * bytes;
    budget.spend(line as u64 * height as u64 * channels as u64)?;
    let compression = file.u16("composite's compression")?;
    let mut lengths = match compression {
        0 => None,
        1 => Some(Cursor::new(file.take((height * channels * 2) as u64, "coded row's length")?, PSD, Order::Big)),
        2 | 3 => return not_yet(PSD, "composite compression (zip)", compression),
        other => return invalid(PSD, "composite compression", other),
    };
    // The composite lists all row lengths before any rows. Walk the borrowed table
    // once to locate each plane, then consume the three planes in step.
    let mut plane = || -> Result<Plane<'_>, ReadError> {
        let (counts, size) = if let Some(table) = &mut lengths {
            let raw = table.take((height * 2) as u64, "coded row's length")?;
            let size = raw.as_chunks::<2>().0.iter().map(|v| u64::from(u16::from_be_bytes(*v))).sum();
            (Some(Cursor::new(raw, PSD, Order::Big)), size)
        } else {
            (None, line as u64 * height as u64)
        };
        let data =
            Cursor::new(file.take(size, if counts.is_some() { "coded row" } else { "composite" })?, PSD, Order::Big);
        Ok(Plane { data, counts, scratch: Vec::new() })
    };
    let planes = [plane()?, plane()?, plane()?];
    let id = stack.insert(0, "Image")?;
    budget.room.take(stack.tile_size(), rect, 8)?;
    colours(stack, id, rect, decoder, bytes, planes, None)
}
