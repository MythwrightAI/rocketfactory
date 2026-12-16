//! The sample peak, and the true peak against the most oversampling can miss of a sine.

use rocketfactory_audio::math::{cos_pi, db_to_gain, log10};
use rocketfactory_audio::{Channel, oversampling};

use crate::{Noise, measured, sine};

fn true_peak(rate: u32, samples: &[f32]) -> f64 {
    measured(rate, &[Channel::Mono], &[samples], 65_536, true).true_peak().unwrap()[0]
}

/// The same, finished as if silence followed.
fn ended(samples: &[f32]) -> f64 {
    measured(48_000, &[Channel::Mono], &[samples], 65_536, true).true_peak_ended().unwrap()[0]
}

/// `samples` faded in over their first `frames`, so that their start from the silence before is not itself a peak.
fn faded(mut samples: Vec<f32>, frames: usize) -> Vec<f32> {
    for (n, sample) in samples.iter_mut().take(frames).enumerate() {
        *sample *= n as f32 / frames as f32;
    }
    samples
}

/// A burst of a full-scale 12 kHz sine sampled at 45°, `frames` long.
fn burst(frames: usize) -> Vec<f32> {
    sine(48_000, 12_000.0, 0.0, frames as f64 / 48_000.0, 0.125)
}

#[test]
fn a_sines_true_peak_lies_between_its_amplitude_and_the_most_oversampling_can_miss() {
    let allowance = db_to_gain(0.01);
    for rate in [48_000, 44_100, 96_000] {
        let factor = oversampling(rate) as f64;
        for step in 0..50 {
            // From 100 Hz to 0.4 of the rate.
            let hz = 100.0 + (0.4 * f64::from(rate) - 100.0) * f64::from(step) / 49.0;
            for phase in 0..16 {
                let amplitude = db_to_gain(-6.0);
                // Faded in over 5 ms: the silence before the programme is looked at too, and an abrupt start
                // overshoots by up to 1.09 dB.
                let samples = faded(sine(rate, hz, -6.0, 0.05, f64::from(phase) / 16.0), rate as usize / 200);
                let peak = true_peak(rate, &samples);
                let least = amplitude * cos_pi(hz / (factor * f64::from(rate)));
                assert!(
                    peak >= least / allowance && peak <= amplitude * allowance,
                    "{hz} Hz at {rate}, phase {phase}/16: {peak} against {amplitude} (least {least})"
                );
            }
        }
    }
}

#[test]
fn a_sine_at_a_quarter_of_the_rate_sampled_at_45_degrees_peaks_3_db_above_its_samples() {
    let rate = 48_000;
    let samples = faded(sine(rate, 12_000.0, 0.0, 0.05, 0.125), 240);
    let meter = measured(rate, &[Channel::Mono], &[&samples], 65_536, true);
    let sample_peak = 20.0 * log10(f64::from(meter.sample_peak()[0]));
    let true_peak = 20.0 * log10(meter.true_peak().unwrap()[0]);
    assert!((sample_peak + 3.0103).abs() <= 0.001, "{sample_peak}");
    assert!(true_peak.abs() <= 0.01, "{true_peak}");
}

#[test]
fn the_true_peak_is_never_below_the_sample_peak() {
    let mut noise = Noise(3);
    for rate in [44_100, 96_000, 192_000, 384_000] {
        let samples: Vec<f32> = (0..20_000).map(|_| noise.unit() as f32).collect();
        let meter = measured(rate, &[Channel::Mono], &[&samples], 4_096, true);
        assert!(meter.true_peak().unwrap()[0] >= f64::from(meter.sample_peak()[0]));
        if rate >= 192_000 {
            // Not oversampled: the true peak is the sample peak.
            assert_eq!(oversampling(rate), 1);
            assert_eq!(meter.true_peak().unwrap()[0], f64::from(meter.sample_peak()[0]));
        }
    }
}

#[test]
fn a_programme_that_has_ended_is_finished_as_if_silence_followed() {
    let rate = 48_000;
    // A last sample alone at full scale: its interpolated neighbours need the silence after it.
    let mut samples = vec![0.0f32; 1_000];
    samples.push(1.0);
    let meter = measured(rate, &[Channel::Mono], &[&samples], 4_096, true);
    assert_eq!(meter.true_peak_ended().unwrap()[0], 1.0);
    assert_eq!(meter.sample_peak()[0], 1.0);
}

/// The points between the first samples, and between the silence before and the first, are looked at: a burst at the
/// very start reads what the same burst reads later (as 445b9e4 did not: it skipped the first 15 gaps).
#[test]
fn a_burst_at_the_first_sample_reads_what_it_reads_later() {
    for frames in [8, 15, 16, 40] {
        let at_start = [burst(frames), vec![0.0; 48_000]].concat();
        let later = [vec![0.0; 1_000], burst(frames), vec![0.0; 48_000]].concat();
        let (first, second) = (ended(&at_start), ended(&later));
        assert_eq!(first, second, "a burst of {frames}");
        // Above its samples (-3.01 dB): its points between samples were looked at.
        assert!(20.0 * log10(first) > -1.0, "a burst of {frames}: {first}");
    }
    // A whole programme of 15 samples, finished as if silence followed.
    let short = burst(15);
    assert_eq!(ended(&short), ended(&[vec![0.0; 1_000], burst(15)].concat()));
}

/// A burst ending on the last sample: its points between samples are only reached as the programme is finished.
#[test]
fn a_burst_ending_on_the_last_sample_is_reached_only_by_the_tail() {
    let samples = [vec![0.0; 1_000], burst(8)].concat();
    let meter = measured(48_000, &[Channel::Mono], &[&samples], 65_536, true);
    let (before, after) = (meter.true_peak().unwrap()[0], meter.true_peak_ended().unwrap()[0]);
    assert!(20.0 * log10(after / before) > 2.0, "{before} before the tail, {after} after");
    assert_eq!(after, ended(&[burst(8), vec![0.0; 1_000]].concat()));
}
