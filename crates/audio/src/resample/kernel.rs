//! The filter a source is read through: one Kaiser-windowed sinc kept as a table, read between its points.
//!
//! This is the band-limited interpolation of Smith and Gossett (1984). The kernel is `fc · sinc(fc · t) · w(t / L)`
//! for `|t| ≤ L` samples, `w` Kaiser's window, `fc` the cut-off as a part of the source's Nyquist. It is kept once,
//! from `t = 0` to `L` in `steps` points a sample, as `f32`, made with the crate's own arithmetic, so the table is the
//! same bits on every target.
//!
//! - **At a read ratio `r` of one or less** (the source no faster than the output) the taps of a position `φ` past a
//!   sample are the kernel at `φ - k`, for the `2L` samples `k` around it. Each stored phase `j / steps` is scaled to
//!   sum to one, and a position between two stored phases mixes their two sets of taps, so the taps always sum to one
//!   within rounding: a constant level passes unchanged.
//! - **Above one** the kernel is read stretched by `r`, at `(φ - k) / r`, so its cut-off follows the ratio down with no
//!   table per ratio, and its taps grow to `2⌈L·r⌉`. Stretched, its taps no longer fall on stored phases, and their sum
//!   strays by the filter's leak; so each output is divided by its own taps' sum (the council's condition).
//! - **`Draft`** keeps no table. At a ratio of one or less it is Argo's linear rule; above, a triangle `r` samples
//!   wide either side, divided by its taps' sum.

use rocketfactory_core::Quality;

use crate::math::{bessel_i0, sinc};
use crate::{AudioError, limits};

/// What each quality's filter is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    /// Samples of kernel either side, `L`.
    half: usize,
    /// Table points a sample.
    steps: usize,
    /// Kaiser's `β`, from the stopband asked for: `0.1102 (A - 8.7)` for `A` decibels.
    beta: f64,
    /// The cut-off, a part of the source's Nyquist: half way through the band from where the passband ends to the
    /// Nyquist, where the stopband begins.
    cutoff: f64,
}

/// `Final`: flat to 0.9 of the lower Nyquist, 120 dB down from it. Kaiser's formula asks 156 taps for a band of 0.1.
/// Its `β` for 120 dB and a cut-off of 0.95, the design's first guess, measured 115.5 dB at the Nyquist; `β` for 124 dB
/// and a cut-off of 0.945 keep the 156 taps and meet both bounds (measured, in the decision).
const FINAL: Shape = Shape { half: 78, steps: 4_096, beta: 0.1102 * (124.0 - 8.7), cutoff: 0.945 };
/// `Interactive`: flat to 0.85, 90 dB down from the Nyquist; 76 taps for a band of 0.15. The first guess, `β` for
/// 90 dB and a cut-off of 0.925, measured 85.5 dB; `β` for 94 dB and 0.92 keep the 76 taps and meet both.
const INTERACTIVE: Shape = Shape { half: 38, steps: 1_024, beta: 0.1102 * (94.0 - 8.7), cutoff: 0.92 };

/// The taps of one position: where the first stands and their weights, and what an output is divided by.
#[derive(Clone, Debug, PartialEq)]
pub struct Weights {
    /// The first tap's sample, counted from the position's whole sample: `-(taps / 2) + 1`.
    pub first: i64,
    /// Each tap's weight, before the division.
    pub taps: Vec<f64>,
    /// What the weighted sum is divided by: one at a ratio of one or less, the taps' own sum above.
    pub divisor: f64,
}

/// One quality's filter, made once and shared by every resampler of that quality.
#[derive(Clone, Debug, PartialEq)]
pub struct Kernel {
    quality: Quality,
    shape: Option<Shape>,
    /// The kernel at `i / steps` samples, for `i` from 0 to `half × steps`.
    table: Vec<f32>,
    /// One over the sum of each stored phase's taps, for phases `0` to `steps` (the last being the first one sample on).
    inverse: Vec<f64>,
    /// The largest sum of the taps' magnitudes over the stored phases, after scaling.
    bound: f64,
}

impl Kernel {
    /// The filter of `quality`.
    #[must_use]
    pub fn new(quality: Quality) -> Self {
        let shape = match quality {
            Quality::Final => Some(FINAL),
            Quality::Interactive => Some(INTERACTIVE),
            Quality::Draft => None,
        };
        let Some(shape) = shape else {
            return Self { quality, shape, table: Vec::new(), inverse: Vec::new(), bound: 1.0 };
        };
        let (half, steps) = (shape.half, shape.steps);
        let window = bessel_i0(shape.beta);
        let table: Vec<f32> = (0..=half * steps)
            .map(|i| {
                let t = i as f64 / steps as f64;
                let u = t / half as f64;
                let w = bessel_i0(shape.beta * (1.0 - u * u).max(0.0).sqrt()) / window;
                (shape.cutoff * sinc(shape.cutoff * t) * w) as f32
            })
            .collect();
        let mut inverse = Vec::with_capacity(steps + 1);
        let mut bound: f64 = 0.0;
        for j in 0..=steps {
            let (mut sum, mut magnitude) = (0.0, 0.0);
            for k in tap_range(half) {
                let h = f64::from(table[at(j, k, steps)]);
                sum += h;
                magnitude += h.abs();
            }
            inverse.push(1.0 / sum);
            bound = bound.max(magnitude / sum);
        }
        Self { quality, shape: Some(shape), table, inverse, bound }
    }

    /// The quality it is made for.
    #[must_use]
    pub const fn quality(&self) -> Quality {
        self.quality
    }

    /// The largest sum of a stored phase's taps' magnitudes, each phase scaled to sum to one: what the filter can make
    /// of samples at most one in magnitude. One for `Draft`, whose taps are never below nothing.
    #[must_use]
    pub const fn bound(&self) -> f64 {
        self.bound
    }

    /// The bytes its table and its phases' scales take.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.table.len() * size_of::<f32>() + self.inverse.len() * size_of::<f64>()
    }

    /// The taps of a position `fraction` past a sample, read at `ratio`.
    ///
    /// # Errors
    ///
    /// [`AudioError::Fraction`] and [`AudioError::Ratio`] for a fraction or a ratio past its range.
    pub fn weights(&self, fraction: f64, ratio: f64) -> Result<Weights, AudioError> {
        check_fraction(fraction)?;
        let count = taps(self.quality, ratio)? as usize;
        let mut taps = vec![0.0; count];
        let divisor = self.fill(fraction, ratio, &mut taps);
        Ok(Weights { first: 1 - (count / 2) as i64, taps, divisor })
    }

    /// Writes the taps of a position into `into`, as many as [`taps`] gives, and gives back what the weighted sum is
    /// divided by. The fraction and the ratio are in range.
    pub(super) fn fill(&self, fraction: f64, ratio: f64, into: &mut [f64]) -> f64 {
        let Some(shape) = self.shape else {
            return draft(fraction, ratio, into);
        };
        let (half, steps) = (shape.half, shape.steps);
        if ratio <= 1.0 {
            // Between stored phases `j` and `j + 1`, each scaled to sum to one.
            // `u` is never below nothing, so truncating is its floor, and is an instruction on every target.
            let u = fraction * steps as f64;
            let j = (u as usize).min(steps - 1);
            let a = u - j as f64;
            let (low, high) = (self.inverse[j], self.inverse[j + 1]);
            for (slot, k) in into.iter_mut().zip(tap_range(half)) {
                let here = f64::from(self.table[at(j, k, steps)]) * low;
                let next = f64::from(self.table[at(j + 1, k, steps)]) * high;
                *slot = (1.0 - a) * here + a * next;
            }
            return 1.0;
        }
        // Stretched by the ratio: the kernel at |φ - k| / r, read between its points.
        let reach = (half as f64 * ratio).ceil() as i64;
        let scale = steps as f64 / ratio;
        let end = (half * steps) as f64;
        let mut sum = 0.0;
        for (slot, k) in into.iter_mut().zip(1 - reach..=reach) {
            let x = (fraction - k as f64).abs() * scale;
            *slot = if x >= end {
                0.0
            } else {
                // Never below nothing: truncating is the floor.
                let i = x as usize;
                let (h0, h1) = (f64::from(self.table[i]), f64::from(self.table[i + 1]));
                h0 + (h1 - h0) * (x - i as f64)
            };
            sum += *slot;
        }
        sum
    }
}

/// How many taps a position read at `ratio` takes in `quality`: `2L` at a ratio of one or less, and `2⌈L·r⌉` above,
/// `L` being 78 at `Final`, 38 at `Interactive` and 1 at `Draft`.
///
/// # Errors
///
/// [`AudioError::Ratio`] for a ratio that is not a finite number from 0 to [`limits::RATIO`].
pub fn taps(quality: Quality, ratio: f64) -> Result<u64, AudioError> {
    check_ratio(ratio)?;
    Ok(2 * reach(quality, ratio) as u64)
}

/// The units of work one output sample of `channels` channels read at `ratio` costs: a unit for each tap of each
/// channel, and, above a ratio of one, a unit for each tap for their sum, which the channels share. The budget charges
/// these before a call, and the resampler counts them as it works.
///
/// # Errors
///
/// What [`taps`] refuses.
pub fn units(quality: Quality, ratio: f64, channels: usize) -> Result<u64, AudioError> {
    check_ratio(ratio)?;
    Ok(cost(quality, ratio, channels))
}

/// [`units`], of a ratio in range.
pub(super) fn cost(quality: Quality, ratio: f64, channels: usize) -> u64 {
    let taps = 2 * reach(quality, ratio) as u64;
    taps * channels as u64 + if ratio > 1.0 { taps } else { 0 }
}

/// Half the taps of a ratio in range: `⌈L · max(r, 1)⌉`.
pub(super) fn reach(quality: Quality, ratio: f64) -> i64 {
    let half = match quality {
        Quality::Final => FINAL.half,
        Quality::Interactive => INTERACTIVE.half,
        Quality::Draft => 1,
    };
    (half as f64 * ratio.max(1.0)).ceil() as i64
}

/// A read ratio, if it is a finite number from 0 to [`limits::RATIO`].
pub(super) fn check_ratio(ratio: f64) -> Result<(), AudioError> {
    if !ratio.is_finite() || !(0.0..=limits::RATIO).contains(&ratio) {
        return Err(AudioError::Ratio(ratio));
    }
    Ok(())
}

/// A fraction past a sample, if it is in `[0, 1)`.
pub(super) fn check_fraction(fraction: f64) -> Result<(), AudioError> {
    if !fraction.is_finite() || !(0.0..1.0).contains(&fraction) {
        return Err(AudioError::Fraction(fraction));
    }
    Ok(())
}

/// The samples a position's taps stand on, from its whole sample: `-L + 1` to `L`.
fn tap_range(half: usize) -> std::ops::RangeInclusive<i64> {
    1 - half as i64..=half as i64
}

/// Where in the table the tap of sample `k` of stored phase `j` is: `|j / steps - k|` in table points.
fn at(j: usize, k: i64, steps: usize) -> usize {
    (j as i64 - k * steps as i64).unsigned_abs() as usize
}

/// `Draft`'s taps: Argo's linear rule at a ratio of one or less, and above, a triangle `r` samples wide either side,
/// divided by its sum.
fn draft(fraction: f64, ratio: f64, into: &mut [f64]) -> f64 {
    if ratio <= 1.0 {
        into[0] = 1.0 - fraction;
        into[1] = fraction;
        return 1.0;
    }
    let reach = ratio.ceil() as i64;
    let mut sum = 0.0;
    for (slot, k) in into.iter_mut().zip(1 - reach..=reach) {
        *slot = (1.0 - (fraction - k as f64).abs() / ratio).max(0.0);
        sum += *slot;
    }
    sum
}
