//! Readers: a PNG, a TIFF or a layered document from outside, made a raster stack (card rocketfactory-45).
//!
//! Formats M1's second part, under decision 0022. Every file is hostile
//! (AGENTS.md, Security), so each reader:
//!
//! - **is told its format by core's allowlist alone** ([`rocketfactory_core::identify`], on the file's first bytes);
//! - **reads only what remains**: every length a file declares is held to the bytes after it before anything is taken,
//!   and a file that ends early is refused, never read past;
//! - **counts before it allocates**: each number that decides a size (sides, depths, counts, lengths, what a stream
//!   inflates to) goes through the format's limits ([`rocketfactory_formats::limits`]) first, and the tiles a picture
//!   will take go through the stack's ([`ReadOptions::stack_bytes`]);
//! - **works no more than its file's size asks**: what is read again and again is counted as often, and held to the
//!   file's size. No reader has a clock: [`Limits::cpu`] is for the host that calls one to hold, where it can end it;
//! - **refuses in a sentence** ([`ReadError`]): a value its format does not allow, one it allows that nothing here reads
//!   yet, a limit passed, a checksum that does not match, a stream that is not whole. What would change the picture and is
//!   not read is refused, never passed over;
//! - **is fuzzed in the gate**: `tests/fuzz` runs every kept seed and crash, and a fixed budget of mutations made with
//!   each format's structure in mind, natively and in WebAssembly, and a crash found is kept as a test.
//!
//! What is read:
//!
//! - **PNG** ([`png`]): grey, grey and alpha, RGB and RGBA, 8 or 16 bits, not interlaced, in sRGB (no `iCCP`, and a
//!   `gAMA` only of sRGB's 1/2.2, no `tRNS`, and a `cICP` only of sRGB).
//! - **TIFF** ([`tiff`]): one image, grey or RGB with or without alpha, 8 or 16 bits, either byte order, chunky, in
//!   strips, raw or deflated, with or without horizontal differencing; sRGB, or a profile this crate's writers embed.
//! - **The layered format** ([`psd`]): RGB of 8 or 16 bits, pixel layers with their blend modes, opacity, fill,
//!   visibility, clipping, names and masks, raw or PackBits-coded; a document of no layers is read as its composite,
//!   opaque. A layer's block by a key not known to change nothing is refused by its name.
//! - **SVG** ([`svg`]): groups, paths, basic shapes, `use` and styles into a vector drawing, with what was left out
//!   named; or its picture at its own size, refused where something left out would change it (card rocketfactory-68).
//!
//! - **A timeline** ([`timeline`]): the document `rocketfactory-timeline` writes, whole and exact, made a timeline and
//!   not a picture ([`timeline::read`]).
//! - **A timeline in OpenTimelineIO's shape** ([`otio`]), as the timeline crate or another tool writes one, with what was
//!   not read or was rounded said ([`otio::read`]).
//!
//! - **A movie** ([`mp4`]): an MP4's container, its tracks and the tables that find each sample, read through a source
//!   of bytes with no byte of its media read; nothing is decoded.
//!
//! The deflate streams are inflated here ([`inflate`]), held to the bytes their headers say they hold.

mod bytes;
mod decode;
mod error;
pub mod inflate;
mod json;
mod kept;
pub mod mp4;
pub mod otio;
mod place;
pub mod png;
pub mod psd;
pub mod svg;
pub mod tiff;
pub mod timeline;

pub use error::ReadError;
use svg::SvgLimits;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Format, Limits, Rect, identify};
use rocketfactory_formats::limits::{PngHeader, PngLimits, PsdLimits, TiffImage, TiffLimits};
use rocketfactory_raster::{Stack, TileSize};

/// What a read makes and what it is held to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadOptions {
    /// The stack's working space, which the file's colours are brought into.
    pub space: WorkingSpace,
    /// The stack's tiles.
    pub tile: TileSize,
    /// The stack's own limits, which every change made while reading is held to.
    pub limits: Limits,
    /// The most bytes of tiles the stack made may come to, every tile a layer or a mask reaches counted whole. A picture
    /// a pixel wide takes a whole tile for every tile's height of it, hundreds of times its samples, so the samples'
    /// own limits do not bound this. A browser's host, with 4 GiB to address in all, sets its own.
    pub stack_bytes: u64,
    /// What a PNG is held to.
    pub png: PngLimits,
    /// What a TIFF is held to.
    pub tiff: TiffLimits,
    /// What a layered document is held to.
    pub psd: PsdLimits,
    /// What an SVG is held to.
    pub svg: SvgLimits,
}

impl Default for ReadOptions {
    fn default() -> Self {
        Self {
            space: WorkingSpace::LinearSrgb,
            tile: TileSize::DEFAULT,
            limits: Limits::DEFAULT,
            stack_bytes: if cfg!(target_pointer_width = "32") { 1 << 30 } else { 4 << 30 },
            png: PngLimits::DEFAULT,
            tiff: TiffLimits::DEFAULT,
            psd: PsdLimits::DEFAULT,
            svg: SvgLimits::DEFAULT,
        }
    }
}

/// A picture read, with its canvas: the width and height its file's header gives. The stack's layers may reach past
/// it (a layered document's layer may hang over the edge), so what is shown and exported is the canvas, not the stack's
/// content.
#[derive(Debug)]
pub struct Opened {
    /// The picture.
    pub stack: Stack,
    /// The canvas's width, as the header gives it.
    pub width: u32,
    /// The canvas's height, as the header gives it.
    pub height: u32,
}

/// The file `bytes` as a stack, its format told by its first bytes. The stack of [`read_sized`], by the same path.
///
/// # Errors
///
/// [`ReadError::NotAllowed`] for a file on no signature of the allowlist, and whatever its reader refuses.
pub fn read(bytes: &[u8], options: &ReadOptions) -> Result<Stack, ReadError> {
    read_sized(bytes, options).map(|opened| opened.stack)
}

/// The file `bytes` as a stack with its canvas, its format told by its first bytes.
///
/// # Errors
///
/// As [`read`].
pub fn read_sized(bytes: &[u8], options: &ReadOptions) -> Result<Opened, ReadError> {
    match identify(bytes).map_err(ReadError::NotAllowed)? {
        Format::Png => png::read_sized(bytes, options),
        Format::Tiff => tiff::read_sized(bytes, options),
        Format::Psd => psd::read_sized(bytes, options),
        Format::Timeline | Format::Font | Format::Interchange | Format::Mp4 => {
            Err(ReadError::NotOfKind { wanted: "a picture" })
        }
        Format::Svg => svg::picture_sized(bytes, options),
    }
}

/// What a writer is about to write, as a reader is asked of it before any sample is read: a PNG's header, or a TIFF's
/// fields that decide how it is read (`rocketfactory_formats::png_header` and `tiff_image` give each as the writers
/// write it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Header {
    /// A PNG's.
    Png(PngHeader),
    /// A TIFF's.
    Tiff(TiffImage),
}

/// Whether a file of `header` would be read here under `options`, asked before it is written: the readers' own limits,
/// asked of it as reading it asks them (a PNG's header, a TIFF's image), and the bytes of tiles its one layer takes,
/// each tile counted whole, against [`ReadOptions::stack_bytes`]. What a refusal says is what reading the file would
/// say. A file's own size, and anything decided by its bytes past the header, are not asked.
///
/// # Errors
///
/// The [`ReadError`] reading such a file would refuse it with, for its header or its tiles.
pub fn reads_back(header: &Header, options: &ReadOptions) -> Result<(), ReadError> {
    let (width, height) = match header {
        Header::Png(h) => {
            options.png.header(*h)?;
            (h.width, h.height)
        }
        Header::Tiff(image) => {
            let rows_per_strip = image.rows_per_strip.min(image.height);
            options.tiff.image(&TiffImage { rows_per_strip, ..image.clone() })?;
            (image.width, image.height)
        }
    };
    let rect = Rect::new(0, 0, i32::try_from(width).unwrap_or(i32::MAX), i32::try_from(height).unwrap_or(i32::MAX));
    place::Room(options.stack_bytes).take(options.tile, rect, 8)
}
