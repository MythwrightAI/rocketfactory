//! Why a path, or something asked of one, was refused, in a sentence.

use std::fmt;

use rocketfactory_core::Refusal;
use rocketfactory_raster::StackError;

use crate::MOST_COORDINATE;

/// Why a path was refused. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathError {
    /// A number given is not a number, or not finite.
    NotFinite {
        /// What it is, as a person says it.
        what: &'static str,
    },
    /// A coordinate past [`MOST_COORDINATE`].
    OutOfRange {
        /// The coordinate.
        value: f64,
    },
    /// A line, a curve or a close before the first move.
    NoStart,
    /// A tolerance that is not above 0.
    Tolerance {
        /// The tolerance given.
        value: f64,
    },
    /// A size that is not above 0, or a count too small to make the shape.
    Shape {
        /// What was wrong with it, as a person says it.
        why: &'static str,
    },
    /// A curve would take more pieces to measure than one may.
    TooManyPieces {
        /// The most.
        most: u32,
    },
    /// The path would flatten to more lines than one may.
    TooManyLines {
        /// How many it would take.
        asked: u64,
        /// The most.
        most: u64,
    },
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFinite { what } => write!(f, "The path was refused: {what} is not a finite number."),
            Self::OutOfRange { value } => write!(
                f,
                "The path was refused: its coordinate {value} is further from the origin than {MOST_COORDINATE}."
            ),
            Self::NoStart => {
                f.write_str("The path was refused: it has to move to a first point before it draws a line or a curve.")
            }
            Self::Tolerance { value } => {
                write!(f, "A tolerance is a finite number above 0, in the path's units, and {value} was given.")
            }
            Self::Shape { why } => write!(f, "The shape was not made: {why}."),
            Self::TooManyPieces { most } => write!(
                f,
                "The path was not measured: one of its curves would take more than {most} pieces to measure this finely. Give \
                 a larger tolerance."
            ),
            Self::TooManyLines { asked, most } => write!(
                f,
                "The path would take {asked} lines to follow within this tolerance, and at most {most} are made: give a \
                 larger tolerance, or a smaller part of the path."
            ),
        }
    }
}

impl std::error::Error for PathError {}

/// Why a fill was refused. Its [`Display`](fmt::Display) is one sentence, for a person. A refused fill changes nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum FillError {
    /// The path, or what was asked of it.
    Path(PathError),
    /// A colour with a number that is not finite.
    Colour,
    /// The stack keeps a 16-bit file's own words in the file's encoding, which it cannot name yet (decision 0006).
    EncodedWords,
    /// The layer cannot be drawn on, or the mask written: it is not in the stack, is not what was asked, or is locked.
    Layer(StackError),
    /// The fill would pass one of the stack's limits.
    PastLimit(Refusal),
}

impl FillError {
    /// What the stack said of the layer.
    pub(crate) const fn layer(error: StackError) -> Self {
        match error {
            StackError::PastLimit(refusal) => Self::PastLimit(refusal),
            other => Self::Layer(other),
        }
    }
}

impl fmt::Display for FillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(why) => write!(f, "{why}"),
            Self::Colour => f.write_str("A shape's colour was refused: one of its numbers is not finite."),
            Self::EncodedWords => f.write_str(
                "This stack keeps a 16-bit file's own words in the file's encoding, which it cannot name yet \
                 (decision 0006), so no shape is filled into it.",
            ),
            Self::Layer(why) => write!(f, "{why}"),
            Self::PastLimit(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for FillError {}
