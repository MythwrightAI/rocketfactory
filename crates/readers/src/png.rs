//! PNG (the W3C's PNG specification, ISO/IEC 15948): one image, grey or colour, with or without alpha, 8 or 16 bits a
//! sample, as one layer of a stack.
//!
//! Every chunk's length is held to the chunk limits and to what remains before its data is taken, and its CRC must
//! match. IHDR must come first, and its numbers go through [`PngLimits::header`] before anything is allocated: what the
//! image data must inflate to is known then, and the stream is held to exactly that. A critical chunk not read here
//! is refused; an ancillary one is passed over, as the specification makes them to be, but for those the picture would
//! be wrong without: what the colours are, which must be sRGB (iCCP, gAMA, cHRM and cICP), and transparency apart from
//! the samples (tRNS), which is not read yet.

use rocketfactory_core::{Format, Rect, identify};
use rocketfactory_formats::limits::{PngHeader, PngLimits};
use rocketfactory_formats::{Crc32, Encoding};
use rocketfactory_raster::{Format as Words, Stack};

use crate::bytes::{Cursor, Order};
use crate::decode::Decoder;
use crate::error::{corrupt, not_yet, unread};
use crate::{Opened, ReadError, ReadOptions, inflate, place};

const PNG: &str = "PNG";

/// sRGB's white and primaries, as cHRM gives them in hundred-thousandths.
const SRGB_CHROMATICITIES: [u32; 8] = [31_270, 32_900, 64_000, 33_000, 30_000, 60_000, 15_000, 6_000];

/// The PNG `bytes` as a stack of one layer, named "Image".
///
/// # Errors
///
/// [`ReadError::NotAllowed`] for a file that is no PNG, and [`ReadError`]'s others for what the file breaks.
pub fn read(bytes: &[u8], options: &ReadOptions) -> Result<Stack, ReadError> {
    read_sized(bytes, options).map(|opened| opened.stack)
}

/// The PNG `bytes` as [`read`] makes it, with its canvas: the header's width and height.
///
/// # Errors
///
/// As [`read`].
pub fn read_sized(bytes: &[u8], options: &ReadOptions) -> Result<Opened, ReadError> {
    if identify(bytes).map_err(ReadError::NotAllowed)? != Format::Png {
        return Err(ReadError::NotAllowed(rocketfactory_core::Refusal::NotAllowed));
    }
    let image = image(bytes, &options.png)?;
    let mut stack = Stack::new(Words::F16, options.tile, options.space).with_limits(options.limits);
    let id = stack.insert(0, "Image")?;
    let decoder = Decoder::new(options.space, Encoding::Srgb, u32::from(image.header.bit_depth));
    let channels = image.channels;
    let (width, height) = (image.header.width, image.header.height);
    let sample = image.sampler();
    let rect = Rect::new(0, 0, width as i32, height as i32);
    place::pixels(&mut stack, &mut place::Room(options.stack_bytes), id, rect, |x, y| {
        let at = y * image.row + 1 + x * channels * image.bytes;
        let s = |i: usize| sample(at + i * image.bytes);
        let most = if image.bytes == 1 { 255 } else { u16::MAX };
        decoder.colour(match channels {
            1 => [s(0), s(0), s(0), most],
            2 => [s(0), s(0), s(0), s(1)],
            3 => [s(0), s(1), s(2), most],
            _ => [s(0), s(1), s(2), s(3)],
        })
    })?;
    Ok(Opened { stack, width, height })
}

/// A PNG's header and its rows, unfiltered, each still led by its filter byte.
struct Image {
    header: PngHeader,
    channels: usize,
    bytes: usize,
    row: usize,
    data: Vec<u8>,
}

impl Image {
    /// The sample at byte `at`, as many bits as the image has.
    fn sampler(&self) -> impl Fn(usize) -> u16 + '_ {
        move |at| {
            if self.bytes == 1 {
                u16::from(self.data[at])
            } else {
                u16::from_be_bytes([self.data[at], self.data[at + 1]])
            }
        }
    }
}

/// The chunks of `bytes`, read and checked, and the image data inflated and unfiltered.
fn image(bytes: &[u8], limits: &PngLimits) -> Result<Image, ReadError> {
    let mut cursor = Cursor::new(bytes, PNG, Order::Big);
    cursor.skip(8, "signature")?;
    let (mut header, mut expected, mut data) = (None, 0u64, Vec::new());
    // Where the image data stands: not begun, under way, or done, so its chunks are one after another.
    let (mut ancillary, mut index, mut stage) = (0u64, 0u64, 0u8);
    loop {
        let length = cursor.u32("chunk's length")?;
        let kind = cursor.tag("chunk's type")?;
        let is_ancillary = kind[0] & 0x20 != 0;
        limits.chunk(index, length, is_ancillary, ancillary)?;
        if is_ancillary {
            ancillary += u64::from(length);
        }
        let body = cursor.take(u64::from(length), "chunk's data")?;
        let crc = cursor.u32("chunk's checksum")?;
        if Crc32::new().update(&kind).update(body).value() != crc {
            return corrupt(PNG, "a chunk's checksum does not match its type and data");
        }
        if index == 0 && &kind != b"IHDR" {
            return corrupt(PNG, "the first chunk is not IHDR");
        }
        index += 1;
        match &kind {
            b"IHDR" => {
                if header.is_some() {
                    return corrupt(PNG, "IHDR comes twice");
                }
                if body.len() != 13 {
                    return corrupt(PNG, "IHDR is not 13 bytes");
                }
                let mut h = Cursor::new(body, PNG, Order::Big);
                let parsed = PngHeader {
                    width: h.u32("width")?,
                    height: h.u32("height")?,
                    bit_depth: h.u8("bit depth")?,
                    colour_type: h.u8("colour type")?,
                    compression: h.u8("compression method")?,
                    filter: h.u8("filter method")?,
                    interlace: h.u8("interlace method")?,
                };
                expected = limits.header(parsed)?;
                header = Some(parsed);
            }
            b"IDAT" => {
                if stage == 2 {
                    return corrupt(PNG, "image data comes in chunks that are not one after another");
                }
                // Reserved once, at the first: this chunk and every byte after it, which holds every chunk still to
                // come and is never more than the file. So the joined data is never regrown, its old and new both held.
                if stage == 0 {
                    data.reserve_exact(body.len() + cursor.remaining());
                }
                data.extend_from_slice(body);
                stage = 1;
            }
            b"IEND" => break,
            b"PLTE" => {}
            b"iCCP" => return not_yet(PNG, "colour profile (iCCP), beside sRGB,", length),
            b"gAMA" => {
                let gamma = Cursor::new(body, PNG, Order::Big).u32("gamma")?;
                if !(45_454..=45_456).contains(&gamma) {
                    return not_yet(PNG, "gamma, beside sRGB's 45,455,", gamma);
                }
            }
            b"cHRM" => {
                let mut c = Cursor::new(body, PNG, Order::Big);
                for want in SRGB_CHROMATICITIES {
                    let got = c.u32("chromaticities")?;
                    if got.abs_diff(want) > 10 {
                        return not_yet(PNG, "white or primaries, beside sRGB's,", got);
                    }
                }
            }
            // Primaries, transfer function, matrix and range by their code points: sRGB's, full range.
            b"cICP" if body != [1, 13, 0, 1] => {
                return unread(PNG, "chunk of colours other than sRGB's, by their code points,", kind);
            }
            b"tRNS" => return unread(PNG, "chunk of transparency apart from the samples,", kind),
            _ if !is_ancillary => return unread(PNG, "critical chunk", kind),
            _ => {}
        }
        if &kind != b"IDAT" && stage == 1 {
            stage = 2;
        }
    }
    let Some(header) = header else { return corrupt(PNG, "the file has no IHDR") };
    if data.is_empty() {
        return corrupt(PNG, "the file has no image data");
    }
    let expected = usize::try_from(expected)
        .map_err(|_| ReadError::Corrupt { format: PNG, what: "the image is past what this machine holds" })?;
    let mut rows = inflate::zlib(&data, expected, PNG)?.bytes;
    let channels = match header.colour_type {
        0 => 1,
        4 => 2,
        2 => 3,
        _ => 4,
    };
    let bytes = usize::from(header.bit_depth / 8);
    let row = 1 + header.width as usize * channels * bytes;
    unfilter(&mut rows, row, channels * bytes)?;
    Ok(Image { header, channels, bytes, row, data: rows })
}

/// Each row's filter undone in place, its filter byte left where it is.
fn unfilter(data: &mut [u8], row: usize, bpp: usize) -> Result<(), ReadError> {
    for y in 0..data.len() / row {
        let (done, rest) = data.split_at_mut(y * row);
        let up: &[u8] = if y == 0 { &[] } else { &done[(y - 1) * row + 1..] };
        let (filter, line) = rest[..row].split_first_mut().expect("a row holds its filter byte");
        let above = |i: usize| up.get(i).copied().unwrap_or(0);
        match *filter {
            0 => {}
            1 => (bpp..line.len()).for_each(|i| line[i] = line[i].wrapping_add(line[i - bpp])),
            2 => (0..line.len()).for_each(|i| line[i] = line[i].wrapping_add(above(i))),
            3 => {
                for i in 0..line.len() {
                    let left = if i >= bpp { line[i - bpp] } else { 0 };
                    line[i] = line[i].wrapping_add(((u16::from(left) + u16::from(above(i))) / 2) as u8);
                }
            }
            4 => {
                for i in 0..line.len() {
                    let left = if i >= bpp { line[i - bpp] } else { 0 };
                    let corner = if i >= bpp { above(i - bpp) } else { 0 };
                    line[i] = line[i].wrapping_add(paeth(left, above(i), corner));
                }
            }
            other => return crate::error::invalid(PNG, "row's filter type", other),
        }
    }
    Ok(())
}

/// Paeth's predictor: whichever of left, above and above-left is nearest to `left + above − above-left`.
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}
