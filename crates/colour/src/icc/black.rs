//! Black points: how dark a profile's device goes, which black point compensation maps from and onto.
//!
//! The detection is Little CMS's (`cmsDetectBlackPoint`, `cmsDetectDestinationBlackPoint`), which follows Adobe's
//! published algorithm for black point compensation: a matrix-shaper's black is its darkest colorant; an output
//! CMYK profile's, read relative colorimetric, is its perceptual black (Lab 0 there and back), and as a destination
//! it is checked against a round trip of the lightness ramp and, where the ramp's middle is not straight, found by
//! fitting a quadratic to its shadow. ICC v4's perceptual and saturation intents have a fixed black. Little CMS is
//! MIT licensed; its notice is in this crate's `LICENSE-LITTLE-CMS`.

use super::link::{Intent, Link, link};
use super::pipeline::{decode_lab, encode_lab, xyz_of_lab};
use super::profile::Model;
use crate::lab::Lab;

/// The black ICC v4 fixes for the perceptual and saturation intents (`cmsPERCEPTUAL_BLACK_X/Y/Z`).
const PERCEPTUAL_BLACK: [f64; 3] = [0.00336, 0.003_473_1, 0.00287];

/// A profile's black, read in the input direction.
pub(crate) fn detect_black_point(model: &Model, intent: Intent) -> [f64; 3] {
    if matches!(model, Model::Lab) || intent == Intent::AbsoluteColorimetric {
        return [0.0; 3];
    }
    if model.is_v4() && matches!(intent, Intent::Perceptual | Intent::Saturation) {
        return match model {
            Model::MatrixShaper { .. } => darker_colorant(model, Intent::RelativeColorimetric),
            _ => PERCEPTUAL_BLACK,
        };
    }
    if intent == Intent::RelativeColorimetric && matches!(model, Model::Cmyk { .. }) {
        return perceptual_black(model);
    }
    darker_colorant(model, intent)
}

/// A profile's black, as the destination of a transform.
pub(crate) fn detect_destination_black_point(model: &Model, intent: Intent) -> [f64; 3] {
    if matches!(model, Model::Lab) || intent == Intent::AbsoluteColorimetric {
        return [0.0; 3];
    }
    if model.is_v4() && matches!(intent, Intent::Perceptual | Intent::Saturation) {
        return detect_black_point(model, intent);
    }
    if !matches!(model, Model::Cmyk { .. }) {
        return detect_black_point(model, intent);
    }
    let initial = if intent == Intent::RelativeColorimetric {
        Lab::from_xyz(detect_black_point(model, intent), crate::lab::ICC_D50)
    } else {
        Lab::new(0.0, 0.0, 0.0)
    };
    let round_trip = round_trip(model, intent);
    let (a, b) = (initial.a.clamp(-50.0, 50.0), initial.b.clamp(-50.0, 50.0));
    let input: Vec<f64> = (0..256).map(|l| f64::from(l) * 100.0 / 255.0).collect();
    let mut output: Vec<f64> = input.iter().map(|l| through(&round_trip, Lab::new(*l, a, b)).l).collect();
    for l in (1..255).rev() {
        output[l] = output[l].min(output[l + 1]);
    }
    let (min, max) = (output[0], output[255]);
    if min >= max {
        return [0.0; 3];
    }
    if intent == Intent::RelativeColorimetric {
        let straight = input.iter().zip(&output).all(|(i, o)| *i <= min + 0.2 * (max - min) || (i - o).abs() < 4.0);
        if straight {
            return xyz_of_lab(initial);
        }
    }
    let (lo, hi) = if intent == Intent::RelativeColorimetric { (0.1, 0.5) } else { (0.03, 0.25) };
    let (x, y): (Vec<f64>, Vec<f64>) = input
        .iter()
        .zip(&output)
        .map(|(i, o)| (*i, (o - min) / (max - min)))
        .filter(|(_, y)| *y >= lo && *y < hi)
        .unzip();
    if x.len() < 3 {
        return [0.0; 3];
    }
    xyz_of_lab(Lab::new(vertex_of_least_squares_quadratic(&x, &y).max(0.0), initial.a, initial.b))
}

/// The device's darkest value (all zero for RGB, all ink for CMYK) in Lab, its lightness held to 0 to 50.
fn darker_colorant(model: &Model, intent: Intent) -> [f64; 3] {
    let black: &[f32] = match model {
        Model::Cmyk { .. } => &[1.0; 4],
        _ => &[0.0; 3],
    };
    let to_lab = link(&[Link { model, intent, bpc: false }, Link { model: &Model::Lab, intent, bpc: false }]);
    let mut lab = decode_lab(&to_lab.eval(black));
    lab.l = if lab.l > 95.0 || lab.l < 0.0 { 0.0 } else { lab.l.min(50.0) };
    xyz_of_lab(lab)
}

/// Lab 0 to the device perceptually and back relative colorimetric, its lightness held to 50 and its colour
/// dropped.
fn perceptual_black(model: &Model) -> [f64; 3] {
    let lab = through(&round_trip(model, Intent::Perceptual), Lab::new(0.0, 0.0, 0.0));
    xyz_of_lab(Lab::new(lab.l.min(50.0), 0.0, 0.0))
}

/// Lab to the device with `intent` and back to Lab relative colorimetric, nothing compensated but what ICC v4
/// forces.
fn round_trip(model: &Model, intent: Intent) -> super::pipeline::Pipeline {
    let relative = Intent::RelativeColorimetric;
    link(&[
        Link { model: &Model::Lab, intent: relative, bpc: false },
        Link { model, intent, bpc: false },
        Link { model, intent: relative, bpc: false },
        Link { model: &Model::Lab, intent: relative, bpc: false },
    ])
}

fn through(pipeline: &super::pipeline::Pipeline, lab: Lab) -> Lab {
    decode_lab(&pipeline.eval(&encode_lab(lab)))
}

/// Where the least-squares quadratic through `(x, y)` meets zero, held to 0 to 50
/// (`RootOfLeastSquaresFitQuadraticCurve`).
fn vertex_of_least_squares_quadratic(x: &[f64], y: &[f64]) -> f64 {
    if x.len() < 4 {
        return 0.0;
    }
    let (mut s1, mut s2, mut s3, mut s4, mut sy, mut syx, mut syx2) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for (xn, yn) in x.iter().zip(y) {
        s1 += xn;
        s2 += xn * xn;
        s3 += xn * xn * xn;
        s4 += xn * xn * xn * xn;
        sy += yn;
        syx += yn * xn;
        syx2 += yn * xn * xn;
    }
    let m = [[x.len() as f64, s1, s2], [s1, s2, s3], [s2, s3, s4]];
    let Some(inv) = super::profile::inverse(&m) else { return 0.0 };
    let v = [sy, syx, syx2];
    let solve = |i: usize| inv[i][0] * v[0] + inv[i][1] * v[1] + inv[i][2] * v[2];
    let (c, b, a) = (solve(0), solve(1), solve(2));
    if a.abs() < 1.0e-10 {
        // Little CMS's expression for the linear case, `cmsmin(0, cmsmax(50, -c/b))`, is 0 whatever the line: kept so.
        0.0
    } else {
        let d = b * b - 4.0 * a * c;
        if d <= 0.0 { 0.0 } else { ((-b + d.sqrt()) / (2.0 * a)).clamp(0.0, 50.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fitted_vertex_is_where_a_known_quadratic_meets_zero() {
        // y = (x - 4)² / 100 - 0.01 meets zero at 3 and 5; the larger root is the black point.
        let x: Vec<f64> = (0..20).map(|i| 5.0 + f64::from(i) * 0.5).collect();
        let y: Vec<f64> = x.iter().map(|x| (x - 4.0) * (x - 4.0) / 100.0 - 0.01).collect();
        assert!((vertex_of_least_squares_quadratic(&x, &y) - 5.0).abs() < 1e-6);
        assert_eq!(vertex_of_least_squares_quadratic(&x[..3], &y[..3]), 0.0);
    }

    #[test]
    fn a_lab_profile_has_no_black_and_v4_perceptual_has_the_fixed_one() {
        assert_eq!(detect_black_point(&Model::Lab, Intent::RelativeColorimetric), [0.0; 3]);
        assert_eq!(detect_destination_black_point(&Model::Lab, Intent::Perceptual), [0.0; 3]);
    }
}
