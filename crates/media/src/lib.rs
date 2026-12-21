//! Media: what a movie is made of, shared by the reader of movies and the writer of them, and the budget both keep to.
//!
//! Export M1 (docs/spec.md, Pieces and sizes; card rocketfactory-94) writes movies in the ISO base media format (MP4)
//! that `rocketfactory-readers`' MP4 reader (card rocketfactory-76) reads back. So the two never hold two opinions of
//! the format, what both must agree on is here, one layer below the reader:
//!
//! - [`mp4::BOXES`]: one table of the boxes, where each may stand, whether it may be given once and whether it is
//!   needed. The reader takes what it accepts from it, and the muxer is held to it.
//! - [`mp4::Header`]: a box's header, read and written by the same code.
//! - [`mp4::MovieLimits`]: what a movie may hold. A muxer never writes what the reader would refuse.
//! - [`mp4::ByteSource`]: bytes a movie is read from, at any place.
//! - The values a movie is told in ([`mp4::Kind`], [`mp4::Description`], [`mp4::Shape`], [`mp4::Child`],
//!   [`mp4::Edit`]): what the reader gives and the muxer takes.
//! - [`Budget`]: what is kept, charged before it is kept, and given back when it is let go, so a join of many movies
//!   holds one budget, not one a movie.
//!
//! It reads no file and opens nothing: a parser of movies is the reader's, fuzzed by the gate (decision 0022).

mod budget;
pub mod mp4;

pub use budget::{Budget, BudgetError};

pub mod decode;
pub mod opus;
