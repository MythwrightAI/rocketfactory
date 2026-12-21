//! What a reader of each format is to be held to, as plain values, before it allocates anything.
//!
//! No reader is here: reading a file is a parser's (`rocketfactory-readers`, fuzzed by the gate). These are
//! the checks its first steps make on the numbers a file declares (sizes, depths, counts, lengths), as pure
//! functions with their tables of cases, so the parser's review can hold each limit to its use. Each starts from the
//! format's [`Limits`] on core's allowlist ([`Format::limits`]) and adds what that format needs. Where a value is one
//! the format allows but no reader reads yet, it is refused as such, and the sentence says so.

use std::fmt;

use rocketfactory_core::{Format, Limits, Refusal};

/// Why a file would not be read, in a sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It asks for more than the format's limits.
    Limit(Refusal),
    /// A value its format does not allow.
    Invalid {
        /// The format, as a person names it.
        format: &'static str,
        /// What the value is.
        what: &'static str,
        /// The value.
        value: u64,
    },
    /// A value its format allows that is not read yet.
    NotYet {
        /// The format.
        format: &'static str,
        /// What the value is.
        what: &'static str,
        /// The value.
        value: u64,
    },
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Limit(refusal) => write!(f, "{refusal}"),
            Self::Invalid { format, what, value } => {
                write!(f, "The file was not read: its {what} is {value}, which {format} does not allow.")
            }
            Self::NotYet { format, what, value } => write!(
                f,
                "The file was not read: its {what} is {value}, which {format} allows but nothing here reads yet."
            ),
        }
    }
}

impl std::error::Error for Refused {}

fn within(what: &'static str, asked: Option<u64>, limit: u64) -> Result<u64, Refused> {
    match asked {
        Some(asked) if asked <= limit => Ok(asked),
        asked => Err(Refused::Limit(Refusal::PastLimit { what, asked, limit })),
    }
}

fn invalid<T>(format: &'static str, what: &'static str, value: impl Into<u64>) -> Result<T, Refused> {
    Err(Refused::Invalid { format, what, value: value.into() })
}

fn not_yet<T>(format: &'static str, what: &'static str, value: impl Into<u64>) -> Result<T, Refused> {
    Err(Refused::NotYet { format, what, value: value.into() })
}

/// What a PNG reader is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PngLimits {
    /// Combined payload bytes of all IDAT chunks, including any after the zlib stream.
    pub compressed: u64,
    /// Pixels in the image.
    pub pixels: u64,
    /// Bytes the image data may inflate to: exactly what its header says it holds, and at most this.
    pub inflated: u64,
    /// Chunks in the file.
    pub chunks: u64,
    /// Bytes of all ancillary chunks together, an inflated profile among them.
    pub ancillary: u64,
}

/// A PNG's header (IHDR), as its numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PngHeader {
    /// Pixels a row.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// Bits a sample (or a palette index).
    pub bit_depth: u8,
    /// 0 grey, 2 RGB, 3 palette, 4 grey and alpha, 6 RGBA.
    pub colour_type: u8,
    /// 0, deflate, the one there is.
    pub compression: u8,
    /// 0, adaptive filtering, the one there is.
    pub filter: u8,
    /// 0 none, 1 Adam7.
    pub interlace: u8,
}

impl PngLimits {
    /// PNG's limits on core's allowlist; at most 65,536 chunks, and 16 MiB of ancillary chunks.
    pub const DEFAULT: Self = {
        let base = Format::Png.limits();
        Self {
            compressed: base.decompressed_bytes,
            pixels: base.pixels,
            inflated: base.decompressed_bytes,
            chunks: 1 << 16,
            ancillary: 16 << 20,
        }
    };

    /// The bytes `header`'s image data must inflate to, every row with its filter byte, Adam7's seven passes each
    /// counted; or why the header is refused.
    ///
    /// # Errors
    ///
    /// [`Refused::Invalid`] for a side of 0 or past 2³¹ − 1, a colour type and depth PNG does not pair, or a method
    /// it does not have; [`Refused::NotYet`] for interlacing, palettes and depths below 8; [`Refused::Limit`] past the
    /// pixels or the inflated bytes.
    pub fn header(&self, h: PngHeader) -> Result<u64, Refused> {
        const PNG: &str = "PNG";
        for side in [h.width, h.height] {
            if side == 0 || side > (1 << 31) - 1 {
                return invalid(PNG, "width or height", side);
            }
        }
        let channels: u64 = match (h.colour_type, h.bit_depth) {
            (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
            (4, 8 | 16) => 2,
            (2, 8 | 16) => 3,
            (6, 8 | 16) => 4,
            (0 | 2 | 3 | 4 | 6, _) => return invalid(PNG, "bit depth for its colour type", h.bit_depth),
            _ => return invalid(PNG, "colour type", h.colour_type),
        };
        if h.compression != 0 {
            return invalid(PNG, "compression method", h.compression);
        }
        if h.filter != 0 {
            return invalid(PNG, "filter method", h.filter);
        }
        match h.interlace {
            0 => {}
            1 => return not_yet(PNG, "interlace method", 1u8),
            other => return invalid(PNG, "interlace method", other),
        }
        if h.colour_type == 3 {
            return not_yet(PNG, "colour type", 3u8);
        }
        if h.bit_depth < 8 {
            return not_yet(PNG, "bit depth", h.bit_depth);
        }
        let pixels = Limits { pixels: self.pixels, ..Limits::DEFAULT }.pixels(u64::from(h.width), u64::from(h.height));
        pixels.map_err(Refused::Limit)?;
        let row = (u64::from(h.width) * channels * u64::from(h.bit_depth)).div_ceil(8) + 1;
        within("bytes of inflated image data", row.checked_mul(u64::from(h.height)), self.inflated)
    }

    /// That chunk number `index` (from 0), of `length` bytes, ancillary or not, may be read after `ancillary` bytes
    /// of ancillary chunks.
    ///
    /// # Errors
    ///
    /// [`Refused::Invalid`] for a length past 2³¹ − 1, and [`Refused::Limit`] past the chunks or the ancillary bytes.
    pub fn chunk(&self, index: u64, length: u32, is_ancillary: bool, ancillary: u64) -> Result<(), Refused> {
        if length > (1 << 31) - 1 {
            return invalid("PNG", "chunk length", length);
        }
        within("chunks", index.checked_add(1), self.chunks)?;
        if is_ancillary {
            within("bytes of ancillary chunks", ancillary.checked_add(u64::from(length)), self.ancillary)?;
        }
        Ok(())
    }
}

/// What a TIFF reader is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TiffLimits {
    /// Pixels in the image.
    pub pixels: u64,
    /// Bytes its samples may take, decompressed.
    pub decompressed: u64,
    /// Entries in a directory.
    pub entries: u64,
    /// Directories read: the first image only.
    pub directories: u64,
    /// Strips.
    pub strips: u64,
}

/// A TIFF image's fields that decide what is read, as their numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TiffImage {
    /// ImageWidth.
    pub width: u32,
    /// ImageLength.
    pub height: u32,
    /// BitsPerSample, one for each sample.
    pub bits: Vec<u16>,
    /// PhotometricInterpretation: 1 grey (black is 0), 2 RGB.
    pub photometric: u16,
    /// Compression: 1 none, 8 deflate.
    pub compression: u16,
    /// Predictor: 1 none, 2 horizontal differencing.
    pub predictor: u16,
    /// PlanarConfiguration: 1 chunky.
    pub planar: u16,
    /// RowsPerStrip.
    pub rows_per_strip: u32,
}

/// Bytes each TIFF field type's value takes, from type 1 to 12; 0 for a type TIFF 6.0 does not have.
const TIFF_SIZES: [u64; 13] = [0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8];

impl TiffLimits {
    /// TIFF's limits on core's allowlist; one directory of at most 1,000 entries, and 2²⁰ strips.
    pub const DEFAULT: Self = {
        let base = Format::Tiff.limits();
        Self {
            pixels: base.pixels,
            decompressed: base.decompressed_bytes,
            entries: 1_000,
            directories: 1,
            strips: 1 << 20,
        }
    };

    /// That directory number `index` (from 0) of `entries` entries may be read.
    ///
    /// # Errors
    ///
    /// [`Refused::Limit`] past the directories or the entries.
    pub fn directory(&self, index: u64, entries: u16) -> Result<(), Refused> {
        within("image directories", index.checked_add(1), self.directories)?;
        within("directory entries", Some(u64::from(entries)), self.entries).map(|_| ())
    }

    /// The bytes an entry's values take, where they lie within a file of `file` bytes: in the entry itself when four
    /// or fewer, else from `offset`.
    ///
    /// # Errors
    ///
    /// [`Refused::Invalid`] for a field type TIFF does not have, and for values that would lie past the file's end.
    pub fn entry(&self, kind: u16, count: u32, offset: u32, file: u64) -> Result<u64, Refused> {
        let size = TIFF_SIZES.get(usize::from(kind)).copied().unwrap_or(0);
        if size == 0 {
            return invalid("TIFF", "field type", kind);
        }
        let bytes = size * u64::from(count);
        if bytes > 4 && u64::from(offset) + bytes > file {
            return invalid("TIFF", "value's end, past the file's", u64::from(offset) + bytes);
        }
        Ok(bytes)
    }

    /// The bytes `image`'s samples take, decompressed, and how many strips hold them; or why it is refused.
    ///
    /// # Errors
    ///
    /// [`Refused::Invalid`] for a side of 0, samples of mixed depths, or no rows a strip; [`Refused::NotYet`] for a
    /// depth but 8 or 16, a photometric interpretation but grey or RGB with its samples, a compression but none and
    /// deflate, a predictor but none and differencing, and planar samples; [`Refused::Limit`] past the pixels, the
    /// strips or the bytes.
    pub fn image(&self, image: &TiffImage) -> Result<(u64, u64), Refused> {
        const TIFF: &str = "TIFF";
        if image.width == 0 || image.height == 0 {
            return invalid(TIFF, "width or height", image.width.min(image.height));
        }
        let Some(&bits) = image.bits.first() else { return invalid(TIFF, "number of samples", 0u8) };
        if let Some(other) = image.bits.iter().find(|b| **b != bits) {
            return not_yet(TIFF, "bits of a sample beside another's", *other);
        }
        if bits != 8 && bits != 16 {
            return not_yet(TIFF, "bits a sample", bits);
        }
        let samples = image.bits.len() as u64;
        match (image.photometric, samples) {
            (1, 1 | 2) | (2, 3 | 4) => {}
            (0..=2, _) => return not_yet(TIFF, "number of samples for its photometric interpretation", samples),
            (other, _) => return not_yet(TIFF, "photometric interpretation", other),
        }
        if image.compression != 1 && image.compression != 8 {
            return not_yet(TIFF, "compression", image.compression);
        }
        if image.predictor != 1 && image.predictor != 2 {
            return not_yet(TIFF, "predictor", image.predictor);
        }
        if image.planar != 1 {
            return not_yet(TIFF, "planar configuration", image.planar);
        }
        if image.rows_per_strip == 0 {
            return invalid(TIFF, "rows a strip", 0u8);
        }
        let limits = Limits { pixels: self.pixels, ..Limits::DEFAULT };
        limits.pixels(u64::from(image.width), u64::from(image.height)).map_err(Refused::Limit)?;
        let strips = within("strips", Some(u64::from(image.height.div_ceil(image.rows_per_strip))), self.strips)?;
        let bytes = u64::from(image.width) * u64::from(image.height) * samples * u64::from(bits / 8);
        Ok((within("bytes of samples", Some(bytes), self.decompressed)?, strips))
    }
}

/// What a reader of the layered format is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PsdLimits {
    /// Pixels in the canvas, and in one layer.
    pub pixels: u64,
    /// Bytes of channels, decompressed, in all.
    pub decompressed: u64,
    /// Layers.
    pub layers: u64,
    /// Groups within groups.
    pub nesting: u64,
    /// Channels in the composite and in a layer: the format's own 56.
    pub channels: u64,
    /// Bytes of image resources, a profile among them.
    pub resources: u64,
}

/// The layered format's header, as its numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PsdHeader {
    /// 1; 2 is the large-document variant.
    pub version: u16,
    /// Channels of the composite.
    pub channels: u16,
    /// Rows.
    pub height: u32,
    /// Columns.
    pub width: u32,
    /// Bits a sample.
    pub depth: u16,
    /// Colour mode: 3 is RGB.
    pub mode: u16,
}

impl PsdLimits {
    /// The format's limits on core's allowlist; its own 56 channels, and 16 MiB of image resources.
    pub const DEFAULT: Self = {
        let base = Format::Psd.limits();
        Self {
            pixels: base.pixels,
            decompressed: base.decompressed_bytes,
            layers: base.layers,
            nesting: base.depth,
            channels: 56,
            resources: 16 << 20,
        }
    };

    /// The bytes the composite's channels take, decompressed; or why the header is refused.
    ///
    /// # Errors
    ///
    /// [`Refused::Invalid`] for a version, channel count, side, depth or mode the format does not have;
    /// [`Refused::NotYet`] for the large-document variant, depths but 8 and 16 and modes but RGB; [`Refused::Limit`]
    /// past the pixels or the bytes.
    pub fn header(&self, h: PsdHeader) -> Result<u64, Refused> {
        const PSD: &str = "the layered format";
        match h.version {
            1 => {}
            2 => return not_yet(PSD, "version (the large-document variant)", 2u8),
            other => return invalid(PSD, "version", other),
        }
        if h.channels == 0 || u64::from(h.channels) > self.channels {
            return invalid(PSD, "number of channels", h.channels);
        }
        for side in [h.width, h.height] {
            if side == 0 || side > 30_000 {
                return invalid(PSD, "width or height", side);
            }
        }
        match h.depth {
            8 | 16 => {}
            1 | 32 => return not_yet(PSD, "bits a sample", h.depth),
            other => return invalid(PSD, "bits a sample", other),
        }
        match h.mode {
            3 => {}
            0..=4 | 7..=9 => return not_yet(PSD, "colour mode", h.mode),
            other => return invalid(PSD, "colour mode", other),
        }
        if h.channels < 3 {
            return invalid(PSD, "number of channels for RGB", h.channels);
        }
        let limits = Limits { pixels: self.pixels, ..Limits::DEFAULT };
        let pixels = limits.pixels(u64::from(h.width), u64::from(h.height)).map_err(Refused::Limit)?;
        let bytes = pixels * u64::from(h.channels) * u64::from(h.depth / 8);
        within("bytes of the composite's channels", Some(bytes), self.decompressed)
    }

    /// That a layer count, its sign aside, may be read.
    ///
    /// # Errors
    ///
    /// [`Refused::Limit`] past the layers.
    pub fn layers(&self, count: i16) -> Result<u64, Refused> {
        within("layers", Some(u64::from(count.unsigned_abs())), self.layers)
    }

    /// The bytes a layer's channels take, decompressed, from its edges (top, left, bottom, right) and channel count;
    /// or why it is refused.
    ///
    /// # Errors
    ///
    /// [`Refused::Invalid`] for edges the wrong way round or channels past the format's 56, and [`Refused::Limit`]
    /// past the pixels or the bytes.
    pub fn layer(&self, edges: [i32; 4], channels: u16, depth: u16) -> Result<u64, Refused> {
        let [top, left, bottom, right] = edges;
        if bottom < top || right < left {
            return invalid(
                "the layered format",
                "layer's far edge, before its near one",
                bottom.min(right).unsigned_abs(),
            );
        }
        if u64::from(channels) > self.channels {
            return invalid("the layered format", "number of a layer's channels", channels);
        }
        let (width, height) =
            ((i64::from(right) - i64::from(left)) as u64, (i64::from(bottom) - i64::from(top)) as u64);
        let limits = Limits { pixels: self.pixels, ..Limits::DEFAULT };
        let pixels = limits.pixels(width, height).map_err(Refused::Limit)?;
        within(
            "bytes of a layer's channels",
            Some(pixels * u64::from(channels) * u64::from(depth / 8)),
            self.decompressed,
        )
    }

    /// That a PackBits-coded row declared `declared` bytes long may be read for a row of `row` bytes: at most a
    /// header byte for each 128 beside them.
    ///
    /// # Errors
    ///
    /// [`Refused::Invalid`] for a row declared longer than any coding of it can be.
    pub fn packed_row(&self, declared: u64, row: u64) -> Result<(), Refused> {
        if declared > row + row.div_ceil(128) {
            return invalid("the layered format", "coded row's length", declared);
        }
        Ok(())
    }

    /// That groups nested `level` deep may be read.
    ///
    /// # Errors
    ///
    /// [`Refused::Limit`] past the nesting.
    pub fn nesting(&self, level: u64) -> Result<(), Refused> {
        within("levels of nesting", Some(level), self.nesting).map(|_| ())
    }

    /// That image resources of `bytes` may be read.
    ///
    /// # Errors
    ///
    /// [`Refused::Limit`] past the resources' bytes.
    pub fn resources(&self, bytes: u64) -> Result<(), Refused> {
        within("bytes of image resources", Some(bytes), self.resources).map(|_| ())
    }
}
