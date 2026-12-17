//! What a call to the mixer refuses, each in a sentence.

use std::fmt;

use rocketfactory_audio::AudioError;
use rocketfactory_timeline::{SequenceId, TimelineError, TrackId};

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
    /// A gain of the desk, a strip's or the master's (no strip), that is not a finite number from -144 to +24 dB. The
    /// desk is as it was.
    DeskGain {
        /// The strip's track, or `None` for the master.
        strip: Option<TrackId>,
        /// The gain asked for, in decibels.
        gain: f64,
    },
    /// A strip's pan that is not a finite number from -1 to 1. The desk is as it was.
    DeskPan {
        /// The strip's track.
        strip: TrackId,
        /// The pan asked for.
        pan: f64,
    },
    /// A strip more than a desk holds, [`STRIPS`](crate::STRIPS).
    DeskStrips {
        /// The most it holds.
        most: usize,
    },
    /// A desk playing at a rate the audio engine does not take (no sequence), or at another rate than the sequence
    /// mixed.
    DeskRate {
        /// The desk's.
        desk: u32,
        /// The sequence's, where a call was refused for it.
        sequence: Option<u32>,
    },
    /// More strips metered in one call than [`METERED`](crate::METERED).
    Meters(usize),
    /// A meter lent for a track the sequence mixed does not have.
    NoSuchStrip(TrackId),
    /// Two meters lent for one track.
    MeteredTwice(TrackId),
    /// A meter lent at another rate than the sequence's: a strip's, or the mix's (no strip).
    MeterRate {
        /// The strip's track, or `None` for the mix's meter.
        strip: Option<TrackId>,
        /// The meter's.
        meter: u32,
        /// The sequence's.
        mix: u32,
    },
    /// A meter lent of other channels than it reads: a strip's reads left and right; the mix's, left and right, or
    /// mono where the call asks one channel.
    MeterLayout {
        /// The strip's track, or `None` for the mix's meter.
        strip: Option<TrackId>,
        /// How many channels it reads.
        channels: usize,
    },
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
    /// A value of the mix, or of a strip at its meter, that is not a finite number: a fault of the mixer's own, since
    /// every factor is bounded. It reaches no meter's filter; meters lent may have read the frames before it.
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
            Self::DeskGain { strip, gain } => write!(
                f,
                "A gain of {gain} dB cannot be set on {}; it must be a finite number from {} to {} dB.",
                strip.map_or_else(|| "the master".to_owned(), |track| format!("the strip of {track}")),
                rocketfactory_audio::limits::GAIN_MIN,
                rocketfactory_audio::limits::GAIN_MAX
            ),
            Self::DeskPan { strip, pan } => write!(
                f,
                "A pan of {pan} cannot be set on the strip of {strip}; it must be a finite number from -1 to 1."
            ),
            Self::DeskStrips { most } => write!(
                f,
                "The desk holds {most} strips, as many as a sequence holds tracks, and no more; take off the strips of \
                 tracks that are gone."
            ),
            Self::DeskRate { desk, sequence: Some(sequence) } => write!(
                f,
                "The desk plays at {desk} samples a second and the sequence is at {sequence}; begin a desk at the \
                 sequence's rate."
            ),
            Self::DeskRate { desk, sequence: None } => write!(
                f,
                "A desk cannot play at {desk} samples a second; a mix is from {} to {}.",
                rocketfactory_audio::limits::RATE_MIN,
                rocketfactory_audio::limits::RATE_MAX
            ),
            Self::Meters(strips) => write!(
                f,
                "A call meters at most {} strips, not {strips}; meter the rest in another call.",
                crate::METERED
            ),
            Self::NoSuchStrip(track) => {
                write!(f, "A meter was lent for {track}, which the sequence mixed does not have.")
            }
            Self::MeteredTwice(track) => write!(f, "Two meters were lent for {track}; a strip is metered once a call."),
            Self::MeterRate { strip, meter, mix } => write!(
                f,
                "The meter lent for {} measures {meter} samples a second and the sequence is at {mix}; make it at \
                 the sequence's rate.",
                strip.map_or_else(|| "the mix".to_owned(), |track| format!("the strip of {track}"))
            ),
            Self::MeterLayout { strip: Some(track), .. } => write!(
                f,
                "The meter lent for the strip of {track} is not of left and right, in that order; a strip is metered \
                 in those two channels."
            ),
            Self::MeterLayout { strip: None, channels } => write!(
                f,
                "The meter lent for the mix is not of its {channels} channel(s): left and right, in that order, or \
                 mono where the call asks one channel."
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
