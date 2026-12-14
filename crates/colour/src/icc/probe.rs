//! Measuring a device value in Lab, through the same transforms that produce device values.
//!
//! Ported from Argo's `argo-colour` (`lab.rs`, `LabProbe`), Copyright (c) 2026 The Argo Contributors, MIT OR
//! Apache-2.0. Argo measured through Little CMS; here it is this crate's own pipeline, to Little CMS's numbers.

use super::link::{Intent, Link, link};
use super::pipeline::{Pipeline, decode_lab};
use super::profile::{ColourSpace, Model, Profile, ProfileError};
use crate::lab::Lab;

/// Measures a profile's device values in CIE Lab on the D50 white.
#[derive(Clone)]
pub struct LabProbe {
    space: ColourSpace,
    to_lab: Pipeline,
}

impl std::fmt::Debug for LabProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LabProbe").field("space", &self.space).finish_non_exhaustive()
    }
}

impl LabProbe {
    /// A probe measuring `profile`'s device values with `intent`.
    #[must_use]
    pub fn new(profile: &Profile, intent: Intent) -> Self {
        let to_lab = link(&[
            Link { model: profile.model(), intent, bpc: false },
            Link { model: &Model::Lab, intent, bpc: false },
        ]);
        Self { space: profile.space(), to_lab }
    }

    fn measure(&self, space: ColourSpace, device: &[f32]) -> Result<Lab, ProfileError> {
        if space != self.space {
            return Err(ProfileError::SpaceMismatch { expected: space, found: Some(self.space) });
        }
        Ok(decode_lab(&self.to_lab.eval(device)))
    }

    /// One RGB triple.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless the profile is RGB.
    pub fn rgb_f32(&self, rgb: [f32; 3]) -> Result<Lab, ProfileError> {
        self.measure(ColourSpace::Rgb, &rgb)
    }

    /// One CMYK quadruple, ink coverage in 0 to 1: this crate's CMYK float unit everywhere.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless the profile is CMYK.
    pub fn cmyk_f32(&self, cmyk: [f32; 4]) -> Result<Lab, ProfileError> {
        self.measure(ColourSpace::Cmyk, &cmyk)
    }

    /// One 8-bit CMYK quadruple: 0 to 255 is 0 to 1 coverage.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless the profile is CMYK.
    pub fn cmyk8(&self, cmyk: [u8; 4]) -> Result<Lab, ProfileError> {
        self.measure(ColourSpace::Cmyk, &cmyk.map(|b| f32::from(b) / 255.0))
    }
}
