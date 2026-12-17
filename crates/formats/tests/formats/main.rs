//! The formats crate's tests, one binary, which ./check runs natively and as WebAssembly.
//!
//! `checksums` holds CRC-32 and Adler-32 to published values; `deflate` holds the compressor to hand-worked bytes and
//! to an inflater written apart from it; `png`, `tiff` and `layered` hold each writer's files byte by byte where they
//! can be worked by hand, and read back by `read`'s readers, which are the tests' alone, otherwise; `limits` holds the
//! reading limits to their tables of cases, and to the files the writers make; `destination` holds every writer to
//! leaving its destination empty when it refuses, and to stopping when its destination fails; `parted` holds what an
//! export to an editor's page asks: a file in numbered parts, each row told, the clipped pixels counted, and a raw
//! TIFF's size and a PNG's header known before a byte is written.

mod checksums;
mod deflate;
mod destination;
mod layered;
mod limits;
mod parted;
mod png;
mod read;
mod svg;
mod tiff;

use std::io::Cursor;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba, linear_to_srgb};
use rocketfactory_formats::{Depth, WriteError};
use rocketfactory_raster::{Format, LayerId, Stack, TileSize};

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

/// An empty stack of 32-pixel tiles in linear sRGB.
fn stack() -> Stack {
    Stack::new(Format::F16, TileSize::new(32).expect("a size"), WorkingSpace::LinearSrgb)
}

/// A layer of `rect` filled with seeded colours, some transparent, some past 0 to 1.
fn noisy(stack: &mut Stack, place: usize, rect: Rect, seed: u64) -> LayerId {
    let id = stack.insert(place, &format!("noise {seed}")).expect("inserted");
    let mut random = noise(seed);
    let pixels: Vec<Rgba> =
        (0..rect.area()).map(|_| rgba(random() * 1.2 - 0.1, random(), random(), (random() * 1.4).min(1.0))).collect();
    stack.write(id, rect, &pixels).expect("written");
    id
}

/// What a writer wrote into memory.
fn written(write: impl FnOnce(&mut Cursor<Vec<u8>>) -> Result<u64, WriteError>) -> Vec<u8> {
    let mut file = Cursor::new(Vec::new());
    let count = write(&mut file).expect("written");
    let bytes = file.into_inner();
    assert_eq!(count, bytes.len() as u64, "the count returned is the bytes written");
    bytes
}

/// The oracle of a channel leaving linear light as sRGB: the curve, held to 0 to 1, rounded to `depth`.
fn srgb(value: f32, depth: Depth) -> u16 {
    let most = f32::from(depth.most());
    (linear_to_srgb(value).clamp(0.0, 1.0) * most + 0.5) as u16
}
