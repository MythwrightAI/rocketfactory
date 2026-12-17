//! Reading a source at positions between its samples, and at other rates: the resampler.
//!
//! The mixer works out, for each output sample, where it stands in its source ([`Reach`]): a whole sample, the
//! fraction past it, and how fast the source is read there (its read ratio). The resampler only reads: each output
//! sample is a function of the source, its position and its ratio, and of nothing before it. So any split of a range
//! into calls gives the same bits, a source read backwards is the same samples in the other order, and a seek needs no
//! warming up. Its filter is the [`Kernel`] of its quality.
//!
//! - **What it reads** is a window of the source a channel, at most [`limits::WINDOW`] samples, and only where the
//!   window is no wider than the taps of the output samples it serves. So it never reads more samples than it runs
//!   taps, however the positions jump ([`Heard::read`]).
//! - **What a source gives that is not a sample** (not a finite number, or past [`limits::SAMPLE`]) is heard as
//!   silence, and each output sample whose taps read one is counted ([`Heard::not_finite`], [`Heard::out_of_range`]).
//!   Counting output samples rather than source samples keeps the count the same however a range is split, since
//!   windows overlap.
//! - **Where a bounded source has no sample** it is silent, and each output sample standing there is counted
//!   ([`Heard::before`], [`Heard::short`]).
//! - **Its work** is counted in the budget's [`units`], exactly.
//! - [`copy`] is the path a source at the output's rate and a speed of exactly one takes: its samples, bit for bit.

mod kernel;

use std::sync::Arc;

use rocketfactory_core::Quality;

pub use kernel::{Kernel, Weights, taps, units};

use crate::{AudioError, Block, Sound, limits};

/// Where an output sample stands in its source: a whole sample, the fraction past it, and the read ratio there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    index: i64,
    fraction: f64,
    ratio: f64,
}

impl Reach {
    /// `fraction` past source sample `index`, read at `ratio`.
    ///
    /// # Errors
    ///
    /// [`AudioError::Position`] past [`limits::REACH`] either way, [`AudioError::Fraction`] for a fraction that is not
    /// a finite number in `[0, 1)`, and [`AudioError::Ratio`] for a ratio that is not a finite number from 0 to
    /// [`limits::RATIO`].
    pub fn new(index: i64, fraction: f64, ratio: f64) -> Result<Self, AudioError> {
        if !(-limits::REACH..=limits::REACH).contains(&index) {
            return Err(AudioError::Position(index));
        }
        kernel::check_fraction(fraction)?;
        kernel::check_ratio(ratio)?;
        Ok(Self { index, fraction, ratio })
    }

    /// The whole sample.
    #[must_use]
    pub const fn index(&self) -> i64 {
        self.index
    }

    /// The fraction past it.
    #[must_use]
    pub const fn fraction(&self) -> f64 {
        self.fraction
    }

    /// The read ratio.
    #[must_use]
    pub const fn ratio(&self) -> f64 {
        self.ratio
    }
}

/// What one call heard of its source, and what it cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// Units of work, as [`units`] counts them: a unit a tap and channel, a unit a tap for the sum above a ratio of
    /// one, and a unit a copied sample.
    pub work: u64,
    /// Source samples read, every channel's counted.
    pub read: u64,
    /// Output samples whose taps read a source sample that was not a finite number, heard as silence.
    pub not_finite: u64,
    /// Output samples whose taps read a source sample past [`limits::SAMPLE`] in magnitude, heard as silence.
    pub out_of_range: u64,
    /// Output samples standing before a bounded source's first sample.
    pub before: u64,
    /// Output samples standing at or past a bounded source's end: it ended before the samples asked of it.
    pub short: u64,
}

impl Heard {
    /// Both calls' counts together.
    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        Self {
            work: self.work + other.work,
            read: self.read + other.read,
            not_finite: self.not_finite + other.not_finite,
            out_of_range: self.out_of_range + other.out_of_range,
            before: self.before + other.before,
            short: self.short + other.short,
        }
    }
}

/// A resampler: a quality's kernel, and room for one window of every channel, made once.
#[derive(Clone, Debug)]
pub struct Resampler {
    kernel: Arc<Kernel>,
    /// [`limits::WINDOW`] samples for each of [`limits::CHANNELS`] channels.
    window: Vec<f32>,
    /// How many of the window's first samples, on any channel, were not finite numbers; and past the limit.
    not_finite: Vec<u32>,
    out_of_range: Vec<u32>,
    /// The taps of one output sample.
    taps: Vec<f64>,
}

impl Resampler {
    /// A resampler through `kernel`.
    #[must_use]
    pub fn new(kernel: Arc<Kernel>) -> Self {
        let most = 2 * kernel::reach(kernel.quality(), limits::RATIO) as usize;
        Self {
            kernel,
            window: vec![0.0; limits::WINDOW * limits::CHANNELS],
            not_finite: vec![0; limits::WINDOW + 1],
            out_of_range: vec![0; limits::WINDOW + 1],
            taps: vec![0.0; most],
        }
    }

    /// The bytes it holds beside its kernel, fixed when it is made.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.window.capacity() * size_of::<f32>()
            + (self.not_finite.capacity() + self.out_of_range.capacity()) * size_of::<u32>()
            + self.taps.capacity() * size_of::<f64>()
    }

    /// Its kernel.
    #[must_use]
    pub fn kernel(&self) -> &Kernel {
        &self.kernel
    }

    /// Reads `sound` at each of the positions `at`, one output sample each, into `out`, which it overwrites.
    ///
    /// # Errors
    ///
    /// [`AudioError::OutputChannels`] and [`AudioError::OutputFrames`] for a block unlike the source or the positions,
    /// before anything is read.
    pub fn resample(&mut self, sound: &dyn Sound, at: &[Reach], out: &mut Block) -> Result<Heard, AudioError> {
        check_output(sound, at.len(), out)?;
        let quality = self.kernel.quality();
        let channels = sound.channels();
        let end = sound.frames();
        let mut heard = Heard::default();
        let reach = |it: &Reach| kernel::reach(quality, it.ratio);
        let mut frame = 0;
        while frame < at.len() {
            // A run of output samples whose window is no wider than their taps, nor than the room for it.
            let first = &at[frame];
            let (mut low, mut high) = (first.index - reach(first) + 1, first.index + reach(first));
            let mut paid = high - low + 1;
            let mut last = frame + 1;
            while let Some(next) = at.get(last) {
                let r = reach(next);
                let (l, h) = (low.min(next.index - r + 1), high.max(next.index + r));
                let wide = h - l + 1;
                if wide > paid + 2 * r || wide > limits::WINDOW as i64 {
                    break;
                }
                (low, high, paid, last) = (l, h, paid + 2 * r, last + 1);
            }
            let wide = (high - low + 1) as usize;
            self.read_window(sound, low, wide);
            heard.read += (wide * channels) as u64;
            for (offset, it) in at[frame..last].iter().enumerate() {
                let count = 2 * reach(it) as usize;
                let base = (it.index - reach(it) + 1 - low) as usize;
                let divisor = self.kernel.fill(it.fraction, it.ratio, &mut self.taps[..count]);
                let draft_linear = quality == Quality::Draft && it.ratio <= 1.0;
                for channel in 0..channels {
                    let window = &self.window[channel * limits::WINDOW + base..][..count];
                    let y = if draft_linear {
                        linear(window, it, end)
                    } else {
                        let dot: f64 = self.taps[..count].iter().zip(window).map(|(w, x)| w * f64::from(*x)).sum();
                        dot / divisor
                    };
                    out.channel_mut(channel)[frame + offset] = y as f32;
                }
                heard.not_finite += u64::from(self.not_finite[base + count] > self.not_finite[base]);
                heard.out_of_range += u64::from(self.out_of_range[base + count] > self.out_of_range[base]);
                count_outside(&mut heard, it.index, end);
                heard.work += kernel::cost(quality, it.ratio, channels);
            }
            frame = last;
        }
        Ok(heard)
    }

    /// Reads `wide` samples of every channel from `low` into the window, hears what is not a sample as silence, and
    /// counts, for each place in it, how many before it were not.
    fn read_window(&mut self, sound: &dyn Sound, low: i64, wide: usize) {
        let channels = sound.channels();
        for channel in 0..channels {
            sound.read(channel, low, &mut self.window[channel * limits::WINDOW..][..wide]);
        }
        for i in 0..wide {
            let (mut bad, mut loud) = (false, false);
            for channel in 0..channels {
                let x = &mut self.window[channel * limits::WINDOW + i];
                if !x.is_finite() {
                    (*x, bad) = (0.0, true);
                } else if x.abs() > limits::SAMPLE {
                    (*x, loud) = (0.0, true);
                }
            }
            self.not_finite[i + 1] = self.not_finite[i] + u32::from(bad);
            self.out_of_range[i + 1] = self.out_of_range[i] + u32::from(loud);
        }
    }
}

/// Copies `sound`'s samples from position `from` on into `out`, which it overwrites: the path of a source at the
/// output's rate and a speed of exactly one, every sample as the source holds it.
///
/// # Errors
///
/// [`AudioError::Position`] where the first or the last sample is past [`limits::REACH`], and
/// [`AudioError::OutputChannels`] for a block unlike the source, before anything is read.
pub fn copy(sound: &dyn Sound, from: i64, out: &mut Block) -> Result<Heard, AudioError> {
    let frames = out.frames();
    let last = from.saturating_add(frames as i64).saturating_sub(1);
    for index in [from, last] {
        if !(-limits::REACH..=limits::REACH).contains(&index) {
            return Err(AudioError::Position(index));
        }
    }
    check_output(sound, frames, out)?;
    let (channels, end) = (sound.channels(), sound.frames());
    for channel in 0..channels {
        sound.read(channel, from, out.channel_mut(channel));
    }
    let mut heard = Heard { work: (frames * channels) as u64, read: (frames * channels) as u64, ..Heard::default() };
    for frame in 0..frames {
        let (mut bad, mut loud) = (false, false);
        for channel in 0..channels {
            let x = &mut out.channel_mut(channel)[frame];
            if !x.is_finite() {
                (*x, bad) = (0.0, true);
            } else if x.abs() > limits::SAMPLE {
                (*x, loud) = (0.0, true);
            }
        }
        heard.not_finite += u64::from(bad);
        heard.out_of_range += u64::from(loud);
        count_outside(&mut heard, from + frame as i64, end);
    }
    Ok(heard)
}

fn check_output(sound: &dyn Sound, asked: usize, out: &Block) -> Result<(), AudioError> {
    if out.channels() != sound.channels() {
        return Err(AudioError::OutputChannels { block: out.channels(), sound: sound.channels() });
    }
    if out.frames() != asked {
        return Err(AudioError::OutputFrames { block: out.frames(), asked });
    }
    Ok(())
}

/// Argo's linear rule, at `Draft` and a ratio of one or less: nothing before a bounded source's first sample or from
/// its end on, its last sample held up to its end rather than faded, and a fraction of nothing the sample untouched.
/// `window` holds the sample and the one after it.
fn linear(window: &[f32], at: &Reach, end: Option<u64>) -> f64 {
    let here = f64::from(window[0]);
    let next = match end {
        Some(end) if at.index < 0 || at.index as u64 >= end => return 0.0,
        Some(end) if at.index as u64 + 1 >= end => here,
        _ => f64::from(window[1]),
    };
    if at.fraction == 0.0 { here } else { here + (next - here) * at.fraction }
}

fn count_outside(heard: &mut Heard, index: i64, end: Option<u64>) {
    if let Some(end) = end {
        if index < 0 {
            heard.before += 1;
        } else if index as u64 >= end {
            heard.short += 1;
        }
    }
}
