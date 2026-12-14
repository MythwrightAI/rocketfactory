//! ΔE2000, the linear sRGB working space and the Display P3 matrix, held to Argo's fixtures; and ΔE2000 held to its
//! published test data as well.
//!
//! Argo's numbers came from Little CMS (C); these are this crate's pure-Rust ones, which run unchanged in
//! WebAssembly, where ./check runs this file too. The fixtures are in `argo/mod.rs`, copied from Argo's receipt.

mod argo;

use argo::{FLOAT_DELTA_E, PATCHES};
use rocketfactory_colour::{ICC_D50, Lab, Matrix3, WorkingSpace, delta_e_2000};
use rocketfactory_core::Rgba;

/// How far this crate's ΔE2000 may be from Little CMS's on the same pair. The receipt rounds the Labs and the
/// differences to ten places, so the two agree to rounding or not at all.
const SAME_NUMBER: f64 = 1e-9;

/// How far this crate's measurement of a working colour may be from Little CMS's. Argo's contract allows a float
/// transform 0.25 ([`FLOAT_DELTA_E`]), and this is held fifty times tighter. What difference there is, up to 0.0032,
/// is Little CMS's: a profile stores its matrix in s15.16 fixed point. Rounded so, this crate's matrix measures as
/// Little CMS's did to [`SAME_FIXED_POINT_MEASUREMENT`].
const SAME_MEASUREMENT: f64 = FLOAT_DELTA_E / 50.0;

/// How far the measurement may be with this crate's matrix rounded to s15.16, as Little CMS's profile holds it.
const SAME_FIXED_POINT_MEASUREMENT: f64 = 1e-4;

/// How far a linear Display P3 channel may be from Little CMS's: its s15.16 matrices and its f32 output.
const SAME_CHANNEL: f64 = 1e-4;

#[test]
fn delta_e_2000_gives_little_cms_numbers_on_every_pair_of_argos_receipt() {
    let mut nonzero = 0;
    for patch in &PATCHES {
        for (left, right, want, pair) in [
            (patch.input_lab, patch.working_lab, patch.working_lab_delta_e_2000, "input to working"),
            (patch.cmyk_lab, patch.cmyk_working_lab, patch.cmyk_working_lab_delta_e_2000, "CMYK to working"),
        ] {
            let got = delta_e_2000(left, right);
            assert!((got - want).abs() <= SAME_NUMBER, "{} {pair}: ΔE2000 {got}, Little CMS {want}", patch.name);
            assert!((delta_e_2000(right, left) - want).abs() <= SAME_NUMBER, "{} {pair}, reversed", patch.name);
            nonzero += usize::from(want > 0.0);
        }
    }
    // The CMYK pairs are where the receipt's differences are not zero; every one of them is held.
    assert_eq!(nonzero, PATCHES.len(), "the receipt's non-zero differences");
}

#[test]
fn linear_srgb_measures_as_little_cms_measured_it() {
    let exact = WorkingSpace::LinearSrgb.to_pcs_xyz();
    let fixed_point = Matrix3(exact.0.map(|row| row.map(|c| (c * 65536.0).round() / 65536.0)));
    for patch in &PATCHES {
        let measured = WorkingSpace::LinearSrgb.lab_f64(patch.working_rgb);
        let difference = delta_e_2000(measured, patch.working_lab);
        assert!(
            difference <= SAME_MEASUREMENT,
            "{}: {measured:?} is ΔE2000 {difference} from Little CMS's {:?}",
            patch.name,
            patch.working_lab
        );
        let rounded = Lab::from_xyz(fixed_point.apply(patch.working_rgb), ICC_D50);
        let difference = delta_e_2000(rounded, patch.working_lab);
        assert!(
            difference <= SAME_FIXED_POINT_MEASUREMENT,
            "{}: with the matrix in s15.16, {rounded:?} is ΔE2000 {difference} from Little CMS's {:?}",
            patch.name,
            patch.working_lab
        );
    }
}

#[test]
fn display_p3_is_where_little_cms_put_it() {
    let to_p3 = WorkingSpace::LinearSrgb.matrix_to(WorkingSpace::DisplayP3);
    for patch in &PATCHES {
        let ours = to_p3.apply(patch.working_rgb);
        // Argo's display profile is the P3 primaries with a pure 2.2 power curve; undo it to compare linear light.
        let theirs = patch.display_rgb.map(|c| c.max(0.0).powf(2.2));
        for (channel, (o, t)) in ours.iter().zip(theirs).enumerate() {
            assert!((o - t).abs() <= SAME_CHANNEL, "{} channel {channel}: {ours:?}, Little CMS {theirs:?}", patch.name);
        }
        // And the colour is the same colour, measured in both spaces.
        let difference =
            delta_e_2000(WorkingSpace::DisplayP3.lab_f64(ours), WorkingSpace::LinearSrgb.lab_f64(patch.working_rgb));
        assert!(difference <= 1e-6, "{}: moved to P3 it is ΔE2000 {difference} away", patch.name);
    }
}

#[test]
fn argos_alphas_cross_every_conversion_bit_for_bit() {
    for patch in &PATCHES {
        let [r, g, b] = patch.working_rgb.map(|c| c as f32);
        let colour = Rgba::new(r, g, b, f32::from_bits(patch.alpha_bits));
        for to in WorkingSpace::ALL {
            let moved = WorkingSpace::LinearSrgb.conversion_to(to).apply(colour);
            assert_eq!(moved.a.to_bits(), patch.alpha_bits, "{} into {}", patch.name, to.name());
        }
    }
}

/// The 34 pairs Sharma, Wu and Dalal published with "The CIEDE2000 Color-Difference Formula: Implementation Notes,
/// Supplementary Test Data, and Mathematical Observations" (Color Research and Application 30, 2005), to the four
/// places they give. They reach the cases the receipt does not: hues either side of 180°, a colour with no chroma,
/// and the far corners of L.
const SHARMA: [([f64; 3], [f64; 3], f64); 34] = [
    ([50.0000, 2.6772, -79.7751], [50.0000, 0.0000, -82.7485], 2.0425),
    ([50.0000, 3.1571, -77.2803], [50.0000, 0.0000, -82.7485], 2.8615),
    ([50.0000, 2.8361, -74.0200], [50.0000, 0.0000, -82.7485], 3.4412),
    ([50.0000, -1.3802, -84.2814], [50.0000, 0.0000, -82.7485], 1.0000),
    ([50.0000, -1.1848, -84.8006], [50.0000, 0.0000, -82.7485], 1.0000),
    ([50.0000, -0.9009, -85.5211], [50.0000, 0.0000, -82.7485], 1.0000),
    ([50.0000, 0.0000, 0.0000], [50.0000, -1.0000, 2.0000], 2.3669),
    ([50.0000, -1.0000, 2.0000], [50.0000, 0.0000, 0.0000], 2.3669),
    ([50.0000, 2.4900, -0.0010], [50.0000, -2.4900, 0.0009], 7.1792),
    ([50.0000, 2.4900, -0.0010], [50.0000, -2.4900, 0.0010], 7.1792),
    ([50.0000, 2.4900, -0.0010], [50.0000, -2.4900, 0.0011], 7.2195),
    ([50.0000, 2.4900, -0.0010], [50.0000, -2.4900, 0.0012], 7.2195),
    ([50.0000, -0.0010, 2.4900], [50.0000, 0.0009, -2.4900], 4.8045),
    ([50.0000, -0.0010, 2.4900], [50.0000, 0.0010, -2.4900], 4.8045),
    ([50.0000, -0.0010, 2.4900], [50.0000, 0.0011, -2.4900], 4.7461),
    ([50.0000, 2.5000, 0.0000], [50.0000, 0.0000, -2.5000], 4.3065),
    ([50.0000, 2.5000, 0.0000], [73.0000, 25.0000, -18.0000], 27.1492),
    ([50.0000, 2.5000, 0.0000], [61.0000, -5.0000, 29.0000], 22.8977),
    ([50.0000, 2.5000, 0.0000], [56.0000, -27.0000, -3.0000], 31.9030),
    ([50.0000, 2.5000, 0.0000], [58.0000, 24.0000, 15.0000], 19.4535),
    ([50.0000, 2.5000, 0.0000], [50.0000, 3.1736, 0.5854], 1.0000),
    ([50.0000, 2.5000, 0.0000], [50.0000, 3.2972, 0.0000], 1.0000),
    ([50.0000, 2.5000, 0.0000], [50.0000, 1.8634, 0.5757], 1.0000),
    ([50.0000, 2.5000, 0.0000], [50.0000, 3.2592, 0.3350], 1.0000),
    ([60.2574, -34.0099, 36.2677], [60.4626, -34.1751, 39.4387], 1.2644),
    ([63.0109, -31.0961, -5.8663], [62.8187, -29.7946, -4.0864], 1.2630),
    ([61.2901, 3.7196, -5.3901], [61.4292, 2.2480, -4.9620], 1.8731),
    ([35.0831, -44.1164, 3.7933], [35.0232, -40.0716, 1.5901], 1.8645),
    ([22.7233, 20.0904, -46.6940], [23.0331, 14.9730, -42.5619], 2.0373),
    ([36.4612, 47.8580, 18.3852], [36.2715, 50.5065, 21.2231], 1.4146),
    ([90.8027, -2.0831, 1.4410], [91.1528, -1.6435, 0.0447], 1.4441),
    ([90.9257, -0.5406, -0.9208], [88.6381, -0.8985, -0.7239], 1.5381),
    ([6.7747, -0.2908, -2.4247], [5.8714, -0.0985, -2.2286], 0.6377),
    ([2.0776, 0.0795, -1.1350], [0.9033, -0.0636, -0.5514], 0.9082),
];

#[test]
fn delta_e_2000_meets_its_published_test_data() {
    for (i, (left, right, want)) in SHARMA.iter().enumerate() {
        let got = delta_e_2000(Lab::from(*left), Lab::from(*right));
        assert!((got - want).abs() <= 5e-5, "pair {}: {left:?} {right:?} is {got}, published {want}", i + 1);
        let reversed = delta_e_2000(Lab::from(*right), Lab::from(*left));
        assert!((reversed - got).abs() <= 1e-12, "pair {} is not symmetric: {got} {reversed}", i + 1);
    }
}
