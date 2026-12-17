//! The K-weighting, against the recommendation's table.

use rocketfactory_audio::math::log10;
use rocketfactory_audio::{AudioError, KWeighting, PUBLISHED_48K};

fn db(power: f64) -> f64 {
    10.0 * log10(power)
}

#[test]
fn at_48000_the_published_table_is_used_as_written() {
    assert_eq!(KWeighting::at(48_000).unwrap(), PUBLISHED_48K);
    // The table's digits, as BS.1770-4 prints them.
    assert_eq!(PUBLISHED_48K.shelf.b, [1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85]);
    assert_eq!(PUBLISHED_48K.shelf.a, [-1.690_659_293_182_41, 0.732_480_774_215_85]);
    assert_eq!(PUBLISHED_48K.high_pass.b, [1.0, -2.0, 1.0]);
    assert_eq!(PUBLISHED_48K.high_pass.a, [-1.990_047_454_833_98, 0.990_072_250_366_21]);
}

#[test]
fn the_filters_derived_at_48000_have_the_published_response_within_a_thousandth_of_a_decibel() {
    let derived = KWeighting::derived(48_000);
    let mut hz = 10.0;
    while hz <= 20_000.0 {
        let (ours, theirs) = (db(derived.power_gain(hz, 48_000.0)), db(PUBLISHED_48K.power_gain(hz, 48_000.0)));
        assert!((ours - theirs).abs() <= 0.001, "{hz} Hz: {ours} against {theirs}");
        hz *= 1.05;
    }
}

#[test]
fn at_1_khz_the_weighting_adds_what_the_constant_takes_away() {
    // The table gives 1 kHz 0.698 dB, so a sine at -23 dBFS reads -22.99 LUFS.
    let at_48k = db(PUBLISHED_48K.power_gain(1_000.0, 48_000.0));
    assert!((at_48k - 0.691).abs() <= 0.01, "{at_48k} dB");
    // Elsewhere the bilinear transform bends the shelf's frequencies a little otherwise than at 48,000: within 0.02 dB
    // from 32,000 up, and more below, where 1 kHz is near the shelf's corner as the rate sees it.
    for rate in [32_000, 44_100, 96_000, 192_000, 384_000] {
        let gain = db(KWeighting::at(rate).unwrap().power_gain(1_000.0, f64::from(rate)));
        assert!((gain - at_48k).abs() <= 0.02, "at {rate}: {gain} dB");
    }
    for (rate, most) in [(8_000, 0.25), (11_025, 0.12), (22_050, 0.04)] {
        let gain = db(KWeighting::at(rate).unwrap().power_gain(1_000.0, f64::from(rate)));
        assert!((gain - at_48k).abs() <= most, "at {rate}: {gain} dB");
    }
}

#[test]
fn at_other_rates_the_response_below_10_khz_is_the_published_one() {
    for rate in [22_050, 32_000, 44_100, 88_200, 96_000, 192_000, 384_000] {
        let weighting = KWeighting::at(rate).unwrap();
        let mut hz = 20.0;
        while hz <= 10_000.0f64.min(0.4 * f64::from(rate)) {
            let (ours, theirs) =
                (db(weighting.power_gain(hz, f64::from(rate))), db(PUBLISHED_48K.power_gain(hz, 48_000.0)));
            assert!((ours - theirs).abs() <= 0.05, "at {rate}, {hz} Hz: {ours} against {theirs}");
            hz *= 1.1;
        }
    }
}

#[test]
fn a_rate_outside_the_meters_range_is_refused() {
    assert_eq!(KWeighting::at(7_999), Err(AudioError::MeterRate(7_999)));
    assert_eq!(KWeighting::at(384_001), Err(AudioError::MeterRate(384_001)));
    assert!(KWeighting::at(8_000).is_ok() && KWeighting::at(384_000).is_ok());
}
