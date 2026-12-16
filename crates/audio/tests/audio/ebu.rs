//! EBU Tech 3341's cases 1 to 6 and Tech 3342's cases 1 to 4, each signal made here, at 48,000 and 44,100.
//!
//! The cases built on recorded programmes cannot be made by a test and are not run, nor those whose figures are not
//! yet confirmed against the published document.

use rocketfactory_audio::Channel;

use crate::{measured, steps, stereo};

const RATES: [u32; 2] = [48_000, 44_100];

fn integrated(rate: u32, parts: &[(f64, f64)]) -> f64 {
    let samples = steps(rate, parts);
    stereo(rate, &samples, 4_800).integrated().expect("blocks above the gate").lufs
}

#[test]
fn tech_3341_case_1_a_sine_at_minus_23_reads_minus_23_on_every_meter() {
    for rate in RATES {
        let meter = stereo(rate, &steps(rate, &[(-23.0, 20.0)]), 4_800);
        for (what, value) in [
            ("momentary", meter.momentary()),
            ("short-term", meter.short_term()),
            ("integrated", meter.integrated().map(|it| it.lufs)),
        ] {
            let value = value.expect(what);
            assert!((value + 23.0).abs() <= 0.1, "{what} at {rate}: {value}");
        }
    }
}

#[test]
fn tech_3341_case_2_a_sine_at_minus_33_reads_minus_33() {
    for rate in RATES {
        let meter = stereo(rate, &steps(rate, &[(-33.0, 20.0)]), 4_800);
        for value in [meter.momentary(), meter.short_term(), meter.integrated().map(|it| it.lufs)] {
            let value = value.expect("a reading");
            assert!((value + 33.0).abs() <= 0.1, "at {rate}: {value}");
        }
    }
}

#[test]
fn tech_3341_cases_3_to_5_the_gates_leave_minus_23() {
    let cases: [&[(f64, f64)]; 3] = [
        &[(-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0)],
        &[(-72.0, 10.0), (-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0), (-72.0, 10.0)],
        &[(-26.0, 20.0), (-20.0, 20.1), (-26.0, 20.0)],
    ];
    for rate in RATES {
        for (index, parts) in cases.iter().enumerate() {
            let value = integrated(rate, parts);
            assert!((value + 23.0).abs() <= 0.1, "case {} at {rate}: {value}", index + 3);
        }
    }
}

#[test]
fn tech_3341_case_6_five_channels_weighted_read_minus_23() {
    let layout = [Channel::Left, Channel::Right, Channel::Centre, Channel::LeftSurround, Channel::RightSurround];
    for rate in RATES {
        let (front, centre, surround) =
            (steps(rate, &[(-28.0, 20.0)]), steps(rate, &[(-24.0, 20.0)]), steps(rate, &[(-30.0, 20.0)]));
        let channels: [&[f32]; 5] = [&front, &front, &centre, &surround, &surround];
        let meter = measured(rate, &layout, &channels, 4_800, false);
        let value = meter.integrated().expect("blocks").lufs;
        assert!((value + 23.0).abs() <= 0.1, "at {rate}: {value}");
    }
}

#[test]
fn the_low_frequency_channel_is_left_out() {
    let rate = 48_000;
    let tone = steps(rate, &[(-23.0, 5.0)]);
    let loud = steps(rate, &[(0.0, 5.0)]);
    let with = measured(rate, &[Channel::Left, Channel::Right, Channel::Lfe], &[&tone, &tone, &loud], 4_800, false);
    let without = measured(rate, &[Channel::Left, Channel::Right], &[&tone, &tone], 4_800, false);
    assert_eq!(with.integrated(), without.integrated());
}

#[test]
fn tech_3342_cases_1_to_4_give_their_loudness_ranges() {
    let cases: [(&[(f64, f64)], f64); 4] = [
        (&[(-20.0, 20.0), (-30.0, 20.0)], 10.0),
        (&[(-20.0, 20.0), (-15.0, 20.0)], 5.0),
        (&[(-40.0, 20.0), (-20.0, 20.0)], 20.0),
        (&[(-50.0, 20.0), (-35.0, 20.0), (-20.0, 20.0), (-35.0, 20.0), (-50.0, 20.0)], 15.0),
    ];
    for rate in RATES {
        for (index, (parts, expected)) in cases.iter().enumerate() {
            let range = stereo(rate, &steps(rate, parts), 4_800).range().expect("a range");
            for value in [range.low, range.high] {
                assert!((value - expected).abs() <= 1.0, "case {} at {rate}: {range:?}", index + 1);
            }
            assert!(!range.open);
        }
    }
}
