//! Fonts, read whole and checked before any query (card rocketfactory-92, text M1; decision 0030).
//!
//! A font file is hostile input. So, as every reader here:
//!
//! - **It is told its format by core's allowlist alone**: TrueType outlines, CFF outlines, or a collection of faces.
//! - **The file is read once, whole, before any query.** [`Source::new`] checks every face's directory lies in the
//!   file and hashes the bytes once, a step for each 64 of them, for the faces' identities. [`Font::read`] reads a face
//!   and checks everything a query can reach, so a query of a read font meets nothing unchecked, and every prefix of a
//!   file is refused or read the same as the whole.
//! - **Every count is held to the bytes it occupies before a loop runs over it**, every table to the file and every
//!   part to its table, and every glyph a table can give to the glyph count.
//! - **The work is counted, never timed**: a step for each record, segment, group, character walked and byte of a
//!   name, held to [`FontLimits::budget`], so many a byte of the file between a floor and a cap.
//! - **What is kept is charged before it is kept**, every block with core's [`BLOCK`](rocketfactory_core::BLOCK)
//!   beside its bytes, against [`FontLimits::kept`], apart from the file's own bytes and their limit.
//! - **Each refusal is a sentence of where it comes from** ([`FontError`], [`Where`]).
//! - **What is not read is said** ([`Font::unread`]), never passed over in silence.
//!
//! It reads the directory and what a font says of its glyphs: `head`, `maxp`, the metrics of both directions (`hhea`,
//! `hmtx`, `vhea`, `vmtx`, `VORG`), `OS/2`, `post`, `name` and `cmap`, and their outlines, TrueType's (`loca` and
//! `glyf`) or CFF and CFF2, every glyph drawn at read through a pen that keeps nothing. An outline
//! is drawn through a [`Pen`] in 16.16 fixed ([`Fixed`], [`Point`]), each product rounded once, so every target draws
//! the same bits. The reader checks variation data at read, including every inactive region.
//! GDEF, GSUB and GPOS are checked in that order before layout queries.

mod cff;
mod cmap;
mod cursor;
mod directory;
mod error;
mod fixed;
mod font;
mod glyf;
mod gvar;
mod kept;
pub mod layout;
mod limits;
mod names;
mod pen;
mod source;
mod store;
mod tables;
mod tag;
mod unread;
mod variation;

pub use cff::SUBROUTINE_DEPTH;
pub use cmap::CmapUsed;
pub use directory::TableRecord;
pub use error::{FontError, Where};
pub use fixed::{Fixed, MOST_UNITS, Point};
pub use font::{Axis, FaceId, Font, Outlines};
pub use glyf::COMPONENT_DEPTH;
pub use limits::FontLimits;
pub use names::Names;
pub use pen::Pen;
pub use source::{HASHED_A_STEP, Source};
pub use tables::{Metrics, UNITS_PER_EM};
pub use tag::Tag;
pub use unread::{Kind, Unread};
pub use variation::{Coords, Instance, VariationAxis};
