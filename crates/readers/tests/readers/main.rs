//! The readers' tests, one binary, which ./check runs natively and as WebAssembly.
//!
//! `round` holds each reader to the writers: a file written, read and written again comes out byte for byte at 8
//! bits, and within a half float's step at 16, its layers' blend modes, opacity, fill, visibility, clipping, names and
//! masks as they were. `refused` holds the refusals: every prefix of every file refused, and never a panic; each rule
//! broken on purpose refused for its own reason, in a sentence; and the limits held before anything is allocated.
//! `loss` holds that what would change the picture is never passed over: files `built` by hand, each with one thing the
//! readers do not read, refused by its name. `work` holds the work a file can ask for to the file's size, counted and
//! not timed. `timeline` holds a timeline's document to its bytes, its lines and the timeline's own checks, and `otio` the
//! interchange in OpenTimelineIO's shape to what a sequence shows. `held` holds what a read keeps: the canvas it gives,
//! its buffers reserved once and within what the file can fill, and streams one after another inflated into one buffer,
//! each checked from its own start. `again` holds whether a file about to be written will be read here, asked of the
//! readers' own limits, to what reading it once written says. `svg` holds SVG read to the drawing the writer wrote,
//! `omitted`, `sheets` and `spaces` to what the file said, `oracle` to CSS as a parser of CSS Syntax of its own reads
//! it, and `svg_work` its work to what is charged for it and its groups to what a renderer takes.

mod again;
/// What a drawing read is asked, as the fuzzer asks it.
#[path = "../fuzz/asked_svg.rs"]
mod asked;
mod built;
mod carried;
mod held;
mod loss;
mod movies;
mod mp4;
mod omitted;
mod oracle;
mod otio;
mod refused;
mod round;
mod seek;
mod sheets;
mod spaces;
mod svg;
mod svg_work;
mod timeline;
mod work;

use std::io::Cursor;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_formats::WriteError;
use rocketfactory_raster::{Format, LayerId, Stack, TileSize};
use rocketfactory_readers::ReadOptions;

/// The same numbers on every machine: a linear congruential generator, uniform in 0..1.
fn noise(seed: u64) -> impl FnMut() -> f32 {
    let mut state = seed;
    move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// An empty stack of 32-pixel tiles in `space`.
fn stack(space: WorkingSpace) -> Stack {
    Stack::new(Format::F16, TileSize::new(32).expect("a size"), space)
}

/// What a read makes for these tests: tiles of 32, in `space`.
fn options(space: WorkingSpace) -> ReadOptions {
    ReadOptions { space, tile: TileSize::new(32).expect("a size"), ..ReadOptions::default() }
}

/// A layer over `rect` of seeded colours within 0 to 1, some transparent. Alpha is none or at least 0.05: a colour
/// under an alpha that rounds to 0 in a file is not kept (the stack keeps no colour under none), so it would not come
/// back.
fn noisy(stack: &mut Stack, place: usize, rect: Rect, seed: u64) -> LayerId {
    let id = stack.insert(place, &format!("noise {seed}")).expect("inserted");
    let mut random = noise(seed);
    let pixels: Vec<Rgba> = (0..rect.area())
        .map(|_| Rgba {
            r: random(),
            g: random(),
            b: random(),
            a: if random() < 0.1 { 0.0 } else { 0.05 + random() * 0.95 },
        })
        .collect();
    stack.write(id, rect, &pixels).expect("written");
    id
}

/// What a writer wrote into memory.
fn written(write: impl FnOnce(&mut Cursor<Vec<u8>>) -> Result<u64, WriteError>) -> Vec<u8> {
    let mut file = Cursor::new(Vec::new());
    write(&mut file).expect("written");
    file.into_inner()
}
