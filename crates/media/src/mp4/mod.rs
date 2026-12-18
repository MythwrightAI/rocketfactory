//! What a movie in the ISO base media file format (MP4) is made of, as the reader and the muxer both hold it.
//!
//! - [`BOXES`]: each box either side names, where it may stand, whether once, whether needed, which versions of it are
//!   read, and which are refused by name as not read yet. A box not on the table, in a box that is, is passed over.
//! - [`Header`]: a box's header, eight bytes or, for a 64-bit size, sixteen. A size of 2 to 7, or a 64-bit size under 16,
//!   is refused; a size of 0 runs to the end of the file, which only a last `mdat` may (the reader holds that).
//! - [`MovieLimits`]: what a movie may hold, 76's limits moved here so that the muxer is held to them too.
//! - [`ByteSource`] and [`SourceError`]: bytes read at any place.
//! - [`Kind`], [`Description`], [`Shape`], [`Child`], [`Edit`]: what a track is told in.

mod boxes;
mod header;
mod limits;
mod movie;
mod source;

pub use boxes::{BOXES, Fate, Holds, Need, Needed, Parent, Row, needed, once, row};
pub use header::{Header, HeaderError, Size, Small};
pub use limits::MovieLimits;
pub use movie::{Child, Description, Edit, Kind, Shape};
pub use source::{ByteSource, SourceError};

mod mux;
pub use mux::{MovieSpec, MuxError, Muxer, TrackSpec, Unit, Whole, Written, write_whole};
