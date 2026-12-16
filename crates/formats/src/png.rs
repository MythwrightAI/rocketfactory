//! PNG (ISO/IEC 15948, the W3C's PNG specification): the composite of a stack's region in sRGB, 8 or 16 bits a
//! sample, with or without alpha.
//!
//! The chunks are IHDR; sRGB, with the gAMA and cHRM the specification asks a writer of sRGB to add for readers that
//! know only those; the image data, deflated, in IDAT chunks of up to a mebibyte; and IEND. Each row is filtered the
//! way whose bytes, read as signed, sum smallest in magnitude, the specification's suggested choice.

use std::io::Write;

use rocketfactory_core::Rect;
use rocketfactory_raster::Stack;

use crate::WriteError;
use crate::crc::Crc32;
use crate::deflate::{Level, Zlib};
use crate::encode::{Alpha, Depth, Encoder, Encoding, Progress, Written, deflated_at_most, fits, rows};
use crate::limits::PngHeader;
use crate::out::Out;

/// The most pixels a side PNG holds.
const MOST_SIDE: u32 = (1 << 31) - 1;
/// How much image data an IDAT chunk holds at most.
const IDAT: usize = 1 << 20;

/// How to write a PNG.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PngOptions {
    /// Bits a sample.
    pub depth: Depth,
    /// Whether alpha is written; without it the composite is laid over white.
    pub alpha: bool,
    /// How hard the image data is compressed.
    pub level: Level,
}

impl Default for PngOptions {
    fn default() -> Self {
        Self { depth: Depth::Eight, alpha: true, level: Level::DEFAULT }
    }
}

/// `rect` of `stack`'s composite as a PNG file, written to `to` from where it stands. Returns the bytes written.
///
/// What is held at once is a band of the composite as tall as a tile, its samples and a mebibyte of image data; the
/// file itself goes to `to` as it is made.
///
/// # Errors
///
/// [`WriteError::EmptyRegion`], [`WriteError::TooLarge`] past 2³¹ − 1 a side, [`WriteError::PastLimit`] where a band
/// passes the stack's bytes and [`WriteError::Stack`] where the stack refuses its composite, each before anything is
/// written; and [`WriteError::Io`] as soon as the destination fails, the rest of the composite not made.
pub fn png<W: Write>(stack: &Stack, rect: Rect, options: PngOptions, to: &mut W) -> Result<u64, WriteError> {
    png_watched(stack, rect, options, to, &mut |_, _| {}).map(|written| written.bytes)
}

/// [`png`], telling `progress` each row done, and giving back the pixels with a sample clipped beside the bytes.
///
/// # Errors
///
/// As [`png`].
pub fn png_watched<W: Write>(
    stack: &Stack,
    rect: Rect,
    options: PngOptions,
    to: &mut W,
    progress: Progress<'_>,
) -> Result<Written, WriteError> {
    if rect.is_empty() {
        return Err(WriteError::EmptyRegion(rect));
    }
    let (width, height) = (rect.width(), rect.height());
    if width > MOST_SIDE || height > MOST_SIDE {
        return Err(WriteError::TooLarge { format: "PNG", size: (width, height), most: MOST_SIDE });
    }
    let channels: u64 = if options.alpha { 4 } else { 3 };
    // Beside a band: a row's samples, four rows of bytes (the row, the one above, and the filters tried), and the data.
    let line = 1 + u64::from(width) * channels * options.depth.bytes() as u64;
    fits(stack, rect, Some(u64::from(width) * 8 + line * 4 + 2 * IDAT as u64 + deflated_at_most(1 << 20)))?;

    let alpha = if options.alpha { Alpha::Straight } else { Alpha::Dropped };
    let encoder = Encoder::new(stack.working_space(), Encoding::Srgb, options.depth, alpha);
    let mut out = Out::new(to, 0);
    let mut writer = Png::new(width, height, options);
    let clipped = rows(stack, rect, &encoder, progress, |row| {
        writer.row(row);
        out.put(&std::mem::take(&mut writer.out))
    })?;
    out.put(&writer.finish())?;
    Ok(Written { bytes: out.at(), clipped })
}

/// The header [`png`] writes of `rect` with `options`: what a reader's limits
/// ([`PngLimits::header`](crate::limits::PngLimits::header)) are asked of before its image data is read, so that whether
/// a file will be read again can be asked before it is written. A region with no pixels has sides of 0.
#[must_use]
pub fn png_header(rect: Rect, options: PngOptions) -> PngHeader {
    PngHeader {
        width: rect.width(),
        height: rect.height(),
        bit_depth: options.depth.bits() as u8,
        colour_type: if options.alpha { 6 } else { 2 },
        compression: 0,
        filter: 0,
        interlace: 0,
    }
}

/// A PNG written a row at a time.
pub(crate) struct Png {
    out: Vec<u8>,
    zlib: Zlib,
    idat: Vec<u8>,
    depth: Depth,
    channels: usize,
    previous: Vec<u8>,
    current: Vec<u8>,
    trial: Vec<u8>,
}

impl Png {
    /// The signature and every chunk before the image data.
    pub(crate) fn new(width: u32, height: u32, options: PngOptions) -> Self {
        let channels = if options.alpha { 4 } else { 3 };
        let mut png = Self {
            out: b"\x89PNG\r\n\x1a\n".to_vec(),
            zlib: Zlib::new(options.level),
            idat: Vec::new(),
            depth: options.depth,
            channels,
            previous: vec![0; width as usize * channels * options.depth.bytes()],
            current: Vec::new(),
            trial: Vec::new(),
        };
        // Bit depth; colour type 6 (RGBA) or 2 (RGB); deflate; adaptive filtering; not interlaced: as `png_header`.
        let h = png_header(Rect::new(0, 0, width as i32, height as i32), options);
        let mut header = Vec::with_capacity(13);
        header.extend(h.width.to_be_bytes());
        header.extend(h.height.to_be_bytes());
        header.extend([h.bit_depth, h.colour_type, h.compression, h.filter, h.interlace]);
        png.chunk(*b"IHDR", &header);
        // Rendered perceptually; the gamma of 1/2.2 in hundred-thousandths; sRGB's white and primaries likewise.
        png.chunk(*b"sRGB", &[0]);
        png.chunk(*b"gAMA", &45_455u32.to_be_bytes());
        let chromaticities = [31_270u32, 32_900, 64_000, 33_000, 30_000, 60_000, 15_000, 6_000];
        png.chunk(*b"cHRM", &chromaticities.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>());
        png
    }

    /// One row of samples, left to right, alpha left out where the file has none.
    pub(crate) fn row(&mut self, samples: &[[u16; 4]]) {
        self.current.clear();
        for pixel in samples {
            for sample in &pixel[..self.channels] {
                match self.depth {
                    Depth::Eight => self.current.push(*sample as u8),
                    Depth::Sixteen => self.current.extend(sample.to_be_bytes()),
                }
            }
        }
        let filtered = self.filtered();
        self.zlib.write(&filtered);
        std::mem::swap(&mut self.previous, &mut self.current);
        self.idat.extend(self.zlib.take());
        while self.idat.len() >= IDAT {
            let rest = self.idat.split_off(IDAT);
            let full = std::mem::replace(&mut self.idat, rest);
            self.chunk(*b"IDAT", &full);
        }
    }

    /// The current row with the filter whose bytes sum smallest, its type first (the lowest type on a tie).
    fn filtered(&mut self) -> Vec<u8> {
        let bpp = self.channels * self.depth.bytes();
        let (row, up) = (&self.current, &self.previous);
        let mut best = Vec::new();
        let mut least = u64::MAX;
        self.trial.resize(row.len() + 1, 0);
        for kind in 0..5u8 {
            let trial = &mut self.trial;
            trial[0] = kind;
            for (i, out) in trial[1..].iter_mut().enumerate() {
                let (a, b) = (if i >= bpp { row[i - bpp] } else { 0 }, up[i]);
                let predicted = match kind {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                    _ => paeth(a, b, if i >= bpp { up[i - bpp] } else { 0 }),
                };
                *out = row[i].wrapping_sub(predicted);
            }
            let sum: u64 = trial[1..].iter().map(|b| u64::from((*b as i8).unsigned_abs())).sum();
            if sum < least {
                least = sum;
                best.clone_from(trial);
            }
        }
        best
    }

    /// The image data's last bytes and IEND, with whatever of the file is not yet taken.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        let zlib = std::mem::replace(&mut self.zlib, Zlib::new(Level::STORED));
        self.idat.extend(zlib.finish());
        let rest = std::mem::take(&mut self.idat);
        for piece in rest.chunks(IDAT) {
            self.chunk(*b"IDAT", piece);
        }
        self.chunk(*b"IEND", &[]);
        self.out
    }

    /// A chunk: its length, its type, its data and the CRC of the type and data.
    fn chunk(&mut self, kind: [u8; 4], data: &[u8]) {
        self.out.extend((data.len() as u32).to_be_bytes());
        self.out.extend(kind);
        self.out.extend(data);
        self.out.extend(Crc32::new().update(&kind).update(data).value().to_be_bytes());
    }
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
