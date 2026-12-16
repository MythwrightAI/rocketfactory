//! The layered document format whose files begin `8BPS`, as its publisher's specification describes it: a stack's
//! pixel layers, each with its blend mode, opacity, fill, visibility, clipping and mask, and the composite, in RGB
//! of 8 or 16 bits, the sRGB profile embedded.
//!
//! Layers are written bottom first, as the format keeps them. Eight-bit layer channels are PackBits-coded a row at a
//! time; sixteen-bit ones are written raw, and their layer records go in an `Lr16` block, where readers of 16-bit
//! files look for them. The composite is written raw at both depths, so each band of it is put in place in its four
//! channels as it is made. It is the stack's own, in linear light; a reader that blends the layers itself, in the
//! file's encoded values, may make a slightly different one, and in 8 bits it is laid over white, which those readers take out again (decision 0020). Groups and adjustment layers are not
//! written yet, and are refused in a sentence rather than flattened silently.

mod packbits;

use std::io::{Seek, Write};

use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{BlendMode, Entry, Format, Layer, Stack, StackError};

use crate::WriteError;
use crate::encode::{Alpha, Depth, Encoder, Encoding, fits, rows};
use crate::out::{Out, start};

/// The most pixels a side the format holds (its large-document variant holds more, and is not written).
const MOST_SIDE: u32 = 30_000;

/// How to write the layered document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PsdOptions {
    /// Bits a sample.
    pub depth: Depth,
}

impl Default for PsdOptions {
    fn default() -> Self {
        Self { depth: Depth::Sixteen }
    }
}

/// The format's four-letter key for each blend mode. Add is its linear dodge.
const fn key(mode: BlendMode) -> &'static [u8; 4] {
    match mode {
        BlendMode::Normal => b"norm",
        BlendMode::Multiply => b"mul ",
        BlendMode::Screen => b"scrn",
        BlendMode::Overlay => b"over",
        BlendMode::HardLight => b"hLit",
        BlendMode::SoftLight => b"sLit",
        BlendMode::Darken => b"dark",
        BlendMode::Lighten => b"lite",
        BlendMode::ColourBurn => b"idiv",
        BlendMode::ColourDodge => b"div ",
        BlendMode::Difference => b"diff",
        BlendMode::Exclusion => b"smud",
        BlendMode::Hue => b"hue ",
        BlendMode::Saturation => b"sat ",
        BlendMode::Colour => b"colr",
        BlendMode::Luminosity => b"lum ",
        BlendMode::Add => b"lddg",
    }
}

/// `rect` of `stack` as a layered document, written to `to` from where it stands: its pixel layers within `rect`, and
/// its composite. Returns the bytes written.
///
/// What is held at once is a band of one layer's channel, or of the composite, as tall as a tile; the file goes to `to`
/// as it is made, and each length is filled in once what it measures is written.
///
/// # Errors
///
/// Before anything is written: [`WriteError::EmptyRegion`], [`WriteError::TooLarge`] past 30,000 a side,
/// [`WriteError::NotAPixelLayer`] for a group or an adjustment layer, [`WriteError::LayerCount`] for a stack with no
/// layers or more than the format counts, [`WriteError::Stack`] for a stack of 16-bit integers (its words are its
/// file's, not yet composited) or one that refuses its composite, [`WriteError::FileTooLarge`] where a section could
/// pass 4 GiB, [`WriteError::PastLimit`] where what is held passes the stack's bytes, and [`WriteError::Profile`].
/// [`WriteError::Io`] as soon as the destination fails, the rest not made.
pub fn psd<W: Write + Seek>(stack: &Stack, rect: Rect, options: PsdOptions, to: &mut W) -> Result<u64, WriteError> {
    if rect.is_empty() {
        return Err(WriteError::EmptyRegion(rect));
    }
    let (width, height) = (rect.width(), rect.height());
    if width > MOST_SIDE || height > MOST_SIDE {
        return Err(WriteError::TooLarge { format: "the layered format", size: (width, height), most: MOST_SIDE });
    }
    if stack.format() == Format::U16 {
        return Err(WriteError::Stack(StackError::EncodedWords));
    }
    let layers: Vec<&Layer> = pixel_layers(stack.entries())?;
    // With no layers there is no count to be negative, which is what marks the composite's fourth channel as its
    // transparency: a reader would take it for a saved selection.
    let count = i16::try_from(layers.len()).map_err(|_| WriteError::LayerCount(layers.len()))?;
    if count == 0 {
        return Err(WriteError::LayerCount(0));
    }
    let depth = options.depth;
    // The readers of 8-bit files take white back out of a composite by its alpha, so it is put in.
    let alpha = if depth == Depth::Eight { Alpha::Matted } else { Alpha::Straight };
    let encoder = Encoder::new(stack.working_space(), Encoding::Srgb, depth, alpha);
    let profile = encoder.profile()?;
    let placed: Vec<Rect> = layers.iter().map(|layer| layer.pixels().bounds().intersect(rect)).collect();
    let section = placed.iter().zip(&layers).try_fold(1024u64, |sum, (place, layer)| {
        let channels = 4 + u64::from(layer.mask().is_some());
        sum.checked_add(channels_at_most(*place, channels, depth))?.checked_add(512 + layer.name().len() as u64 * 3)
    });
    let most = u64::from(u32::MAX);
    match section {
        Some(asked) if asked <= most => {}
        asked => {
            return Err(WriteError::FileTooLarge {
                format: "the layered format",
                asked: asked.unwrap_or(u64::MAX),
                most,
            });
        }
    }
    // Beside a band of the composite, or of a layer's pixels: one channel of it as samples and as they are coded.
    let band = u64::from(width) * u64::from(stack.tile_size().side().min(height));
    fits(stack, rect, band.checked_mul(2 + 2 * depth.bytes() as u64 + 1))?;

    let start = start(to)?;
    let mut out = Out::new(to, start);
    let mut header = Vec::with_capacity(30);
    header.extend(b"8BPS");
    header.extend(1u16.to_be_bytes());
    header.extend([0; 6]);
    header.extend(4u16.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend(width.to_be_bytes());
    header.extend((depth.bits() as u16).to_be_bytes());
    header.extend(3u16.to_be_bytes());
    header.extend(0u32.to_be_bytes());
    out.put(&header)?;
    // Image resources: the ICC profile (resource 1039), named nothing.
    let resources = out.section()?;
    out.put(b"8BIM")?;
    out.put(&1039u16.to_be_bytes())?;
    out.put(&[0, 0])?;
    out.put(&(profile.bytes().len() as u32).to_be_bytes())?;
    out.put(profile.bytes())?;
    out.pad(resources, 2)?;
    out.close(resources)?;

    let layers_and_masks = out.section()?;
    if depth == Depth::Eight {
        let info = out.section()?;
        layer_info(&mut out, stack, &layers, (rect, &placed), &encoder, depth)?;
        out.pad(info, 2)?;
        out.close(info)?;
    } else {
        out.put(&0u32.to_be_bytes())?;
    }
    // No global layer mask.
    out.put(&0u32.to_be_bytes())?;
    if depth == Depth::Sixteen {
        out.put(b"8BIMLr16")?;
        let block = out.section()?;
        layer_info(&mut out, stack, &layers, (rect, &placed), &encoder, depth)?;
        out.pad(block, 4)?;
        out.close(block)?;
    }
    out.close(layers_and_masks)?;

    // The composite, raw, its four channels one after another, each band's rows put in place in each.
    out.put(&0u16.to_be_bytes())?;
    let base = out.at();
    let line = u64::from(width) * depth.bytes() as u64;
    let plane = line * u64::from(height);
    let mut y = 0u64;
    let mut bytes = Vec::new();
    // Its pixels' samples are held as the layers' are, clipped or not; nothing here reports them.
    rows(stack, rect, &encoder, &mut |_, _| {}, |row| {
        for c in 0..4 {
            bytes.clear();
            row.iter().for_each(|pixel| sample(&mut bytes, pixel[c], depth));
            out.patch(base + c as u64 * plane + y * line, &bytes)?;
        }
        y += 1;
        Ok(())
    })?;
    Ok(out.at())
}

/// The stack's entries as pixel layers, bottom first, or the first that is not one.
fn pixel_layers(entries: &[Entry]) -> Result<Vec<&Layer>, WriteError> {
    entries.iter().map(|entry| entry.as_layer().ok_or(WriteError::NotAPixelLayer(entry.id()))).collect()
}

/// The most bytes `channels` channels of `rect` take, PackBits-coded at worst or raw, with their counts.
fn channels_at_most(rect: Rect, channels: u64, depth: Depth) -> u64 {
    let line = u64::from(rect.width()) * depth.bytes() as u64;
    let row = match depth {
        Depth::Eight => packbits::at_most(line as usize) as u64 + 2,
        Depth::Sixteen => line,
    };
    channels * (2 + row * u64::from(rect.height()))
}

/// Where `place`, a part of `region`, is on the file's canvas, whose corner is the region's: top, left, bottom, right.
fn edges(region: Rect, place: Rect) -> [i32; 4] {
    if place.is_empty() {
        return [0; 4];
    }
    [place.y0 - region.y0, place.x0 - region.x0, place.y1 - region.y0, place.x1 - region.x0]
}

/// The layer records and every layer's channels, each placed within the region written: the count, negative since the
/// composite's fourth channel is its transparency.
fn layer_info<W: Write + Seek>(
    out: &mut Out<'_, W>,
    stack: &Stack,
    layers: &[&Layer],
    (region, placed): (Rect, &[Rect]),
    encoder: &Encoder,
    depth: Depth,
) -> Result<(), WriteError> {
    out.put(&(-(layers.len() as i16)).to_be_bytes())?;
    // Where each channel's length is to be written once its data is.
    let mut lengths: Vec<Vec<u64>> = Vec::with_capacity(layers.len());
    for (layer, place) in layers.iter().zip(placed) {
        let mut record = Vec::new();
        let edges = edges(region, *place);
        for edge in edges {
            record.extend(edge.to_be_bytes());
        }
        let ids: &[i16] = if layer.mask().is_some() { &[-1, 0, 1, 2, -2] } else { &[-1, 0, 1, 2] };
        record.extend((ids.len() as u16).to_be_bytes());
        let mut at = Vec::new();
        for id in ids {
            record.extend(id.to_be_bytes());
            at.push(out.at() + record.len() as u64);
            record.extend(0u32.to_be_bytes());
        }
        lengths.push(at);
        record.extend(b"8BIM");
        record.extend(key(layer.blend()));
        record.push(Depth::Eight.quantise(layer.opacity()) as u8);
        record.push(u8::from(layer.clipped()));
        record.push(if layer.visible() { 0 } else { 2 });
        record.push(0);
        // The extra data: its length, the mask, no blending ranges, the name and the tagged blocks.
        let mut extra = Vec::new();
        match layer.mask() {
            None => extra.extend(0u32.to_be_bytes()),
            Some(mask) => {
                extra.extend(20u32.to_be_bytes());
                for edge in edges {
                    extra.extend(edge.to_be_bytes());
                }
                extra.extend([if mask.reveals() { 255 } else { 0 }, 0, 0, 0]);
            }
        }
        extra.extend(0u32.to_be_bytes());
        let name: Vec<u8> = layer.name().chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }).take(255).collect();
        let start = extra.len();
        extra.push(name.len() as u8);
        extra.extend(&name);
        extra.resize(start + (1 + name.len()).div_ceil(4) * 4, 0);
        let units: Vec<u16> = layer.name().encode_utf16().collect();
        let mut unicode = (units.len() as u32).to_be_bytes().to_vec();
        units.iter().for_each(|u| unicode.extend(u.to_be_bytes()));
        tagged(&mut extra, b"luni", &unicode);
        if layer.fill() < 1.0 {
            tagged(&mut extra, b"iOpa", &[Depth::Eight.quantise(layer.fill()) as u8]);
        }
        record.extend((extra.len() as u32).to_be_bytes());
        record.extend(extra);
        out.put(&record)?;
    }
    for ((layer, place), at) in layers.iter().zip(placed).zip(&lengths) {
        let channels = if layer.mask().is_some() { 5 } else { 4 };
        for (channel, at) in at.iter().enumerate().take(channels) {
            let begun = out.at();
            channel_data(out, stack, layer, *place, encoder, depth, channel)?;
            let length = u32::try_from(out.at() - begun).map_err(|_| WriteError::FileTooLarge {
                format: "a channel of the layered format",
                asked: out.at() - begun,
                most: u64::from(u32::MAX),
            })?;
            out.patch(*at, &length.to_be_bytes())?;
        }
    }
    Ok(())
}

/// Channel `channel` of `layer` over `place` (alpha, red, green, blue, then its mask), its compression first: PackBits
/// in 8 bits, its rows' coded lengths filled in after them, raw in 16. The layer is read a band of rows at a time.
fn channel_data<W: Write + Seek>(
    out: &mut Out<'_, W>,
    stack: &Stack,
    layer: &Layer,
    place: Rect,
    encoder: &Encoder,
    depth: Depth,
    channel: usize,
) -> Result<(), WriteError> {
    let packed = depth == Depth::Eight && !place.is_empty();
    out.put(&u16::from(packed).to_be_bytes())?;
    let counts_at = out.at();
    if packed {
        out.put(&vec![0; place.height() as usize * 2])?;
    }
    let mut counts = Vec::with_capacity(place.height() as usize * 2);
    let band = stack.tile_size().side() as i32;
    let mut y = place.y0;
    let (mut row, mut coded) = (Vec::new(), Vec::new());
    while y < place.y1 {
        let part = Rect::new(place.x0, y, place.x1, y.saturating_add(band).min(place.y1));
        let values: Vec<u16> = if channel == 4 {
            stack.read_mask(layer.id(), part)?.into_iter().map(|v| depth.quantise(v)).collect()
        } else {
            let index = [3, 0, 1, 2][channel];
            let pixels: Vec<Rgba> = stack.read(layer.id(), part)?;
            pixels.into_iter().map(|p| encoder.straight(p)[index]).collect()
        };
        coded.clear();
        for line in values.chunks_exact(place.width() as usize) {
            row.clear();
            line.iter().for_each(|v| sample(&mut row, *v, depth));
            if packed {
                let before = coded.len();
                packbits::pack(&row, &mut coded);
                counts.extend(((coded.len() - before) as u16).to_be_bytes());
            } else {
                coded.extend(&row);
            }
        }
        out.put(&coded)?;
        y = part.y1;
    }
    if packed {
        out.patch(counts_at, &counts)?;
    }
    Ok(())
}

/// A sample, big-endian.
fn sample(out: &mut Vec<u8>, value: u16, depth: Depth) {
    match depth {
        Depth::Eight => out.push(value as u8),
        Depth::Sixteen => out.extend(value.to_be_bytes()),
    }
}

/// A block of additional layer information onto `extra`: its signature, key, length and data, padded to four bytes.
fn tagged(extra: &mut Vec<u8>, key: &[u8; 4], data: &[u8]) {
    let padded = data.len().div_ceil(4) * 4;
    extra.extend(b"8BIM");
    extra.extend(key);
    extra.extend((padded as u32).to_be_bytes());
    extra.extend(data);
    extra.resize(extra.len() + padded - data.len(), 0);
}
