//! Why something was refused, in a sentence. What is refused changes nothing.

use std::fmt;

use crate::limits;
use crate::{ClipId, MediaId, SequenceId, TrackId};

/// Why a timeline refused something. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineError {
    /// No media of the timeline has this id.
    NoSuchMedia(MediaId),
    /// No sequence of the timeline has this id.
    NoSuchSequence(SequenceId),
    /// No track of the sequence has this id.
    NoSuchTrack(TrackId),
    /// A clip with this id is in the timeline already.
    ClipTwice(ClipId),
    /// A frame rate or a sample rate that is not positive, or past [`limits::RATE`].
    Rate,
    /// Rates whose clock would pass [`limits::CLOCK`] ticks a second.
    ClockTooFine,
    /// A length that is not at least one tick, or a place or a length past [`limits::TICKS`].
    Length,
    /// A place or a length on a track of pictures that falls between two frames.
    NotWhole {
        /// The ticks given.
        ticks: i64,
        /// The ticks of one.
        each: i64,
    },
    /// A source instant written at more than [`limits::SOURCE_RATE`] a second, or past [`limits::SOURCE_SECONDS`].
    SourceInstant,
    /// A speed past [`limits::SPEED`] times, or with a denominator past [`limits::SPEED_DENOMINATOR`].
    Speed,
    /// Speeds that are not a ramp, and why.
    Ramp(&'static str),
    /// A media laid on a track of a kind it has nothing of.
    NothingOfKind {
        /// The media.
        media: MediaId,
        /// "pictures" or "sound".
        what: &'static str,
    },
    /// A clip that would show what its source does not have.
    PastSource {
        /// "frames" or "samples".
        what: &'static str,
        /// The first the clip would show, counted from the source's first.
        first: i64,
        /// The last.
        last: i64,
        /// How many the source has.
        has: i64,
    },
    /// A sequence that would be inside itself.
    InsideItself(SequenceId),
    /// Sequences nested deeper than [`limits::DEPTH`].
    TooDeep,
    /// A sequence one of whose frames could come to more than [`limits::LAYERS`] layers.
    TooManyLayers(SequenceId),
    /// More of something than a timeline holds.
    TooMany {
        /// What, as a person says it.
        what: &'static str,
        /// The most there may be.
        limit: u64,
    },
}

impl fmt::Display for TimelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchMedia(id) => write!(f, "The timeline has no {id}."),
            Self::NoSuchSequence(id) => write!(f, "The timeline has no {id}."),
            Self::NoSuchTrack(id) => write!(f, "The sequence has no {id}."),
            Self::ClipTwice(id) => write!(f, "There is already a {id} in the timeline."),
            Self::Rate => write!(
                f,
                "A rate must be above zero and at most {} a second, over at most {} seconds.",
                limits::RATE,
                limits::RATE_DENOMINATOR
            ),
            Self::ClockTooFine => write!(
                f,
                "No clock of at most {} ticks a second holds both that frame rate and that sample rate whole.",
                limits::CLOCK
            ),
            Self::Length => write!(
                f,
                "A clip, a gap or a track must be at least one tick long and at most {} ticks.",
                limits::TICKS
            ),
            Self::NotWhole { ticks, each } => write!(
                f,
                "{ticks} ticks is not a whole number of frames: a frame is {each} ticks, and pictures are cut between frames only."
            ),
            Self::SourceInstant => write!(
                f,
                "A source's instant must be within {} seconds of its start and written at most at {} a second.",
                limits::SOURCE_SECONDS,
                limits::SOURCE_RATE
            ),
            Self::Speed => write!(
                f,
                "A speed must be at most {} times, either way, with a denominator of at most {}.",
                limits::SPEED,
                limits::SPEED_DENOMINATOR
            ),
            Self::Ramp(why) => f.write_str(why),
            Self::NothingOfKind { media, what } => write!(f, "The {media} has no {what}, so it has no place there."),
            Self::PastSource { what, first, last, has } => write!(
                f,
                "The clip would show {what} {first} to {last} of its source, which has {has}, counted from 0."
            ),
            Self::InsideItself(id) => write!(f, "The {id} would be inside itself."),
            Self::TooDeep => write!(f, "Sequences may be nested {} deep at most.", limits::DEPTH),
            Self::TooManyLayers(id) => write!(
                f,
                "A frame of the {id} could come to more than {} layers, counted through every sequence in it.",
                limits::LAYERS
            ),
            Self::TooMany { what, limit } => write!(f, "There may be at most {limit} {what}."),
        }
    }
}

impl std::error::Error for TimelineError {}
