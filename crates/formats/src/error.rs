//! Why a file was not written, in a sentence.

use std::fmt;

use rocketfactory_colour::ProfileError;
use rocketfactory_core::{Rect, Refusal};
use rocketfactory_raster::{LayerId, StackError};

/// Why a file was not written. Its [`Display`](fmt::Display) is one sentence, for a person. A refusal is made before
/// anything is written, and a destination that fails part way gives [`WriteError::Io`] and is left with part of a file.
/// One thing more can stop a write part way, and it is no `WriteError`: a tile spilled to a disk that cannot be read
/// back is a panic in the stack (decision 0019), since the disk held the only copy of it.
#[derive(Clone, Debug, PartialEq)]
pub enum WriteError {
    /// The region to write holds no pixels.
    EmptyRegion(Rect),
    /// The region is wider or taller than the format holds.
    TooLarge {
        /// The format, as a person names it.
        format: &'static str,
        /// The region's width and height.
        size: (u32, u32),
        /// The most the format holds a side.
        most: u32,
    },
    /// The file could pass the most bytes its format can address.
    FileTooLarge {
        /// The format.
        format: &'static str,
        /// The most bytes the file could take.
        asked: u64,
        /// The most the format can address.
        most: u64,
    },
    /// What the writer would hold at once passes the stack's limits, counted before anything was allocated.
    PastLimit(Refusal),
    /// The stack refused what was asked of it: its composite or a layer's pixels.
    Stack(StackError),
    /// An entry the layered writer does not write yet: a group or an adjustment layer.
    NotAPixelLayer(LayerId),
    /// The stack holds no layer, or more than the layered format counts.
    LayerCount(usize),
    /// A vector drawing holds a number no file can: what is wrong with it, as the end of a sentence.
    Drawing(&'static str),
    /// The colour profile to embed could not be made.
    Profile(ProfileError),
    /// The destination refused a write or a move, with its kind and what it said.
    Io {
        /// What kind of failure.
        kind: std::io::ErrorKind,
        /// What the destination said.
        said: String,
    },
}

impl WriteError {
    pub(crate) fn io(error: std::io::Error) -> Self {
        Self::Io { kind: error.kind(), said: error.to_string() }
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyRegion(r) => write!(
                f,
                "Nothing was written: the region from ({}, {}) to ({}, {}) holds no pixels. Give the canvas's region.",
                r.x0, r.y0, r.x1, r.y1
            ),
            Self::TooLarge { format, size, most } => write!(
                f,
                "Nothing was written: {format} holds at most {most} pixels a side, and the region is {} by {}.",
                size.0, size.1
            ),
            Self::FileTooLarge { format, asked, most } => write!(
                f,
                "Nothing was written: the file could take {asked} bytes, and {format} addresses at most {most}. Write \
                 fewer layers, a smaller region, or 8 bits a sample."
            ),
            Self::PastLimit(Refusal::PastLimit { what, asked: Some(asked), limit }) => write!(
                f,
                "Nothing was written, and nothing was allocated: writing it would hold {asked} {what} at once, and the \
                 stack allows at most {limit}. Write a narrower region, or raise the stack's limit."
            ),
            Self::PastLimit(Refusal::PastLimit { what, asked: None, limit }) => write!(
                f,
                "Nothing was written, and nothing was allocated: writing it would hold more {what} than can be \
                 counted, and the stack allows at most {limit}."
            ),
            Self::PastLimit(Refusal::NotAllowed) => f.write_str("Nothing was written: the format is not allowed."),
            Self::Stack(why) => write!(f, "Nothing was written: {why}"),
            Self::NotAPixelLayer(id) => write!(
                f,
                "Nothing was written: entry {} is a group or an adjustment layer, and the layered writer writes pixel \
                 layers only so far. Merge it into a pixel layer first.",
                id.0
            ),
            Self::LayerCount(0) => f.write_str(
                "Nothing was written: the stack has no layers, and a layered document without one cannot say that its \
                 picture is transparent. Add a layer first, or write a PNG.",
            ),
            Self::LayerCount(layers) => write!(
                f,
                "Nothing was written: the layered format counts at most {} layers, and the stack has {layers}.",
                i16::MAX
            ),
            Self::Drawing(why) => write!(f, "Nothing was written: in the drawing, {why}."),
            Self::Profile(why) => write!(f, "Nothing was written: its colour profile could not be made. {why}"),
            Self::Io { kind, said } => write!(
                f,
                "The file was not finished: its destination refused to be written ({kind}: {said}). What was written \
                 is incomplete; write it again."
            ),
        }
    }
}

impl std::error::Error for WriteError {}

impl From<StackError> for WriteError {
    fn from(error: StackError) -> Self {
        Self::Stack(error)
    }
}

impl From<ProfileError> for WriteError {
    fn from(error: ProfileError) -> Self {
        Self::Profile(error)
    }
}
