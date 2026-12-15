//! Paint: a brush engine fed by pointer samples, writing its dabs into raster's layers.
//!
//! Paint M1 (docs/spec.md, Pieces and sizes; card rocketfactory-43), and what its decision says of its shape:
//!
//! - **Samples in.** A [`Sample`] is what a `PointerEvent` gives: a position, pressure, tilt and time.
//! - **Dabs out.** A [`Stroke`] lays [`Dab`]s at even steps along the path between samples, the step a share of
//!   each dab's size, carried across samples; pressure, tilt and time ramp between them.
//! - **A brush.** A [`Brush`] is a [`Tool`] (paint, erase, smudge), a tip (radius, hardness, spacing), opacity and
//!   flow, and how pressure changes a dab's size, opacity and flow ([`Response`]: off, or a monotone curve of up
//!   to sixteen points), how far tilt flattens it along the pen's lean, and how far speed thins it.
//! - **Every pixel by one arithmetic.** A dab's coverage, the stroke's build-up toward its opacity, the layer under
//!   paint or the eraser, and a smudge's drag are functions of [`dab`], each with its WGSL in [`Dab::WGSL`], which
//!   `rocketfactory-gpu` runs and holds to them within raster's `F16_TOLERANCE`.
//! - **Into the layer as one step.** A [`Painting`] is the CPU oracle of a stroke on a layer, its state kept in
//!   patches over what the dabs reach and held to the stack's limits. It shows the layer under the stroke at any
//!   time, writes it into a stack shown while the stroke goes on, and writes it into the document at the end as one
//!   undoable step, through the stack's bounded writes. A mask (a selection) scales what each pixel takes.
//!
//! Pure Rust, no `unsafe`, natively and in WebAssembly: ./check builds and runs the tests for both. Ideas are taken
//! from Argo's `argo-raster` brush as contracts, each module saying which.

mod brush;
pub mod dab;
mod error;
mod painting;
mod sample;
mod stroke;

pub use brush::{Brush, Response, Tool};
pub use dab::Dab;
pub use error::PaintError;
pub use painting::Painting;
pub use sample::Sample;
pub use stroke::Stroke;
