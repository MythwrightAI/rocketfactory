//! Why something was refused, in a sentence. What is refused changes nothing.

use std::fmt;

use crate::{Channel, limits};

/// Why the audio engine refused something. Each variant is where the refusal comes from, so two refusals that share
/// a number are still told apart. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Debug, PartialEq)]
pub enum AudioError {
    /// A block made at a sample rate outside [`limits::RATE_MIN`] to [`limits::RATE_MAX`].
    BlockRate(u32),
    /// A meter made at a sample rate outside the same range.
    MeterRate(u32),
    /// A block of no channels, or of more than [`limits::CHANNELS`].
    BlockChannels(usize),
    /// A meter given no channels, or more than [`limits::CHANNELS`].
    MeterChannels(usize),
    /// A block of more than [`limits::FRAMES`] frames.
    Frames(usize),
    /// A block whose channels are not all as long as the first.
    Ragged {
        /// The channel that differs.
        channel: usize,
        /// Its length.
        frames: usize,
        /// The first channel's.
        expected: usize,
    },
    /// A meter's layout that names a channel twice.
    ChannelTwice(Channel),
    /// A block given to a meter of another rate.
    OtherRate {
        /// The block's.
        block: u32,
        /// The meter's.
        meter: u32,
    },
    /// A block given to a meter of another number of channels.
    OtherChannels {
        /// The block's.
        block: usize,
        /// The meter's.
        meter: usize,
    },
    /// A power given to [`Bins`](crate::Bins) that is not a finite number, is below nothing, or is louder than
    /// [`limits::LOUDNESS`].
    BinPower(f64),
    /// A source made at a sample rate outside [`limits::RATE_MIN`] to [`limits::RATE_MAX`].
    SoundRate(u32),
    /// A source of no channels, or of more than [`limits::CHANNELS`].
    SoundChannels(usize),
    /// A source whose channels are not all as long as the first.
    SoundRagged {
        /// The channel that differs.
        channel: usize,
        /// Its length.
        frames: usize,
        /// The first channel's.
        expected: usize,
    },
    /// Samples that would take the sources kept past what their holder may keep ([`limits::HELD`] by default).
    Held {
        /// The bytes asked for.
        asked: u64,
        /// What was left.
        left: u64,
    },
    /// A tone whose frequency is not a finite number from nothing to half its rate.
    ToneFrequency {
        /// The frequency asked for, in hertz.
        hertz: f64,
        /// The tone's rate.
        rate: u32,
    },
    /// A tone whose phase is not a finite number of turns from -1 to 1.
    TonePhase(f64),
    /// A generated source whose amplitude is not a finite number of at most [`limits::SAMPLE`].
    Amplitude(f64),
    /// A position farther than [`limits::REACH`] from the source's first sample.
    Position(i64),
    /// A fraction past a source sample that is not a finite number in `[0, 1)`.
    Fraction(f64),
    /// A read ratio that is not a finite number from nothing to [`limits::RATIO`].
    Ratio(f64),
    /// An output block whose channels are not the source's.
    OutputChannels {
        /// The block's.
        block: usize,
        /// The source's.
        sound: usize,
    },
    /// An output block whose frames are not as many as the positions given.
    OutputFrames {
        /// The block's.
        block: usize,
        /// The positions'.
        asked: usize,
    },
    /// A gain, in decibels, that is not a finite number from [`limits::GAIN_MIN`] to [`limits::GAIN_MAX`].
    Gain(f64),
    /// A pan or a balance that is not a finite number from -1 to 1.
    Pan(f64),
    /// A ramp at a sample rate outside [`limits::RATE_MIN`] to [`limits::RATE_MAX`].
    RampRate(u32),
    /// A ramp from or to a value that is not a finite number of at most [`limits::RAMP`] in magnitude.
    RampValue(f64),
    /// A sample that is not a finite number, or whose magnitude passes [`limits::SAMPLE`].
    Sample {
        /// Its channel.
        channel: usize,
        /// Its frame in the block.
        frame: usize,
        /// The sample.
        value: f32,
    },
    /// A sample given to a meter that is not a finite number. A meter takes any finite sample.
    NotFinite {
        /// Its channel.
        channel: usize,
        /// Its frame in the block.
        frame: usize,
        /// The sample.
        value: f32,
    },
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (low, high) = (limits::RATE_MIN, limits::RATE_MAX);
        match self {
            Self::BlockRate(rate) => {
                write!(f, "A block of samples at {rate} a second cannot be made; its rate must be {low} to {high}.")
            }
            Self::MeterRate(rate) => {
                write!(f, "A meter cannot measure sound at {rate} samples a second; it measures {low} to {high}.")
            }
            Self::BlockChannels(count) => {
                write!(f, "A block of {count} channels cannot be made; it may have 1 to {} channels.", limits::CHANNELS)
            }
            Self::MeterChannels(count) => {
                write!(f, "A meter of {count} channels cannot be made; it measures 1 to {} channels.", limits::CHANNELS)
            }
            Self::Frames(frames) => write!(
                f,
                "A block of {frames} frames is too long; one block holds at most {}, so give it in parts.",
                limits::FRAMES
            ),
            Self::Ragged { channel, frames, expected } => write!(
                f,
                "Channel {channel} has {frames} frames where the first has {expected}; every channel of a block is \
                 as long as the first."
            ),
            Self::ChannelTwice(channel) => {
                write!(f, "The layout names the {} channel twice; each channel may be named once.", channel.name())
            }
            Self::OtherRate { block, meter } => write!(
                f,
                "A block at {block} samples a second was given to a meter at {meter}; resample it first, or make a \
                 meter at its rate."
            ),
            Self::OtherChannels { block, meter } => {
                write!(f, "A block of {block} channels was given to a meter of {meter}; give it blocks of {meter}.")
            }
            Self::BinPower(power) => write!(
                f,
                "A power of {power} cannot be counted; it must be a finite number from nothing to that of {} LUFS.",
                limits::LOUDNESS
            ),
            Self::SoundRate(rate) => {
                write!(
                    f,
                    "A source of sound at {rate} samples a second cannot be made; its rate must be {low} to {high}."
                )
            }
            Self::SoundChannels(count) => write!(
                f,
                "A source of {count} channels cannot be made; it may have 1 to {} channels.",
                limits::CHANNELS
            ),
            Self::SoundRagged { channel, frames, expected } => write!(
                f,
                "Channel {channel} of the source has {frames} samples where the first has {expected}; every channel of \
                 a source is as long as the first."
            ),
            Self::Held { asked, left } => write!(
                f,
                "Keeping {asked} more bytes of samples would pass what the sources may keep, with {left} left; free \
                 a source first, or keep a shorter one."
            ),
            Self::ToneFrequency { hertz, rate } => write!(
                f,
                "A tone of {hertz} Hz cannot be made at {rate} samples a second; its frequency must be from 0 to half \
                 the rate."
            ),
            Self::TonePhase(phase) => {
                write!(f, "A tone cannot start {phase} turns in; its phase must be a number of turns from -1 to 1.")
            }
            Self::Amplitude(amplitude) => write!(
                f,
                "An amplitude of {amplitude} cannot be made; it must be a finite number of at most {} in magnitude.",
                limits::SAMPLE
            ),
            Self::Position(index) => write!(
                f,
                "Source sample {index} is farther than {} from the source's first; ask for nearer samples.",
                limits::REACH
            ),
            Self::Fraction(fraction) => {
                write!(f, "A position {fraction} past a source sample cannot be read; it must be from 0 to below 1.")
            }
            Self::Ratio(ratio) => write!(
                f,
                "A source cannot be read at a ratio of {ratio}; the ratio must be a finite number from 0 to {}.",
                limits::RATIO
            ),
            Self::OutputChannels { block, sound } => write!(
                f,
                "An output block of {block} channels was given for a source of {sound}; give it a block of {sound}."
            ),
            Self::OutputFrames { block, asked } => write!(
                f,
                "An output block of {block} frames was given for {asked} positions; give it one frame a position."
            ),
            Self::Gain(db) => write!(
                f,
                "A gain of {db} dB cannot be applied; it must be a finite number from {} to {} dB.",
                limits::GAIN_MIN,
                limits::GAIN_MAX
            ),
            Self::Pan(pan) => write!(f, "A pan of {pan} cannot be applied; it must be a finite number from -1 to 1."),
            Self::RampRate(rate) => {
                write!(f, "A ramp at {rate} samples a second cannot be made; its rate must be {low} to {high}.")
            }
            Self::RampValue(value) => write!(
                f,
                "A ramp cannot run from or to {value}; both ends must be finite numbers of at most {} in magnitude.",
                limits::RAMP
            ),
            Self::Sample { channel, frame, value } => write!(
                f,
                "The sample at frame {frame} of channel {channel} is {value}, which is not a finite number of at most \
                 {} in magnitude; the block was refused whole.",
                limits::SAMPLE
            ),
            Self::NotFinite { channel, frame, value } => write!(
                f,
                "The sample at frame {frame} of channel {channel} is {value}, which is not a finite number; a meter \
                 measures any finite sample, and the block was refused whole."
            ),
        }
    }
}

impl std::error::Error for AudioError {}
