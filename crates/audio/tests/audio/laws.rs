//! The gain and pan laws at their values and edges, and the desk's ramp at its first and last sample.

use rocketfactory_audio::laws::{Ramp, balance, fold, gain, pan};
use rocketfactory_audio::math::log10;
use rocketfactory_audio::{AudioError, limits};

#[test]
fn a_gain_is_ten_to_the_db_over_20_from_minus_144_to_24_and_refused_past_them() {
    assert_eq!(gain(0.0), Ok(1.0));
    assert_eq!(gain(20.0), Ok(10.0));
    assert!((gain(-6.020_599_913_279_624).unwrap() - 0.5).abs() < 1e-15);
    assert!((gain(limits::GAIN_MAX).unwrap() - 15.848_931_924_611_133).abs() < 1e-13);
    assert!(gain(limits::GAIN_MIN).unwrap() > 0.0);
    for db in [-144.000_001, 24.000_001, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(gain(db).map_err(|it| it.to_string()), Err(AudioError::Gain(db).to_string()));
    }
}

#[test]
fn a_mono_pan_keeps_its_power_wherever_it_stands_and_is_3_db_down_each_side_at_the_centre() {
    assert_eq!(pan(-1.0), Ok((1.0, 0.0)));
    assert_eq!(pan(1.0), Ok((0.0, 1.0)));
    let (left, right) = pan(0.0).unwrap();
    assert_eq!(left, right);
    assert!((20.0 * log10(left) + 3.010_299_956_639_812).abs() < 1e-12, "{left}");
    for n in -100..=100 {
        let p = f64::from(n) / 100.0;
        let (left, right) = pan(p).unwrap();
        assert!((left * left + right * right - 1.0).abs() < 1e-15, "{p}");
        assert!(n >= 0 || left > right, "{p}");
    }
}

#[test]
fn a_stereo_balance_turns_down_only_the_side_panned_away_from() {
    assert_eq!(balance(0.0), Ok((1.0, 1.0)));
    assert_eq!(balance(-1.0), Ok((1.0, 0.0)));
    assert_eq!(balance(1.0), Ok((0.0, 1.0)));
    assert_eq!(balance(0.75), Ok((0.5, 1.0)));
    assert_eq!(balance(-0.75), Ok((1.0, 0.5)));
    for p in [-1.000_001, 1.000_001, f64::NAN, f64::INFINITY] {
        let said = AudioError::Pan(p).to_string();
        assert_eq!(pan(p).map_err(|it| it.to_string()), Err(said.clone()));
        assert_eq!(balance(p).map_err(|it| it.to_string()), Err(said));
    }
    assert_eq!(fold(0.5, 0.25), 0.375);
    assert_eq!(fold(256.0, 256.0), 256.0);
}

#[test]
fn the_desks_ramp_holds_its_ends_exactly_and_runs_a_hundredth_of_a_second() {
    for (rate, length) in [(48_000, 480), (44_100, 441), (11_025, 110), (8_000, 80), (384_000, 3_840)] {
        let ramp = Ramp::new(rate, 1_000, 0.25, 1.0).unwrap();
        assert_eq!(ramp.length(), length);
        // The first sample is the old value, and so is every one before it.
        assert_eq!((ramp.at(0), ramp.at(1_000)), (0.25, 0.25));
        assert!(ramp.at(1_001) > 0.25);
        // The last sample of the ramp is not yet the new value; the one after it is, and every one after.
        assert!(ramp.at(1_000 + length - 1) < 1.0);
        assert_eq!((ramp.at(1_000 + length), ramp.at(u64::MAX)), (1.0, 1.0));
        // Half way, half way.
        assert!((ramp.at(1_000 + length / 2) - (0.25 + 0.75 * (length / 2) as f64 / length as f64)).abs() < 1e-15);
        let values: Vec<f64> = (1_000..=1_000 + length).map(|it| ramp.at(it)).collect();
        assert!(values.windows(2).all(|it| it[0] < it[1]));
    }
    // To silence, as a mute does, and back.
    let mute = Ramp::new(48_000, 0, 1.0, 0.0).unwrap();
    assert_eq!((mute.at(0), mute.at(480)), (1.0, 0.0));
    // The ends are held to 16 either way, so every value between is finite.
    let widest = Ramp::new(48_000, 0, -limits::RAMP, limits::RAMP).unwrap();
    assert!((0..=480).all(|it| widest.at(it).is_finite() && widest.at(it).abs() <= limits::RAMP));
    for end in [16.000_001, -1.7e308, 1.7e308, f64::MAX] {
        assert_eq!(
            Ramp::new(48_000, 0, end, 0.0).map_err(|it| it.to_string()),
            Err(AudioError::RampValue(end).to_string())
        );
        assert_eq!(
            Ramp::new(48_000, 0, 0.0, end).map_err(|it| it.to_string()),
            Err(AudioError::RampValue(end).to_string())
        );
    }
    assert_eq!(Ramp::new(7_999, 0, 0.0, 1.0), Err(AudioError::RampRate(7_999)));
    assert_eq!(Ramp::new(48_000, 0, f64::NEG_INFINITY, 1.0), Err(AudioError::RampValue(f64::NEG_INFINITY)));
    assert_eq!(
        Ramp::new(48_000, 0, 0.0, f64::NAN).map_err(|it| it.to_string()),
        Err(AudioError::RampValue(f64::NAN).to_string())
    );
}
