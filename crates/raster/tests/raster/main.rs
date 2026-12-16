//! The raster crate's tests, one binary, which ./check runs natively and as WebAssembly.
//!
//! `selecting` holds the marquees and lassos to the area a shape encloses in each pixel, the ways of combining to the
//! laws of sets, select all, none and invert, a selection's undo and its refusals; `reshaping` holds the wand, feather,
//! grow, shrink and transform each to an oracle of its own. `view` holds a view's CPU oracle, its mip levels and the tiles it reaches; `adjust` holds levels, curves and hue and saturation, and adjustment layers in the composite; `groups` holds the nested stack, its locks and refusals and every change undone; `layering` holds masks,
//! clipping and groups in the composite to their arithmetic by hand; `blend` holds the blend modes' oracle to W3C's formulas; `sample` holds the two formats' words to the values they store; `pixels` the tiles over the canvas; `stack` the
//! layer stack as a plain value and every refusal; `history` undo and redo and what a step costs; `spilling` tiles spilled to a disk and read back, and undo held to its bytes; `composite` the
//! CPU oracle to the blend written out by hand.

mod adjust;
mod blend;
mod composite;
mod groups;
mod history;
mod layering;
mod pixels;
mod reshaping;
mod sample;
mod selecting;
mod session;
mod spilling;
mod stack;
mod view;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::Rgba;
use rocketfactory_raster::{Format, Stack, TileSize};

/// A straight-alpha pixel.
fn rgba(r: f32, g: f32, b: f32, a: f32) -> Rgba {
    Rgba { r, g, b, a }
}

/// The same numbers on every machine: a linear congruential generator, uniform in 0..1.
fn noise(seed: u64) -> impl FnMut() -> f32 {
    let mut state = seed;
    move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// An empty stack in `format` with tiles of `side`, in linear sRGB.
fn stack(format: Format, side: u32) -> Stack {
    Stack::new(format, TileSize::new(side).expect("a tile size"), WorkingSpace::LinearSrgb)
}
