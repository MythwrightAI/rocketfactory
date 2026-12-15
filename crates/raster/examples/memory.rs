//! What a document costs in memory: the figures decision 0006 gives, measured.
//!
//! `cargo run --release --offline --locked -p rocketfactory-raster --example memory`
//!
//! For each tile size from 64 to 512, an 8192 × 8192 document in 16-bit floats with 20 layers, as a picture being
//! worked on has them: a photo filling the canvas, nine layers filled with one colour over the whole canvas (as a
//! colour fill or a solid backdrop is), and ten painted over a 1024-pixel square each. Then 100 brush-sized steps on
//! it, each a dab of noise on the photo at a place of its own, at three brush sizes. What the document counts
//! ([`Memory`]) is given beside what the process holds (its resident set, read from `/proc/self/statm` on Linux;
//! elsewhere it says it cannot), each measurement in a process of its own. Last, the worst case, every layer its own
//! pixels everywhere, at the default tile size, for 1, 2 and 4 layers, since twenty would want 10 GiB.

use std::time::Instant;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{Document, Format, LayerId, Memory, Stack, TileSize};

const SIDE: i32 = 8192;
const MIB: f64 = 1024.0 * 1024.0;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["working", side, brush] => working(number(side), number(brush)),
        ["full", layers] => full(number(layers)),
        [] => everything(),
        _ => eprintln!("memory [working <tile side> <brush side> | full <layers>]"),
    }
}

fn number(text: &str) -> u32 {
    text.parse().expect("a whole number")
}

/// Each measurement in a process of its own, so that what one let go is not counted by the next.
fn everything() {
    let me = std::env::current_exe().expect("this program's path");
    let run = |args: &[String]| {
        let out = std::process::Command::new(&me).args(args).output().expect("a measurement runs");
        print!("{}", String::from_utf8_lossy(&out.stdout));
    };
    println!("An 8192 x 8192 document in 16-bit floats with 20 layers: a photo, 9 filled, 10 painted over 1024 x 1024");
    println!("each; then 100 steps, each a dab of noise on the photo. Each row is a process of its own.");
    println!();
    println!("| tile | tiles | solid | counted | resident | dab | 100 steps: counted | resident | mean step |");
    println!("|---|---|---|---|---|---|---|---|---|");
    for side in [64, 128, 256, 512] {
        for brush in [32, 200, 500] {
            run(&["working".to_owned(), side.to_string(), brush.to_string()]);
        }
    }
    println!();
    println!("The worst case, every layer its own pixels everywhere, at the default tile size, 256:");
    for layers in [1, 2, 4] {
        run(&["full".to_owned(), layers.to_string()]);
    }
}

fn working(side: u32, brush: u32) {
    let before = resident_bytes();
    let (mut document, layers) = working_document(side);
    let made = document.memory();
    let made_resident = resident_bytes();
    let photo = layers[0];
    let mut next = noise(side.into());
    let span = (SIDE - brush as i32) as f32;
    let mut spent = 0.0;
    for i in 0..100u64 {
        let (x, y) = ((next() * span) as i32, (next() * span) as i32);
        let rect = Rect::at((x, y), brush, brush);
        let pixels = noise_pixels(rect, i);
        let started = Instant::now();
        document.change("Brush", |stack| stack.write(photo, rect, &pixels)).expect("a dab");
        spent += started.elapsed().as_secs_f64();
    }
    let after = document.memory();
    let stack = document.stack();
    let tiles: usize = stack.layers().iter().map(|l| l.pixels().tile_count()).sum();
    let solid: usize = stack.layers().iter().map(|l| l.pixels().solid_tile_count()).sum();
    println!(
        "| {side} | {tiles} | {solid} | {} | {} | {brush} px | +{} | +{} | {:.2} ms |",
        mib(made.bytes()),
        delta(before, made_resident),
        mib(after.bytes() - made.bytes()),
        delta(made_resident, resident_bytes()),
        spent * 1000.0 / 100.0,
    );
}

fn full(layers: u32) {
    let before = resident_bytes();
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    for n in 0..layers {
        let id = stack.insert(stack.layers().len(), "photo").expect("a layer");
        paint_canvas(&mut stack, id, n.into());
    }
    let counted = Memory::of([&stack]).bytes();
    println!(
        "  {layers} full layers: counted {}, resident {}; so 20 would be {:.0} MiB counted",
        mib(counted),
        delta(before, resident_bytes()),
        counted as f64 / f64::from(layers) * 20.0 / MIB
    );
}

/// The working document, made in one step each.
fn working_document(side: u32) -> (Document, Vec<LayerId>) {
    let stack = Stack::new(Format::F16, TileSize::new(side).expect("a tile size"), WorkingSpace::LinearSrgb);
    let mut stack = stack;
    let mut layers = Vec::new();
    for n in 0..20 {
        layers.push(stack.insert(n, &format!("layer {n}")).expect("a layer"));
    }
    paint_canvas(&mut stack, layers[0], 0);
    let canvas = Rect::new(0, 0, SIDE, SIDE);
    for (n, id) in layers[1..10].iter().enumerate() {
        let shade = n as f32 / 10.0;
        stack.fill_region(*id, canvas, Rgba { r: shade, g: 0.5, b: 1.0 - shade, a: 0.5 }).expect("filled");
    }
    let mut next = noise(99);
    for (n, id) in layers[10..].iter().enumerate() {
        let (x, y) = ((next() * 7000.0) as i32, (next() * 7000.0) as i32);
        let rect = Rect::at((x, y), 1024, 1024);
        stack.write(*id, rect, &noise_pixels(rect, 1000 + n as u64)).expect("painted");
    }
    (Document::new(stack), layers)
}

/// Every pixel of the canvas its own, a band of rows at a time.
fn paint_canvas(stack: &mut Stack, id: LayerId, seed: u64) {
    for band in (0..SIDE).step_by(256) {
        let rect = Rect::new(0, band, SIDE, band + 256);
        stack.write(id, rect, &noise_pixels(rect, seed * 1000 + band as u64)).expect("painted");
    }
}

fn noise_pixels(rect: Rect, seed: u64) -> Vec<Rgba> {
    let mut next = noise(seed);
    (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 1.0 }).collect()
}

fn noise(seed: u64) -> impl FnMut() -> f32 {
    let mut state = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / MIB)
}

/// The process's resident set in bytes, where the system says it.
fn resident_bytes() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4096)
}

fn delta(before: Option<u64>, after: Option<u64>) -> String {
    match (before, after) {
        (Some(b), Some(a)) => format!("{:.1} MiB", (a as f64 - b as f64) / MIB),
        _ => "not known here".to_owned(),
    }
}
