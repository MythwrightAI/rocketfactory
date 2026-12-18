//! Sources of sound: what the resampler reads, a window at a time.
//!
//! [`Sound`] is the one way a source is read: a channel's samples from any whole position, silence where it has none.
//! A source keeps no place of its own, so the same window asked twice is the same samples, and a mix that asks for
//! them in any order hears the same thing. [`Pcm`] holds samples handed in, charged to a [`Held`] before they are kept;
//! [`Tone`], [`Silence`] and [`Noise`] make them, for tests and for the page, from the position alone. The shape is
//! Argo's (`argo-audio`'s `field.rs`, MIT OR Apache-2.0): a tone's phase from its position, never from a counter, and
//! stored samples silent outside their span.
//!
//! A source may hold samples that are not finite numbers, or past [`limits::SAMPLE`]: a decoder can give them. They
//! are not refused here; the resampler hears each as silence and says how many output samples read one.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rocketfactory_core::BLOCK;

use crate::math::{sin_pi, two_product};
use crate::{AudioError, limits};

/// A source of sound, read a channel and a window at a time.
pub trait Sound {
    /// Samples a second.
    fn rate(&self) -> u32;

    /// How many channels, 1 to [`limits::CHANNELS`].
    fn channels(&self) -> usize;

    /// How many samples each channel holds from position 0, or `None` for a source that has one at every position,
    /// before 0 too.
    fn frames(&self) -> Option<u64>;

    /// Fills `into` with channel `channel`'s samples from position `from` on, silence where the source has none. Panics
    /// past the last channel. A window is asked within `i64`: its last position, `from + into.len() - 1`, is at most
    /// `i64::MAX`; the resampler asks none past [`limits::REACH`] and a filter's width.
    fn read(&self, channel: usize, from: i64, into: &mut [f32]);
}

/// What the sources kept by one holder may take, and what they take: every byte is charged here before it is kept,
/// and comes back when what keeps it is dropped.
///
/// A holder is one budget, so it cannot be copied or cloned:
///
/// ```compile_fail
/// let held = rocketfactory_audio::Held::default();
/// let second = held.clone();
/// ```
#[derive(Debug)]
pub struct Held {
    most: u64,
    /// Shared with each source charged to it, which gives its bytes back to this count, and no other, as it is dropped.
    kept: Arc<AtomicU64>,
}

impl Held {
    /// A holder that may keep `most` bytes.
    #[must_use]
    pub fn new(most: u64) -> Self {
        Self { most, kept: Arc::new(AtomicU64::new(0)) }
    }

    /// The bytes charged and not yet given back.
    #[must_use]
    pub fn kept(&self) -> u64 {
        self.kept.load(Ordering::Acquire)
    }

    /// Charges `bytes` about to be kept, to be given back by [`Charge`]'s drop.
    ///
    /// # Errors
    ///
    /// [`AudioError::Held`] where they would pass what may be kept; nothing is charged then.
    pub fn charge(&self, bytes: u64) -> Result<Charge, AudioError> {
        let mut kept = self.kept();
        loop {
            let left = self.most.saturating_sub(kept);
            if bytes > left {
                return Err(AudioError::Held { asked: bytes, left });
            }
            match self.kept.compare_exchange(kept, kept + bytes, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Ok(Charge { bytes, to: Arc::clone(&self.kept) }),
                Err(now) => kept = now,
            }
        }
    }

    /// Whether `bytes` could be charged now, with nothing charged: what a source of them is asked before it is made.
    ///
    /// # Errors
    ///
    /// [`AudioError::Held`] where they would pass what may be kept.
    pub fn room(&self, bytes: u64) -> Result<(), AudioError> {
        let left = self.most.saturating_sub(self.kept());
        if bytes > left { Err(AudioError::Held { asked: bytes, left }) } else { Ok(()) }
    }
}

impl Default for Held {
    /// A holder that may keep [`limits::HELD`].
    fn default() -> Self {
        Self::new(limits::HELD)
    }
}

/// Bytes charged to one holder, given back to it, once, as this is dropped.
#[derive(Debug)]
pub struct Charge {
    bytes: u64,
    to: Arc<AtomicU64>,
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.to.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

/// Samples handed in, kept planar, silent before position 0 and from their end on. Its bytes are charged to its holder
/// before they are kept, and given back to that holder as it is dropped. It cannot be cloned, since a clone would keep
/// bytes no holder was charged; it is shared, where it must be, behind an `Arc`:
///
/// ```compile_fail
/// let held = rocketfactory_audio::Held::default();
/// let pcm = rocketfactory_audio::Pcm::new(48_000, &[&[0.0; 4]], &held).unwrap();
/// let second = pcm.clone();
/// ```
#[derive(Debug)]
pub struct Pcm {
    rate: u32,
    channels: usize,
    frames: usize,
    samples: Vec<f32>,
    charge: Charge,
}

impl PartialEq for Pcm {
    /// The same samples at the same rate; where each is charged does not count.
    fn eq(&self, other: &Self) -> bool {
        (self.rate, self.channels, self.frames) == (other.rate, other.channels, other.frames)
            && self.samples == other.samples
    }
}

impl Pcm {
    /// The bytes a source of `channels` channels of `frames` samples is charged: its samples, in one block, and what
    /// the allocator may round that block up to. `None` past what `u64` holds.
    #[must_use]
    pub fn charge_for(channels: usize, frames: usize) -> Option<u64> {
        let samples = u64::try_from(channels).ok()?.checked_mul(u64::try_from(frames).ok()?)?;
        samples.checked_mul(size_of::<f32>() as u64)?.checked_add(BLOCK as u64)
    }

    /// These channels' samples, copied, at `rate`, charged to `held` before they are kept.
    ///
    /// # Errors
    ///
    /// [`AudioError::SoundRate`] and [`AudioError::SoundChannels`] past their limits, [`AudioError::SoundRagged`]
    /// where a channel is not as long as the first, and [`AudioError::Held`] where `held` may not keep them. Nothing
    /// is charged or kept when one is refused.
    pub fn new(rate: u32, channels: &[&[f32]], held: &Held) -> Result<Self, AudioError> {
        if !(limits::RATE_MIN..=limits::RATE_MAX).contains(&rate) {
            return Err(AudioError::SoundRate(rate));
        }
        if !(1..=limits::CHANNELS).contains(&channels.len()) {
            return Err(AudioError::SoundChannels(channels.len()));
        }
        let frames = channels[0].len();
        if let Some((channel, other)) = channels.iter().enumerate().find(|(_, it)| it.len() != frames) {
            return Err(AudioError::SoundRagged { channel, frames: other.len(), expected: frames });
        }
        let charge = held.charge(Self::charge_for(channels.len(), frames).unwrap_or(u64::MAX))?;
        let mut samples = Vec::with_capacity(channels.len() * frames);
        channels.iter().for_each(|it| samples.extend_from_slice(it));
        Ok(Self { rate, channels: channels.len(), frames, samples, charge })
    }

    /// The bytes this source was charged, and gives back as it is dropped.
    #[must_use]
    pub const fn charged(&self) -> u64 {
        self.charge.bytes
    }
}

impl Sound for Pcm {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        self.channels
    }

    fn frames(&self) -> Option<u64> {
        Some(self.frames as u64)
    }

    fn read(&self, channel: usize, from: i64, into: &mut [f32]) {
        assert!(channel < self.channels, "channel {channel} of a source of {}", self.channels);
        let samples = &self.samples[channel * self.frames..(channel + 1) * self.frames];
        into.fill(0.0);
        // The part of [from, from + len) that is inside [0, frames), worked out in i128 so no end can wrap.
        let (start, end) = (i128::from(from), i128::from(from) + into.len() as i128);
        let (low, high) = (start.max(0), end.min(self.frames as i128));
        if low < high {
            let (at, to) = ((low - start) as usize, (high - start) as usize);
            into[at..to].copy_from_slice(&samples[low as usize..high as usize]);
        }
    }
}

/// Silence of some channels at a rate, at every position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Silence {
    rate: u32,
    channels: usize,
}

impl Silence {
    /// Silence of `channels` channels at `rate`.
    ///
    /// # Errors
    ///
    /// [`AudioError::SoundRate`] and [`AudioError::SoundChannels`] past their limits.
    pub fn new(rate: u32, channels: usize) -> Result<Self, AudioError> {
        check(rate, channels)?;
        Ok(Self { rate, channels })
    }
}

impl Sound for Silence {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        self.channels
    }

    fn frames(&self) -> Option<u64> {
        None
    }

    fn read(&self, channel: usize, _from: i64, into: &mut [f32]) {
        assert!(channel < self.channels, "channel {channel} of a source of {}", self.channels);
        into.fill(0.0);
    }
}

/// A sine, the same on every channel, at every position: `amplitude × sin(2π (hertz × n / rate + phase))` at sample
/// `n`, made with the engine's own sine so it is the same on every target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    rate: u32,
    channels: usize,
    hertz: f64,
    amplitude: f64,
    phase: f64,
}

impl Tone {
    /// A tone of `hertz` at `rate`, of peak `amplitude`, starting `phase` turns in at position 0.
    ///
    /// # Errors
    ///
    /// [`AudioError::SoundRate`] and [`AudioError::SoundChannels`] past their limits, [`AudioError::ToneFrequency`]
    /// for a frequency that is not finite or not from 0 to half the rate, [`AudioError::Amplitude`] for an amplitude
    /// that is not finite or past [`limits::SAMPLE`], and [`AudioError::TonePhase`] for a phase that is not a finite
    /// number of turns from -1 to 1.
    pub fn new(rate: u32, channels: usize, hertz: f64, amplitude: f64, phase: f64) -> Result<Self, AudioError> {
        check(rate, channels)?;
        if !hertz.is_finite() || hertz < 0.0 || hertz > f64::from(rate) / 2.0 {
            return Err(AudioError::ToneFrequency { hertz, rate });
        }
        amplitude_in_range(amplitude)?;
        if !phase.is_finite() || !(-1.0..=1.0).contains(&phase) {
            return Err(AudioError::TonePhase(phase));
        }
        Ok(Self { rate, channels, hertz, amplitude, phase })
    }

    /// The tone's sample at position `n`, before it is rounded to `f32`.
    ///
    /// Its turns, `hertz × n / rate`, are worked out from `n = q × rate + m`, so that they keep their fraction at any
    /// position: the fraction of `hertz × q`, from a product kept with its rounding error, then `hertz × m / rate`, then
    /// the phase, each part taken to its fraction before the next is added. Far in, `hertz × n` in one product would
    /// have lost every bit of a turn's fraction by 2⁵³.
    #[must_use]
    pub fn at(&self, n: i64) -> f64 {
        let rate = i64::from(self.rate);
        let (q, m) = (n.div_euclid(rate), n.rem_euclid(rate));
        let (whole, error) = two_product(self.hertz, q as f64);
        let seconds = fraction(fraction(whole) + error);
        let part = fraction(self.hertz * m as f64 / f64::from(self.rate));
        let turns = fraction(fraction(seconds + part) + self.phase);
        self.amplitude * sin_pi(2.0 * turns)
    }
}

impl Sound for Tone {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        self.channels
    }

    fn frames(&self) -> Option<u64> {
        None
    }

    fn read(&self, channel: usize, from: i64, into: &mut [f32]) {
        assert!(channel < self.channels, "channel {channel} of a source of {}", self.channels);
        for (n, slot) in (from..).zip(into.iter_mut()) {
            *slot = self.at(n) as f32;
        }
    }
}

/// White noise, at every position: each sample a number from `-amplitude` to `amplitude` worked out from the seed, the
/// channel and the position alone, so any window is the same however it is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    rate: u32,
    channels: usize,
    amplitude: f64,
    seed: u64,
}

impl Noise {
    /// Noise of `channels` channels at `rate`, of peak `amplitude`, from `seed`.
    ///
    /// # Errors
    ///
    /// [`AudioError::SoundRate`] and [`AudioError::SoundChannels`] past their limits, and [`AudioError::Amplitude`]
    /// for an amplitude that is not finite or past [`limits::SAMPLE`].
    pub fn new(rate: u32, channels: usize, amplitude: f64, seed: u64) -> Result<Self, AudioError> {
        check(rate, channels)?;
        amplitude_in_range(amplitude)?;
        Ok(Self { rate, channels, amplitude, seed })
    }
}

impl Sound for Noise {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        self.channels
    }

    fn frames(&self) -> Option<u64> {
        None
    }

    fn read(&self, channel: usize, from: i64, into: &mut [f32]) {
        assert!(channel < self.channels, "channel {channel} of a source of {}", self.channels);
        let stream = self.seed ^ (channel as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for (n, slot) in (from..).zip(into.iter_mut()) {
            // SplitMix64 of the stream and the position: 53 bits, made a number from -1 to 1.
            let mut z = stream.wrapping_add((n as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9));
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^= z >> 31;
            let unit = (z >> 11) as f64 / (1u64 << 52) as f64 - 1.0;
            *slot = (self.amplitude * unit) as f32;
        }
    }
}

/// `x` less its floor: from nothing to below one, for `x` within 2⁵³.
fn fraction(x: f64) -> f64 {
    let left = x - x.floor();
    // A part just below nothing, added to a whole, can round up to one.
    if left >= 1.0 { 0.0 } else { left }
}

fn check(rate: u32, channels: usize) -> Result<(), AudioError> {
    if !(limits::RATE_MIN..=limits::RATE_MAX).contains(&rate) {
        return Err(AudioError::SoundRate(rate));
    }
    if !(1..=limits::CHANNELS).contains(&channels) {
        return Err(AudioError::SoundChannels(channels));
    }
    Ok(())
}

fn amplitude_in_range(amplitude: f64) -> Result<(), AudioError> {
    if !amplitude.is_finite() || amplitude.abs() > f64::from(limits::SAMPLE) {
        return Err(AudioError::Amplitude(amplitude));
    }
    Ok(())
}
