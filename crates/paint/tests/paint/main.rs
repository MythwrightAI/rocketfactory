//! The paint crate's tests, one binary, which ./check runs natively and as WebAssembly.
//!
//! `samples` holds pointer samples to their ranges and the tilt's conversion; `brush` the brush's checks and its
//! dynamics; `stroke` the dabs' spacing along the path, carried across samples, and the ramps between samples;
//! `dabs` each pixel's arithmetic to its definition; `painting` a stroke on a layer: paint, erase and smudge, the
//! mask and the region, one undo step a stroke, and every refusal.

mod brush;
mod dabs;
mod edges;
mod painting;
mod samples;
mod stroke;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{Format, LayerId, Stack, TileSize};

/// A straight-alpha pixel.
const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Rgba {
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

/// A half-float stack in linear sRGB with one layer filled with `fill` over `rect`, and the layer's id.
fn filled(rect: Rect, fill: Rgba) -> (Stack, LayerId) {
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    let id = stack.insert(0, "paper").expect("a layer");
    stack.fill_region(id, rect, fill).expect("filled");
    (stack, id)
}

/// A half-float stack with one layer of noise over `rect`, each pixel opaque, and the layer's id.
fn noisy(rect: Rect, seed: u64) -> (Stack, LayerId) {
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    let id = stack.insert(0, "photo").expect("a layer");
    let mut next = noise(seed);
    let pixels: Vec<Rgba> = (0..rect.area()).map(|_| rgba(next(), next(), next(), 1.0)).collect();
    stack.write(id, rect, &pixels).expect("written");
    (stack, id)
}

/// The words a pixel is stored as.
fn words(pixel: Rgba) -> [u16; 4] {
    Format::F16.store(pixel)
}
