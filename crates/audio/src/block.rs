//! A block of samples: a few channels of the same length, at one rate.
//!
//! The shape is Argo's `Samples` (`argo-audio`'s `field.rs`, MIT OR Apache-2.0), one buffer at one rate, held here
//! planar rather than interleaved: a filter runs along one channel, and the browser's audio output takes channels
//! apart.

use crate::{AudioError, limits};

/// Samples of one or more channels, each as long as the others, at one rate, kept channel after channel.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    rate: u32,
    channels: usize,
    frames: usize,
    samples: Vec<f32>,
}

impl Block {
    /// A block of silence.
    ///
    /// # Errors
    ///
    /// [`AudioError::BlockRate`], [`AudioError::BlockChannels`] or [`AudioError::Frames`] past their limits.
    pub fn silent(rate: u32, channels: usize, frames: usize) -> Result<Self, AudioError> {
        check(rate, channels, frames)?;
        Ok(Self { rate, channels, frames, samples: vec![0.0; channels * frames] })
    }

    /// A block of these channels, copied.
    ///
    /// # Errors
    ///
    /// What [`Block::silent`] refuses, and [`AudioError::Ragged`] where a channel is not as long as the first.
    pub fn from_channels(rate: u32, channels: &[&[f32]]) -> Result<Self, AudioError> {
        let frames = channels.first().map_or(0, |first| first.len());
        check(rate, channels.len(), frames)?;
        if let Some((channel, other)) = channels.iter().enumerate().find(|(_, it)| it.len() != frames) {
            return Err(AudioError::Ragged { channel, frames: other.len(), expected: frames });
        }
        Ok(Self { rate, channels: channels.len(), frames, samples: channels.concat() })
    }

    /// Samples a second.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// How many channels.
    #[must_use]
    pub const fn channels(&self) -> usize {
        self.channels
    }

    /// How many frames: samples in each channel.
    #[must_use]
    pub const fn frames(&self) -> usize {
        self.frames
    }

    /// Channel `index`'s samples. Panics past the last channel, as a slice does.
    #[must_use]
    pub fn channel(&self, index: usize) -> &[f32] {
        assert!(index < self.channels, "channel {index} of a block of {}", self.channels);
        &self.samples[index * self.frames..(index + 1) * self.frames]
    }

    /// Channel `index`'s samples, to be written. Panics past the last channel, as a slice does.
    pub fn channel_mut(&mut self, index: usize) -> &mut [f32] {
        assert!(index < self.channels, "channel {index} of a block of {}", self.channels);
        &mut self.samples[index * self.frames..(index + 1) * self.frames]
    }

    /// The first sample that is not a finite number of at most [`limits::SAMPLE`] in magnitude, if any: what a source's
    /// samples are held to.
    ///
    /// # Errors
    ///
    /// [`AudioError::Sample`], naming it.
    pub fn check_samples(&self) -> Result<(), AudioError> {
        match self.first(|it| !it.is_finite() || it.abs() > limits::SAMPLE) {
            Some((channel, frame, value)) => Err(AudioError::Sample { channel, frame, value }),
            None => Ok(()),
        }
    }

    /// The first sample that is not a finite number, if any: what a meter takes is any finite sample, `f32::MAX` among
    /// them.
    ///
    /// # Errors
    ///
    /// [`AudioError::NotFinite`], naming it.
    pub fn check_finite(&self) -> Result<(), AudioError> {
        match self.first(|it| !it.is_finite()) {
            Some((channel, frame, value)) => Err(AudioError::NotFinite { channel, frame, value }),
            None => Ok(()),
        }
    }

    /// The first sample `bad` says is, by its channel and frame.
    fn first(&self, bad: impl Fn(f32) -> bool) -> Option<(usize, usize, f32)> {
        (0..self.channels).find_map(|channel| {
            let samples = self.channel(channel);
            samples.iter().position(|it| bad(*it)).map(|frame| (channel, frame, samples[frame]))
        })
    }
}

fn check(rate: u32, channels: usize, frames: usize) -> Result<(), AudioError> {
    if !(limits::RATE_MIN..=limits::RATE_MAX).contains(&rate) {
        return Err(AudioError::BlockRate(rate));
    }
    if !(1..=limits::CHANNELS).contains(&channels) {
        return Err(AudioError::BlockChannels(channels));
    }
    if frames > limits::FRAMES {
        return Err(AudioError::Frames(frames));
    }
    Ok(())
}
