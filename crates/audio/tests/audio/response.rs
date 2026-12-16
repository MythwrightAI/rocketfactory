//! The filters held to the design's figures: flat in the passband, quiet in the stopband, a 1 kHz sine's residual,
//! each phase's taps summing to one, a constant level passed unchanged at every ratio, and the taps' magnitudes bounded.
//! The conversions are named: up from 44,100 to 48,000, down from 48,000 to 44,100, from 96,000 to 44,100 (a ratio of
//! about 2.18), and a ratio of 1.075 (51,600 to 48,000), just above one.

use rocketfactory_audio::{Held, Kernel, Pcm, Tone};
use rocketfactory_core::Quality;

use crate::measure::{converted, db, fit, read, rms, walk};
use crate::{Noise as Numbers, QUALITIES, resampler};

const CONVERSIONS: [(u32, u32); 4] = [(44_100, 48_000), (48_000, 44_100), (96_000, 44_100), (51_600, 48_000)];

/// The level, in decibels against the input, of a sine of `hertz` at `from` converted to `to`; and of what is left of
/// it once the sine fitted is taken away.
fn converted_sine(quality: Quality, from: u32, to: u32, hertz: f64, frames: usize) -> (f64, f64, Vec<f32>) {
    let tone = Tone::new(from, 1, hertz, 0.5, 0.1).unwrap();
    let out = read(&mut resampler(quality), &tone, &converted(1_000, from, to, frames));
    let (amplitude, left) = fit(&out, hertz / f64::from(to));
    (db(amplitude / 0.5), db(left / (0.5 / 2f64.sqrt())), out)
}

#[test]
fn final_is_flat_within_a_hundredth_of_a_db_to_0_9_of_the_lower_nyquist() {
    for (from, to) in CONVERSIONS {
        let nyquist = f64::from(from.min(to)) / 2.0;
        for i in 1..=8 {
            let (level, _, _) = converted_sine(Quality::Final, from, to, nyquist * 0.9 * f64::from(i) / 8.0, 2_048);
            assert!(level.abs() <= 0.01, "{from} to {to}, {i}/8 of the band: {level} dB");
        }
    }
}

#[test]
fn interactive_is_flat_within_five_hundredths_of_a_db_to_0_85_of_the_lower_nyquist() {
    for (from, to) in CONVERSIONS {
        let nyquist = f64::from(from.min(to)) / 2.0;
        for i in 1..=8 {
            let (level, _, _) =
                converted_sine(Quality::Interactive, from, to, nyquist * 0.85 * f64::from(i) / 8.0, 2_048);
            assert!(level.abs() <= 0.05, "{from} to {to}, {i}/8 of the band: {level} dB");
        }
    }
}

#[test]
fn above_the_lower_nyquist_final_is_120_db_down_and_interactive_90() {
    for (quality, floor) in [(Quality::Final, -120.0), (Quality::Interactive, -90.0)] {
        for (from, to) in [(96_000u32, 44_100u32), (48_000, 44_100), (51_600, 48_000)] {
            let (low, high) = (f64::from(to) / 2.0, f64::from(from) / 2.0 * 0.99);
            // Thickest near the Nyquist, where the band ends and the filter is weakest.
            for i in 0..=12 {
                let hertz = low + (high - low) * (f64::from(i) / 12.0) * (f64::from(i) / 12.0);
                let tone = Tone::new(from, 1, hertz, 0.5, 0.1).unwrap();
                let out = read(&mut resampler(quality), &tone, &converted(1_000, from, to, 2_048));
                let level = db(rms(&out) / (0.5 / 2f64.sqrt()));
                assert!(level <= floor, "{} {from} to {to} at {hertz} Hz: {level} dB", quality.name());
            }
        }
    }
}

#[test]
fn a_1_khz_sines_residual_is_120_db_down_at_final_and_90_at_interactive() {
    for (quality, floor) in [(Quality::Final, -120.0), (Quality::Interactive, -90.0)] {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100)] {
            let (level, residual, _) = converted_sine(quality, from, to, 1_000.0, 4_096);
            assert!(level.abs() < 0.01, "{level}");
            assert!(residual <= floor, "{} {from} to {to}: {residual} dB", quality.name());
        }
    }
}

#[test]
fn at_a_ratio_of_one_or_less_the_taps_sum_to_one_within_their_count_times_2_to_the_minus_24() {
    let mut numbers = Numbers(21);
    for quality in [Quality::Final, Quality::Interactive] {
        let kernel = Kernel::new(quality);
        for ratio in [0.0, 0.5, 0.918_75, 1.0] {
            for n in 0..10_000 {
                let fraction = if n < 3 { [0.0, 0.5, 1.0 - f64::EPSILON][n] } else { (numbers.unit() + 1.0) / 2.0 };
                let weights = kernel.weights(fraction.min(1.0 - f64::EPSILON), ratio).unwrap();
                let bound = weights.taps.len() as f64 * (2.0f64).powi(-24);
                let sum: f64 = weights.taps.iter().sum();
                assert_eq!(weights.divisor, 1.0);
                assert!((sum - 1.0).abs() <= bound, "{} at {fraction}: {sum}", quality.name());
            }
        }
    }
}

#[test]
fn a_constant_level_passes_unchanged_at_every_ratio_each_output_divided_by_its_taps_sum_above_one() {
    let level = Pcm::new(48_000, &[&[0.75; 9_000]], &Held::default()).unwrap();
    for quality in QUALITIES {
        for ratio in [0.5, 1.0, 1.0125, 1.025, 1.075, 1.088_435, 1.25, 2.5, 7.3, 16.0] {
            let out = read(&mut resampler(quality), &level, &walk(4_000.123, ratio, ratio, 64));
            assert!(out.iter().all(|it| *it == 0.75), "{} at {ratio}: {:?}", quality.name(), &out[..4]);
        }
    }
}

#[test]
fn the_taps_magnitudes_sum_to_at_most_four_so_no_sum_of_bounded_samples_leaves_its_range() {
    let mut numbers = Numbers(8);
    for quality in QUALITIES {
        let kernel = Kernel::new(quality);
        assert!(kernel.bound() <= 4.0, "{}", kernel.bound());
        for _ in 0..2_000 {
            let ratio = numbers.below(16_001) as f64 / 1_000.0;
            let weights = kernel.weights((numbers.unit() + 1.0) / 2.0 * 0.999_999, ratio).unwrap();
            let magnitude: f64 = weights.taps.iter().map(|it| it.abs()).sum::<f64>() / weights.divisor;
            assert!(magnitude <= 4.0, "{} at {ratio}: {magnitude}", quality.name());
        }
    }
}
