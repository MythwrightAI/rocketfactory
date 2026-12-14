//! Linking profiles into a pipeline: each profile's tables in turn, and between them the conversion of the
//! connection space that the rendering intent asks for.
//!
//! The rules are ICC's as Little CMS applies them (`DefaultICCintents`, `ComputeConversion`, `AddConversion`): the
//! first profile is read device to connection space, then each profile in the direction the current space asks;
//! at each profile read towards its device, relative colorimetric connects the spaces as they are, absolute scales
//! by the ratio of the media whites, and black point compensation maps one black point onto the other. Perceptual
//! and saturation on ICC v4 profiles always compensate, and absolute never does. Little CMS is MIT licensed; its
//! notice is in this crate's `LICENSE-LITTLE-CMS`.

use super::black::{detect_black_point, detect_destination_black_point};
use super::clut::Interpolation;
use super::pipeline::{MAX_ENCODEABLE_XYZ, Pipeline, Stage};
use super::profile::{Model, inverse, media_white};
use crate::lab::ICC_D50;

/// ICC rendering intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intent {
    /// Fit the whole gamut, as the profile's maker judged best.
    Perceptual,
    /// Keep every colour in gamut exactly, white on white.
    RelativeColorimetric,
    /// Keep saturation, at the cost of hue and lightness.
    Saturation,
    /// Keep every colour exactly, white included: paper white is shown, not normalised away.
    AbsoluteColorimetric,
}

impl Intent {
    /// Stable identifier, for receipts, cache keys and settings files.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Perceptual => "perceptual",
            Self::RelativeColorimetric => "relative_colorimetric",
            Self::Saturation => "saturation",
            Self::AbsoluteColorimetric => "absolute_colorimetric",
        }
    }

    /// Parse [`Intent::code`]. Unknown text is refused rather than defaulted, so a typo in a settings file cannot
    /// silently change output colour.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        [Self::Perceptual, Self::RelativeColorimetric, Self::Saturation, Self::AbsoluteColorimetric]
            .into_iter()
            .find(|intent| intent.code() == code)
    }
}

/// The space a stage boundary carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Data {
    Rgb,
    Cmyk,
    Xyz,
    Lab,
}

impl Model {
    /// The device side.
    pub(crate) const fn data(&self) -> Data {
        match self {
            Self::MatrixShaper { .. } => Data::Rgb,
            Self::Cmyk { .. } => Data::Cmyk,
            Self::Lab => Data::Lab,
        }
    }

    /// The connection side.
    pub(crate) const fn pcs(&self) -> Data {
        match self {
            Self::MatrixShaper { .. } => Data::Xyz,
            Self::Cmyk { .. } | Self::Lab => Data::Lab,
        }
    }

    /// Device to connection space. Every intent reads the same tables here: a matrix-shaper has one, and this
    /// crate's CMYK profiles offer one characterisation for every intent.
    pub(crate) fn input(&self) -> Pipeline {
        let mut p = Pipeline::new(self.data().channels());
        match self {
            Self::MatrixShaper { colorants, curves } => {
                p.push(Stage::Curves(curves.to_vec()));
                p.push(Stage::Matrix { m: colorants.map(|row| row.map(|c| c / MAX_ENCODEABLE_XYZ)), offset: None });
            }
            Self::Cmyk { a2b, .. } => p.push(Stage::Clut(a2b.clone(), Interpolation::Tetrahedral)),
            Self::Lab => {}
        }
        p
    }

    /// Connection space to device. A table read from Lab is interpolated trilinearly, as Little CMS does.
    pub(crate) fn output(&self) -> Pipeline {
        let mut p = Pipeline::new(self.pcs().channels());
        match self {
            Self::MatrixShaper { colorants, curves } => {
                let Some(inv) = inverse(colorants) else { unreachable!("a profile's colorants are invertible") };
                p.push(Stage::Matrix { m: inv.map(|row| row.map(|c| c * MAX_ENCODEABLE_XYZ)), offset: None });
                p.push(Stage::InverseCurves(curves.to_vec()));
            }
            Self::Cmyk { b2a, .. } => p.push(Stage::Clut(b2a.clone(), Interpolation::Trilinear)),
            Self::Lab => {}
        }
        p
    }

    /// Whether it is ICC v4: every profile this crate makes is.
    pub(crate) const fn is_v4(&self) -> bool {
        true
    }
}

impl Data {
    pub(crate) const fn channels(self) -> usize {
        match self {
            Self::Cmyk => 4,
            _ => 3,
        }
    }
}

/// One profile of a chain, the intent it is read with and whether black points are compensated into it.
#[derive(Clone, Copy)]
pub(crate) struct Link<'a> {
    pub(crate) model: &'a Model,
    pub(crate) intent: Intent,
    pub(crate) bpc: bool,
}

/// A matrix and an offset on XYZ (real XYZ, not encoded).
type Conversion = ([[f64; 3]; 3], [f64; 3]);

const IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The pipeline through `chain`, optimised as Little CMS optimises before it runs.
pub(crate) fn link(chain: &[Link<'_>]) -> Pipeline {
    let mut chain: Vec<Link<'_>> = chain.to_vec();
    for l in &mut chain {
        if matches!(l.intent, Intent::Perceptual | Intent::Saturation) && l.model.is_v4() {
            l.bpc = true;
        }
    }
    let mut current = chain[0].model.data();
    let mut out = Pipeline::new(current.channels());
    for (i, l) in chain.iter().enumerate() {
        let abstract_profile = matches!(l.model, Model::Lab);
        let as_input = !abstract_profile && (i == 0 || !matches!(current, Data::Xyz | Data::Lab));
        if abstract_profile {
            let conversion = if i > 0 { compute_conversion(&chain, i) } else { (IDENTITY, [0.0; 3]) };
            add_conversion(&mut out, current, Data::Lab, conversion);
            out.extend(l.model.input());
            current = Data::Lab;
        } else if as_input {
            out.extend(l.model.input());
            current = l.model.pcs();
        } else {
            add_conversion(&mut out, current, l.model.pcs(), compute_conversion(&chain, i));
            out.extend(l.model.output());
            current = l.model.data();
        }
    }
    out.optimise();
    out
}

/// The conversion into profile `i` from the one before it (`ComputeConversion`).
fn compute_conversion(chain: &[Link<'_>], i: usize) -> Conversion {
    let (previous, this) = (chain[i - 1].model, chain[i]);
    match this.intent {
        // Fully adapted (adaptation state 1): the ratio of the media whites.
        Intent::AbsoluteColorimetric => {
            let (from, to) = (white_of(previous), white_of(this.model));
            ([[from[0] / to[0], 0.0, 0.0], [0.0, from[1] / to[1], 0.0], [0.0, 0.0, from[2] / to[2]]], [0.0; 3])
        }
        _ if this.bpc => {
            let black_in = detect_black_point(previous, this.intent);
            let black_out = detect_destination_black_point(this.model, this.intent);
            if black_in == black_out { (IDENTITY, [0.0; 3]) } else { black_point_compensation(black_in, black_out) }
        }
        _ => (IDENTITY, [0.0; 3]),
    }
}

fn white_of(model: &Model) -> [f64; 3] {
    match model {
        Model::Lab => ICC_D50,
        _ => media_white(),
    }
}

/// The scaling that lands `black_in` on `black_out` and keeps D50 where it is (`ComputeBlackPointCompensation`).
fn black_point_compensation(black_in: [f64; 3], black_out: [f64; 3]) -> Conversion {
    let mut m = IDENTITY;
    let mut offset = [0.0; 3];
    for k in 0..3 {
        let t = black_in[k] - ICC_D50[k];
        m[k][k] = (black_out[k] - ICC_D50[k]) / t;
        offset[k] = -ICC_D50[k] * (black_out[k] - black_in[k]) / t;
    }
    (m, offset)
}

/// Whether a conversion is near enough the identity to be left out (`IsEmptyLayer`).
fn is_empty((m, offset): &Conversion) -> bool {
    let diff: f64 = (0..3).map(|i| (0..3).map(|j| (m[i][j] - IDENTITY[i][j]).abs()).sum::<f64>()).sum::<f64>()
        + offset.iter().map(|o| o.abs()).sum::<f64>();
    diff < 0.002
}

/// The stages taking `from` to `to` through `conversion` (`AddConversion`).
fn add_conversion(out: &mut Pipeline, from: Data, to: Data, conversion: Conversion) {
    let empty = is_empty(&conversion);
    let matrix = || Stage::Matrix { m: conversion.0, offset: Some(conversion.1.map(|o| o / MAX_ENCODEABLE_XYZ)) };
    match (from, to) {
        (Data::Xyz, Data::Xyz) if !empty => out.push(matrix()),
        (Data::Xyz, Data::Lab) => {
            if !empty {
                out.push(matrix());
            }
            out.push(Stage::XyzToLab);
        }
        (Data::Lab, Data::Xyz) => {
            out.push(Stage::LabToXyz);
            if !empty {
                out.push(matrix());
            }
        }
        (Data::Lab, Data::Lab) if !empty => {
            out.push(Stage::LabToXyz);
            out.push(matrix());
            out.push(Stage::XyzToLab);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intents_have_stable_codes() {
        for intent in
            [Intent::Perceptual, Intent::RelativeColorimetric, Intent::Saturation, Intent::AbsoluteColorimetric]
        {
            assert_eq!(Intent::from_code(intent.code()), Some(intent));
        }
        assert_eq!(Intent::from_code("relative"), None);
    }

    #[test]
    fn compensation_lands_black_on_black_and_keeps_white() {
        let (m, offset) = black_point_compensation([0.0; 3], [0.0055, 0.0057, 0.0047]);
        for (k, want) in [0.0055, 0.0057, 0.0047].into_iter().enumerate() {
            assert!((m[k][k] * 0.0 + offset[k] - want).abs() < 1e-15);
            assert!((m[k][k] * ICC_D50[k] + offset[k] - ICC_D50[k]).abs() < 1e-15);
        }
        assert!(is_empty(&(IDENTITY, [0.0; 3])));
        assert!(!is_empty(&(m, offset)));
    }
}
