//! Why a change to a stack was refused, in a sentence. A refused change changes nothing.

use std::fmt;

use rocketfactory_core::Refusal;

use crate::{AdjustmentError, LayerId};

/// Why a change to a [`Stack`](crate::Stack) was refused. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Debug, PartialEq)]
pub enum StackError {
    /// A buffer could not be reserved before writing.
    Memory,
    /// No entry of the stack has this id: it was removed, or it is another stack's.
    NoSuchLayer(LayerId),
    /// This entry is locked, the one changed or a group it is in or, for a removal, one in it.
    Locked(LayerId),
    /// The change is a pixel layer's (or, for clipping, any layer's), and this is not one.
    NotALayer(LayerId),
    /// The change is an adjustment layer's, and this is not one.
    NotAnAdjustment(LayerId),
    /// An adjustment's parameters are out of their ranges.
    Adjustment(AdjustmentError),
    /// The change is a group's, or puts something in a group, and this is a layer.
    NotAGroup(LayerId),
    /// The change is to a mask, and this entry has none.
    NoMask(LayerId),
    /// A group cannot be moved into itself or into a group in it.
    IntoItself(LayerId),
    /// A place in the stack past its top.
    NoSuchPlace {
        /// The place asked for, 0 the bottom.
        index: usize,
        /// How many places there are to choose from.
        places: usize,
    },
    /// An opacity or a fill that is not a number from 0 to 1.
    NotAFraction {
        /// "opacity" or "fill".
        what: &'static str,
        /// The value given.
        value: f32,
    },
    /// Pixels given for a region they do not fill.
    WrongLength {
        /// How many the region holds.
        expected: u64,
        /// How many were given.
        given: usize,
    },
    /// A tile size that is not a power of two from 32 to 1024.
    TileSize(u32),
    /// The change, read or composite would pass one of the stack's limits (layers, pixels in one change, tiles in
    /// one layer, bytes in one buffer).
    PastLimit(Refusal),
    /// A 16-bit integer stack keeps its file's own words in the file's encoding, which the stack cannot yet name, so
    /// it is not composited (decision 0006).
    EncodedWords,
    /// A view that cannot be drawn, and why.
    NotAView(&'static str),
}

impl fmt::Display for StackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Memory => f.write_str("There is not enough memory to store this layer."),
            Self::NoSuchLayer(id) => write!(f, "Layer {} is not in this stack: it was removed, or is another's.", id.0),
            Self::Locked(id) => write!(
                f,
                "Entry {} is locked: unlock it before changing it or what is in it (showing, hiding, renaming and moving \
                 aside), or removing it.",
                id.0
            ),
            Self::NotALayer(id) => write!(
                f,
                "Entry {} is not a pixel layer: only a pixel layer has pixels or fill, and only a layer is clipped.",
                id.0
            ),
            Self::NotAnAdjustment(id) => write!(f, "Entry {} is not an adjustment layer.", id.0),
            Self::Adjustment(why) => write!(f, "{why}"),
            Self::NotAGroup(id) => {
                write!(f, "Entry {} is a layer, and only a group holds other entries or is pass-through.", id.0)
            }
            Self::NoMask(id) => write!(f, "Entry {} has no mask: add one first.", id.0),
            Self::IntoItself(id) => write!(f, "Group {} cannot be moved into itself or into a group in it.", id.0),
            Self::NoSuchPlace { index, places } => {
                write!(
                    f,
                    "There is no place {index} in the stack: the places run from 0 (the bottom) to {}.",
                    places - 1
                )
            }
            Self::NotAFraction { what, value } => {
                write!(f, "A layer's {what} is a number from 0 to 1, and {value} is not.")
            }
            Self::WrongLength { expected, given } => {
                write!(f, "The region holds {expected} pixels, and {given} were given: give one for each, row by row.")
            }
            Self::TileSize(side) => {
                write!(f, "A tile is a power of two from 32 to 1024 pixels a side, and {side} is not.")
            }
            Self::PastLimit(refusal) => write!(f, "Refused before anything was allocated: {}", limit_sentence(refusal)),
            Self::EncodedWords => f.write_str(
                "A 16-bit integer stack keeps its file's words in the file's own encoding, which the stack cannot name \
                 yet, so it is not composited: decode it into a 16-bit float stack to composite it.",
            ),
            Self::NotAView(why) => write!(f, "The view cannot be drawn: {why}."),
        }
    }
}

fn limit_sentence(refusal: &Refusal) -> String {
    match refusal {
        Refusal::PastLimit { what, asked: Some(asked), limit } => {
            format!("it asks for {asked} {what}, and the stack allows at most {limit}.")
        }
        Refusal::PastLimit { what, asked: None, limit } => {
            format!("it asks for more {what} than can be counted, and the stack allows at most {limit}.")
        }
        Refusal::NotAllowed => "a file it reads is not on the allowlist.".to_owned(),
    }
}

impl std::error::Error for StackError {}
