//! Formats: writing a raster stack as PNG, 16-bit TIFF and the layered document format, and the limits a reader of
//! each is to be held to.
//!
//! Formats M1's first part (docs/spec.md, Pieces and sizes; card rocketfactory-45), and decision 0020 on its shape.
//! Writers only: reading a file is a parser's, and the readers are `rocketfactory-readers`, fuzzed by the gate's own
//! fuzzer (AGENTS.md, Security). What a reader is held to is here, as plain values ([`limits`]).
//!
//! - **Checksums and deflate of its own** ([`Crc32`], [`Adler32`], [`Deflater`], [`Zlib`]): no outside crate.
//! - **PNG** ([`png`]): sRGB, 8 or 16 bits, with or without alpha, each row filtered the way that sums smallest.
//! - **TIFF** ([`tiff`]): 16 (or 8) bits, sRGB or the working space's linear light, its ICC profile embedded,
//!   uncompressed or deflated with horizontal differencing.
//! - **The layered document** ([`psd`]): each pixel layer with its blend mode, opacity, fill, visibility, clipping and
//!   mask, and the composite, in 8 or 16 bits.
//! - **SVG** ([`svg`]): a vector drawing, its paths and groups as they are, every number read back to the bit (card
//!   rocketfactory-67).
//! - **For an export to an editor's page** (card rocketfactory-91): [`Parts`], a destination that hands a PNG or a TIFF
//!   on in numbered parts as it is written; [`png_watched`] and [`tiff_watched`], which tell each row done and count
//!   the pixels with a sample clipped ([`Written`]); and, before a byte is written, a raw TIFF's size ([`tiff_size`])
//!   and the header each will write ([`png_header`], [`tiff_image`]), for a reader's limits to be asked of.
//!
//! Colours leave the linear working space once, here, at the boundary (colour M1's first rule), held to what a file
//! can hold, 0 to 1. Every writer refuses in a sentence, before its first byte; and stops where its destination fails.

pub mod deflate;
pub mod limits;

mod crc;
mod encode;
mod error;
mod out;
mod parts;
mod png;
mod psd;
mod svg;
mod tiff;

pub use crc::{Adler32, Crc32};
pub use deflate::{Deflater, Level, Zlib, zlib};
pub use encode::{Depth, Encoding, Progress, Written, embedded_profile};
pub use error::WriteError;
pub use parts::Parts;
pub use png::{PngOptions, png, png_header, png_watched};
pub use psd::{PsdOptions, psd};
pub use svg::svg;
pub use tiff::{TiffCompression, TiffOptions, tiff, tiff_image, tiff_size, tiff_watched};
