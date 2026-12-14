//! Tone reproduction curves: the ICC parametric curves a matrix-shaper profile is built on.
//!
//! Ported from Argo's `argo-colour` (`synth.rs`, `Trc`), Copyright (c) 2026 The Argo Contributors, MIT OR
//! Apache-2.0. Argo wrote its curves through Little CMS; here they are evaluated and inverted in Rust, by the
//! formulas ICC.1 gives for its `parametricCurveType` and with Little CMS's treatment of values outside 0 to 1, so
//! that the numbers are the ones Argo's fixtures hold. Little CMS is MIT licensed; its notice is in this crate's
//! `LICENSE-LITTLE-CMS`.

use super::fixed::quantise_s15_fixed16;

/// The tone reproduction curve of a matrix-shaper profile, as it is specified.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trc {
    /// A pure power, `Y = X^g`: ICC parametric curve type 0.
    Gamma(f64),
    /// The IEC 61966-2-1 piecewise sRGB curve, written as ICC parametric curve type 3 so the profile stays small and
    /// exact.
    Srgb,
}

impl Trc {
    /// A stable one-line description of the curve, as Argo's fixture receipt records it.
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::Gamma(g) => format!("gamma {g}"),
            Self::Srgb => "iec61966-2-1".to_string(),
        }
    }

    /// The curve as a profile holds it: its parameters rounded to s15.16.
    pub(crate) fn curve(self) -> Curve {
        match self {
            Self::Gamma(g) => Curve::Gamma(quantise_s15_fixed16(g)),
            // Y = (aX + b)^g for X >= d, cX below.
            Self::Srgb => {
                let p = [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045].map(quantise_s15_fixed16);
                Curve::Type3 { g: p[0], a: p[1], b: p[2], c: p[3], d: p[4] }
            }
        }
    }
}

/// Below this, a parameter counts as zero and a gamma as one (Little CMS's `MATRIX_DET_TOLERANCE`).
const TOLERANCE: f64 = 1e-4;

/// An ICC parametric curve with its parameters as a profile stores them (already rounded to s15.16).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Curve {
    /// Type 0: `Y = X^g`.
    Gamma(f64),
    /// Type 3: `Y = (aX + b)^g` for `X >= d`, `Y = cX` below.
    Type3 { g: f64, a: f64, b: f64, c: f64, d: f64 },
}

impl Curve {
    /// The ICC function type.
    pub(crate) const fn icc_type(&self) -> u16 {
        match self {
            Self::Gamma(_) => 0,
            Self::Type3 { .. } => 3,
        }
    }

    /// The parameters in ICC order.
    pub(crate) fn parameters(&self) -> Vec<f64> {
        match *self {
            Self::Gamma(g) => vec![g],
            Self::Type3 { g, a, b, c, d } => vec![g, a, b, c, d],
        }
    }

    /// The curve at `x`. Below 0 a gamma of one is linear and any other gives 0; above 1 the formula runs on.
    pub(crate) fn eval(&self, x: f64) -> f64 {
        match *self {
            Self::Gamma(g) => {
                if x < 0.0 {
                    if (g - 1.0).abs() < TOLERANCE { x } else { 0.0 }
                } else {
                    x.powf(g)
                }
            }
            Self::Type3 { g, a, b, c, d } => {
                if x >= d {
                    let e = a * x + b;
                    if e > 0.0 { e.powf(g) } else { 0.0 }
                } else {
                    x * c
                }
            }
        }
    }

    /// The inverse at `y`, by formula rather than by search, as Little CMS inverts a parametric curve.
    pub(crate) fn eval_inverse(&self, y: f64) -> f64 {
        match *self {
            Self::Gamma(g) => {
                if y < 0.0 {
                    if (g - 1.0).abs() < TOLERANCE { y } else { 0.0 }
                } else if g.abs() < TOLERANCE {
                    f64::INFINITY
                } else {
                    y.powf(1.0 / g)
                }
            }
            Self::Type3 { g, a, b, c, d } => {
                let e = a * d + b;
                let knee = if e < 0.0 { 0.0 } else { e.powf(g) };
                if y >= knee {
                    if g.abs() < TOLERANCE || a.abs() < TOLERANCE { 0.0 } else { (y.powf(1.0 / g) - b) / a }
                } else if c.abs() < TOLERANCE {
                    0.0
                } else {
                    y / c
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_curve_inverts_itself_over_its_domain() {
        for trc in [Trc::Gamma(1.0), Trc::Gamma(2.2), Trc::Srgb] {
            let curve = trc.curve();
            for i in 0..=1000 {
                let x = f64::from(i) / 1000.0;
                let back = curve.eval_inverse(curve.eval(x));
                assert!((back - x).abs() < 1e-9, "{trc:?} at {x}: {back}");
            }
        }
    }

    #[test]
    fn the_srgb_curve_is_the_standards_to_the_profiles_precision() {
        let curve = Trc::Srgb.curve();
        for i in 0..=255 {
            let x = f64::from(i) / 255.0;
            let exact = if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
            assert!((curve.eval(x) - exact).abs() < 2e-5, "{x}");
        }
        assert_eq!(curve.icc_type(), 3);
        assert_eq!(curve.parameters().len(), 5);
    }

    #[test]
    fn outside_the_domain_a_gamma_of_one_runs_on_and_any_other_stops_at_zero() {
        let one = Trc::Gamma(1.0).curve();
        assert_eq!(one.eval(-0.25), -0.25);
        assert_eq!(one.eval_inverse(-0.25), -0.25);
        assert_eq!(one.eval(1.5), 1.5);
        let two = Trc::Gamma(2.2).curve();
        assert_eq!(two.eval(-0.25), 0.0);
        assert_eq!(two.eval_inverse(-0.25), 0.0);
        assert!(two.eval(1.5) > 1.5);
        assert_eq!(Trc::Gamma(2.2).describe(), "gamma 2.2");
        assert_eq!(Trc::Srgb.describe(), "iec61966-2-1");
    }
}
