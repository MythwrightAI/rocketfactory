//! The display as a 33³ lookup table onto a display-p3 canvas, and the soft proof with its gamut flag, held to the
//! transforms they sample and to Argo's tolerances.
//!
//! The table is what a GPU samples; [`DisplayLut::sample`] is that lookup on the CPU, and these tests hold it to
//! the transform it stands for, in ΔE2000 on the canvas, with exact filter weights and with the 8-bit weights the
//! coarsest WebGPU filtering may use. ./check runs them natively and as WebAssembly.

use super::argo::{FLOAT_DELTA_E, PATCHES};
use rocketfactory_colour::{
    DISPLAY_LUT_SIZE, DisplayLut, Intent, LabProbe, Profile, RgbProfileSpec, TransferFunction, Transform,
    TransformOptions, WorkingSpace, delta_e_2000,
};

/// How far the lookup may be from the transform it samples. Argo's contract allows a float transform ΔE2000 0.25
/// ([`FLOAT_DELTA_E`]); the table is held to that at its worst and to a twenty-fifth of it on average. Measured over
/// 200,000 colours: at most 0.093 (0.094 with 8-bit filter weights), on average 0.0055.
const WORST: f64 = FLOAT_DELTA_E;
const MEAN: f64 = FLOAT_DELTA_E / 25.0;

/// How far a soft proof's lookup may be from its transform. Coarser than the display's: the press's own tables (9⁴
/// device to Lab, 17³ back) bend where the ink limit and the paper's floor bite, in the deep shadows and just under
/// paper white, and 33 nodes do not follow every bend. Measured over 100,000 colours: at most 0.885, on average
/// 0.086, and 0.54 at the 99th percentile; about one just-noticeable difference at its worst.
const PROOF_WORST: f64 = 1.0;
const PROOF_MEAN: f64 = 0.15;

/// A fixed spread of linear colours: uniform, and cubed so the shadows, where the eye is keenest, are well covered.
fn samples() -> impl Iterator<Item = [f32; 3]> {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    (0..6000).map(move |i| {
        let rgb = [next(), next(), next()];
        if i % 2 == 0 { rgb.map(|x| x * x * x) } else { rgb }
    })
}

fn canvas_transform() -> Transform {
    Transform::new(&Profile::working_linear_srgb(), &Profile::display_p3_canvas(), TransformOptions::default())
        .expect("working to canvas")
}

fn run(transform: &Transform, rgb: [f32; 3]) -> [f32; 3] {
    let mut out = [[0.0f32; 3]; 1];
    transform.apply_rgb_f32(&[rgb], &mut out).expect("the transform runs");
    out[0]
}

fn rgb(v: [f32; 4]) -> [f32; 3] {
    [v[0], v[1], v[2]]
}

#[test]
fn the_nodes_are_the_transform_at_the_nodes() {
    let transform = canvas_transform();
    let lut = DisplayLut::display_p3(&Profile::working_linear_srgb(), TransformOptions::default());
    let n = DISPLAY_LUT_SIZE;
    for (r, g, b) in [(0, 0, 0), (32, 32, 32), (32, 0, 0), (7, 19, 3), (16, 16, 16), (0, 32, 32)] {
        let node = |i: usize| TransferFunction::Srgb.to_linear(i as f32 / (n - 1) as f32);
        let at = [node(r), node(g), node(b)];
        assert_eq!(rgb(lut.node(r, g, b)), run(&transform, at), "node {r} {g} {b}");
        assert_eq!(lut.node(r, g, b)[3], 0.0, "a plain display flags nothing");
        // On a node the lookup is the node, to the shaper's round trip.
        let (sampled, node) = (lut.sample(at), lut.node(r, g, b));
        assert!((0..4).all(|k| (sampled[k] - node[k]).abs() <= 1e-5), "{sampled:?} {node:?}");
    }
    assert_eq!(lut.rgba32f().len(), n * n * n * 4);
}

#[test]
fn the_canvas_is_display_p3_with_the_srgb_curve() {
    // The same colours the first slice's matrices give, encoded with the sRGB curve, to the profile's s15.16: within
    // a 10-bit step, and the same colour measured in either working space.
    let transform = canvas_transform();
    let to_p3 = WorkingSpace::LinearSrgb.conversion_to(WorkingSpace::DisplayP3);
    for colour in samples().take(500).chain([[0.0; 3], [1.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]) {
        let want = to_p3.rgb(colour).map(|c| TransferFunction::Srgb.from_linear(c));
        let got = run(&transform, colour);
        for k in 0..3 {
            assert!((got[k] - want[k]).abs() <= 1.0 / 1023.0, "{colour:?}: {got:?}, matrices {want:?}");
        }
        let shown = got.map(|c| f64::from(TransferFunction::Srgb.to_linear(c)));
        let difference = delta_e_2000(
            WorkingSpace::DisplayP3.lab_f64(shown),
            WorkingSpace::LinearSrgb.lab_f64(colour.map(f64::from)),
        );
        assert!(difference <= 0.01, "{colour:?}: the canvas shows it ΔE2000 {difference} away");
    }
    let white = run(&transform, [1.0; 3]);
    assert!(white.iter().all(|c| (c - 1.0).abs() < 1e-4), "white is white: {white:?}");
    assert_eq!(run(&transform, [0.0; 3]), [0.0; 3]);
    assert_eq!(
        Profile::display_p3_canvas().hash(),
        Profile::matrix_shaper(&RgbProfileSpec::DISPLAY_P3_CANVAS).expect("DISPLAY_P3_CANVAS").hash(),
        "made once, from its specification"
    );
}

#[test]
fn the_lookup_is_the_transform_within_argos_tolerance() {
    let transform = canvas_transform();
    let lut = DisplayLut::display_p3(&Profile::working_linear_srgb(), TransformOptions::default());
    let probe = LabProbe::new(&Profile::display_p3_canvas(), Intent::RelativeColorimetric);
    let measure = |c: [f32; 3]| probe.rgb_f32(c).expect("measure");
    for bits in [None, Some(8)] {
        let (mut worst, mut sum, mut count) = (0.0f64, 0.0, 0);
        for colour in samples() {
            let want = measure(run(&transform, colour));
            let got = match bits {
                None => lut.sample(colour),
                Some(bits) => lut.sample_with_weight_bits(colour, bits),
            };
            let difference = delta_e_2000(want, measure(rgb(got)));
            assert!(difference <= WORST, "{colour:?} ({bits:?}-bit weights): ΔE2000 {difference}");
            worst = worst.max(difference);
            sum += difference;
            count += 1;
        }
        let mean = sum / f64::from(count);
        assert!(mean <= MEAN, "mean ΔE2000 {mean} ({bits:?}-bit weights)");
        assert!(worst > 0.0, "a table that never differs from its transform is not being sampled");
    }
}

#[test]
fn half_float_texels_hold_the_table_to_half_precision() {
    let lut = DisplayLut::display_p3(&Profile::working_linear_srgb(), TransformOptions::default());
    let decode = |h: u16| {
        let (e, m) = (i32::from((h >> 10) & 0x1f), f32::from(h & 0x3ff));
        let magnitude = if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
        if h & 0x8000 == 0 { magnitude } else { -magnitude }
    };
    let (full, half) = (lut.rgba32f(), lut.rgba16f());
    assert_eq!(full.len(), half.len());
    for (f, h) in full.iter().zip(half) {
        // Half an ulp of a half: 2⁻¹¹ relative, or 2⁻²⁵ among the subnormals.
        let bound = (f.abs() * 2f32.powi(-11)).max(2f32.powi(-25));
        assert!((decode(h) - f).abs() <= bound, "{f} became {}", decode(h));
    }
}

#[test]
fn the_soft_proof_shows_the_print_and_flags_what_it_cannot_reach() {
    let working = Profile::working_linear_srgb();
    let press = Profile::synthetic_press();
    let canvas = Profile::display_p3_canvas();
    let options = TransformOptions::default();
    let lut = DisplayLut::soft_proof(&working, &press, options).expect("the soft proof's table");
    let proof = Transform::proofing(&working, &canvas, &press, options, Intent::AbsoluteColorimetric, Some([0, 0, 0]))
        .expect("the proof");
    let unalarmed = Transform::proofing(&working, &canvas, &press, options, Intent::AbsoluteColorimetric, None)
        .expect("the proof without an alarm");
    let n = DISPLAY_LUT_SIZE;
    let node = |i: usize| TransferFunction::Srgb.to_linear(i as f32 / (n - 1) as f32);
    let (mut flagged, mut clear) = (0, 0);
    for b in (0..n).step_by(4) {
        for g in (0..n).step_by(4) {
            for r in (0..n).step_by(4) {
                let at = [node(r), node(g), node(b)];
                let texel = lut.node(r, g, b);
                // The colour is the print's, never an alarm colour baked in; the flag is the gamut check's.
                assert_eq!(rgb(texel), run(&unalarmed, at), "node {r} {g} {b}");
                assert_eq!(texel[3] == 1.0, proof.out_of_gamut(at), "node {r} {g} {b}");
                if texel[3] == 1.0 { flagged += 1 } else { clear += 1 }
            }
        }
    }
    assert!(flagged > 0 && clear > flagged, "{flagged} flagged, {clear} clear");
    // The lookup against the proof it samples, over the spread of colours.
    let probe = LabProbe::new(&canvas, Intent::RelativeColorimetric);
    let measure = |c: [f32; 3]| probe.rgb_f32(c).expect("measure");
    let (mut worst, mut sum, mut count) = (0.0f64, 0.0, 0);
    for colour in samples() {
        let difference = delta_e_2000(measure(rgb(lut.sample(colour))), measure(run(&unalarmed, colour)));
        assert!(difference <= PROOF_WORST, "{colour:?}: ΔE2000 {difference}");
        worst = worst.max(difference);
        sum += difference;
        count += 1;
    }
    assert!(sum / f64::from(count) <= PROOF_MEAN, "mean ΔE2000 {}", sum / f64::from(count));
    assert!(worst > 0.0);
    // Argo's patches, looked up: the print's colour within the same bound, and where the gamut check is sure (the
    // flag at its corners agrees), the flag Argo recorded.
    for patch in &PATCHES {
        let colour = patch.working_rgb.map(|c| c as f32);
        let looked_up = lut.sample(colour);
        let difference = delta_e_2000(
            probe.rgb_f32(rgb(looked_up)).expect("measure"),
            probe.rgb_f32(run(&unalarmed, colour)).expect("measure"),
        );
        assert!(difference <= PROOF_WORST, "{}: ΔE2000 {difference}", patch.name);
        if looked_up[3] == 0.0 || looked_up[3] == 1.0 {
            assert_eq!(looked_up[3] == 1.0, patch.out_of_gamut, "{} flag", patch.name);
        }
    }
    // A plain display is not a proof, and a table needs RGB on both sides.
    assert_eq!(
        DisplayLut::soft_proof(&working, &canvas, options).expect_err("RGB is not a press").code(),
        "profile_space_mismatch"
    );
    let to_press = Transform::new(&working, &press, options).expect("working to press");
    assert_eq!(DisplayLut::new(&to_press).expect_err("CMYK out").code(), "profile_space_mismatch");
}

#[test]
fn the_shader_samples_as_the_oracle_does() {
    // The WGSL lookup's shaper and texel mapping are the oracle's: sRGB encoding with its constants, then the
    // half-texel offset that puts 0 and 1 on the first and last nodes' centres.
    for needle in ["1.055", "1.0 / 2.4", "0.055", "12.92", "0.0031308", "* 32.0 + 0.5) / 33.0", "textureSampleLevel"] {
        assert!(DisplayLut::WGSL.contains(needle), "the shader lacks {needle}");
    }
    assert_eq!(DISPLAY_LUT_SIZE, 33);
}
