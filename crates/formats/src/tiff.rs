//! TIFF (revision 6.0, baseline, with the deflate compression and ICC profile tags its later notes added): the
//! composite of a stack's region as RGB or RGBA, 16 or 8 bits a sample, little-endian, chunky, in strips.
//!
//! Strips hold about a mebibyte of samples each. Deflated, each strip is a zlib stream of its own after horizontal
//! differencing (predictor 2), sample by sample, which is what makes smooth 16-bit images small. Alpha is unassociated
//! (straight), as the working space keeps it. The ICC profile of the samples is embedded, so a reader knows whether
//! they are sRGB or the working space's linear light.

use std::io::{Seek, Write};

use rocketfactory_core::Rect;
use rocketfactory_raster::Stack;

use crate::WriteError;
use crate::deflate::{Level, zlib};
use crate::encode::{Alpha, Depth, Encoder, Encoding, deflated_at_most, fits, rows};
use crate::out::{Out, start};

/// How a TIFF's strips are compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TiffCompression {
    /// Not at all.
    None,
    /// Deflate (compression 8) at a level, after horizontal differencing.
    Deflate(Level),
}

/// How to write a TIFF.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TiffOptions {
    /// Bits a sample.
    pub depth: Depth,
    /// Whether alpha is written; without it the composite is laid over white.
    pub alpha: bool,
    /// What the samples are.
    pub encoding: Encoding,
    /// How its strips are compressed.
    pub compression: TiffCompression,
}

impl Default for TiffOptions {
    fn default() -> Self {
        Self {
            depth: Depth::Sixteen,
            alpha: true,
            encoding: Encoding::Srgb,
            compression: TiffCompression::Deflate(Level::DEFAULT),
        }
    }
}

/// About how many bytes of samples a strip holds.
const STRIP: u64 = 1 << 20;

/// `rect` of `stack`'s composite as a TIFF file, written to `to` from where it stands. Returns the bytes written.
///
/// What is held at once is a band of the composite as tall as a tile and one strip, raw and compressed; the file goes
/// to `to` as it is made, and the header is pointed at the directory last.
///
/// # Errors
///
/// [`WriteError::EmptyRegion`], [`WriteError::FileTooLarge`] where the file could pass a classic TIFF's 4 GiB,
/// [`WriteError::PastLimit`] where what is held passes the stack's bytes, [`WriteError::Stack`] where the stack refuses
/// its composite and [`WriteError::Profile`], each before anything is written; and [`WriteError::Io`] as soon as the
/// destination fails, the rest of the composite not made.
pub fn tiff<W: Write + Seek>(stack: &Stack, rect: Rect, options: TiffOptions, to: &mut W) -> Result<u64, WriteError> {
    if rect.is_empty() {
        return Err(WriteError::EmptyRegion(rect));
    }
    let (width, height) = (rect.width(), rect.height());
    let channels = if options.alpha { 4 } else { 3 };
    let line = u64::from(width) * channels as u64 * options.depth.bytes() as u64;
    let rows_per_strip = (STRIP / line).clamp(1, u64::from(height)) as u32;
    let strip_bytes = line * u64::from(rows_per_strip);
    let strips = u64::from(height.div_ceil(rows_per_strip));
    // The widest regions' bytes pass what can be counted, so they are counted with care.
    let data = match options.compression {
        TiffCompression::None => line.checked_mul(u64::from(height)),
        TiffCompression::Deflate(_) => strips.checked_mul(deflated_at_most(strip_bytes)),
    };
    let alpha = if options.alpha { Alpha::Straight } else { Alpha::Dropped };
    let encoder = Encoder::new(stack.working_space(), options.encoding, options.depth, alpha);
    let profile = encoder.profile()?;
    let most = u64::from(u32::MAX);
    match data.and_then(|data| data.checked_add(strips * 9 + profile.bytes().len() as u64 + 512)) {
        Some(asked) if asked <= most => {}
        asked => {
            let asked = asked.unwrap_or(u64::MAX);
            return Err(WriteError::FileTooLarge { format: "a classic TIFF", asked, most });
        }
    }
    // Beside a band: a row's samples and its differences, and one strip, raw and compressed.
    fits(stack, rect, Some(u64::from(width) * 16 + strip_bytes + deflated_at_most(strip_bytes) + strips * 8))?;

    let start = start(to)?;
    let mut out = Out::new(to, start);
    out.put(b"II*\0\0\0\0\0")?;
    let (mut offsets, mut counts) = (Vec::new(), Vec::new());
    let mut strip: Vec<u8> = Vec::with_capacity(strip_bytes as usize);
    let mut rows_in_strip = 0;
    let mut flush = |strip: &mut Vec<u8>, out: &mut Out<'_, W>| -> Result<(), WriteError> {
        let compressed;
        let bytes = match options.compression {
            TiffCompression::None => &strip[..],
            TiffCompression::Deflate(level) => {
                compressed = zlib(strip, level);
                &compressed[..]
            }
        };
        offsets.push(out.at() as u32);
        counts.push(bytes.len() as u32);
        out.put(bytes)?;
        strip.clear();
        if out.at() % 2 == 1 {
            out.put(&[0])?;
        }
        Ok(())
    };
    let mut differences = Vec::with_capacity(width as usize);
    rows(stack, rect, &encoder, |row| {
        differences.clear();
        differences.extend_from_slice(row);
        if let TiffCompression::Deflate(_) = options.compression {
            for x in (1..differences.len()).rev() {
                let before = differences[x - 1];
                for (sample, left) in differences[x][..channels].iter_mut().zip(&before) {
                    *sample = match options.depth {
                        Depth::Eight => u16::from((*sample as u8).wrapping_sub(*left as u8)),
                        Depth::Sixteen => sample.wrapping_sub(*left),
                    };
                }
            }
        }
        for pixel in &differences {
            for sample in &pixel[..channels] {
                match options.depth {
                    Depth::Eight => strip.push(*sample as u8),
                    Depth::Sixteen => strip.extend(sample.to_le_bytes()),
                }
            }
        }
        rows_in_strip += 1;
        if rows_in_strip == rows_per_strip {
            rows_in_strip = 0;
            flush(&mut strip, &mut out)?;
        }
        Ok(())
    })?;
    if rows_in_strip > 0 {
        flush(&mut strip, &mut out)?;
    }

    let samples = channels as u16;
    let per_sample = |value: u16| Value::Shorts(vec![value; channels]);
    let mut entries = vec![
        (254, Value::Longs(vec![0])),
        (256, Value::Longs(vec![width])),
        (257, Value::Longs(vec![height])),
        (258, per_sample(options.depth.bits() as u16)),
        (259, Value::Shorts(vec![if options.compression == TiffCompression::None { 1 } else { 8 }])),
        (262, Value::Shorts(vec![2])),
        (273, Value::Longs(offsets)),
        (274, Value::Shorts(vec![1])),
        (277, Value::Shorts(vec![samples])),
        (278, Value::Longs(vec![rows_per_strip])),
        (279, Value::Longs(counts)),
        (282, Value::Rational(72, 1)),
        (283, Value::Rational(72, 1)),
        (284, Value::Shorts(vec![1])),
        (296, Value::Shorts(vec![2])),
        (305, Value::Ascii("rocketfactory")),
        (339, per_sample(1)),
        (34_675, Value::Undefined(profile.bytes().to_vec())),
    ];
    if options.compression != TiffCompression::None {
        entries.push((317, Value::Shorts(vec![2])));
    }
    if options.alpha {
        entries.push((338, Value::Shorts(vec![2])));
    }
    entries.sort_by_key(|(tag, _)| *tag);
    directory(&mut out, &entries)?;
    Ok(out.at())
}

/// A field's values.
enum Value {
    Shorts(Vec<u16>),
    Longs(Vec<u32>),
    Rational(u32, u32),
    Ascii(&'static str),
    Undefined(Vec<u8>),
}

impl Value {
    /// Its type, its count and its bytes, little-endian.
    fn encoded(&self) -> (u16, u32, Vec<u8>) {
        match self {
            Self::Shorts(v) => (3, v.len() as u32, v.iter().flat_map(|s| s.to_le_bytes()).collect()),
            Self::Longs(v) => (4, v.len() as u32, v.iter().flat_map(|l| l.to_le_bytes()).collect()),
            Self::Rational(n, d) => (5, 1, n.to_le_bytes().into_iter().chain(d.to_le_bytes()).collect()),
            Self::Ascii(text) => (2, text.len() as u32 + 1, text.bytes().chain([0]).collect()),
            Self::Undefined(bytes) => (7, bytes.len() as u32, bytes.clone()),
        }
    }
}

/// Writes the values too long for their entries, then the directory, and points the header at it. A value of four
/// bytes or fewer sits in its entry, left-justified; a longer one is written before, on a word's edge, and its entry
/// holds where.
fn directory<W: Write + Seek>(out: &mut Out<'_, W>, entries: &[(u16, Value)]) -> Result<(), WriteError> {
    let mut fields = Vec::with_capacity(entries.len());
    for (tag, value) in entries {
        let (kind, count, bytes) = value.encoded();
        let held = if bytes.len() <= 4 {
            let mut inline = [0u8; 4];
            inline[..bytes.len()].copy_from_slice(&bytes);
            inline
        } else {
            let at = out.at() as u32;
            out.put(&bytes)?;
            if out.at() % 2 == 1 {
                out.put(&[0])?;
            }
            at.to_le_bytes()
        };
        fields.push((*tag, kind, count, held));
    }
    let at = out.at() as u32;
    let mut ifd = Vec::with_capacity(2 + 12 * fields.len() + 4);
    ifd.extend((fields.len() as u16).to_le_bytes());
    for (tag, kind, count, held) in fields {
        ifd.extend(tag.to_le_bytes());
        ifd.extend(kind.to_le_bytes());
        ifd.extend(count.to_le_bytes());
        ifd.extend(held);
    }
    ifd.extend(0u32.to_le_bytes());
    out.put(&ifd)?;
    out.patch(4, &at.to_le_bytes())
}
