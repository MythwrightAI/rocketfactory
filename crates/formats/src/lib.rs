//! Formats: writing a raster stack as PNG, 16-bit TIFF and the layered document format, and the limits a reader of
//! each is to be held to.
//!
//! Formats M1's first part (docs/spec.md, Pieces and sizes; card rocketfactory-45), and decision next-the-writers-come-first-streaming-with-a-deflate-of-their-own on its shape.
//! Writers only: reading a file is a parser's, and no parser is let in until the gate fuzzes it (AGENTS.md, Security).
//! What a reader will be held to is here already, as plain values ([`limits`]).
//!
//! - **Checksums and deflate of its own** ([`Crc32`], [`Adler32`], [`Deflater`], [`Zlib`]): no outside crate.
//! - **PNG** ([`png`]): sRGB, 8 or 16 bits, with or without alpha, each row filtered the way that sums smallest.
//! - **TIFF** ([`tiff`]): 16 (or 8) bits, sRGB or the working space's linear light, its ICC profile embedded,
//!   uncompressed or deflated with horizontal differencing.
//! - **The layered document** ([`psd`]): each pixel layer with its blend mode, opacity, fill, visibility, clipping and
//!   mask, and the composite, in 8 or 16 bits.
//!
//! Colours leave the linear working space once, here, at the boundary (colour M1's first rule), held to what a file
//! can hold, 0 to 1. Every writer refuses in a sentence, before its first byte; and stops where its destination fails.

pub mod deflate;
pub mod limits;

mod crc;
mod encode;
mod error;
mod out;
mod png;
mod psd;
mod tiff;

pub use crc::{Adler32, Crc32};
pub use deflate::{Deflater, Level, Zlib, zlib};
pub use encode::{Depth, Encoding};
pub use error::WriteError;
pub use png::{PngOptions, png};
pub use psd::{PsdOptions, psd};
pub use tiff::{TiffCompression, TiffOptions, tiff};
