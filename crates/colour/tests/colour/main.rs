//! The colour crate's tests, one binary so that Argo's fixture table is shared whole.
//!
//! `argo` is the table, copied from Argo's receipt. `working_spaces` holds the first slice (the working spaces,
//! their matrices and ΔE2000) to it; `icc` holds the ICC transforms, the soft proof and the gamut alarm to it;
//! `display_lut` holds the display's 45³ lookup table to the transforms it samples; `profile_spec` holds that a
//! specification that makes no profile is refused, never a panic; `table16` holds the 16-bit image path to the
//! values path and the float pipeline. ./check runs this binary natively
//! and as WebAssembly.

mod argo;
mod display_lut;
mod icc;
mod profile_spec;
mod table16;
mod working_spaces;
