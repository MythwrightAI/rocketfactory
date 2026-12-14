//! Profiles: what a device's values mean, the errors that refuse a use of one, and the profiles this crate makes.
//!
//! Ported from Argo's `argo-colour` (`profile.rs` and `synth.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR
//! Apache-2.0. Argo parsed profile bytes through Little CMS and kept the bytes. Here a profile is made in code, from
//! a specification, and its bytes are written from it: reading a profile from a file is a parser, which waits for
//! the fuzzing tool (AGENTS.md, Security). Argo's error codes are kept for every refusal that can happen without a
//! parser; the parsing ones (`profile_empty`, `profile_corrupt` and the rest) come with the parser. One code is
//! rocketfactory's own: `profile_spec_invalid`, for a specification that makes no profile, which Argo never met
//! because its specifications were all its own constants.

use std::fmt;
use std::sync::{Arc, OnceLock};

use rocketfactory_core::ContentHash;

use super::clut::Clut16;
use super::curve::{Curve, Trc};
use super::fixed::{fits_s15_fixed16, quantise_s15_fixed16};
use super::write::{self, Body, Header};
use crate::lab::ICC_D50;
use crate::matrix::Chromaticity;
use crate::space::D65;

/// The device space of a profile, as its callers reason about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColourSpace {
    /// Three channels: red, green, blue.
    Rgb,
    /// Four channels of ink: cyan, magenta, yellow, black.
    Cmyk,
}

impl ColourSpace {
    /// Colour components, not counting alpha (which never enters a transform).
    #[must_use]
    pub const fn components(self) -> usize {
        match self {
            Self::Rgb => 3,
            Self::Cmyk => 4,
        }
    }

    /// Its stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rgb => "rgb",
            Self::Cmyk => "cmyk",
        }
    }
}

/// Why a use of a profile was refused.
///
/// The `code()` of each variant is stable, Argo's: callers that surface a diagnostic, and tests that assert one,
/// match on the code. The `Display` text is for people and may be reworded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileError {
    /// The profile is valid, but not in the space this use needs.
    SpaceMismatch {
        /// The space the use needs.
        expected: ColourSpace,
        /// The space the profile is in, or `None` where there is no profile at all.
        found: Option<ColourSpace>,
    },
    /// A required profile was not supplied. Untagged CMYK is the named case: it never silently becomes sRGB.
    CmykProfileRequired,
    /// Source and destination buffers disagree about how many pixels there are.
    LengthMismatch {
        /// Pixels (or bytes, where the buffer is ragged) in.
        input: usize,
        /// Pixels (or bytes) out.
        output: usize,
    },
    /// A matrix-shaper specification makes no profile: its numbers are not colours, or they make matrices a profile
    /// cannot hold.
    SpecInvalid(SpecFault),
}

/// What is wrong with an [`RgbProfileSpec`] that [`Profile::matrix_shaper`] refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpecFault {
    /// The white is not a chromaticity (x and y finite, x at least 0, y above 0, x + y at most 1), or it is one no
    /// eye adapts to (a cone of Bradford's sees none of it).
    White,
    /// A primary is not a chromaticity: 0 is red, 1 green, 2 blue.
    Primary(usize),
    /// The primaries are collinear, or near enough: they span no gamut.
    Primaries,
    /// The gamma is not a finite power above zero that a profile's s15.16 holds and that can be inverted.
    Gamma,
    /// The adaptation or the colorants come out beyond what a profile's s15.16 numbers hold, or the colorants as
    /// stored cannot be inverted (so nothing could be converted into the profile).
    Unrepresentable,
}

impl fmt::Display for SpecFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::White => f.write_str("the white is not a chromaticity a profile can adapt from"),
            Self::Primary(i) => {
                let name = ["red", "green", "blue"].get(*i).copied().unwrap_or("a");
                write!(f, "the {name} primary is not a chromaticity")
            }
            Self::Primaries => f.write_str("the primaries are degenerate: they span no gamut"),
            Self::Gamma => f.write_str("the gamma is not a positive power a profile can hold"),
            Self::Unrepresentable => f.write_str("its matrices do not fit a profile's numbers"),
        }
    }
}

impl ProfileError {
    /// The stable diagnostic code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::SpaceMismatch { .. } => "profile_space_mismatch",
            Self::CmykProfileRequired => "cmyk_profile_required",
            Self::LengthMismatch { .. } => "buffer_length_mismatch",
            Self::SpecInvalid(_) => "profile_spec_invalid",
        }
    }
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SpaceMismatch { expected, found: Some(found) } => {
                write!(f, "expected a {} profile, found {}", expected.name(), found.name())
            }
            Self::SpaceMismatch { expected, found: None } => {
                write!(f, "expected a {} profile, found none", expected.name())
            }
            Self::CmykProfileRequired => f.write_str("CMYK profile required"),
            Self::LengthMismatch { input, output } => write!(f, "input holds {input} pixels but output holds {output}"),
            Self::SpecInvalid(fault) => write!(f, "invalid profile specification: {fault}"),
        }
    }
}

impl std::error::Error for ProfileError {}

/// What the profile's numbers are, as a reader of its bytes would have them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Model {
    /// RGB through three curves and a matrix onto XYZ: a display profile (`mntr`), connection space XYZ.
    MatrixShaper {
        /// Columns red, green and blue; rows X, Y and Z, on D50 (as `rXYZ`, `gXYZ`, `bXYZ` hold them).
        colorants: [[f64; 3]; 3],
        /// The curve on each channel.
        curves: [Curve; 3],
    },
    /// CMYK through 16-bit tables onto Lab: an output profile (`prtr`), connection space Lab, one characterisation
    /// offered for every intent.
    Cmyk {
        /// Device to Lab (`A2B0`): four inputs, three outputs.
        a2b: Arc<Clut16>,
        /// Lab to device (`B2A0`): three inputs, four outputs.
        b2a: Arc<Clut16>,
    },
    /// The Lab identity Little CMS measures with (`cmsCreateLab4Profile`): an abstract profile, Lab both sides. It
    /// is never a [`Profile`]: it has no bytes.
    Lab,
}

/// The white a profile's media is: D50 as an `XYZType` stores it, for every profile this crate makes (ICC v4 writes
/// the connection space's white there and keeps the adaptation in `chad`).
pub(crate) fn media_white() -> [f64; 3] {
    ICC_D50.map(quantise_s15_fixed16)
}

/// A profile: what its device values mean, its bytes, and their hash.
///
/// Plain data, `Send + Sync`, to share in an `Arc` and key a cache by [`Profile::hash`].
#[derive(Clone, PartialEq)]
pub struct Profile {
    model: Model,
    space: ColourSpace,
    bytes: Arc<[u8]>,
    hash: ContentHash,
}

impl fmt::Debug for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Profile")
            .field("space", &self.space)
            .field("bytes", &self.bytes.len())
            .field("hash", &self.hash)
            .finish()
    }
}

impl Profile {
    fn new(model: Model, space: ColourSpace, bytes: Vec<u8>) -> Self {
        let hash = ContentHash::of(&bytes);
        Self { model, space, bytes: bytes.into(), hash }
    }

    /// A matrix-shaper RGB profile made from `spec`: an ICC v4.4 display profile whose bytes are those Little CMS
    /// writes for it (`cmsCreateRGBProfile`, then Argo's description and copyright).
    ///
    /// # Errors
    ///
    /// `profile_spec_invalid` ([`ProfileError::SpecInvalid`]) for a specification that makes no profile, its
    /// [`SpecFault`] saying why. Nothing is written for it, and nothing panics.
    pub fn matrix_shaper(spec: &RgbProfileSpec) -> Result<Self, ProfileError> {
        validate(spec).map_err(ProfileError::SpecInvalid)?;
        let chad = adaptation_to_d50(spec.white).map_err(ProfileError::SpecInvalid)?;
        let colorants = colorants_on_d50(spec.white, spec.primaries, &chad).map_err(ProfileError::SpecInvalid)?;
        let curve = spec.trc.curve();
        let header = Header { version: 0x0440_0000, class: *b"mntr", space: *b"RGB ", pcs: *b"XYZ ", intent: 0 };
        let column = |j: usize| [colorants[0][j], colorants[1][j], colorants[2][j]];
        let bytes = write::profile(
            &header,
            &[
                (*b"desc", Body::Data(write::mluc(spec.description))),
                (*b"cprt", Body::Data(write::mluc(spec.copyright))),
                (*b"wtpt", Body::Data(write::xyz(ICC_D50))),
                (*b"chad", Body::Data(write::sf32(&chad))),
                (*b"rXYZ", Body::Data(write::xyz(column(0)))),
                (*b"bXYZ", Body::Data(write::xyz(column(2)))),
                (*b"gXYZ", Body::Data(write::xyz(column(1)))),
                (*b"rTRC", Body::Data(write::para(&curve))),
                (*b"gTRC", Body::Link(7)),
                (*b"bTRC", Body::Link(7)),
                (*b"chrm", Body::Data(write::chrm(&spec.primaries))),
            ],
        );
        let colorants = colorants.map(|row| row.map(quantise_s15_fixed16));
        Ok(Self::new(Model::MatrixShaper { colorants, curves: [curve; 3] }, ColourSpace::Rgb, bytes))
    }

    /// A matrix-shaper profile from one of this crate's own constant specifications, which the tests hold valid.
    pub(crate) fn of_constant(spec: &RgbProfileSpec) -> Self {
        let Ok(profile) = Self::matrix_shaper(spec) else {
            unreachable!("{} is a valid specification", spec.description)
        };
        profile
    }

    /// A CMYK output profile of two tables, written as Little CMS writes an ICC v4.3 output profile: `A2B0` and
    /// `B2A0` as `lutAToBType` and `lutBToAType` between identity curves, the other intents linked to them.
    pub(crate) fn cmyk(description: &str, copyright: &str, a2b: Clut16, b2a: Clut16) -> Self {
        let header = Header { version: 0x0430_0000, class: *b"prtr", space: *b"CMYK", pcs: *b"Lab ", intent: 1 };
        let bytes = write::profile(
            &header,
            &[
                (*b"wtpt", Body::Data(write::xyz(ICC_D50))),
                (*b"desc", Body::Data(write::mluc(description))),
                (*b"cprt", Body::Data(write::mluc(copyright))),
                (*b"A2B0", Body::Data(write::lut_ab(b"mAB ", &a2b))),
                (*b"B2A0", Body::Data(write::lut_ab(b"mBA ", &b2a))),
                (*b"A2B1", Body::Link(3)),
                (*b"A2B2", Body::Link(3)),
                (*b"B2A1", Body::Link(4)),
                (*b"B2A2", Body::Link(4)),
            ],
        );
        Self::new(Model::Cmyk { a2b: Arc::new(a2b), b2a: Arc::new(b2a) }, ColourSpace::Cmyk, bytes)
    }

    /// The document working space: linear light on the sRGB primaries, D65 (Argo's first rule). Made once and
    /// shared, because every import and every presentation names it.
    #[must_use]
    pub fn working_linear_srgb() -> Arc<Self> {
        static WORKING: OnceLock<Arc<Profile>> = OnceLock::new();
        Arc::clone(WORKING.get_or_init(|| Arc::new(Self::of_constant(&RgbProfileSpec::WORKING_LINEAR_SRGB))))
    }

    /// The display-p3 canvas: the Display P3 primaries with the sRGB transfer function, D65, as a browser's
    /// `display-p3` canvas holds its values.
    #[must_use]
    pub fn display_p3_canvas() -> Arc<Self> {
        static CANVAS: OnceLock<Arc<Profile>> = OnceLock::new();
        Arc::clone(CANVAS.get_or_init(|| Arc::new(Self::of_constant(&RgbProfileSpec::DISPLAY_P3_CANVAS))))
    }

    /// The ICC bytes, to embed in an export.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The SHA-256 of [`Profile::bytes`]: the identity a transform cache keys on.
    #[must_use]
    pub const fn hash(&self) -> ContentHash {
        self.hash
    }

    /// The device space.
    #[must_use]
    pub const fn space(&self) -> ColourSpace {
        self.space
    }

    /// Device channels, not counting alpha.
    #[must_use]
    pub const fn channels(&self) -> usize {
        self.space.components()
    }

    pub(crate) const fn model(&self) -> &Model {
        &self.model
    }

    /// Refuse this profile unless it is in `expected`.
    pub(crate) fn require(&self, expected: ColourSpace) -> Result<(), ProfileError> {
        if self.space == expected {
            Ok(())
        } else {
            Err(ProfileError::SpaceMismatch { expected, found: Some(self.space) })
        }
    }
}

/// Everything that decides a matrix-shaper RGB profile's bytes. Argo's receipt records each, so a reviewer can
/// rebuild the profile from it and compare hashes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RgbProfileSpec {
    /// Written to `desc`.
    pub description: &'static str,
    /// Written to `cprt`: the profile carries its own licence, which is what makes it redistributable.
    pub copyright: &'static str,
    /// The white, as a chromaticity.
    pub white: Chromaticity,
    /// Red, green and blue.
    pub primaries: [Chromaticity; 3],
    /// The curve on all three channels.
    pub trc: Trc,
}

const SRGB_PRIMARIES: [Chromaticity; 3] =
    [Chromaticity::new(0.64, 0.33), Chromaticity::new(0.30, 0.60), Chromaticity::new(0.15, 0.06)];
const P3_PRIMARIES: [Chromaticity; 3] =
    [Chromaticity::new(0.68, 0.32), Chromaticity::new(0.265, 0.69), Chromaticity::new(0.15, 0.06)];
const SRGB_CC0: &str = "Generated by Argo from the published IEC 61966-2-1 sRGB chromaticities. Public domain (CC0 \
                        1.0); no third-party profile data is included.";

impl RgbProfileSpec {
    /// The document working space: linear, because compositing is.
    pub const WORKING_LINEAR_SRGB: Self = Self {
        description: "Argo linear sRGB working space",
        copyright: SRGB_CC0,
        white: D65,
        primaries: SRGB_PRIMARIES,
        trc: Trc::Gamma(1.0),
    };

    /// A tagged input profile: the sRGB gamut with a plain 2.2 power, so transforms through it are visibly not the
    /// identity.
    pub const INPUT_RGB_GAMMA22: Self = Self {
        description: "Argo generated sRGB-primaries gamma 2.2 input profile",
        copyright: SRGB_CC0,
        white: D65,
        primaries: SRGB_PRIMARIES,
        trc: Trc::Gamma(2.2),
    };

    /// The profile untagged RGB is assumed to be in, explicitly: the import policy names it and the provenance
    /// records `assumed_srgb`.
    pub const ASSUMED_SRGB: Self = Self {
        description: "Argo generated IEC 61966-2-1 sRGB profile",
        copyright: "Generated by Argo from the published IEC 61966-2-1 sRGB chromaticities and transfer function. \
                    Public domain (CC0 1.0); no third-party profile data is included.",
        white: D65,
        primaries: SRGB_PRIMARIES,
        trc: Trc::Srgb,
    };

    /// A display wider than the working space, gamma 2.2.
    pub const DISPLAY_RGB_P3: Self = Self {
        description: "Argo generated Display-P3-primaries gamma 2.2 display profile",
        copyright: "Generated by Argo from the published SMPTE RP 431-2 (DCI-P3) chromaticities. Public domain (CC0 \
                    1.0); no third-party profile data is included.",
        white: D65,
        primaries: P3_PRIMARIES,
        trc: Trc::Gamma(2.2),
    };

    /// The display-p3 canvas a browser composites: Display P3 primaries, the sRGB transfer function, D65.
    pub const DISPLAY_P3_CANVAS: Self = Self {
        description: "rocketfactory display-p3 canvas: Display P3 primaries, IEC 61966-2-1 transfer, D65",
        copyright: "Generated by rocketfactory from the published SMPTE EG 432-1 Display P3 chromaticities and the IEC \
                    61966-2-1 transfer function. Public domain (CC0 1.0); no third-party profile data is included.",
        white: D65,
        primaries: P3_PRIMARIES,
        trc: Trc::Srgb,
    };
}

/// The inverse of `a`, by cofactors and a division by the determinant, as Little CMS inverts (`_cmsMAT3inverse`).
pub(crate) fn inverse(a: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let c0 = a[1][1] * a[2][2] - a[1][2] * a[2][1];
    let c1 = -a[1][0] * a[2][2] + a[1][2] * a[2][0];
    let c2 = a[1][0] * a[2][1] - a[1][1] * a[2][0];
    let det = a[0][0] * c0 + a[0][1] * c1 + a[0][2] * c2;
    if !det.is_finite() || det.abs() < 1e-4 {
        return None;
    }
    Some([
        [c0 / det, (a[0][2] * a[2][1] - a[0][1] * a[2][2]) / det, (a[0][1] * a[1][2] - a[0][2] * a[1][1]) / det],
        [c1 / det, (a[0][0] * a[2][2] - a[0][2] * a[2][0]) / det, (a[0][2] * a[1][0] - a[0][0] * a[1][2]) / det],
        [c2 / det, (a[0][1] * a[2][0] - a[0][0] * a[2][1]) / det, (a[0][0] * a[1][1] - a[0][1] * a[1][0]) / det],
    ])
}

fn apply(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

/// Below this a stored gamma counts as zero and has no inverse (the curve's `TOLERANCE`, Little CMS's).
const SMALLEST_GAMMA: f64 = 1e-4;

/// Whether `c` is a chromaticity: x and y finite, x at least 0, y above 0 (Y = 1 divides by it), x + y at most 1.
fn is_chromaticity(c: Chromaticity) -> bool {
    c.x.is_finite() && c.y.is_finite() && c.x >= 0.0 && c.y > 0.0 && c.x + c.y <= 1.0
}

/// Refuse what is wrong with `spec` on its face, before anything is computed from it.
fn validate(spec: &RgbProfileSpec) -> Result<(), SpecFault> {
    if !is_chromaticity(spec.white) {
        return Err(SpecFault::White);
    }
    if let Some(i) = spec.primaries.iter().position(|p| !is_chromaticity(*p)) {
        return Err(SpecFault::Primary(i));
    }
    if let Trc::Gamma(g) = spec.trc
        && !(fits_s15_fixed16(g) && quantise_s15_fixed16(g) >= SMALLEST_GAMMA)
    {
        return Err(SpecFault::Gamma);
    }
    Ok(())
}

/// Whether every entry of `m` is a number a profile's s15.16 holds.
fn fits(m: &[[f64; 3]; 3]) -> bool {
    m.iter().flatten().all(|v| fits_s15_fixed16(*v))
}

/// Bradford's adaptation from `white` to D50, computed as Little CMS computes it (`_cmsAdaptationMatrix`): refused
/// for a white a cone sees none of, and where the adaptation does not fit a profile's numbers.
fn adaptation_to_d50(white: Chromaticity) -> Result<[[f64; 3]; 3], SpecFault> {
    const BRADFORD: [[f64; 3]; 3] = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let Some(inverse_bradford) = inverse(&BRADFORD) else { unreachable!("Bradford's matrix is invertible") };
    let (source, dest) = (apply(&BRADFORD, white.xyz()), apply(&BRADFORD, ICC_D50));
    if !source.iter().all(|s| s.is_finite() && *s > 0.0) {
        return Err(SpecFault::White);
    }
    let cone = [[dest[0] / source[0], 0.0, 0.0], [0.0, dest[1] / source[1], 0.0], [0.0, 0.0, dest[2] / source[2]]];
    let chad = super::pipeline::multiply(&inverse_bradford, &super::pipeline::multiply(&cone, &BRADFORD));
    if fits(&chad) { Ok(chad) } else { Err(SpecFault::Unrepresentable) }
}

/// The colorants on D50 (`_cmsBuildRGB2XYZtransferMatrix`, then `_cmsAdaptMatrixToD50`), given the white's
/// adaptation `chad`: refused where the primaries span no gamut, or where the colorants, as a profile stores them,
/// do not fit or cannot be inverted.
fn colorants_on_d50(
    white: Chromaticity,
    p: [Chromaticity; 3],
    chad: &[[f64; 3]; 3],
) -> Result<[[f64; 3]; 3], SpecFault> {
    let primaries = [[p[0].x, p[1].x, p[2].x], [p[0].y, p[1].y, p[2].y], p.map(|c| 1.0 - c.x - c.y)];
    let inverse_primaries = inverse(&primaries).ok_or(SpecFault::Primaries)?;
    let coef = apply(&inverse_primaries, white.xyz());
    let m = [0, 1, 2].map(|i| [0, 1, 2].map(|j| coef[j] * primaries[i][j]));
    let colorants = super::pipeline::multiply(chad, &m);
    let stored = colorants.map(|row| row.map(quantise_s15_fixed16));
    if fits(&colorants) && inverse(&stored).is_some() { Ok(colorants) } else { Err(SpecFault::Unrepresentable) }
}
