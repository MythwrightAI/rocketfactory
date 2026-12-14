//! A matrix-shaper specification that makes no profile is refused with `profile_spec_invalid`, and none panics.
//!
//! Today every [`RgbProfileSpec`] is one of this crate's constants; one day a spec will come from a document or a
//! host, and then its numbers are a stranger's. These tests hand [`Profile::matrix_shaper`] what a stranger might:
//! a white or primary off the chromaticity diagram, NaN and the infinities, collinear primaries, gammas a profile
//! cannot hold, and a deterministic sweep of everything in between, and hold that each is refused in a sentence or
//! makes a profile a transform can use, never a panic.

use std::sync::Arc;

use rocketfactory_colour::{
    Chromaticity, D65, Profile, ProfileError, RgbProfileSpec, SpecFault, Transform, TransformOptions, Trc,
};

const SPEC: RgbProfileSpec = RgbProfileSpec::DISPLAY_RGB_P3;

/// Converts a pixel into `profile` from the working space and back out of it: the colorants a transform inverts
/// are invertible.
fn converts(profile: &Arc<Profile>) {
    let working = Profile::working_linear_srgb();
    for (from, to) in [(&working, profile), (profile, &working)] {
        let transform = Transform::new(from, to, TransformOptions::default()).expect("RGB to RGB");
        let mut out = [[0.0f32; 3]];
        transform.apply_rgb_f32(&[[0.25, 0.5, 0.75]], &mut out).expect("one pixel");
    }
}

fn refused(spec: &RgbProfileSpec) -> SpecFault {
    match Profile::matrix_shaper(spec) {
        Err(ProfileError::SpecInvalid(fault)) => fault,
        other => panic!("{spec:?} was not refused as a spec: {other:?}"),
    }
}

fn with_white(x: f64, y: f64) -> RgbProfileSpec {
    RgbProfileSpec { white: Chromaticity::new(x, y), ..SPEC }
}

fn with_primary(i: usize, x: f64, y: f64) -> RgbProfileSpec {
    let mut primaries = SPEC.primaries;
    primaries[i] = Chromaticity::new(x, y);
    RgbProfileSpec { primaries, ..SPEC }
}

#[test]
fn each_constant_spec_makes_its_profile() {
    for spec in [
        RgbProfileSpec::WORKING_LINEAR_SRGB,
        RgbProfileSpec::INPUT_RGB_GAMMA22,
        RgbProfileSpec::ASSUMED_SRGB,
        RgbProfileSpec::DISPLAY_RGB_P3,
        RgbProfileSpec::DISPLAY_P3_CANVAS,
    ] {
        assert!(Profile::matrix_shaper(&spec).is_ok(), "{}", spec.description);
    }
    assert_eq!(
        Profile::working_linear_srgb().hash(),
        Profile::matrix_shaper(&RgbProfileSpec::WORKING_LINEAR_SRGB).expect("working").hash()
    );
}

#[test]
fn a_white_off_the_diagram_is_refused() {
    for (x, y) in [
        (f64::NAN, 0.33),
        (0.31, f64::NAN),
        (f64::INFINITY, 0.33),
        (0.31, f64::NEG_INFINITY),
        (0.31, 0.0),
        (0.31, -0.0),
        (0.31, -0.33),
        (-0.01, 0.33),
        (0.7, 0.4),
        (1.0, 1.0),
        // On the diagram, but a cone of Bradford's sees none of it: 1.0565x + 0.4278y - 0.1614 = 0 at x = 0.
        (0.0, 0.1614 / 0.4278),
        (0.0, 0.2),
    ] {
        assert_eq!(refused(&with_white(x, y)), SpecFault::White, "white ({x}, {y})");
    }
    let err = Profile::matrix_shaper(&with_white(0.31, 0.0)).expect_err("y = 0");
    assert_eq!(err.code(), "profile_spec_invalid");
    assert_eq!(
        err.to_string(),
        "invalid profile specification: the white is not a chromaticity a profile can adapt from"
    );
}

#[test]
fn a_primary_off_the_diagram_is_refused_by_name() {
    for i in 0..3 {
        for (x, y) in [(f64::NAN, 0.3), (0.3, f64::INFINITY), (0.3, 0.0), (-0.1, 0.3), (0.8, 0.3)] {
            assert_eq!(refused(&with_primary(i, x, y)), SpecFault::Primary(i), "primary {i} ({x}, {y})");
        }
    }
    let err = Profile::matrix_shaper(&with_primary(1, 0.3, 0.0)).expect_err("green y = 0");
    assert_eq!(err.to_string(), "invalid profile specification: the green primary is not a chromaticity");
}

#[test]
fn primaries_that_span_no_gamut_are_refused() {
    let one_point = [Chromaticity::new(0.3, 0.3); 3];
    let on_a_line = [Chromaticity::new(0.1, 0.1), Chromaticity::new(0.3, 0.3), Chromaticity::new(0.5, 0.5)];
    for primaries in [one_point, on_a_line] {
        assert_eq!(refused(&RgbProfileSpec { primaries, ..SPEC }), SpecFault::Primaries, "{primaries:?}");
    }
    let err = Profile::matrix_shaper(&RgbProfileSpec { primaries: one_point, ..SPEC }).expect_err("one point");
    assert_eq!(err.to_string(), "invalid profile specification: the primaries are degenerate: they span no gamut");
}

#[test]
fn a_gamma_a_profile_cannot_hold_is_refused() {
    for g in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, -2.2, 1e-9, 0.5 / 65536.0, 32768.0, 1e300] {
        assert_eq!(refused(&RgbProfileSpec { trc: Trc::Gamma(g), ..SPEC }), SpecFault::Gamma, "gamma {g}");
    }
    // The smallest and largest a profile holds and can invert are made.
    for g in [7.0 / 65536.0, 32767.0, 1.0, 2.6] {
        assert!(Profile::matrix_shaper(&RgbProfileSpec { trc: Trc::Gamma(g), ..SPEC }).is_ok(), "gamma {g}");
    }
}

#[test]
fn matrices_a_profile_cannot_hold_are_refused_and_a_bare_gamut_is_made() {
    // A white a hair inside where Bradford's second cone sees none of it (-0.7869x + 1.6768y + 0.0367 = 0): the
    // cone sees almost nothing, so adapting it to D50 multiplies by far more than s15.16 holds.
    let x = 0.3;
    assert_eq!(refused(&with_white(x, (0.7869 * x - 0.0367) / 1.6768 + 1e-9)), SpecFault::Unrepresentable);
    // Primaries all but collinear stop at Little CMS's tolerance (a determinant of 1e-4): just inside it they still
    // make a profile, whose colorants fit and invert, so that converting into it and out of it works.
    let gamut = |dy: f64| {
        let primaries = [Chromaticity::new(0.1, 0.1), Chromaticity::new(0.3, 0.3), Chromaticity::new(0.45, 0.45 + dy)];
        RgbProfileSpec { primaries, ..SPEC }
    };
    assert_eq!(refused(&gamut(4.9e-4)), SpecFault::Primaries);
    let barely = Arc::new(Profile::matrix_shaper(&gamut(5.001e-4)).expect("barely a gamut"));
    converts(&barely);
}

/// A deterministic generator (SplitMix64), so the sweep is the same on every run and every target.
struct Mix(u64);

impl Mix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in 0 to 1.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// One time in sixteen an edge, a special value or raw bits; otherwise `near`, moved by up to `spread`.
    fn value(&mut self, near: f64, spread: f64) -> f64 {
        const EDGES: [f64; 12] = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            -0.0,
            1.0,
            1e-300,
            -1e-12,
            1e-9,
            0.5,
            1e300,
            f64::MIN_POSITIVE,
        ];
        match self.next() % 32 {
            0 => EDGES[(self.next() % EDGES.len() as u64) as usize],
            1 => f64::from_bits(self.next()),
            _ => near + (self.unit() * 2.0 - 1.0) * spread,
        }
    }

    fn chromaticity(&mut self, near: Chromaticity, spread: f64) -> Chromaticity {
        Chromaticity::new(self.value(near.x, spread), self.value(near.y, spread))
    }
}

#[test]
fn no_spec_panics_and_every_profile_made_converts() {
    let mut mix = Mix(0x726f_636b_6574_0015);
    let (mut made, mut refused) = (0, 0);
    for _ in 0..4000 {
        // The white near D65 and the primaries anywhere near the diagram, so that the sweep both makes profiles and
        // refuses them, and crosses each edge between.
        let trc = if mix.next().is_multiple_of(4) { Trc::Srgb } else { Trc::Gamma(mix.value(2.0, 2.0)) };
        let middle = Chromaticity::new(0.35, 0.35);
        let spec = RgbProfileSpec {
            white: mix.chromaticity(D65, 0.25),
            primaries: [mix.chromaticity(middle, 0.45), mix.chromaticity(middle, 0.45), mix.chromaticity(middle, 0.45)],
            trc,
            ..SPEC
        };
        match Profile::matrix_shaper(&spec) {
            Ok(profile) => {
                made += 1;
                converts(&Arc::new(profile));
            }
            Err(err) => {
                refused += 1;
                assert_eq!(err.code(), "profile_spec_invalid", "{spec:?}");
            }
        }
    }
    // The sweep reaches both sides, or it proves nothing.
    assert!(made > 50 && refused > 50, "made {made}, refused {refused}");
}
