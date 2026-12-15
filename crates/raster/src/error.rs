//! Why a change to a stack was refused, in a sentence. A refused change changes nothing.

use std::fmt;

use rocketfactory_core::Refusal;

use crate::LayerId;

/// Why a change to a [`Stack`](crate::Stack) was refused. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Debug, PartialEq)]
pub enum StackError {
    /// No layer of the stack has this id: it was removed, or it is another stack's.
    NoSuchLayer(LayerId),
    /// The layer is locked, and the change would alter its pixels, its opacity, fill or blend mode, or take it away.
    Locked(LayerId),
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
    /// it is not composited (decision 0008).
    EncodedWords,
}

impl fmt::Display for StackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchLayer(id) => write!(f, "Layer {} is not in this stack: it was removed, or is another's.", id.0),
            Self::Locked(id) => write!(
                f,
                "Layer {} is locked: unlock it before changing its pixels, opacity, fill or blend mode, or removing it.",
                id.0
            ),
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
