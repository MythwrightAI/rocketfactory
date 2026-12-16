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
    /// A sample that is not a finite number, or whose magnitude passes [`limits::SAMPLE`].
    Sample {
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
            Self::Sample { channel, frame, value } => write!(
                f,
                "The sample at frame {frame} of channel {channel} is {value}, which is not a finite number of at most \
                 {} in magnitude; the block was refused whole.",
                limits::SAMPLE
            ),
        }
    }
}

impl std::error::Error for AudioError {}
