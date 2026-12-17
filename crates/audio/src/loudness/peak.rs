//! The true peak: each channel oversampled four times below 96,000 samples a second and twice below 192,000, by a
//! windowed sinc of our own, its largest magnitude kept.
//!
//! The history starts as silence, so the points between the silence before a programme and its first samples are
//! looked at too: a clip that starts loud reads what it would read with silence in front. An interpolated point needs
//! the samples after it, so the peak runs [`HALF`] samples behind what has been given; [`TruePeak::with_tail`]
//! finishes it as if silence followed.

use crate::math::{bessel_i0, sinc};

/// Zero crossings of the kernel either side: each interpolated point is made of `2 × HALF` samples.
pub(crate) const HALF: usize = 16;
/// The Kaiser window's shape.
const BETA: f64 = 8.0;

/// How many times a rate is oversampled: four below 96,000, twice below 192,000, and not at all from there.
#[must_use]
pub fn oversampling(rate: u32) -> usize {
    if rate < 96_000 {
        4
    } else if rate < 192_000 {
        2
    } else {
        1
    }
}

/// The taps of each phase between two samples, `p / factor` past the first, from the earliest sample on. Each
/// phase's taps are scaled to sum to one.
pub(crate) fn phases(factor: usize) -> Vec<[f64; 2 * HALF]> {
    let window = bessel_i0(BETA);
    (1..factor)
        .map(|p| {
            let mut taps = [0.0; 2 * HALF];
            for (j, tap) in taps.iter_mut().enumerate() {
                let t = (HALF - 1) as f64 - j as f64 + p as f64 / factor as f64;
                let u = t / HALF as f64;
                let w = if u.abs() >= 1.0 { 0.0 } else { bessel_i0(BETA * (1.0 - u * u).sqrt()) / window };
                *tap = sinc(t) * w;
            }
            let sum: f64 = taps.iter().sum();
            taps.iter_mut().for_each(|tap| *tap /= sum);
            taps
        })
        .collect()
}

/// The true peak of each channel, so far.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TruePeak {
    phases: Vec<[f64; 2 * HALF]>,
    /// Each channel's last `2 × HALF` samples, kept twice over so that they read in order from any start.
    history: Vec<[f64; 4 * HALF]>,
    at: usize,
    peak: Vec<f64>,
}

impl TruePeak {
    pub(crate) fn new(rate: u32, channels: usize) -> Self {
        let phases = phases(oversampling(rate));
        Self { phases, history: vec![[0.0; 4 * HALF]; channels], at: 0, peak: vec![0.0; channels] }
    }

    /// One frame, a sample a channel.
    pub(crate) fn push(&mut self, frame: impl Iterator<Item = f64>) {
        let at = self.at;
        for (channel, x) in frame.enumerate() {
            let history = &mut self.history[channel];
            history[at] = x;
            history[at + 2 * HALF] = x;
            let peak = &mut self.peak[channel];
            // The sample itself is a point of the curve.
            *peak = peak.max(x.abs());
        }
        self.at = (at + 1) % (2 * HALF);
        // From the first sample on: what is before the programme is the history's silence.
        for (channel, history) in self.history.iter().enumerate() {
            let window = &history[self.at..self.at + 2 * HALF];
            for taps in &self.phases {
                let y: f64 = taps.iter().zip(window).map(|(tap, x)| tap * x).sum();
                self.peak[channel] = self.peak[channel].max(y.abs());
            }
        }
    }

    /// The peaks so far, as linear magnitudes.
    pub(crate) fn peaks(&self) -> &[f64] {
        &self.peak
    }

    /// The peaks with the last points finished as if silence followed.
    pub(crate) fn with_tail(&self) -> Vec<f64> {
        let mut finished = self.clone();
        let channels = self.peak.len();
        for _ in 0..HALF {
            finished.push(std::iter::repeat_n(0.0, channels));
        }
        finished.peak
    }
}
