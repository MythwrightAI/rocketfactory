//! The import policy: what a document does with an image that carries no profile.
//!
//! Ported from Argo's `argo-colour` (`import.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.
//! "No profile" is never silently sRGB: for RGB it is explicitly sRGB, recorded as [`Provenance::AssumedSrgb`] so
//! the document and its interface can say so; for CMYK it is refused, because there is no defensible default press.
//!
//! An embedded profile reaches this only once a profile can be read from a file, which waits for a parser; until
//! then the embedded profile a caller hands over is one made in code.

use std::sync::{Arc, OnceLock};

use super::profile::{ColourSpace, Profile, ProfileError, RgbProfileSpec};

/// What to do with untagged RGB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImportPolicy {
    /// Treat untagged RGB as IEC 61966-2-1 sRGB, and say so.
    #[default]
    AssumeSrgb,
    /// Refuse untagged RGB: a print-first document may want nothing entering it unlabelled.
    Reject,
}

/// Where the profile a decode used came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provenance {
    /// The image carried a profile, and it was authoritative.
    Embedded,
    /// The image carried none and the policy supplied sRGB.
    AssumedSrgb,
}

impl Provenance {
    /// Stable identifier, recorded in documents and surfaced in diagnostics.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::AssumedSrgb => "assumed_srgb",
        }
    }
}

/// The IEC 61966-2-1 sRGB profile untagged RGB is assumed to be in.
#[must_use]
pub fn assumed_srgb() -> Arc<Profile> {
    static SRGB: OnceLock<Arc<Profile>> = OnceLock::new();
    Arc::clone(SRGB.get_or_init(|| Arc::new(Profile::matrix_shaper(&RgbProfileSpec::ASSUMED_SRGB))))
}

/// Which profile an RGB decode uses. An embedded profile wins outright, over the policy too.
///
/// # Errors
///
/// `profile_space_mismatch` for an embedded profile that is not RGB, or for none under [`ImportPolicy::Reject`].
pub fn resolve_rgb_source(
    embedded: Option<Arc<Profile>>,
    policy: ImportPolicy,
) -> Result<(Arc<Profile>, Provenance), ProfileError> {
    match (embedded, policy) {
        (Some(profile), _) => {
            profile.require(ColourSpace::Rgb)?;
            Ok((profile, Provenance::Embedded))
        }
        (None, ImportPolicy::AssumeSrgb) => Ok((assumed_srgb(), Provenance::AssumedSrgb)),
        (None, ImportPolicy::Reject) => Err(ProfileError::SpaceMismatch { expected: ColourSpace::Rgb, found: None }),
    }
}

/// Which profile a CMYK decode uses: the one the file carried, and no other.
///
/// # Errors
///
/// `cmyk_profile_required` ("CMYK profile required") for none; `profile_space_mismatch` for one that is not CMYK.
pub fn resolve_cmyk_source(embedded: Option<Arc<Profile>>) -> Result<(Arc<Profile>, Provenance), ProfileError> {
    let profile = embedded.ok_or(ProfileError::CmykProfileRequired)?;
    profile.require(ColourSpace::Cmyk)?;
    Ok((profile, Provenance::Embedded))
}
