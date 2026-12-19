//! SVG drawn twice: our picture of each file of resvg's regression suite against resvg's own (card rocketfactory-96).
//!
//! `resvg/` holds the suite as `tools/import-svg-suite` took it: `suite.bin`, every SVG and reference one after another,
//! and `manifest.txt`, a line a file. `outcomes.txt` pins what each file comes to, a line each, in the manifest's order:
//! drawn as its reference, refused (and what for), or listed as differing, with its kind, its figures and a sentence.
//! Nothing here writes it: a line is changed by hand, in the change that moves it, and a failure gives the line to write.
//!
//! **How ours is drawn** (`pictures`): read, every colour encoded to sRGB, then [`svg::picture_of`] at the reference's
//! size, so the picture is laid as SVG lays it and held to everything [`svg::picture`] is held to; and read back times
//! 255 with no transfer. For drawings with gradients, use the engine's linear composite and encode it once on readback.
//! A difference due to this composite is pinned as blending, with the same pixel comparison and figures.
//! The reference is read by the readers' own PNG reader and brought back to 8-bit sRGB.
//!
//! **How they are compared** (`rule`): premultiplied RGBA, both ways, each pixel within a tolerance of the segment
//! between two colours of the other picture's 3 x 3 neighbourhood; 8 where either neighbourhood is flat, 40 only where
//! both have an edge; zero failing pixels. Both figures are ceilings that only fall, each held by a planted fault just
//! past it (`faults`).
//!
//! **What it cannot see**, by measurement (council of rocketfactory-96): a difference within a pixel of an edge, such as
//! a bevel drawn for a miter on a stroke 2 wide; on a line up to 2 pixels wide, a colour up to about 40 off, or an
//! opacity or width wrong by a quarter, which look like a coverage difference. A right hairline 0.3 px off fails; a file
//! that fails so is listed `sampling`, held to the conditions in `rule::sampling`.
//!
//! Natively every file is drawn; in WebAssembly, every fourth line of the manifest and every listed difference.
//!
//! [`svg::picture_of`]: rocketfactory_readers::svg::picture_of
//! [`svg::picture`]: rocketfactory_readers::svg::picture

mod faults;
mod manifest;
mod outcomes;
mod pictures;
mod rule;
mod shipped;
mod suite;

/// The suite: every SVG and reference, one after another.
const SUITE: &[u8] = include_bytes!("resvg/suite.bin");
/// A line a file of the suite, written by the importer.
const MANIFEST: &str = include_str!("resvg/manifest.txt");
/// What each file comes to, pinned by hand.
const OUTCOMES: &str = include_str!("outcomes.txt");
