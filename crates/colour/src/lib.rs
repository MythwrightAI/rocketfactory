//! Colour: the working spaces, the transfer functions, premultiplied alpha, the metric tolerances are stated in, ICC
//! transforms, soft proofing, and the display as a lookup table.
//!
//! Colour M1 (docs/spec.md, Pieces and sizes), in two slices. The first: the working spaces and their matrices, the
//! transfer functions, premultiplied alpha, Lab and ΔE2000. The second: ICC profiles made in code and the transforms
//! between them ([`Profile`], [`Transform`], [`LabProbe`]), soft proofing with a gamut alarm
//! ([`Transform::proofing`]), the import policy for untagged images, and the display as a 45³ lookup table onto a
//! display-p3 canvas for a GPU to sample ([`DisplayLut`]); all to Little CMS 2.19's numbers, which Argo's fixtures
//! hold. Reading a profile from a file is a parser, which waits for the fuzzing tool. And for images, a 16-bit path
//! through tables, keeping those numbers to a word: [`Convert16`] between working spaces, and
//! [`Transform::apply_rgba16`] for the ICC transforms. Argo's three rules hold here as they did in `argo-colour`:
//!
//! 1. **The working space is linear.** A [`WorkingSpace`] is linear light on a set of primaries and a white: linear
//!    sRGB (the document's, unless it names another), Display P3, Rec.2020 and ACEScg. Its matrices are derived by
//!    the compiler from the published chromaticities and moved between with a [`Conversion`]. An encoding, a
//!    [`TransferFunction`] (sRGB, PQ, HLG), is applied once, at a boundary.
//! 2. **Alpha is never a colour channel.** Every conversion and every encoding takes `r`, `g` and `b` and hands `a`
//!    back bit for bit. A colour is straight in the model and [`Premultiplied`] where it is filtered or composited,
//!    and the two are distinct types.
//! 3. **Tolerances are stated in ΔE2000.** [`WorkingSpace::lab`] measures a colour in CIE [`Lab`] on the ICC's D50
//!    white and [`delta_e_2000`] compares two, held to Argo's fixtures (the crate's `tests/colour/`).
//!
//! Pure Rust, no `unsafe`, no foreign code, and the same numbers native and in WebAssembly: ./check builds and runs
//! the tests for both.
//!
//! Parts are ported from Argo (MIT OR Apache-2.0, as rocketfactory is); each ported file says so and keeps Argo's
//! notice. The ICC transforms compute as Little CMS does (MIT); its notice is in the crate's `LICENSE-LITTLE-CMS`.

mod alpha;
mod display;
pub mod half;
mod icc;
mod lab;
mod matrix;
mod space;
mod table16;
mod transfer;

pub use alpha::{Premultiplied, premultiply_slice, unpremultiply_slice};
pub use display::{DISPLAY_LUT_SIZE, DisplayLut};
pub use icc::{
    ColourSpace, FIXTURE_TIMESTAMP, ImportPolicy, Intent, LabProbe, PRESS_COPYRIGHT, PRESS_DESCRIPTION, PRESS_GRID_A2B,
    PRESS_GRID_B2A, PRESS_INK_LIMIT, PRESS_PAPER_FLOOR, Profile, ProfileError, Provenance, RgbProfileSpec, SpecFault,
    Transform, TransformOptions, Trc, assumed_srgb, ink_to_srgb_encoded, resolve_cmyk_source, resolve_rgb_source,
    srgb_encoded_to_ink,
};
pub use lab::{ICC_D50, Lab, delta_e_2000};
pub use matrix::{Chromaticity, Matrix3};
pub use space::{ACES_WHITE, Conversion, D65, WorkingSpace};
pub use table16::Convert16;
pub use transfer::{PQ_PEAK_NITS, TransferFunction, hlg_to_linear, linear_to_hlg, linear_to_pq, pq_to_linear};
