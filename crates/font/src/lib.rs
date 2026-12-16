//! Fonts, read whole and checked before any query (card rocketfactory-92, text M1; decision draft
//! next-fonts-are-read-and-shaped-by-our-own-code).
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
//! This first part reads the directory and what a font says of its glyphs but their shapes: `head`, `maxp`, the
//! metrics of both directions (`hhea`, `hmtx`, `vhea`, `vmtx`, `VORG`), `OS/2`, `post`, `name` and `cmap`. The
//! outlines, variations and layout tables are held whole by the directory and named as not yet read.

mod cmap;
mod cursor;
mod directory;
mod error;
mod font;
mod kept;
mod limits;
mod names;
mod source;
mod tables;
mod tag;
mod unread;

pub use cmap::CmapUsed;
pub use directory::TableRecord;
pub use error::{FontError, Where};
pub use font::{Axis, FaceId, Font, Outlines};
pub use limits::FontLimits;
pub use names::Names;
pub use source::{HASHED_A_STEP, Source};
pub use tables::{Metrics, UNITS_PER_EM};
pub use tag::Tag;
pub use unread::{Kind, Unread};
