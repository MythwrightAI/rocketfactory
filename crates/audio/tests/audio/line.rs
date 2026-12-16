//! The steep line (the council's condition on commit 2): `x[k] = (k - c)/16` within 4,096 samples of `c`, so it reaches
//! exactly 256 and the checks on a source's samples stay on, and silence outside. Read within 2,048 samples of `c`,
//! where even the widest window (1,248 either side at a ratio of 16) stays inside the line, every output must be the
//! line at its position within 1/1,024 of a unit, which is 1/64 of a sample. A sample off, or a fraction dropped, is
//! 64 times that. The ratios are named, those just above one among them, where the stretched filter's taps stray most
//! from summing to one before each output is divided by their sum.

use rocketfactory_audio::{Held, Pcm, Reach};
use rocketfactory_core::Quality;

use crate::measure::{at, read, walk};
use crate::resampler;

const C: i64 = 6_000;
/// Where the first position stands past a whole sample, so no output falls on one.
const OFF_GRID: f64 = 0.317_1;
const RATIOS: [f64; 17] =
    [0.0, 0.25, 0.5, 0.918_75, 1.0, 1.0125, 1.025, 1.05, 1.075, 1.088_435, 1.125, 1.25, 1.5, 2.5, 4.0, 15.9, 16.0];

fn line() -> Pcm {
    let samples: Vec<f32> =
        (0..12_001i64).map(|k| if (k - C).abs() <= 4_096 { (k - C) as f32 / 16.0 } else { 0.0 }).collect();
    Pcm::new(48_000, &[&samples], &Held::default()).unwrap()
}

/// The farthest an output is from the line at its position, in samples.
fn worst(quality: Quality, positions: &[Reach]) -> f64 {
    let out = read(&mut resampler(quality), &line(), positions);
    positions
        .iter()
        .zip(&out)
        .map(|(it, y)| {
            let p = it.index() as f64 + it.fraction();
            assert!((p - C as f64).abs() <= 2_048.0, "{p}");
            ((f64::from(*y) - (p - C as f64) / 16.0) * 16.0).abs()
        })
        .fold(0.0, f64::max)
}

#[test]
fn the_steep_line_is_read_within_a_64th_of_a_sample_at_every_named_ratio() {
    for quality in [Quality::Final, Quality::Interactive] {
        for ratio in RATIOS {
            let error = worst(quality, &walk(C as f64 - 2_048.0 + OFF_GRID, 4.0, ratio, 1_024));
            assert!(error <= 1.0 / 64.0, "{} at {ratio}: {error} samples", quality.name());
        }
    }
}

#[test]
fn a_ramp_through_every_ratio_reads_the_line_within_a_64th_of_a_sample() {
    // From a crawl to 16 and back, the ratio each step's speed.
    let mut p = C as f64 - 2_000.0;
    let mut positions = Vec::new();
    for n in 0..512 {
        let speed = 0.01 + 15.99 * (1.0 - (f64::from(n) / 256.0 - 1.0).abs());
        positions.push(at(p, speed));
        p += speed.min(7.8);
    }
    for quality in [Quality::Final, Quality::Interactive] {
        let error = worst(quality, &positions);
        assert!(error <= 1.0 / 64.0, "{}: {error} samples", quality.name());
    }
}

#[test]
fn draft_reads_the_line_exactly_at_a_ratio_of_one_or_less() {
    for ratio in [0.0, 0.5, 1.0] {
        let error = worst(Quality::Draft, &walk(C as f64 - 2_048.0 + OFF_GRID, 4.0, ratio, 1_024));
        // Only the output's rounding to f32, a part in 2^24 of 128.
        assert!(error <= 16.0 * 128.0 * f64::from(f32::EPSILON), "at {ratio}: {error}");
    }
}
