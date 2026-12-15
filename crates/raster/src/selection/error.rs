//! Why a change to a selection was refused, in a sentence. A refused change changes nothing.

use std::fmt;

use rocketfactory_core::{Rect, Refusal};

use crate::StackError;

/// Why a change to a [`Selection`](crate::Selection) was refused. Its [`Display`](fmt::Display) is one sentence, for a
/// person.
#[derive(Clone, Debug, PartialEq)]
pub enum SelectionError {
    /// The change would pass one of the selection's limits (pixels in one change, tiles, bytes in all), counted before
    /// anything was allocated.
    PastLimit(Refusal),
    /// A number given that is infinite or not a number.
    NotFinite {
        /// What it was: "a point of the polygon", "the feather's radius".
        what: &'static str,
    },
    /// A number given outside the range it may take.
    OutOfRange {
        /// What it was.
        what: &'static str,
        /// The value given.
        value: f64,
        /// The least it may be.
        least: f64,
        /// The most it may be.
        most: f64,
    },
    /// A polygon of fewer than three points, which encloses nothing.
    TooFewPoints {
        /// How many were given.
        given: usize,
    },
    /// A polygon of more points than a selection takes.
    TooManyPoints {
        /// How many were given.
        given: usize,
        /// The most it takes.
        most: usize,
    },
    /// A transform that flattens the plane onto a line or a point, which leaves nothing to select.
    Flattens,
    /// A transform that shrinks the selection past what resampling averages.
    ShrinksTooFar {
        /// How many pixels of the selection one pixel of the result would stand for, along its longer side.
        across: f64,
        /// The most it may stand for.
        most: f64,
    },
    /// The wand was given a point outside the region it searches.
    Outside {
        /// The point.
        at: (i32, i32),
        /// The region.
        within: Rect,
    },
    /// Work laid out from another selection, or from this one before it changed, was given to be put in place.
    NotThisSelection,
    /// Tiles made for laid-out work that are not what it asked for.
    WrongTiles {
        /// How many tiles it asked for.
        tiles: usize,
        /// How many words a tile has.
        words: usize,
        /// The number given that is not one of those: of tiles, or of a tile's words.
        given: usize,
    },
    /// What the wand samples was refused by the stack: no such layer, not a pixel layer, a stack whose words are not
    /// composited, or past the stack's own limits.
    Sample(StackError),
}

impl fmt::Display for SelectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PastLimit(Refusal::PastLimit { what, asked: Some(asked), limit }) => write!(
                f,
                "The selection was not changed, and nothing was allocated: it asks for {asked} {what}, and the \
                 selection allows at most {limit}. Select a smaller region, or one at a time."
            ),
            Self::PastLimit(Refusal::PastLimit { what, asked: None, limit }) => write!(
                f,
                "The selection was not changed, and nothing was allocated: it asks for more {what} than can be \
                 counted, and the selection allows at most {limit}."
            ),
            Self::PastLimit(Refusal::NotAllowed) => {
                f.write_str("The selection was not changed: what it reads is not on the allowlist.")
            }
            Self::NotFinite { what } => write!(f, "The selection was not changed: {what} is not a finite number."),
            Self::OutOfRange { what, value, least, most } => {
                write!(f, "The selection was not changed: {what} is {value}, and it may be from {least} to {most}.")
            }
            Self::TooFewPoints { given } => write!(
                f,
                "The selection was not changed: a polygon needs three points or more to enclose anything, and {given} \
                 were given."
            ),
            Self::TooManyPoints { given, most } => write!(
                f,
                "The selection was not changed: a polygon may have at most {most} points, and {given} were given. \
                 Simplify the path first."
            ),
            Self::Flattens => f.write_str(
                "The selection was not changed: the transform flattens it onto a line or a point (its determinant is \
                 0), so nothing would be left selected.",
            ),
            Self::ShrinksTooFar { across, most } => write!(
                f,
                "The selection was not changed: the transform makes one pixel stand for {across:.1} pixels of the \
                 selection, and at most {most} are averaged. Shrink it in two steps."
            ),
            Self::Outside { at, within } => write!(
                f,
                "The selection was not changed: the wand's point ({}, {}) is outside the region it searches, from \
                 ({}, {}) to ({}, {}).",
                at.0, at.1, within.x0, within.y0, within.x1, within.y1
            ),
            Self::NotThisSelection => f.write_str(
                "The selection was not changed: the work was laid out from another selection, or from this one before \
                 it changed. Lay it out again.",
            ),
            Self::WrongTiles { tiles, words, given } => write!(
                f,
                "The selection was not changed: the work asks for {tiles} tiles of {words} words each, and {given} \
                 was given in their place."
            ),
            Self::Sample(why) => write!(f, "The selection was not changed: the wand could not sample. {why}"),
        }
    }
}

impl std::error::Error for SelectionError {}

impl From<StackError> for SelectionError {
    fn from(error: StackError) -> Self {
        Self::Sample(error)
    }
}
