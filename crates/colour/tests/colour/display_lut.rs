//! The display as a 45³ lookup table onto a display-p3 canvas, and the soft proof with its gamut flag, held to the
//! transforms they sample and to Argo's tolerances, over the working cube and every colour the canvas can show.
//!
//! The table is what a GPU samples; [`DisplayLut::sample`] is that lookup on the CPU, and these tests hold it to
//! the transform it stands for, in ΔE2000 on the canvas, with exact filter weights and with the 8-bit weights the
//! coarsest WebGPU filtering may use. ./check runs them natively and as WebAssembly.

use super::argo::{FLOAT_DELTA_E, PATCHES};
use rocketfactory_colour::{
    D65, DISPLAY_LUT_SIZE, DisplayLut, Intent, LabProbe, Profile, RgbProfileSpec, TransferFunction, Transform,
    TransformOptions, Trc, WorkingSpace, delta_e_2000,
};

/// How far the lookup may be from the transform it samples, inside the working cube. Argo's contract allows a float
/// transform ΔE2000 0.25 ([`FLOAT_DELTA_E`]); the table is held to that at its worst and to a twenty-fifth of it on
/// average. Measured over 200,000 colours: at most 0.093, on average 0.0065 (a 33³ table over the cube alone, as
/// colour M1 first made it: 0.090 and 0.0061).
const WORST: f64 = FLOAT_DELTA_E;
const MEAN: f64 = FLOAT_DELTA_E / 25.0;

/// How far the lookup may be from the transform for the colours only the P3 canvas can show, which a table over the
/// cube alone clipped (by ΔE2000 up to 9.8, 1.6 on average). They lie where a canvas channel crosses 0 and the
/// sRGB curve bends hardest, and are coarser: over 200,000 colours of the canvas's gamut, at most 0.353, on average
/// 0.029; held to half a just-noticeable difference.
const REACH_WORST: f64 = 0.5;
const REACH_MEAN: f64 = 0.05;

/// How far a soft proof's lookup may be from its transform. Coarser than the display's: the press's own tables (9⁴
/// device to Lab, 17³ back) bend where the ink limit and the paper's floor bite, in the deep shadows and just under
/// paper white, and 45 nodes over the canvas's reach do not follow every bend. Measured over 200,000 colours of the
/// cube: at most 1.12, on average 0.059 (a 33³ table over the cube alone: 1.07 and 0.060); over 200,000 of the
/// canvas's gamut, at most 1.18. The bound is set above both with a margin, not at what these tests' 6,000 colours
/// happen to reach: about one just-noticeable difference and a quarter at its worst.
const PROOF_WORST: f64 = 1.25;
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

/// The working value at node `i` of axis `k`: evenly spaced in the odd sRGB encoding, across the table's box.
fn node_at(lut: &DisplayLut, k: usize, i: usize) -> f32 {
    let [lo, hi] = lut.encoded_domain();
    let u = lo[k] + (hi[k] - lo[k]) * i as f32 / (DISPLAY_LUT_SIZE - 1) as f32;
    u.signum() * TransferFunction::Srgb.to_linear(u.abs())
}

/// The canvas's colours, random across its gamut, as working values: what only a P3 display shows among them has a
/// channel below 0 or above 1.
fn canvas_gamut() -> Vec<[f32; 3]> {
    let back =
        Transform::new(&Profile::display_p3_canvas(), &Profile::working_linear_srgb(), TransformOptions::default())
            .expect("canvas to working");
    samples().map(|canvas| run(&back, canvas)).collect()
}

fn inside_cube(colour: [f32; 3]) -> bool {
    colour.iter().all(|c| (0.0..=1.0).contains(c))
}

#[test]
fn the_nodes_are_the_transform_at_the_nodes() {
    let transform = canvas_transform();
    let lut = DisplayLut::display_p3(&Profile::working_linear_srgb(), TransformOptions::default());
    let n = DISPLAY_LUT_SIZE;
    for (r, g, b) in [(0, 0, 0), (44, 44, 44), (44, 0, 0), (7, 19, 3), (22, 22, 22), (0, 44, 44), (30, 30, 30)] {
        let at = [node_at(&lut, 0, r), node_at(&lut, 1, g), node_at(&lut, 2, b)];
        assert_eq!(rgb(lut.node(r, g, b)), run(&transform, at), "node {r} {g} {b}");
        assert_eq!(lut.node(r, g, b)[3], 0.0, "a plain display flags nothing");
        // On a node the lookup is the node held to the canvas, to the shaper's round trip.
        let (sampled, node) = (lut.sample(at), lut.node(r, g, b));
        let shown = node.map(|c| c.clamp(0.0, 1.0));
        assert!((0..4).all(|k| (sampled[k] - shown[k]).abs() <= 1e-5), "{sampled:?} {node:?}");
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
        for colour in samples().filter(|c| inside_cube(*c)) {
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
    assert_eq!(lut.domain(), DisplayLut::display_p3(&working, options).domain(), "the display's reach");
    let (mut flagged, mut clear) = (0, 0);
    for b in (0..n).step_by(4) {
        for g in (0..n).step_by(4) {
            for r in (0..n).step_by(4) {
                let at = [node_at(&lut, 0, r), node_at(&lut, 1, g), node_at(&lut, 2, b)];
                let texel = lut.node(r, g, b);
                // The colour is the print's, never an alarm colour baked in; the flag is the gamut check's.
                assert_eq!(rgb(texel), run(&unalarmed, at), "node {r} {g} {b}");
                assert_eq!(texel[3] == 1.0, proof.out_of_gamut(at), "node {r} {g} {b}");
                if texel[3] == 1.0 { flagged += 1 } else { clear += 1 }
            }
        }
    }
    // Both sides of the press's gamut: most of the box lies beyond the cube, and most of that beyond the press.
    assert!(flagged > clear && clear * 3 > flagged, "{flagged} flagged, {clear} clear");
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
    // Colours only the canvas shows reach the proof too, and each is checked at its own colour as well as at the
    // cube's nearest edge, which is less saturated and which the press may print (rocketfactory-21): the flag is
    // raised for most of them, where the check of the edge was raised for few. Of the table's 91,125 nodes 60,885 lie
    // beyond the cube: 48,077 are flagged, where 10,352 were. Where the flag at the corners agrees it is the check's
    // of that colour, but for a few, where a cell's corners agree and the colour between them does not.
    let (mut beyond, mut flagged_beyond, mut flagged_at_the_edge, mut other) = (0, 0, 0, 0);
    for colour in canvas_gamut().into_iter().filter(|c| !inside_cube(*c)) {
        let looked_up = lut.sample(colour);
        if looked_up[3] == 0.0 || looked_up[3] == 1.0 {
            other += usize::from((looked_up[3] == 1.0) != proof.out_of_gamut(colour));
            beyond += 1;
            flagged_beyond += usize::from(looked_up[3] == 1.0);
            flagged_at_the_edge += usize::from(proof.out_of_gamut(colour.map(|c| c.clamp(0.0, 1.0))));
        }
    }
    assert!(beyond > 100 && flagged_beyond < beyond, "{flagged_beyond} of {beyond} flagged");
    assert!(other * 100 <= beyond, "{other} of {beyond} are flagged other than their check");
    assert!(
        flagged_beyond * 2 > beyond && flagged_at_the_edge * 4 < flagged_beyond,
        "{flagged_beyond} of {beyond} flagged, and {flagged_at_the_edge} as the cube's edge"
    );
    // P3's green, which the press cannot print though it prints sRGB's: flagged on every node around it.
    let back = Transform::new(&canvas, &working, options).expect("canvas to working");
    let green = run(&back, [0.0, 1.0, 0.0]);
    assert_eq!(lut.sample(green)[3], 1.0, "P3's green, {green:?}");
    assert!(!proof.out_of_gamut([0.0, 1.0, 0.0]), "sRGB's green prints");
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
    // half-texel offset that puts the box's corners on the first and last nodes' centres.
    // The shaper made odd, held to the table's box, and the colour held to the canvas after the lookup.
    for needle in [
        "1.055",
        "1.0 / 2.4",
        "0.055",
        "12.92",
        "0.0031308",
        "abs(linear)",
        "sign(linear) * shaped, lo, hi)",
        "(encoded - lo) / (hi - lo) * 44.0 + 0.5) / 45.0",
        "textureSampleLevel",
        "clamp(texel.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), texel.a)",
    ] {
        assert!(DisplayLut::WGSL.contains(needle), "the shader lacks {needle}");
    }
    assert_eq!(DISPLAY_LUT_SIZE, 45);
}

#[test]
fn the_table_covers_the_cube_and_every_colour_the_canvas_can_show() {
    // Linear sRGB: the canvas's cube taken back is P3's primaries in sRGB terms, beyond the cube on every axis.
    let options = TransformOptions::default();
    let lut = DisplayLut::display_p3(&Profile::working_linear_srgb(), options);
    let to_srgb = WorkingSpace::DisplayP3.conversion_to(WorkingSpace::LinearSrgb);
    let (mut lo, mut hi) = ([0.0f32; 3], [1.0f32; 3]);
    for corner in 0..8 {
        let at = to_srgb.rgb([corner & 1, (corner >> 1) & 1, (corner >> 2) & 1].map(|bit| bit as f32));
        for k in 0..3 {
            lo[k] = lo[k].min(at[k]);
            hi[k] = hi[k].max(at[k]);
        }
    }
    let [low, high] = lut.domain();
    for k in 0..3 {
        // The profiles' s15.16 matrices against the first slice's, to a thousandth.
        assert!((low[k] - lo[k]).abs() <= 1e-3 && (high[k] - hi[k]).abs() <= 1e-3, "{low:?} {high:?}: {lo:?} {hi:?}");
        assert!(low[k] < -0.04 && high[k] > 1.04, "axis {k} reaches past the cube: {low:?} {high:?}");
    }
    assert!((low[0] + 0.225).abs() < 1e-3 && (high[0] - 1.225).abs() < 1e-3, "P3's green and red in sRGB's red");
    // A working space wider than the canvas: the cube, as a table over the cube alone is, but for the thousandth P3's
    // blue lies beyond Rec.2020's at the same luminance.
    let rec2020 = Profile::matrix_shaper(&RgbProfileSpec {
        description: "linear Rec.2020, for a test",
        copyright: "Public domain (CC0 1.0).",
        white: D65,
        primaries: WorkingSpace::Rec2020.primaries(),
        trc: Trc::Gamma(1.0),
    })
    .expect("linear Rec.2020");
    let [low, high] = DisplayLut::display_p3(&rec2020, options).domain();
    assert!(low.iter().all(|c| c.abs() <= 2e-3) && high.iter().all(|c| (c - 1.0).abs() <= 2e-3), "{low:?} {high:?}");
    let to_canvas = Transform::new(&Profile::working_linear_srgb(), &Profile::display_p3_canvas(), options)
        .expect("working to canvas");
    let cube = DisplayLut::new(&to_canvas).expect("the cube's table");
    let [low, high] = cube.domain();
    assert!(low == [0.0; 3] && high.iter().all(|c| (c - 1.0).abs() <= 1e-6), "{low:?} {high:?}");
}

#[test]
fn colours_only_the_p3_canvas_can_show_reach_it() {
    let transform = canvas_transform();
    let lut = DisplayLut::display_p3(&Profile::working_linear_srgb(), TransformOptions::default());
    let cube = DisplayLut::new(&transform).expect("a table over the cube alone");
    let probe = LabProbe::new(&Profile::display_p3_canvas(), Intent::RelativeColorimetric);
    let measure = |c: [f32; 3]| probe.rgb_f32(c).expect("measure");
    let (mut worst, mut sum, mut count, mut clipped) = (0.0f64, 0.0, 0, 0.0f64);
    for colour in canvas_gamut().into_iter().filter(|c| !inside_cube(*c)) {
        let want = measure(run(&transform, colour));
        for bits in [None, Some(8)] {
            let got = match bits {
                None => lut.sample(colour),
                Some(bits) => lut.sample_with_weight_bits(colour, bits),
            };
            let difference = delta_e_2000(want, measure(rgb(got)));
            assert!(difference <= REACH_WORST, "{colour:?} ({bits:?}-bit weights): ΔE2000 {difference}");
            worst = worst.max(difference);
            sum += difference;
            count += 1;
        }
        clipped = clipped.max(delta_e_2000(want, measure(rgb(cube.sample(colour)))));
    }
    assert!(count > 1000, "{count} colours beyond sRGB");
    assert!(sum / f64::from(count) <= REACH_MEAN, "mean ΔE2000 {}", sum / f64::from(count));
    assert!(worst > 0.0);
    assert!(clipped > 3.0, "a table over the cube alone clips them: ΔE2000 {clipped} at most");
    // P3's own primaries and secondaries, each to its place on the canvas.
    let back =
        Transform::new(&Profile::display_p3_canvas(), &Profile::working_linear_srgb(), TransformOptions::default())
            .expect("canvas to working");
    for corner in 1..8 {
        let canvas = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1].map(|bit| bit as f32);
        let shown = rgb(lut.sample(run(&back, canvas)));
        assert!((0..3).all(|k| (shown[k] - canvas[k]).abs() <= 2e-3), "{canvas:?} shown as {shown:?}");
    }
}

#[test]
fn beyond_the_box_a_value_is_held_and_the_canvas_clips() {
    let lut = DisplayLut::display_p3(&Profile::working_linear_srgb(), TransformOptions::default());
    let [low, high] = lut.domain();
    let white = rgb(lut.sample([4.0; 3]));
    assert!(white.iter().all(|c| *c == 1.0), "four times white is white: {white:?}");
    assert_eq!(rgb(lut.sample([-1.0; 3])), [0.0; 3], "below black is black");
    let to_srgb = WorkingSpace::Rec2020.conversion_to(WorkingSpace::LinearSrgb);
    for colour in samples() {
        // Wild values: brighter than white, Rec.2020's gamut, and below black; each shown as the box's edge is.
        let wild = to_srgb.rgb(colour.map(|c| c * 6.0 - 1.0));
        let held: [f32; 3] = std::array::from_fn(|k| wild[k].clamp(low[k], high[k]));
        let (shown, at_edge) = (lut.sample(wild), lut.sample(held));
        assert!(shown[..3].iter().all(|c| (0.0..=1.0).contains(c)), "{wild:?} shown as {shown:?}");
        assert!((0..4).all(|k| (shown[k] - at_edge[k]).abs() <= 1e-6), "{wild:?}: {shown:?}, held {at_edge:?}");
    }
}
