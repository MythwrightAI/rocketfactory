//! CIE Lab, and the metric colour tolerances are stated in: ΔE2000.
//!
//! Ported from Argo's `argo-colour` (`lab.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0. Argo
//! took ΔE2000 from Little CMS, which is C; here it is written out in Rust from its definition (CIE 142-2001, as
//! Sharma, Wu and Dalal, 2005, state it to be implemented), and held both to their published test data and to the
//! numbers Little CMS gave in Argo's fixtures.
//!
//! Colour correctness is not "the bytes match": two transforms can differ in the last encoded step and be the same
//! colour, and agree to the byte on one patch and be visibly wrong on another. So tolerances are stated in ΔE2000,
//! and this module is how a test or a receipt gets there: [`WorkingSpace::lab`] measures a linear colour in Lab on
//! the ICC's D50 white, as Argo's probe did, and [`delta_e_2000`] compares two.

use core::f64::consts::PI;

use rocketfactory_core::Rgba;

use crate::WorkingSpace;
use crate::matrix::{Matrix3, bradford};

/// The ICC profile connection space's white, D50, as XYZ (ICC.1, and Little CMS's `cmsD50_XYZ`).
pub const ICC_D50: [f64; 3] = [0.9642, 1.0, 0.8249];

/// A CIE Lab value; this crate's are relative to [`ICC_D50`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lab {
    /// Lightness, 0 to 100.
    pub l: f64,
    /// Green (negative) to red (positive).
    pub a: f64,
    /// Blue (negative) to yellow (positive).
    pub b: f64,
}

impl Lab {
    /// The Lab value (L, a, b).
    #[must_use]
    pub const fn new(l: f64, a: f64, b: f64) -> Self {
        Self { l, a, b }
    }

    /// CIE XYZ to Lab, relative to `white` (as XYZ).
    #[must_use]
    pub fn from_xyz(xyz: [f64; 3], white: [f64; 3]) -> Self {
        // CIE 15: ε = (6/29)³ and the linear segment's slope (29/6)²/3.
        const EPSILON: f64 = 216.0 / 24389.0;
        fn f(t: f64) -> f64 {
            if t > EPSILON { t.cbrt() } else { t * 841.0 / 108.0 + 16.0 / 116.0 }
        }
        let (fx, fy, fz) = (f(xyz[0] / white[0]), f(xyz[1] / white[1]), f(xyz[2] / white[2]));
        Self { l: 116.0 * fy - 16.0, a: 500.0 * (fx - fy), b: 200.0 * (fy - fz) }
    }
}

impl From<[f64; 3]> for Lab {
    fn from(v: [f64; 3]) -> Self {
        Self { l: v[0], a: v[1], b: v[2] }
    }
}

impl WorkingSpace {
    /// A linear colour of this space, measured in Lab on the ICC's D50 white: to XYZ, adapted from the space's white
    /// to D50 by Bradford (relative colorimetric, as an ICC profile's colorants are), then to Lab. Alpha is not a
    /// colour channel and is not looked at.
    #[must_use]
    pub fn lab(self, colour: Rgba) -> Lab {
        self.lab_f64([f64::from(colour.r), f64::from(colour.g), f64::from(colour.b)])
    }

    /// [`WorkingSpace::lab`], from `f64` channels.
    #[must_use]
    pub fn lab_f64(self, rgb: [f64; 3]) -> Lab {
        Lab::from_xyz(self.to_pcs_xyz().apply(rgb), ICC_D50)
    }

    /// The matrix taking its linear RGB to XYZ adapted to the ICC's D50 white by Bradford: the colorant matrix a
    /// matrix-shaper ICC profile of this space carries (before the profile rounds it to s15.16).
    #[must_use]
    pub const fn to_pcs_xyz(self) -> Matrix3 {
        bradford(self.white().xyz(), ICC_D50).mul(&self.to_xyz())
    }
}

/// The CIEDE2000 colour difference between `left` and `right`, its three weights (kL, kC, kH) all 1.
///
/// Symmetric, never negative, zero only between equal colours (up to rounding). Where one colour has no chroma, its
/// hue is taken as 0 and the mean hue as the other's, as CIE 142-2001 says.
#[must_use]
pub fn delta_e_2000(left: Lab, right: Lab) -> f64 {
    const POW25_7: f64 = 6_103_515_625.0; // 25⁷
    let degrees = |radians: f64| radians * 180.0 / PI;
    let radians = |degrees: f64| degrees * PI / 180.0;
    let hue = |b: f64, a: f64| {
        if a == 0.0 && b == 0.0 {
            0.0
        } else {
            let h = degrees(b.atan2(a));
            if h < 0.0 { h + 360.0 } else { h }
        }
    };

    let c1 = left.a.hypot(left.b);
    let c2 = right.a.hypot(right.b);
    let c_mean7 = ((c1 + c2) / 2.0).powi(7);
    let g = 0.5 * (1.0 - (c_mean7 / (c_mean7 + POW25_7)).sqrt());
    let (a1, a2) = ((1.0 + g) * left.a, (1.0 + g) * right.a);
    let (c1, c2) = (a1.hypot(left.b), a2.hypot(right.b));
    let (h1, h2) = (hue(left.b, a1), hue(right.b, a2));

    let delta_l = right.l - left.l;
    let delta_c = c2 - c1;
    let chroma_product = c1 * c2;
    let delta_h = if chroma_product == 0.0 {
        0.0
    } else {
        let d = h2 - h1;
        if d > 180.0 {
            d - 360.0
        } else if d < -180.0 {
            d + 360.0
        } else {
            d
        }
    };
    let delta_big_h = 2.0 * chroma_product.sqrt() * (radians(delta_h) / 2.0).sin();

    let l_mean = (left.l + right.l) / 2.0;
    let c_mean = (c1 + c2) / 2.0;
    let h_mean = if chroma_product == 0.0 {
        h1 + h2
    } else if (h1 - h2).abs() <= 180.0 {
        (h1 + h2) / 2.0
    } else if h1 + h2 < 360.0 {
        (h1 + h2 + 360.0) / 2.0
    } else {
        (h1 + h2 - 360.0) / 2.0
    };

    let t = 1.0 - 0.17 * radians(h_mean - 30.0).cos()
        + 0.24 * radians(2.0 * h_mean).cos()
        + 0.32 * radians(3.0 * h_mean + 6.0).cos()
        - 0.20 * radians(4.0 * h_mean - 63.0).cos();
    let delta_theta = 30.0 * (-((h_mean - 275.0) / 25.0).powi(2)).exp();
    let c_mean7 = c_mean.powi(7);
    let r_c = 2.0 * (c_mean7 / (c_mean7 + POW25_7)).sqrt();
    let l50 = (l_mean - 50.0).powi(2);
    let s_l = 1.0 + 0.015 * l50 / (20.0 + l50).sqrt();
    let s_c = 1.0 + 0.045 * c_mean;
    let s_h = 1.0 + 0.015 * c_mean * t;
    let r_t = -(radians(2.0 * delta_theta)).sin() * r_c;

    let (l, c, h) = (delta_l / s_l, delta_c / s_c, delta_big_h / s_h);
    (l * l + c * c + h * h + r_t * c * h).max(0.0).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_and_black_measure_as_white_and_black_in_every_space() {
        for space in WorkingSpace::ALL {
            let white = space.lab(Rgba::WHITE);
            assert!((white.l - 100.0).abs() < 1e-9 && white.a.abs() < 1e-9 && white.b.abs() < 1e-9, "{white:?}");
            assert_eq!(space.lab(Rgba::BLACK), Lab::new(0.0, 0.0, 0.0));
        }
    }

    #[test]
    fn the_same_colour_measures_the_same_in_every_space() {
        let colour = Rgba::new(0.7, 0.3, 0.1, 1.0);
        let reference = WorkingSpace::LinearSrgb.lab(colour);
        for space in WorkingSpace::ALL {
            let moved = WorkingSpace::LinearSrgb.matrix_to(space).apply([0.7, 0.3, 0.1]);
            let measured = space.lab_f64(moved);
            assert!(delta_e_2000(reference, measured) < 1e-5, "{}: {measured:?} vs {reference:?}", space.name());
        }
    }

    #[test]
    fn the_difference_is_symmetric_non_negative_and_zero_only_for_equal_colours() {
        let colours =
            [Lab::new(50.0, 2.5, 0.0), Lab::new(73.0, 25.0, -18.0), Lab::new(0.0, 0.0, 0.0), Lab::new(100.0, 0.0, 0.0)];
        for x in colours {
            assert_eq!(delta_e_2000(x, x), 0.0);
            for y in colours {
                let (xy, yx) = (delta_e_2000(x, y), delta_e_2000(y, x));
                assert!(xy >= 0.0 && (xy - yx).abs() < 1e-12, "{x:?} {y:?}: {xy} {yx}");
                assert!(x == y || xy > 0.0);
            }
        }
    }
}
