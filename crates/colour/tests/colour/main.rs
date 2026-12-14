//! The colour crate's tests, one binary so that Argo's fixture table is shared whole.
//!
//! `argo` is the table, copied from Argo's receipt. `working_spaces` holds the first slice (the working spaces,
//! their matrices and ΔE2000) to it; `icc` holds the ICC transforms, the soft proof and the gamut alarm to it;
//! `display_lut` holds the display's 33³ lookup table to the transforms it samples. ./check runs this binary natively
//! and as WebAssembly.

mod argo;
mod display_lut;
mod icc;
mod working_spaces;
