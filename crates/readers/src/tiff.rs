//! TIFF (revision 6.0, with the deflate compression and ICC profile tags its later notes added): the first image of a
//! file, grey or RGB with or without unassociated alpha, 8 or 16 bits a sample, chunky, in strips, raw or deflated,
//! with or without horizontal differencing, as one layer of a stack.
//!
//! The first directory is the only one read. Its entry count and each entry's values are held to the limits and to
//! the file before they are taken; the fields that decide what is read go through [`TiffLimits::image`](rocketfactory_formats::limits::TiffLimits::image) before any
//! sample is allocated, and each strip is held to the bytes its rows take. The colours are sRGB unless the file embeds
//! a profile: then it must be one of those this repository's writers embed, sRGB's or a working space's linear light,
//! since no profile is read from a file yet. A white point or primaries given as fields must be sRGB's, and a transfer
//! function or the bits of a byte filled from the lowest are not read yet.
//!
//! The strips' lengths together are held to the file's: strips may lie anywhere in it, and many that shared the same
//! bytes would each be read again, the work growing with their number times their length.

use rocketfactory_colour::{TransferFunction, WorkingSpace};
use rocketfactory_core::{Format, Rect, Refusal, identify};
use rocketfactory_formats::limits::TiffImage;
use rocketfactory_formats::{Encoding, embedded_profile};
use rocketfactory_raster::{Format as Words, Stack};

use crate::bytes::{Cursor, Order};
use crate::decode::Decoder;
use crate::error::{corrupt, invalid, not_yet, within};
use crate::{Opened, ReadError, ReadOptions, inflate, place};

const TIFF: &str = "TIFF";

/// The most values an entry this reader reads may hold: a strip's offsets and lengths at most, and a profile's bytes.
const MOST_VALUES: u32 = 1 << 24;

/// sRGB's white point and its primaries (red, green and blue, each x and y), by the tags that give them.
const SRGB_COLOURS: [(u16, &str, &[f64]); 2] = [
    (318, "field of a white point other than sRGB's, by its tag,", &[0.3127, 0.3290]),
    (319, "field of primaries other than sRGB's, by its tag,", &[0.64, 0.33, 0.30, 0.60, 0.15, 0.06]),
];

/// One directory entry: its tag, its type, how many values, and where they are.
#[derive(Clone, Copy, Debug)]
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    /// The entry's last four bytes: the values themselves when they fit, else where they are.
    field: [u8; 4],
}

/// The TIFF `bytes`' first image as a stack of one layer, named "Image".
///
/// # Errors
///
/// [`ReadError::NotAllowed`] for a file that is no TIFF, and [`ReadError`]'s others for what the file breaks.
pub fn read(bytes: &[u8], options: &ReadOptions) -> Result<Stack, ReadError> {
    read_sized(bytes, options).map(|opened| opened.stack)
}

/// The TIFF `bytes` as [`read`] makes it, with its canvas: the image's width and height.
///
/// # Errors
///
/// As [`read`].
pub fn read_sized(bytes: &[u8], options: &ReadOptions) -> Result<Opened, ReadError> {
    if identify(bytes).map_err(ReadError::NotAllowed)? != Format::Tiff {
        return Err(ReadError::NotAllowed(Refusal::NotAllowed));
    }
    let limits = &options.tiff;
    let order = if bytes.starts_with(b"II") { Order::Little } else { Order::Big };
    let mut head = Cursor::new(bytes, TIFF, order);
    head.skip(4, "header")?;
    let first = head.u32("first directory's place")?;
    let mut directory = head.at(u64::from(first), "first directory")?;
    let count = directory.u16("directory's entry count")?;
    limits.directory(0, count)?;
    let mut entries = crate::error::buffer(usize::from(count))?;
    for _ in 0..count {
        let entry = Entry {
            tag: directory.u16("directory entry")?,
            kind: directory.u16("directory entry")?,
            count: directory.u32("directory entry")?,
            field: directory.tag("directory entry")?,
        };
        limits.entry(entry.kind, entry.count, field(entry, order), bytes.len() as u64)?;
        if entries.iter().any(|before: &Entry| before.tag == entry.tag) {
            return corrupt(TIFF, "its directory gives a field twice, and which of them it means is not said");
        }
        entries.push(entry);
    }
    // The next directory's place, which ends the directory; no other directory is read.
    directory.u32("next directory's place")?;
    let fields = Fields { entries: &entries, bytes, order };
    let one = |tag: u16, default: Option<u32>| fields.one(tag, default);
    let samples = one(277, Some(1))?;
    // Held before anything is made of it: it is a number from the file, and red, green, blue and alpha are the most read.
    if samples == 0 {
        return invalid(TIFF, "number of samples", samples);
    }
    if samples > 4 {
        return not_yet(TIFF, "number of samples", samples);
    }
    let mut bits = crate::error::buffer(samples as usize)?;
    if let Some(values) = fields.numbers(258)? {
        if values.len() as u32 != samples {
            return invalid(TIFF, "number of bits a sample given beside its samples", values.len() as u64);
        }
        bits.extend(values.into_iter().map(narrow));
    } else {
        bits.resize(samples as usize, 1);
    }
    let mut image = TiffImage {
        width: one(256, None)?,
        height: one(257, None)?,
        bits,
        photometric: narrow(one(262, None)?),
        compression: narrow(one(259, Some(1))?),
        predictor: narrow(one(317, Some(1))?),
        planar: narrow(one(284, Some(1))?),
        rows_per_strip: one(278, Some(u32::MAX))?,
    };
    for (tag, what) in [(322, "tile width (tiles, not strips)"), (330, "sub-image directories")] {
        if fields.find(tag).is_some() {
            return not_yet(TIFF, what, u64::from(tag));
        }
    }
    if one(274, Some(1))? != 1 {
        return not_yet(TIFF, "orientation", one(274, Some(1))?);
    }
    if one(266, Some(1))? != 1 {
        return not_yet(TIFF, "fill order (bits from the lowest)", one(266, Some(1))?);
    }
    if fields.find(301).is_some() {
        return not_yet(TIFF, "field of a transfer function, by its tag,", 301u16);
    }
    for (tag, what, srgb) in SRGB_COLOURS {
        let Some(given) = fields.rationals(tag)? else { continue };
        if given.len() != srgb.len() || !given.iter().zip(srgb).all(|(got, want)| (got - want).abs() <= 1e-3) {
            return not_yet(TIFF, what, tag);
        }
    }
    if let Some(formats) = fields.numbers(339)?
        && formats.iter().any(|f| *f != 1)
    {
        return not_yet(TIFF, "sample format (only unsigned whole numbers are read)", formats[0]);
    }
    let rows_per_strip = image.rows_per_strip.min(image.height);
    image.rows_per_strip = rows_per_strip;
    let (_, strips) = limits.image(&image)?;
    let extra = fields.numbers(338)?.unwrap_or_default();
    let colours = if image.photometric == 1 { 1 } else { 3 };
    match (samples - colours, extra.as_slice()) {
        (0, []) => {}
        (1, [2]) => {}
        (1, [1]) => return not_yet(TIFF, "kind of extra sample (associated alpha)", 1u8),
        (1, [other]) => return not_yet(TIFF, "kind of extra sample", *other),
        _ => return invalid(TIFF, "number of extra samples", extra.len() as u64),
    }
    let decoder = decoder(fields.bytes_of(34_675)?, options.space, u32::from(image.bits[0]))?;
    let offsets =
        fields.numbers(273)?.ok_or(ReadError::Corrupt { format: TIFF, what: "the image has no strip offsets" })?;
    let counts =
        fields.numbers(279)?.ok_or(ReadError::Corrupt { format: TIFF, what: "the image has no strip lengths" })?;
    if offsets.len() as u64 != strips || counts.len() as u64 != strips {
        return invalid(TIFF, "number of strips given, beside the strips its rows make", offsets.len() as u64);
    }
    let together = counts.iter().map(|count| u64::from(*count)).sum();
    within("bytes of strips, their lengths added up, beside the file's own", Some(together), bytes.len() as u64)?;
    let bytes_a_sample = usize::from(image.bits[0] / 8);
    let line = image.width as usize * samples as usize * bytes_a_sample;
    let mut stack = Stack::new(Words::F16, options.tile, options.space).with_limits(options.limits);
    let id = stack.insert(0, "Image")?;
    let (width, height) = (image.width as i32, image.height as i32);
    let most = if bytes_a_sample == 1 { 255 } else { u16::MAX };
    let samples = samples as usize;
    place::Room(options.stack_bytes).take(options.tile, Rect::new(0, 0, width, height), 8)?;
    let file = Cursor::new(bytes, TIFF, order);
    let band = line * place::band_rows(line);
    let mut top = 0;
    let mut write = |data: &mut [u8]| {
        if image.predictor == 2 {
            undifference(data, line, samples, bytes_a_sample, order);
        }
        let bottom = top + (data.len() / line) as i32;
        let rect = Rect::new(0, top, width, bottom);
        top = bottom;
        place::pixels(&mut stack, id, rect, |x, y| {
            let at = y * line + x * samples * bytes_a_sample;
            let s = |i: usize| {
                let at = at + i * bytes_a_sample;
                match (bytes_a_sample, order) {
                    (1, _) => u16::from(data[at]),
                    (_, Order::Little) => u16::from_le_bytes([data[at], data[at + 1]]),
                    (_, Order::Big) => u16::from_be_bytes([data[at], data[at + 1]]),
                }
            };
            decoder.colour(match samples {
                1 => [s(0), s(0), s(0), most],
                2 => [s(0), s(0), s(0), s(1)],
                3 => [s(0), s(1), s(2), most],
                _ => [s(0), s(1), s(2), s(3)],
            })
        })
    };
    let mut raw = Vec::new();
    for (i, (offset, count)) in offsets.iter().zip(&counts).enumerate() {
        let rows = (image.height - i as u32 * rows_per_strip).min(rows_per_strip) as usize;
        let expected = rows.checked_mul(line).ok_or(ReadError::Memory)?;
        let stored = file.at(u64::from(*offset), "strip")?.take(u64::from(*count), "strip")?;
        if image.compression != 1 {
            inflate::bands(stored.iter().copied(), expected, band, TIFF, &mut write)?;
        } else {
            let body = stored.get(..expected).ok_or(ReadError::Truncated { format: TIFF, what: "strip" })?;
            // One spare byte between each pair of rows is enough to shift the picture,
            // even if the writer left the final row unpadded.
            if rows > 1 && stored.len() - expected >= rows - 1 {
                return corrupt(TIFF, "a raw strip has spare bytes that could be padding between rows");
            }
            for part in body.chunks(band) {
                raw.clear();
                raw.try_reserve_exact(part.len())?;
                raw.extend_from_slice(part);
                write(&mut raw)?;
            }
        }
    }

    Ok(Opened { stack, width: image.width, height: image.height })
}

/// Upper bound on decoded bytes available across strips. Actual scratch holds only a band.
#[must_use]
pub fn reserved(declared: u64, counts: &[u32], deflated: bool) -> u64 {
    let each = if deflated { 1032 } else { 1 };
    let can = counts.iter().fold(0u64, |sum, count| sum.saturating_add(u64::from(*count).saturating_mul(each)));
    declared.min(can)
}

/// What the samples' colours are: sRGB with no profile, else the profile the writers embed that it is.
fn decoder(profile: Option<&[u8]>, space: WorkingSpace, bits: u32) -> Result<Decoder, ReadError> {
    let Some(profile) = profile else { return Ok(Decoder::new(space, Encoding::Srgb, bits)) };
    let made = |from: WorkingSpace, encoding: Encoding| embedded_profile(from, encoding).map(|p| p.bytes() == profile);
    if made(space, Encoding::Srgb).unwrap_or(false) {
        return Ok(Decoder::new(space, Encoding::Srgb, bits));
    }
    for from in WorkingSpace::ALL {
        if made(from, Encoding::WorkingLinear).unwrap_or(false) {
            return Ok(Decoder::from(from, TransferFunction::Linear, space, bits));
        }
    }
    not_yet(
        TIFF,
        "embedded profile (only sRGB's and a working space's linear light are known), of bytes",
        profile.len() as u64,
    )
}

/// Horizontal differencing undone in place, sample by sample along each row.
fn undifference(data: &mut [u8], line: usize, samples: usize, bytes: usize, order: Order) {
    for row in data.chunks_exact_mut(line) {
        for i in samples..row.len() / bytes {
            let (at, left) = (i * bytes, (i - samples) * bytes);
            if bytes == 1 {
                row[at] = row[at].wrapping_add(row[left]);
            } else {
                let get = |r: &[u8], at: usize| match order {
                    Order::Little => u16::from_le_bytes([r[at], r[at + 1]]),
                    Order::Big => u16::from_be_bytes([r[at], r[at + 1]]),
                };
                let sum = get(row, at).wrapping_add(get(row, left));
                let out = match order {
                    Order::Little => sum.to_le_bytes(),
                    Order::Big => sum.to_be_bytes(),
                };
                row[at..at + 2].copy_from_slice(&out);
            }
        }
    }
}

/// An entry's four bytes as the place of its values.
const fn field(entry: Entry, order: Order) -> u32 {
    match order {
        Order::Little => u32::from_le_bytes(entry.field),
        Order::Big => u32::from_be_bytes(entry.field),
    }
}

/// A short field's value; one too large for its field is refused where it is checked.
fn narrow(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

/// The directory's entries, and the file their values are in.
struct Fields<'a> {
    entries: &'a [Entry],
    bytes: &'a [u8],
    order: Order,
}

impl<'a> Fields<'a> {
    fn find(&self, tag: u16) -> Option<&'a Entry> {
        self.entries.iter().find(|e| e.tag == tag)
    }

    /// The values of `tag`, as many as it holds, where they are bytes, shorts or longs.
    fn numbers(&self, tag: u16) -> Result<Option<Vec<u32>>, ReadError> {
        let Some(entry) = self.find(tag) else { return Ok(None) };
        if entry.count > MOST_VALUES {
            return Err(ReadError::Refused(rocketfactory_formats::limits::Refused::Limit(Refusal::PastLimit {
                what: "values of a directory entry",
                asked: Some(u64::from(entry.count)),
                limit: u64::from(MOST_VALUES),
            })));
        }
        let size: u64 = match entry.kind {
            1 => 1,
            3 => 2,
            4 => 4,
            other => return invalid(TIFF, "field type of a number", other),
        };
        let raw = self.raw(entry, size)?;
        let mut cursor = Cursor::new(raw, TIFF, self.order);
        let mut out = crate::error::buffer(entry.count as usize)?;
        for _ in 0..entry.count {
            out.push(match size {
                1 => u32::from(cursor.u8("entry's values")?),
                2 => u32::from(cursor.u16("entry's values")?),
                _ => cursor.u32("entry's values")?,
            });
        }
        Ok(Some(out))
    }

    /// The fractions `tag` holds, each a long over a long.
    fn rationals(&self, tag: u16) -> Result<Option<Vec<f64>>, ReadError> {
        let Some(entry) = self.find(tag) else { return Ok(None) };
        if entry.kind != 5 {
            return invalid(TIFF, "field type of a fraction", entry.kind);
        }
        // None read here holds more than three colours' x and y.
        if entry.count > 6 {
            return invalid(TIFF, "number of fractions of a field", entry.count);
        }
        let mut cursor = Cursor::new(self.raw(entry, 8)?, TIFF, self.order);
        let mut out = crate::error::buffer(entry.count as usize)?;
        for _ in 0..entry.count {
            let (over, under) = (cursor.u32("entry's values")?, cursor.u32("entry's values")?);
            out.push(f64::from(over) / f64::from(under));
        }
        Ok(Some(out))
    }

    /// The one value of `tag`, or `default` where it is not there.
    fn one(&self, tag: u16, default: Option<u32>) -> Result<u32, ReadError> {
        match (self.numbers(tag)?, default) {
            (Some(values), _) if values.len() == 1 => Ok(values[0]),
            (Some(values), _) => invalid(TIFF, "number of values of a field that holds one", values.len() as u64),
            (None, Some(default)) => Ok(default),
            (None, None) => invalid(TIFF, "missing field, by its tag,", tag),
        }
    }

    /// The bytes of `tag`, an undefined or byte field.
    fn bytes_of(&self, tag: u16) -> Result<Option<&'a [u8]>, ReadError> {
        let Some(entry) = self.find(tag) else { return Ok(None) };
        if entry.kind != 7 && entry.kind != 1 {
            return invalid(TIFF, "field type of a profile", entry.kind);
        }
        if entry.count > MOST_VALUES {
            return invalid(TIFF, "length of a profile", entry.count);
        }
        self.raw(entry, 1).map(Some)
    }

    /// An entry's values' bytes: in the entry itself when four or fewer, else from where it says.
    fn raw(&self, entry: &'a Entry, size: u64) -> Result<&'a [u8], ReadError> {
        let length = size * u64::from(entry.count);
        if length <= 4 {
            return Ok(&entry.field[..length as usize]);
        }
        let at = u64::from(field(*entry, self.order));
        Cursor::new(self.bytes, TIFF, self.order).at(at, "entry's values")?.take(length, "entry's values")
    }
}
