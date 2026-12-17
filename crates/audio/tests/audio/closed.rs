//! A steady sine has a loudness that can be worked out: `-0.691 + 10 log10(Σ G A²/2 |H(f)|²)`, with `|H|` from the
//! filter's coefficients. Every meter must give it, at nine rates from 8,000 to 384,000.

use rocketfactory_audio::KWeighting;
use rocketfactory_audio::math::{db_to_gain, log10};

use crate::{sine, stereo};

const RATES: [u32; 9] = [8_000, 11_025, 22_050, 32_000, 44_100, 48_000, 96_000, 192_000, 384_000];

/// What a stereo sine of peak `dbfs` at `hz` reads.
fn expected(rate: u32, hz: f64, dbfs: f64) -> f64 {
    let gain = KWeighting::at(rate).unwrap().power_gain(hz, f64::from(rate));
    let amplitude = db_to_gain(dbfs);
    -0.691 + 10.0 * log10(2.0 * amplitude * amplitude / 2.0 * gain)
}

#[test]
fn a_steady_sine_reads_what_the_filter_says_at_every_rate() {
    for rate in RATES {
        // Whole periods in every 400 ms (each a multiple of 2.5 Hz), low, at 1 kHz, and high in the band.
        let high = (0.3 * f64::from(rate) / 2.5).round() * 2.5;
        for hz in [100.0, 1_000.0, high] {
            let dbfs = -20.0;
            let meter = stereo(rate, &sine(rate, hz, dbfs, 3.5, 0.1), 65_536);
            let want = expected(rate, hz, dbfs);
            let momentary = meter.momentary().unwrap();
            let short = meter.short_term().unwrap();
            let integrated = meter.integrated().unwrap().lufs;
            assert!((momentary - want).abs() <= 0.001, "momentary at {rate}, {hz} Hz: {momentary}, not {want}");
            assert!((short - want).abs() <= 0.001, "short-term at {rate}, {hz} Hz: {short}, not {want}");
            assert!((integrated - want).abs() <= 0.005, "integrated at {rate}, {hz} Hz: {integrated}, not {want}");
        }
    }
}
