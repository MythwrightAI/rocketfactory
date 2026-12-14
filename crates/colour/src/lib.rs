//! Colour: the working spaces, the transfer functions, premultiplied alpha, and the metric tolerances are stated in.
//!
//! The first slice of colour M1 (docs/spec.md, Pieces and sizes). ICC transforms and the display's LUT are a later
//! slice. Argo's three rules hold here as they did in `argo-colour`:
//!
//! 1. **The working space is linear.** A [`WorkingSpace`] is linear light on a set of primaries and a white: linear
//!    sRGB (the document's, unless it names another), Display P3, Rec.2020 and ACEScg. Its matrices are derived by
//!    the compiler from the published chromaticities and moved between with a [`Conversion`]. An encoding, a
//!    [`TransferFunction`] (sRGB, PQ, HLG), is applied once, at a boundary.
//! 2. **Alpha is never a colour channel.** Every conversion and every encoding takes `r`, `g` and `b` and hands `a`
//!    back bit for bit. A colour is straight in the model and [`Premultiplied`] where it is filtered or composited,
//!    and the two are distinct types.
//! 3. **Tolerances are stated in ΔE2000.** [`WorkingSpace::lab`] measures a colour in CIE [`Lab`] on the ICC's D50
//!    white and [`delta_e_2000`] compares two, held to Argo's fixtures (the crate's `tests/argo_fixtures.rs`).
//!
//! Pure Rust, no `unsafe`, no foreign code, and the same numbers native and in WebAssembly: ./check builds and runs
//! the tests for both.
//!
//! Parts are ported from Argo (MIT OR Apache-2.0, as rocketfactory is); each ported file says so and keeps Argo's
//! notice.

mod alpha;
mod lab;
mod matrix;
mod space;
mod transfer;

pub use alpha::{Premultiplied, premultiply_slice, unpremultiply_slice};
pub use lab::{ICC_D50, Lab, delta_e_2000};
pub use matrix::{Chromaticity, Matrix3};
pub use space::{ACES_WHITE, Conversion, D65, WorkingSpace};
pub use transfer::{PQ_PEAK_NITS, TransferFunction, hlg_to_linear, linear_to_hlg, linear_to_pq, pq_to_linear};
