//! ICC transforms held to Argo's fixtures: its profiles to the byte, its transforms to its receipt's last decimal.
//!
//! Ported from Argo's `argo-colour/tests/icc_fixtures.rs`, Copyright (c) 2026 The Argo Contributors, MIT OR
//! Apache-2.0. Argo's numbers came from Little CMS 2.19 (C); these are this crate's, in Rust, which ./check runs
//! natively and as WebAssembly. Argo's suite has four jobs, and so has this one:
//!
//! 1. The profiles are Argo's: made here from the same specification, each has the SHA-256 Argo's receipt records.
//! 2. The transforms reproduce the receipt: float values to [`RGB_EPSILON`], Lab to [`LAB_EPSILON`] and bytes
//!    exactly, and the contract's ΔE2000 tolerances besides.
//! 3. Alpha is copied, never converted.
//! 4. Every refusal returns its stable code.
//!
//! What is not here: Argo's tests of parsing hostile profile bytes. Nothing reads a profile yet (that is a parser,
//! and waits for the fuzzing tool), so there is nothing to refuse.

use std::sync::Arc;

use super::argo::{ENCODED_CHANNEL, FLOAT_DELTA_E, GAMUT_ALARM, PATCHES, PROFILES, PROOF_DELTA_E, ROUND_TRIP_DELTA_E};
use rocketfactory_colour::{
    ColourSpace, FIXTURE_TIMESTAMP, ImportPolicy, Intent, Lab, LabProbe, PRESS_DESCRIPTION, Profile, ProfileError,
    Provenance, RgbProfileSpec, Transform, TransformOptions, assumed_srgb, delta_e_2000, resolve_cmyk_source,
    resolve_rgb_source,
};

/// How far a float channel may be from the receipt's. The receipt rounds to nine places (so 5e-10 is as close as it
/// can say), and this crate lands within that; Argo's margin, kept, allows for a JSON reader's last place.
const RGB_EPSILON: f64 = 1e-6;
/// How far a Lab value may be from the receipt's, which rounds to ten places.
const LAB_EPSILON: f64 = 1e-9;

fn profile(spec: &RgbProfileSpec) -> Arc<Profile> {
    Arc::new(Profile::matrix_shaper(spec).expect(spec.description))
}

fn input() -> Arc<Profile> {
    profile(&RgbProfileSpec::INPUT_RGB_GAMMA22)
}

fn display() -> Arc<Profile> {
    profile(&RgbProfileSpec::DISPLAY_RGB_P3)
}

fn f32s<const N: usize>(v: [f64; N]) -> [f32; N] {
    v.map(|c| c as f32)
}

#[track_caller]
fn assert_rgb(got: [f32; 3], want: [f64; 3], context: &str) {
    for channel in 0..3 {
        let difference = (f64::from(got[channel]) - want[channel]).abs();
        assert!(
            difference <= RGB_EPSILON,
            "{context}: channel {channel} is {} and Argo's is {}",
            got[channel],
            want[channel]
        );
    }
}

#[track_caller]
fn assert_lab(got: Lab, want: Lab, context: &str) {
    for (label, left, right) in [("L", got.l, want.l), ("a", got.a, want.a), ("b", got.b, want.b)] {
        assert!((left - right).abs() <= LAB_EPSILON, "{context}: {label} is {left} and Argo's is {right}");
    }
}

fn relative(profile: &Profile) -> LabProbe {
    LabProbe::new(profile, Intent::RelativeColorimetric)
}

fn run(transform: &Transform, rgb: [f32; 3]) -> [f32; 3] {
    let mut out = [[0.0f32; 3]; 1];
    transform.apply_rgb_f32(&[rgb], &mut out).expect("the float transform runs");
    out[0]
}

// ---------------------------------------------------------------------------
// 1. The profiles are Argo's
// ---------------------------------------------------------------------------

#[test]
fn every_profile_is_argos_byte_for_byte() {
    let made = [
        Profile::matrix_shaper(&RgbProfileSpec::WORKING_LINEAR_SRGB).expect("WORKING_LINEAR_SRGB"),
        Profile::matrix_shaper(&RgbProfileSpec::ASSUMED_SRGB).expect("ASSUMED_SRGB"),
        Profile::matrix_shaper(&RgbProfileSpec::INPUT_RGB_GAMMA22).expect("INPUT_RGB_GAMMA22"),
        Profile::matrix_shaper(&RgbProfileSpec::DISPLAY_RGB_P3).expect("DISPLAY_RGB_P3"),
        (*Profile::synthetic_press()).clone(),
    ];
    for (profile, entry) in made.iter().zip(&PROFILES) {
        assert_eq!(profile.hash().to_string(), format!("sha256:{}", entry.sha256), "{}", entry.file);
        assert_eq!(profile.bytes().len(), entry.bytes, "{}", entry.file);
        assert_eq!(profile.channels(), entry.channels, "{}", entry.file);
        assert_eq!(&profile.bytes()[24..36], &FIXTURE_TIMESTAMP, "{} creation date", entry.file);
        assert_eq!(&profile.bytes()[36..40], b"acsp", "{}", entry.file);
    }
    assert_eq!(PROFILES[4].description, PRESS_DESCRIPTION);
    assert_eq!(made[4].space(), ColourSpace::Cmyk);
}

#[test]
fn the_shared_profiles_are_the_ones_argo_committed() {
    assert_eq!(Profile::working_linear_srgb().hash().to_string(), format!("sha256:{}", PROFILES[0].sha256));
    assert_eq!(assumed_srgb().hash().to_string(), format!("sha256:{}", PROFILES[1].sha256));
    assert_ne!(assumed_srgb().hash(), Profile::working_linear_srgb().hash());
    // Made once and shared.
    assert!(Arc::ptr_eq(&Profile::working_linear_srgb(), &Profile::working_linear_srgb()));
    assert!(Arc::ptr_eq(&Profile::synthetic_press(), &Profile::synthetic_press()));
}

// ---------------------------------------------------------------------------
// 2. The transforms reproduce the receipt
// ---------------------------------------------------------------------------

#[test]
fn tagged_patches_land_where_argo_put_them_and_within_its_delta_e() {
    let (input, working, display) = (input(), Profile::working_linear_srgb(), display());
    let options = TransformOptions::default();
    let to_working = Transform::new(&input, &working, options).expect("input to working");
    let to_input = Transform::new(&working, &input, options).expect("working to input");
    let to_display = Transform::new(&working, &display, options).expect("working to display");
    let (input_probe, working_probe, display_probe) = (relative(&input), relative(&working), relative(&display));

    for patch in &PATCHES {
        let name = patch.name;
        let source = f32s(patch.input_rgb);
        let working_rgb = run(&to_working, source);
        assert_rgb(working_rgb, patch.working_rgb, &format!("{name} working RGB"));
        assert_lab(input_probe.rgb_f32(source).expect("measure"), patch.input_lab, &format!("{name} source Lab"));
        let measured = working_probe.rgb_f32(working_rgb).expect("measure");
        assert_lab(measured, patch.working_lab, &format!("{name} working Lab"));
        let difference = delta_e_2000(patch.input_lab, measured);
        assert!(difference <= FLOAT_DELTA_E, "{name}: working transform is ΔE2000 {difference}");

        let round_trip = run(&to_input, working_rgb);
        assert_rgb(round_trip, patch.round_trip_rgb, &format!("{name} round trip RGB"));
        let difference = delta_e_2000(patch.input_lab, input_probe.rgb_f32(round_trip).expect("measure"));
        assert!(difference <= ROUND_TRIP_DELTA_E, "{name}: round trip is ΔE2000 {difference}");

        let shown = run(&to_display, working_rgb);
        assert_rgb(shown, patch.display_rgb, &format!("{name} display RGB"));
        let difference = delta_e_2000(patch.input_lab, display_probe.rgb_f32(shown).expect("measure"));
        assert!(difference <= FLOAT_DELTA_E, "{name}: display transform is ΔE2000 {difference}");
    }
}

#[test]
fn encoded_transforms_give_argos_bytes_and_the_float_paths_colour() {
    let display = display();
    let transform = Transform::new(&input(), &display, TransformOptions::default()).expect("input to display");
    let probe = relative(&display);
    for patch in &PATCHES {
        let quantised = patch.input_rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        let mut encoded = [0u8; 3];
        transform.apply_encoded8(&quantised, &mut encoded).expect("the encoded transform runs");
        assert_eq!(encoded, patch.display_rgb8, "{} encoded", patch.name);
        // The same colour as the float path on the same quantised input, within the float tolerance: a 16-bit
        // rounding near black is worth a code or two of a gamma 2.2 value and perceptually nothing.
        let floated = run(&transform, quantised.map(|b| f32::from(b) / 255.0));
        let decoded = encoded.map(|b| f32::from(b) / 255.0);
        let difference =
            delta_e_2000(probe.rgb_f32(decoded).expect("measure"), probe.rgb_f32(floated).expect("measure"));
        assert!(difference <= FLOAT_DELTA_E, "{}: encoded and float paths differ by ΔE2000 {difference}", patch.name);
    }
}

#[test]
fn the_press_and_the_soft_proof_reproduce_argos_proof() {
    let (working, display, press) = (Profile::working_linear_srgb(), display(), Profile::synthetic_press());
    let options = TransformOptions::default();
    let to_press = Transform::new(&working, &press, options).expect("working to press");
    let proofed = Transform::proofing(&working, &display, &press, options, Intent::AbsoluteColorimetric, None)
        .expect("the proof transform builds");
    let to_display = Transform::new(&working, &display, options).expect("working to display");
    let (press_probe, display_probe) = (relative(&press), relative(&display));

    for patch in &PATCHES {
        let name = patch.name;
        let working_rgb = f32s(patch.working_rgb);
        let mut ink = [[0u8; 4]; 1];
        to_press.apply_rgb_f32_to_cmyk8(&[working_rgb], &mut ink).expect("the CMYK transform runs");
        assert_eq!(ink[0], patch.cmyk8, "{name} CMYK");
        let measured = press_probe.cmyk8(ink[0]).expect("measure the ink");
        assert_lab(measured, patch.cmyk_lab, &format!("{name} ink Lab"));

        // The proof shows the ink, not the document.
        let shown = run(&proofed, working_rgb);
        assert_rgb(shown, patch.proof_display_rgb, &format!("{name} proofed RGB"));
        let difference = delta_e_2000(measured, display_probe.rgb_f32(shown).expect("measure"));
        assert!(difference <= PROOF_DELTA_E, "{name}: the proof is ΔE2000 {difference} from its ink");
        // Proofing never rewrites the document, and turning it off is the ordinary display transform again.
        assert_rgb(run(&to_display, working_rgb), patch.display_rgb, &format!("{name} proof off"));
    }
}

#[test]
fn the_gamut_alarm_flags_exactly_the_patches_argo_flagged_and_paints_its_colour() {
    let (working, display, press) = (Profile::working_linear_srgb(), display(), Profile::synthetic_press());
    let checked = Transform::proofing(
        &working,
        &display,
        &press,
        TransformOptions::default(),
        Intent::AbsoluteColorimetric,
        Some(GAMUT_ALARM),
    )
    .expect("the gamut check builds");
    let alarm = GAMUT_ALARM.map(|w| f32::from(w) / 65535.0);
    let mut flagged = 0;
    for patch in &PATCHES {
        let working_rgb = f32s(patch.working_rgb);
        assert_eq!(checked.out_of_gamut(working_rgb), patch.out_of_gamut, "{} gamut flag", patch.name);
        let shown = run(&checked, working_rgb);
        if patch.out_of_gamut {
            assert_eq!(shown, alarm, "{}: an out-of-gamut patch is painted the alarm", patch.name);
            flagged += 1;
        } else {
            assert_rgb(shown, patch.proof_display_rgb, &format!("{} in gamut", patch.name));
        }
    }
    assert!(flagged > 0 && flagged < PATCHES.len(), "the patches must fall both sides of the press's gamut");
    // Without an alarm nothing is flagged.
    let unchecked = Transform::proofing(
        &working,
        &display,
        &press,
        TransformOptions::default(),
        Intent::AbsoluteColorimetric,
        None,
    )
    .expect("the proof builds");
    assert!(PATCHES.iter().all(|patch| !unchecked.out_of_gamut(f32s(patch.working_rgb))));
}

/// Canvas colours a P3 display shows and linear sRGB holds only with a channel below 0 or above 1, as working
/// values: a fixed spread across the canvas's encoded cube, those inside the working cube left out.
fn p3_only() -> Vec<[f32; 3]> {
    let back = Transform::new(&Profile::display_p3_canvas(), &Profile::working_linear_srgb(), Default::default())
        .expect("canvas to working");
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    (0..12_000)
        .map(|_| run(&back, [next(), next(), next()]))
        .filter(|c| c.iter().any(|x| !(0.0..=1.0).contains(x)))
        .collect()
}

/// Beyond the working cube a colour is flagged by its nearest edge's flag or by its own check (rocketfactory-21).
///
/// Little CMS's check holds a colour to 0 to 1 first, so a colour only a P3 display shows was flagged as the less
/// saturated edge of the cube is. Measured over this test's sample, 200,000 colours of the display-p3 canvas from
/// one seed, 96,153 of them outside linear sRGB's cube: held to the cube, 5,365 were flagged; with their own check
/// besides, 69,020 are. The 63,655 that changed were all left clear before; no flag was cleared, and inside the cube
/// none changed.
///
/// What the flag is held to here is measured apart from the check: the colour printed (relative colorimetric,
/// 8-bit ink) and its ink measured, in ΔE76 from the colour. The check's threshold is 5.5, on a round trip through
/// 16-bit ink. Of the 96,153, each of the 49,440 that print more than 8 away is flagged, where 2,884 were: that zero
/// left clear is this sample's, not a rule. Of the 6,662 that print within 3, 268 are flagged, each of them by Little
/// CMS's flag of the nearest edge, which flags a little beyond the gamut's edge as it does inside the cube.
///
/// The known gap, pinned: two saturated oranges from another sample (rocketfactory-21's council), which print 10.2
/// and 15.8 away and are left clear, because the own check keeps Little CMS's ratio of the first miss to the second
/// (`Transform::out_of_gamut`). They are asserted clear as they are today; rocketfactory-38, which is to flag them,
/// turns those assertions round.
#[test]
fn beyond_the_cube_a_colour_is_flagged_by_its_nearest_edge_or_its_own_check() {
    let (working, canvas, press) =
        (Profile::working_linear_srgb(), Profile::display_p3_canvas(), Profile::synthetic_press());
    let options = TransformOptions::default();
    let checked =
        Transform::proofing(&working, &canvas, &press, options, Intent::AbsoluteColorimetric, Some(GAMUT_ALARM))
            .expect("the gamut check builds");
    let held = |colour: [f32; 3]| checked.out_of_gamut(colour.map(|c| c.clamp(0.0, 1.0)));
    let to_press = Transform::new(&working, &press, TransformOptions::new(Intent::RelativeColorimetric, false))
        .expect("working to press");
    let (working_probe, press_probe) = (relative(&working), relative(&press));
    let print_misses_by = |colour: [f32; 3]| {
        let mut ink = [[0u8; 4]; 1];
        to_press.apply_rgb_f32_to_cmyk8(&[colour], &mut ink).expect("the CMYK transform runs");
        let (want, got) = (working_probe.rgb_f32(colour).expect("measure"), press_probe.cmyk8(ink[0]).expect("ink"));
        ((want.l - got.l).powi(2) + (want.a - got.a).powi(2) + (want.b - got.b).powi(2)).sqrt()
    };

    let colours = p3_only();
    let (mut near, mut far, mut far_flagged, mut far_flagged_held, mut changed) = (0, 0, 0, 0, 0);
    for &colour in &colours {
        let (flagged, miss) = (checked.out_of_gamut(colour), print_misses_by(colour));
        changed += usize::from(flagged != held(colour));
        assert!(flagged || !held(colour), "{colour:?}: Little CMS's flag of its nearest edge was cleared");
        if miss < 3.0 {
            assert!(!flagged || held(colour), "{colour:?} prints ΔE76 {miss} away and is flagged by its own check");
            near += 1;
        } else if miss > 8.0 {
            far += 1;
            far_flagged += usize::from(flagged);
            far_flagged_held += usize::from(held(colour));
        }
    }
    assert!(colours.len() > 5000 && near > 300 && far > 2500, "{} colours, {near} near, {far} far", colours.len());
    // This sample's: here every colour printing more than 8 away is flagged, which does not hold everywhere (the
    // oranges below).
    assert_eq!(
        far_flagged, far,
        "in this sample, {far_flagged} of the {far} printing more than ΔE76 8 away are flagged"
    );
    assert!(far_flagged_held * 10 < far, "held to the cube, {far_flagged_held} of the {far} were flagged");
    assert!(changed * 2 > colours.len(), "{changed} of {} flagged differently", colours.len());

    // The known gap (rocketfactory-38): two oranges beyond the cube, display-p3 about (0.993, 0.478, 0.177) and
    // (0.997, 0.478, 0.137), here as working values, that the press cannot print and the check leaves clear. Both
    // print to the same corner of the press's gamut, whose second trip misses too, so the ratio clears the first.
    for (orange, printed) in
        [([1.162_896_6, 0.160_590_34, -0.005_562_562_5], 10.0), ([1.172_485_7, 0.161_076_56, -0.016_351_84], 15.0)]
    {
        let miss = print_misses_by(orange);
        assert!(miss > printed, "{orange:?} prints ΔE76 {miss} away");
        assert!(
            !checked.out_of_gamut(orange) && !held(orange),
            "{orange:?} is flagged now: if rocketfactory-38 has flagged it, turn these assertions round"
        );
    }
    // P3's green: the press cannot print it, though it prints sRGB's green, the cube's nearest edge to it.
    let green = run(&Transform::new(&canvas, &working, options).expect("canvas to working"), [0.0, 1.0, 0.0]);
    assert!(green[0] < -0.2 && green[2] < 0.0, "P3's green in linear sRGB: {green:?}");
    assert!(checked.out_of_gamut(green) && !held(green) && !checked.out_of_gamut([0.0, 1.0, 0.0]));
    let alarm = GAMUT_ALARM.map(|w| f32::from(w) / 65535.0);
    assert_eq!(run(&checked, green), alarm, "a colour the press cannot print is painted the alarm beyond the cube too");
    // Brighter than paper: far above white is out of gamut, however far, where the cube's white corner is not.
    assert!(checked.out_of_gamut([2.0; 3]) && checked.out_of_gamut([f32::INFINITY, 0.5, 0.5]) && !held([2.0; 3]));
    // A channel that is not a number is held to 0, inside the cube and beyond it.
    assert_eq!(checked.out_of_gamut([f32::NAN, 0.5, 0.5]), checked.out_of_gamut([0.0, 0.5, 0.5]));
    assert_eq!(checked.out_of_gamut([f32::NAN, 1.5, 0.5]), checked.out_of_gamut([0.0, 1.5, 0.5]));
    // No flag ends at the cube's faces: a colour just inside that is flagged is flagged just outside. (Over 200,000
    // points of the faces, 297 begin a flag just outside, where the colour's own check misses and the table's did
    // not reach; none ends one.)
    for colour in &colours {
        let axis = (0..3).find(|k| !(0.0..=1.0).contains(&colour[*k])).expect("beyond the cube");
        let face = colour.map(|c| c.clamp(0.0, 1.0));
        let outward = if colour[axis] < 0.0 { -1e-4 } else { 1e-4 };
        let (mut inside, mut outside) = (face, face);
        inside[axis] -= outward;
        outside[axis] += outward;
        assert!(!checked.out_of_gamut(inside) || checked.out_of_gamut(outside), "a flag ends at the face by {face:?}");
    }
    // Inside the cube and on its faces the check is Little CMS's table, which the patches hold to Argo's flags; and
    // without an alarm nothing is flagged, beyond the cube either.
    let unchecked = Transform::proofing(&working, &canvas, &press, options, Intent::AbsoluteColorimetric, None)
        .expect("the proof builds");
    assert!(colours.iter().all(|colour| !unchecked.out_of_gamut(*colour)));
}

#[test]
fn cmyk_float_coverage_is_zero_to_one_across_the_crate() {
    // Argo's guard against reading coverage as percent ink, which fails silently: every pixel near paper white.
    let (working, press) = (Profile::working_linear_srgb(), Profile::synthetic_press());
    let from_press = Transform::new(&press, &working, TransformOptions::default()).expect("press to working");
    assert_eq!((from_press.input_space(), from_press.output_space()), (ColourSpace::Cmyk, ColourSpace::Rgb));
    let (working_probe, press_probe) = (relative(&working), relative(&press));
    for patch in &PATCHES {
        let name = patch.name;
        // The receipt states its unit, byte over 255.
        let coverage = patch.cmyk8.map(|b| f32::from(b) / 255.0);
        assert_eq!(coverage, f32s(patch.cmyk_coverage), "{name} coverage");
        // (a) Argo's value for the leg, and (b) the Lab it lands on.
        let mut out = [[0.0f32; 3]; 1];
        from_press.apply_cmyk_f32_to_rgb_f32(&[coverage], &mut out).expect("the CMYK import runs");
        assert_rgb(out[0], patch.cmyk_working_rgb, &format!("{name} CMYK to working"));
        assert_lab(working_probe.rgb_f32(out[0]).expect("measure"), patch.cmyk_working_lab, &format!("{name} Lab"));
        // (c) The two float CMYK entry points agree on the ink.
        let float_ink = press_probe.cmyk_f32(coverage).expect("measure");
        assert_lab(float_ink, patch.cmyk_lab, &format!("{name} float ink"));
        // (d) The 8-bit leg, whose unit is not in question, agrees to its own step.
        let mut encoded = [0u8; 3];
        from_press.apply_encoded8(&patch.cmyk8, &mut encoded).expect("the encoded CMYK import runs");
        for channel in 0..3 {
            let difference = (f64::from(out[0][channel]) - f64::from(encoded[channel]) / 255.0).abs();
            assert!(difference <= ENCODED_CHANNEL, "{name}: channel {channel} is {difference} from the 8-bit leg");
        }
    }
    // (e) Half cyan is a strong cyan, not the paper it would be if 0.5 were half a percent.
    let measure = |ink: [f32; 4]| {
        let mut out = [[0.0f32; 3]; 1];
        from_press.apply_cmyk_f32_to_rgb_f32(&[ink], &mut out).expect("runs");
        working_probe.rgb_f32(out[0]).expect("measure")
    };
    let separation = delta_e_2000(measure([0.0; 4]), measure([0.5, 0.0, 0.0, 0.0]));
    assert!(separation > 10.0, "50% cyan is only ΔE2000 {separation} from bare paper");
}

// ---------------------------------------------------------------------------
// 3. Alpha
// ---------------------------------------------------------------------------

#[test]
fn alpha_is_copied_bit_for_bit_never_converted() {
    let (input, working, display) = (input(), Profile::working_linear_srgb(), display());
    let options = TransformOptions::default();
    let to_working = Transform::new(&input, &working, options).expect("input to working");
    let to_display = Transform::new(&working, &display, options).expect("working to display");

    let source: Vec<[f32; 4]> = PATCHES
        .iter()
        .map(|p| {
            let [r, g, b] = f32s(p.input_rgb);
            [r, g, b, f32::from_bits(p.alpha_bits)]
        })
        .collect();
    let mut converted = vec![[0.0f32; 4]; source.len()];
    to_working.apply_rgba_f32(&source, &mut converted).expect("the RGBA transform runs");
    for ((patch, out), src) in PATCHES.iter().zip(&converted).zip(&source) {
        assert_eq!(out[3].to_bits(), src[3].to_bits(), "{}: alpha", patch.name);
        assert_rgb([out[0], out[1], out[2]], patch.working_rgb, &format!("{} colour", patch.name));
    }
    // A second leg does not accumulate alpha error either.
    let mut twice = vec![[0.0f32; 4]; source.len()];
    to_display.apply_rgba_f32(&converted, &mut twice).expect("the second leg runs");
    for (out, src) in twice.iter().zip(&source) {
        assert_eq!(out[3].to_bits(), src[3].to_bits());
    }
    // Values a colour transform would happily mangle: alpha is not colour.
    let hostile = [f32::NAN, -0.0, 2.5, f32::from_bits(1), f32::from_bits(0x7fc0_1234)].map(|a| [0.5, 0.5, 0.5, a]);
    let mut out = [[0.0f32; 4]; 5];
    to_working.apply_rgba_f32(&hostile, &mut out).expect("runs");
    for (o, h) in out.iter().zip(&hostile) {
        assert_eq!(o[3].to_bits(), h[3].to_bits());
    }
    // Encoded: the alpha byte out is the byte in.
    let encoded: Vec<u8> = PATCHES
        .iter()
        .flat_map(|p| {
            let [r, g, b] = p.input_rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
            [r, g, b, (p.alpha * 255.0).round() as u8]
        })
        .collect();
    let mut encoded_out = vec![0u8; encoded.len()];
    to_working.apply_encoded8_rgba(&encoded, &mut encoded_out).expect("the encoded RGBA transform runs");
    for (src, out) in encoded.as_chunks::<4>().0.iter().zip(encoded_out.as_chunks::<4>().0) {
        assert_eq!(out[3], src[3]);
    }
}

// ---------------------------------------------------------------------------
// 4. Refusals
// ---------------------------------------------------------------------------

#[test]
fn mismatched_profiles_and_buffers_are_refused_with_their_codes() {
    let (working, display, press) = (Profile::working_linear_srgb(), display(), Profile::synthetic_press());
    let options = TransformOptions::default();
    let to_press = Transform::new(&working, &press, options).expect("working to press");
    let err = to_press.apply_rgb_f32(&[[0.5; 3]], &mut [[0.0; 3]]).expect_err("RGB to CMYK is not RGB to RGB");
    assert_eq!(err.code(), "profile_space_mismatch");
    assert_eq!(err, ProfileError::SpaceMismatch { expected: ColourSpace::Rgb, found: Some(ColourSpace::Cmyk) });
    let to_display = Transform::new(&working, &display, options).expect("working to display");
    let err = to_display.apply_rgb_f32_to_cmyk8(&[[0.5; 3]], &mut [[0; 4]]).expect_err("RGB to RGB is not CMYK");
    assert_eq!(err.code(), "profile_space_mismatch");
    let err = to_display.apply_cmyk_f32_to_rgb_f32(&[[0.5; 4]], &mut [[0.0; 3]]).expect_err("nor CMYK in");
    assert_eq!(err.code(), "profile_space_mismatch");
    let err = to_press.apply_encoded8_rgba(&[0; 4], &mut [0; 4]).expect_err("RGBA needs RGB to RGB");
    assert_eq!(err.code(), "profile_space_mismatch");

    let err = to_display.apply_rgb_f32(&[[0.1; 3], [0.2; 3]], &mut [[0.0; 3]]).expect_err("two in, one out");
    assert_eq!(err, ProfileError::LengthMismatch { input: 2, output: 1 });
    assert_eq!(err.code(), "buffer_length_mismatch");
    assert_eq!(
        to_display.apply_encoded8(&[0, 1, 2], &mut [0; 5]).expect_err("ragged").code(),
        "buffer_length_mismatch"
    );
    assert_eq!(
        to_display.apply_encoded8_rgba(&[0; 6], &mut [0; 8]).expect_err("ragged").code(),
        "buffer_length_mismatch"
    );
    assert_eq!(
        to_press.apply_encoded8(&[0; 3], &mut [0; 8]).expect_err("one in, two out").code(),
        "buffer_length_mismatch"
    );

    // Device to device CMYK is a separation change, not a conversion; a proof needs a CMYK press and RGB either side.
    assert_eq!(Transform::new(&press, &press, options).expect_err("CMYK to CMYK").code(), "profile_space_mismatch");
    for (input, display, proof) in
        [(&working, &display, &display), (&press, &display, &press), (&working, &press, &press)]
    {
        let err = Transform::proofing(input, display, proof, options, Intent::AbsoluteColorimetric, None)
            .expect_err("a proof needs RGB, RGB and CMYK");
        assert_eq!(err.code(), "profile_space_mismatch");
    }
    // A probe measures only its own profile's device values.
    assert_eq!(relative(&working).cmyk8([0; 4]).expect_err("RGB probe").code(), "profile_space_mismatch");
    assert_eq!(relative(&press).rgb_f32([0.0; 3]).expect_err("CMYK probe").code(), "profile_space_mismatch");
    let err = relative(&working).cmyk_f32([0.0; 4]).expect_err("RGB probe");
    assert_eq!(err.to_string(), "expected a cmyk profile, found rgb");
}

#[test]
fn untagged_rgb_is_explicitly_srgb_and_untagged_cmyk_is_refused() {
    let (assumed, provenance) = resolve_rgb_source(None, ImportPolicy::AssumeSrgb).expect("untagged RGB assumes sRGB");
    assert_eq!((provenance, provenance.code()), (Provenance::AssumedSrgb, "assumed_srgb"));
    assert_eq!(assumed.hash().to_string(), format!("sha256:{}", PROFILES[1].sha256));
    // Untagged lands where explicitly tagged sRGB does.
    let tagged = profile(&RgbProfileSpec::ASSUMED_SRGB);
    let working = Profile::working_linear_srgb();
    let options = TransformOptions::default();
    let from_assumed = Transform::new(&assumed, &working, options).expect("assumed to working");
    let from_tagged = Transform::new(&tagged, &working, options).expect("tagged to working");
    for sample in [[0.0f32; 3], [0.25, 0.5, 0.75], [1.0, 0.0, 0.0], [1.0; 3]] {
        assert_eq!(run(&from_assumed, sample), run(&from_tagged, sample));
    }
    // An embedded profile is authoritative, policy notwithstanding.
    let display = display();
    let (chosen, provenance) =
        resolve_rgb_source(Some(Arc::clone(&display)), ImportPolicy::Reject).expect("embedded wins");
    assert_eq!((chosen.hash(), provenance.code()), (display.hash(), "embedded"));
    // A document that refuses unlabelled input gets a refusal, not a default.
    let err = resolve_rgb_source(None, ImportPolicy::Reject).expect_err("rejecting policy");
    assert_eq!(
        (err.code(), err.to_string().as_str()),
        ("profile_space_mismatch", "expected a rgb profile, found none")
    );
    // Untagged CMYK never becomes sRGB, and RGB never stands in for CMYK.
    let err = resolve_cmyk_source(None).expect_err("untagged CMYK");
    assert_eq!((err.code(), err.to_string().as_str()), ("cmyk_profile_required", "CMYK profile required"));
    assert_eq!(resolve_cmyk_source(Some(display)).expect_err("RGB").code(), "profile_space_mismatch");
    let (press, provenance) = resolve_cmyk_source(Some(Profile::synthetic_press())).expect("a CMYK profile");
    assert_eq!((press.space(), provenance), (ColourSpace::Cmyk, Provenance::Embedded));
}

#[test]
fn profiles_and_transforms_are_shared_across_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Profile>();
    assert_send_sync::<Transform>();
    assert_send_sync::<LabProbe>();
    // WebAssembly without threads (decision 0003) cannot spawn one, so the threads run natively only.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let transform = Arc::new(
            Transform::new(&Profile::working_linear_srgb(), &display(), TransformOptions::default())
                .expect("transform"),
        );
        let alone = run(&transform, [0.25, 0.25, 0.75]);
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let transform = Arc::clone(&transform);
                std::thread::spawn(move || run(&transform, [0.25, 0.25, 0.75]))
            })
            .collect();
        for handle in handles {
            assert_eq!(handle.join().expect("the thread finished"), alone);
        }
    }
}
