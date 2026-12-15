//! Pointer samples: their ranges, and the tilt's conversion to which way and how far the pen leans.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use rocketfactory_paint::{PaintError, Sample};

#[test]
fn a_sample_out_of_its_range_is_refused_naming_the_value() {
    let ok = Sample::at(10.0, 20.0, 0.0);
    assert_eq!(ok.check(), Ok(()));
    let cases = [
        (Sample { x: f32::NAN, ..ok }, "x"),
        (Sample { y: 2.0e7, ..ok }, "y"),
        (ok.pressing(1.5), "pressure"),
        (ok.pressing(-0.1), "pressure"),
        (ok.leaning(91.0, 0.0), "tilt x"),
        (ok.leaning(0.0, f32::INFINITY), "tilt y"),
        (Sample { time: f64::NAN, ..ok }, "time"),
    ];
    for (sample, named) in cases {
        match sample.check() {
            Err(PaintError::Sample { what, .. }) => assert_eq!(what, named),
            other => panic!("{sample:?} gave {other:?}"),
        }
        let said = sample.check().unwrap_err().to_string();
        assert!(said.starts_with("A pointer sample's") && said.ends_with('.'), "{said}");
    }
}

#[test]
fn tilt_becomes_the_azimuth_and_altitude_pointer_events_give() {
    let close = |(a, b): (f32, f32), (c, d): (f32, f32)| (a - c).abs() < 1e-5 && (b - d).abs() < 1e-5;
    let upright = Sample::at(0.0, 0.0, 0.0);
    assert_eq!(upright.azimuth_altitude(), (0.0, FRAC_PI_2));
    let cases = [
        ((45.0, 0.0), (0.0, FRAC_PI_4)),
        ((0.0, 45.0), (FRAC_PI_2, FRAC_PI_4)),
        ((-45.0, 0.0), (PI, FRAC_PI_4)),
        ((0.0, -45.0), (3.0 * FRAC_PI_2, FRAC_PI_4)),
        // Leaning 45 degrees both ways: toward the diagonal, and lower than either alone.
        ((45.0, 45.0), (FRAC_PI_4, (1.0f32 / 2.0f32.sqrt()).atan())),
        ((90.0, 0.0), (0.0, 0.0)),
        ((0.0, -90.0), (3.0 * FRAC_PI_2, 0.0)),
    ];
    for ((tx, ty), want) in cases {
        let got = upright.leaning(tx, ty).azimuth_altitude();
        assert!(close(got, want), "tilt ({tx}, {ty}) gave {got:?}, not {want:?}");
    }
}
