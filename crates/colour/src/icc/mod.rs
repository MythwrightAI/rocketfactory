//! ICC colour management in Rust: profiles made in code, transforms between them, soft proofing with a gamut
//! alarm, and Lab measurement.
//!
//! The second slice of colour M1, ported from Argo's `argo-colour` (MIT OR Apache-2.0; each file says what it took)
//! with Argo's three rules: the working endpoint is linear sRGB ([`Profile::working_linear_srgb`]); alpha is never a
//! colour channel; and a refusal carries a stable code ([`ProfileError::code`]). Argo ran Little CMS, which is C;
//! this is pure Rust with no `unsafe`, the same native and in WebAssembly, and it computes as Little CMS 2.19 did to
//! its last rounding where Argo's fixtures can tell (its fixed-point encodings, its pipeline of `f32` stages, its
//! interpolations, its black point detection and its gamut check). Little CMS is MIT licensed; its notice is in this
//! crate's `LICENSE-LITTLE-CMS`.
//!
//! Profiles are only made, never read: reading one from a file is a parser, and no parser reads a file from outside
//! until the fuzzing tool is wired into ./check (AGENTS.md, Security). What can be made: matrix-shaper RGB from
//! primaries, a white and a curve ([`RgbProfileSpec`]), and Argo's synthetic press ([`Profile::synthetic_press`]).

mod black;
mod clut;
mod curve;
mod fixed;
mod import;
mod link;
mod pipeline;
mod press;
mod probe;
mod profile;
mod shaper16;
mod transform;
mod write;

pub use curve::Trc;
pub use import::{ImportPolicy, Provenance, assumed_srgb, resolve_cmyk_source, resolve_rgb_source};
pub use link::Intent;
pub use press::{
    PRESS_COPYRIGHT, PRESS_DESCRIPTION, PRESS_GRID_A2B, PRESS_GRID_B2A, PRESS_INK_LIMIT, PRESS_PAPER_FLOOR,
    ink_to_srgb_encoded, srgb_encoded_to_ink,
};
pub use probe::LabProbe;
pub use profile::{ColourSpace, Profile, ProfileError, RgbProfileSpec, SpecFault};
pub use transform::{Transform, TransformOptions};
pub use write::FIXTURE_TIMESTAMP;
