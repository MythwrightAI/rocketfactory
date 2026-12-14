//! The 16-bit image path held to the crate's numbers: [`Convert16`] to the values path between working spaces, and
//! [`Transform::apply_rgba16`] to the float pipeline, each channel the same word or the one next to it, natively and
//! in WebAssembly (./check runs this file in both).

use std::sync::Arc;

use rocketfactory_colour::{
    Convert16, Intent, Profile, ProfileError, RgbProfileSpec, TransferFunction, Transform, TransformOptions,
    WorkingSpace, assumed_srgb,
};

/// How far a tabled channel may be from the values path's, in words.
const ONE_STEP: u16 = 1;

/// The brief's integer hash.
fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// The colours each path is checked on: every 7th grey, each channel ramped every 7th word with the others hashed,
/// and hashed colours, about 56,000 in all.
fn colours() -> Vec<[u16; 3]> {
    let mut colours = Vec::new();
    for w in (0..=65535u32).step_by(7).chain([65535]) {
        let w = w as u16;
        let h = hash32(u32::from(w));
        let (a, b) = (h as u16, (h >> 16) as u16);
        colours.extend([[w, w, w], [w, a, b], [a, w, b], [a, b, w]]);
    }
    for i in 0..18_000u32 {
        let (h1, h2) = (hash32(2 * i), hash32(2 * i + 1));
        colours.push([h1 as u16, (h1 >> 16) as u16, h2 as u16]);
    }
    colours
}

/// The largest difference between `got` and `want` over `colours`, and how many channels differ at all.
fn compare(
    colours: &[[u16; 3]],
    got: impl Fn([u16; 3]) -> [u16; 3],
    want: impl Fn([u16; 3]) -> [u16; 3],
) -> (u16, usize) {
    let (mut largest, mut differ) = (0, 0);
    for &colour in colours {
        for (g, w) in got(colour).into_iter().zip(want(colour)) {
            largest = largest.max(g.abs_diff(w));
            differ += usize::from(g != w);
        }
    }
    (largest, differ)
}

#[test]
fn convert16_is_the_values_path_to_a_word_for_every_pair_of_transfer_functions() {
    let colours = colours();
    let spaces = [
        (WorkingSpace::LinearSrgb, WorkingSpace::DisplayP3),
        (WorkingSpace::DisplayP3, WorkingSpace::LinearSrgb),
        (WorkingSpace::Rec2020, WorkingSpace::AcesCg),
        (WorkingSpace::AcesCg, WorkingSpace::Rec2020),
    ];
    for (i, source) in TransferFunction::ALL.into_iter().enumerate() {
        for (j, target) in TransferFunction::ALL.into_iter().enumerate() {
            let (from, to) = spaces[(i + j) % spaces.len()];
            let convert = Convert16::new(source, from, to, target);
            let (largest, differ) = compare(&colours, |c| convert.rgb16(c), |c| convert.rgb16_exact(c));
            let what = format!("{} {} to {} {}", source.name(), from.name(), to.name(), target.name());
            assert!(largest <= ONE_STEP, "{what}: {largest} words from the values path");
            // A word's difference is a rounding of a value within a quarter step of a half: at most one channel in
            // fifty (1.25% at worst, measured).
            assert!(differ * 50 <= colours.len() * 3, "{what}: {differ} channels of {} differ", colours.len() * 3);
        }
    }
}

#[test]
fn convert16_copies_alpha_and_refuses_buffers_of_different_lengths() {
    let convert = Convert16::new(
        TransferFunction::Srgb,
        WorkingSpace::LinearSrgb,
        WorkingSpace::DisplayP3,
        TransferFunction::Srgb,
    );
    let src = [[65535, 0, 0, 0], [0, 32768, 65535, 1], [1, 2, 3, 65535], [9, 9, 9, 32768]];
    let mut dst = [[7u16; 4]; 4];
    convert.apply_rgba16(&src, &mut dst).expect("as many pixels");
    for (out, pixel) in dst.iter().zip(&src) {
        assert_eq!(out[3], pixel[3]);
        assert_eq!(out[..3], convert.rgb16([pixel[0], pixel[1], pixel[2]]));
    }
    // sRGB red is inside P3: no longer full red, and mostly red.
    assert!(dst[0][0] < 65535 && dst[0][0] > dst[0][1] && dst[0][1] > dst[0][2], "{:?}", dst[0]);
    let mut short = [[7u16; 4]; 3];
    let refused = convert.apply_rgba16(&src, &mut short).expect_err("fewer pixels out");
    assert_eq!(refused.code(), "buffer_length_mismatch");
    assert_eq!(short, [[7u16; 4]; 3], "nothing is written when refused");
}

fn profile(spec: &RgbProfileSpec) -> Arc<Profile> {
    Arc::new(Profile::matrix_shaper(spec).expect(spec.description))
}

/// `transform`'s 16-bit path on one colour.
fn rgb16(transform: &Transform, rgb: [u16; 3]) -> [u16; 3] {
    let mut out = [[0u16; 4]];
    transform.apply_rgba16(&[[rgb[0], rgb[1], rgb[2], 65535]], &mut out).expect("RGB to RGB");
    [out[0][0], out[0][1], out[0][2]]
}

#[test]
fn a_matrix_shaper_transform_through_tables_is_its_float_pipeline_to_a_word() {
    let colours = colours();
    let (srgb, canvas) = (assumed_srgb(), Profile::display_p3_canvas());
    let (gamma22, display) = (profile(&RgbProfileSpec::INPUT_RGB_GAMMA22), profile(&RgbProfileSpec::DISPLAY_RGB_P3));
    let working = Profile::working_linear_srgb();
    let relative = TransformOptions::new(Intent::RelativeColorimetric, false);
    let cases = [
        ("sRGB to the display-p3 canvas", &srgb, &canvas, relative),
        ("sRGB to the canvas, with BPC", &srgb, &canvas, TransformOptions::default()),
        ("sRGB to the canvas, perceptual", &srgb, &canvas, TransformOptions::new(Intent::Perceptual, true)),
        ("gamma 2.2 to the P3 display (gamma 2.2)", &gamma22, &display, relative),
        ("the working space to the P3 display", &working, &display, TransformOptions::default()),
        ("the P3 display to the working space", &display, &working, relative),
        ("the canvas to sRGB", &canvas, &srgb, relative),
        ("sRGB to itself", &srgb, &srgb, relative),
    ];
    for (what, input, output, options) in cases {
        let transform = Transform::new(input, output, options).expect(what);
        let exact = |c| transform.rgb16_exact(c).expect("RGB to RGB");
        let (largest, differ) = compare(&colours, |c| rgb16(&transform, c), exact);
        assert!(largest <= ONE_STEP, "{what}: {largest} words from the float pipeline");
        assert!(differ * 50 <= colours.len() * 3, "{what}: {differ} channels of {} differ", colours.len() * 3);
    }
}

#[test]
fn a_transform_the_tables_do_not_cover_runs_its_pipeline_and_alpha_is_copied() {
    let (working, display, press) =
        (Profile::working_linear_srgb(), profile(&RgbProfileSpec::DISPLAY_RGB_P3), Profile::synthetic_press());
    let proof = Transform::proofing(
        &working,
        &display,
        &press,
        TransformOptions::default(),
        Intent::RelativeColorimetric,
        Some([65535, 0, 65535]),
    )
    .expect("the proof builds");
    let colours = &colours()[..4000];
    let src: Vec<[u16; 4]> = colours.iter().map(|c| [c[0], c[1], c[2], c[0] ^ c[2]]).collect();
    let mut dst = vec![[0u16; 4]; src.len()];
    proof.apply_rgba16(&src, &mut dst).expect("RGB to RGB");
    for (out, pixel) in dst.iter().zip(&src) {
        assert_eq!(out[..3], proof.rgb16_exact([pixel[0], pixel[1], pixel[2]]).expect("RGB to RGB"));
        assert_eq!(out[3], pixel[3]);
    }
    let to_press = Transform::new(&working, &press, TransformOptions::default()).expect("working to press");
    let refused: ProfileError = to_press.apply_rgba16(&src, &mut dst).expect_err("RGB to CMYK has no RGBA16 path");
    assert_eq!(refused.code(), "profile_space_mismatch");
    assert_eq!(to_press.rgb16_exact([0; 3]).expect_err("nor one colour").code(), "profile_space_mismatch");
    let to_display = Transform::new(&working, &display, TransformOptions::default()).expect("working to display");
    let refused = to_display.apply_rgba16(&src, &mut dst[1..]).expect_err("fewer pixels out");
    assert_eq!(refused.code(), "buffer_length_mismatch");
}
