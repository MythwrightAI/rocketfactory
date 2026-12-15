//! Why a brush, a sample or a stroke was refused, in a sentence. A refused one changes nothing.

use std::fmt;

use rocketfactory_core::Refusal;
use rocketfactory_raster::{LayerId, StackError};

/// Why painting was refused. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Debug, PartialEq)]
pub enum PaintError {
    /// A brush's setting is not a number in its range.
    Setting {
        /// The setting, as a person reads it ("radius", "hardness", ...).
        what: &'static str,
        /// The value given.
        value: f32,
        /// Its range, as a person reads it.
        range: &'static str,
    },
    /// A dynamics curve's points are not a curve: `why` says how.
    Curve {
        /// Which curve ("size", "opacity", "flow").
        what: &'static str,
        /// What is wrong with its points.
        why: &'static str,
    },
    /// A pointer sample's value is not a number in its range.
    Sample {
        /// The value, as a person reads it ("pressure", "tilt x", ...).
        what: &'static str,
        /// The value given.
        value: f64,
        /// Its range, as a person reads it.
        range: &'static str,
    },
    /// A sample came with a time before the sample before it.
    BackInTime {
        /// The time of the sample before, in milliseconds.
        before: f64,
        /// The time given.
        given: f64,
    },
    /// One sample would lay more dabs than one sample may.
    TooManyDabs {
        /// How many it would lay, at least.
        asked: u64,
        /// How many one sample may lay.
        limit: u64,
    },
    /// The layer is a stack's 16-bit integer layer, whose words are in its file's encoding (decision 0006): it is
    /// painted once the stack can name that encoding.
    EncodedWords,
    /// The region a stroke may paint is empty.
    NoRegion,
    /// The layer cannot be painted: it is not in the stack, is not a pixel layer, or is held by a lock.
    Layer(StackError),
    /// The stroke would pass one of the stack's limits (pixels in one change, tiles, bytes).
    PastLimit(Refusal),
}

impl PaintError {
    /// The layer `id` refused, as the stack says why.
    pub(crate) const fn layer(error: StackError) -> Self {
        match error {
            StackError::PastLimit(refusal) => Self::PastLimit(refusal),
            other => Self::Layer(other),
        }
    }

    /// Layer `id`, which is not in the stack.
    pub(crate) const fn no_layer(id: LayerId) -> Self {
        Self::Layer(StackError::NoSuchLayer(id))
    }
}

impl fmt::Display for PaintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Setting { what, value, range } => {
                write!(f, "A brush's {what} is {range}, and {value} was given.")
            }
            Self::Curve { what, why } => write!(f, "The {what} curve was refused: {why}."),
            Self::Sample { what, value, range } => {
                write!(f, "A pointer sample's {what} is {range}, and {value} was given.")
            }
            Self::BackInTime { before, given } => write!(
                f,
                "A pointer sample at {given} ms came after one at {before} ms: a stroke's samples come in the order of \
                 their times."
            ),
            Self::TooManyDabs { asked, limit } => write!(
                f,
                "One pointer sample would lay {asked} dabs, more than the {limit} one sample may: the pointer jumped \
                 too far for the brush's spacing. Send the samples between, or widen the spacing."
            ),
            Self::EncodedWords => f.write_str(
                "This stack keeps a 16-bit file's own words in the file's encoding, which it cannot name yet \
                 (decision 0006), so it is not painted.",
            ),
            Self::NoRegion => f.write_str("The region a stroke may paint is empty: give it the document's bounds."),
            Self::Layer(why) => write!(f, "{why}"),
            Self::PastLimit(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for PaintError {}
