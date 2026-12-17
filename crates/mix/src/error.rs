//! What a call to the mixer refuses, each in a sentence.

use std::fmt;

use rocketfactory_audio::AudioError;
use rocketfactory_timeline::{SequenceId, TimelineError};

/// A call refused, or a fault of the mixer's own.
#[derive(Clone, Debug, PartialEq)]
pub enum MixError {
    /// No frame asked, or more than [`rocketfactory_audio::limits::FRAMES`].
    Frames(usize),
    /// An output of other than one or two channels.
    Channels(usize),
    /// A first frame past [`rocketfactory_audio::limits::REACH`] either way, or a last one past it.
    From(i64),
    /// No sequence of the timeline has this id.
    NoSuchSequence(SequenceId),
    /// A sequence whose sample rate the audio engine does not take, 8,000 to 384,000.
    Rate(i64),
    /// The call would pass its budget. Its first `fits` frames would not, and the same call for those frames gives
    /// the same bits as this one would have.
    PastBudget {
        /// The units the call may spend.
        most: u64,
        /// How many frames from its first fit.
        fits: usize,
    },
    /// Not even the first frame fits the budget: what must be asked before it is mixed passes it alone. Asking again
    /// changes nothing.
    NothingFits {
        /// The units the call may spend.
        most: u64,
    },
    /// A value of the mix that is not a finite number: a fault of the mixer's own, since every factor is bounded.
    NotFinite {
        /// The frame, from the call's first.
        frame: usize,
    },
    /// A question to the timeline refused while mixing, after the call was charged: a fault of the mixer's own.
    Timeline(TimelineError),
    /// The audio engine refused what the mixer asked of it: a fault of the mixer's own.
    Audio(AudioError),
}

impl fmt::Display for MixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frames(frames) => {
                write!(f, "A call mixes from 1 to {} frames, not {frames}.", rocketfactory_audio::limits::FRAMES)
            }
            Self::Channels(channels) => write!(f, "The mix is one channel or two, not {channels}."),
            Self::From(from) => write!(
                f,
                "A call's frames stand within {} samples of the sequence's start either way, and {from} does not.",
                rocketfactory_audio::limits::REACH
            ),
            Self::NoSuchSequence(id) => write!(f, "The timeline has no {id}."),
            Self::Rate(rate) => write!(
                f,
                "The sequence's sample rate is {rate}; a mix is from {} to {} samples a second.",
                rocketfactory_audio::limits::RATE_MIN,
                rocketfactory_audio::limits::RATE_MAX
            ),
            Self::PastBudget { most, fits } => write!(
                f,
                "The call is past its budget of {most} units; its first {fits} frames fit, so ask for those, then go on \
                 from there."
            ),
            Self::NothingFits { most } => write!(
                f,
                "Not one frame fits the budget of {most} units: what is heard there is too much to ask of a call. Asking \
                 again changes nothing; fewer voices, effects or nested sequences would."
            ),
            Self::NotFinite { frame } => write!(
                f,
                "The mix came to a value that is not a finite number at frame {frame}; every factor is bounded, so this \
                 is a fault of the mixer's own. Please report it."
            ),
            Self::Timeline(error) => {
                write!(f, "The timeline refused a question asked while mixing, a fault of the mixer's own: {error}")
            }
            Self::Audio(error) => {
                write!(f, "The audio engine refused what the mixer asked of it, a fault of the mixer's own: {error}")
            }
        }
    }
}

impl std::error::Error for MixError {}

impl From<AudioError> for MixError {
    fn from(error: AudioError) -> Self {
        Self::Audio(error)
    }
}
