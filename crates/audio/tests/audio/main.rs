//! The audio crate's tests, one binary, which ./check runs natively and as WebAssembly.
//!
//! `math` holds the engine's own arithmetic to the standard library's within two units in the last place, and to one
//! hash on both targets; `weighting` the K-weighting to the recommendation's table; `ebu` the meter to EBU Tech 3341's
//! and 3342's cases, the signals made here; `closed` steady sines to the loudness worked out from the filter's
//! response; `oracle` the bins to a measure that keeps every block; `edges` the gates, sub-blocks at rates that do not
//! divide, and any cut into blocks; `peaks` the true peak to the most oversampling can miss, from the first sample to
//! the tail; `ranges` the loudness range's bracket on values given directly; `refusals` each refusal to its origin and
//! its sentence. `sources` holds the sources to their charge and their windows; `resampling` the resampler to its
//! contracts (the copy, Argo's linear rule, any split, reading backwards, its work and what it reads, what it hears as
//! silence); `response` its filters to their passband, stopband and residual, and their taps to their sums; `line` it
//! to the steep line at named ratios; `laws` the gain and pan laws and the desk's ramp.

mod closed;
mod ebu;
mod edges;
mod laws;
mod line;
mod math;
mod measure;
mod oracle;
mod peaks;
mod ranges;
mod refusals;
mod resampling;
mod response;
mod sources;
mod weighting;

use std::sync::{Arc, OnceLock};

use rocketfactory_audio::math::{db_to_gain, sin_pi};
use rocketfactory_audio::{Block, Channel, Kernel, Loudness, Resampler};
use rocketfactory_core::Quality;

/// A resampler of `quality`, its kernel made once for the whole binary: the table at `Final` is 319,489 points.
fn resampler(quality: Quality) -> Resampler {
    static KERNELS: [OnceLock<Arc<Kernel>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let slot = match quality {
        Quality::Draft => 0,
        Quality::Interactive => 1,
        Quality::Final => 2,
    };
    Resampler::new(KERNELS[slot].get_or_init(|| Arc::new(Kernel::new(quality))).clone())
}

/// The three qualities.
const QUALITIES: [Quality; 3] = [Quality::Final, Quality::Interactive, Quality::Draft];

/// The same numbers on every machine: a linear congruential generator.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 11
    }

    /// From -1 to 1.
    fn unit(&mut self) -> f64 {
        (self.next() as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// `seconds` of a sine of `hz` at `dbfs` (its peak), from `phase` turns, made with the engine's own sine so that it
/// is the same on both targets.
fn sine(rate: u32, hz: f64, dbfs: f64, seconds: f64, phase: f64) -> Vec<f32> {
    let amplitude = db_to_gain(dbfs);
    let frames = (seconds * f64::from(rate)).round() as usize;
    (0..frames).map(|n| (amplitude * sin_pi(2.0 * (hz * n as f64 / f64::from(rate) + phase))) as f32).collect()
}

/// Parts one after another: each `(dbfs, seconds)` of a 1 kHz sine, its phase running on across them.
fn steps(rate: u32, parts: &[(f64, f64)]) -> Vec<f32> {
    let mut out = Vec::new();
    for &(dbfs, seconds) in parts {
        let amplitude = db_to_gain(dbfs);
        let frames = (seconds * f64::from(rate)).round() as usize;
        let start = out.len();
        out.extend(
            (start..start + frames).map(|n| (amplitude * sin_pi(2.0 * 1_000.0 * n as f64 / f64::from(rate))) as f32),
        );
    }
    out
}

/// A meter of `layout` given `channels` in blocks of `each` frames.
fn measured(rate: u32, layout: &[Channel], channels: &[&[f32]], each: usize, true_peak: bool) -> Loudness {
    let mut meter = if true_peak { Loudness::new(rate, layout) } else { Loudness::without_true_peak(rate, layout) }
        .expect("a meter");
    let frames = channels[0].len();
    let mut at = 0;
    while at < frames {
        let end = (at + each).min(frames);
        let parts: Vec<&[f32]> = channels.iter().map(|it| &it[at..end]).collect();
        meter.push(&Block::from_channels(rate, &parts).expect("a block")).expect("measured");
        at = end;
    }
    meter
}

/// The same signal on two channels, left and right.
fn stereo(rate: u32, samples: &[f32], each: usize) -> Loudness {
    measured(rate, &[Channel::Left, Channel::Right], &[samples, samples], each, false)
}
