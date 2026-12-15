//! What writing a picture costs: the figures decision next-the-writers-come-first-streaming-with-a-deflate-of-their-own gives, measured.
//!
//! `cargo run --release --offline --locked -p rocketfactory-formats --example write [side] [folder]`
//!
//! A stack of four layers, `side` pixels square (8192 unless given): a smooth gradient, a layer of noise multiplied
//! over it with a mask, a clipped layer, and a hidden one. Each writer runs once, in one thread, and its time and size
//! are printed. Given a folder, the files are also saved there, for a reader elsewhere to open.

use std::io::Cursor;
use std::time::Instant;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_formats::{
    Depth, Encoding, Level, PngOptions, PsdOptions, TiffCompression, TiffOptions, WriteError, png, psd, tiff,
};
use rocketfactory_raster::{BlendMode, Format, MaskDepth, Stack, TileSize};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let side: i32 = args.first().map_or(8192, |s| s.parse().expect("a side in pixels"));
    let folder = args.get(1).map(std::path::PathBuf::from);
    let stack = picture(side);
    let canvas = Rect::new(0, 0, side, side);
    println!("| file | time | size | of raw samples |");
    println!("|---|---|---|---|");
    type Writer<'a> = Box<dyn Fn(&mut Cursor<Vec<u8>>) -> Result<u64, WriteError> + 'a>;
    let srgb16 = TiffOptions::default();
    let writers: Vec<(&str, u64, Writer)> = vec![
        ("png-8.png", 4, Box::new(|to| png(&stack, canvas, PngOptions::default(), to))),
        (
            "png-16.png",
            8,
            Box::new(|to| png(&stack, canvas, PngOptions { depth: Depth::Sixteen, ..PngOptions::default() }, to)),
        ),
        (
            "png-8-opaque.png",
            3,
            Box::new(|to| png(&stack, canvas, PngOptions { alpha: false, ..PngOptions::default() }, to)),
        ),
        (
            "png-8-fast.png",
            4,
            Box::new(|to| png(&stack, canvas, PngOptions { level: Level::new(1), ..PngOptions::default() }, to)),
        ),
        ("tiff-16-srgb-deflate.tif", 8, Box::new(|to| tiff(&stack, canvas, srgb16, to))),
        (
            "tiff-16-linear-deflate.tif",
            8,
            Box::new(|to| tiff(&stack, canvas, TiffOptions { encoding: Encoding::WorkingLinear, ..srgb16 }, to)),
        ),
        (
            "tiff-16-srgb-raw.tif",
            8,
            Box::new(|to| tiff(&stack, canvas, TiffOptions { compression: TiffCompression::None, ..srgb16 }, to)),
        ),
        (
            "tiff-8-rgb.tif",
            3,
            Box::new(|to| tiff(&stack, canvas, TiffOptions { depth: Depth::Eight, alpha: false, ..srgb16 }, to)),
        ),
        ("layered-8.psd", 4 * 5, Box::new(|to| psd(&stack, canvas, PsdOptions { depth: Depth::Eight }, to))),
        ("layered-16.psd", 8 * 5, Box::new(|to| psd(&stack, canvas, PsdOptions { depth: Depth::Sixteen }, to))),
    ];
    for (name, bytes_a_pixel, write) in writers {
        let mut file = Cursor::new(Vec::new());
        let began = Instant::now();
        write(&mut file).expect("written");
        let bytes = file.into_inner();
        let took = began.elapsed().as_secs_f64();
        let raw = (side as u64).pow(2) * bytes_a_pixel;
        println!(
            "| {name} | {took:.2} s | {:.1} MiB | {:.0}% |",
            bytes.len() as f64 / 1024.0 / 1024.0,
            100.0 * bytes.len() as f64 / raw as f64
        );
        if let Some(folder) = &folder {
            std::fs::write(folder.join(name), &bytes).expect("saved");
        }
    }
}

/// The picture: a gradient, noise multiplied over it through a mask, a clipped layer above that, and a hidden one.
fn picture(side: i32) -> Stack {
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    let gradient = stack.insert(0, "gradient").expect("inserted");
    let noise = stack.insert(1, "noise").expect("inserted");
    let clipped = stack.insert(2, "clipped").expect("inserted");
    let hidden = stack.insert(3, "hidden, ünïcödé").expect("inserted");
    let mut state = 11u64;
    let mut random = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    };
    for band in (0..side).step_by(256) {
        let rect = Rect::new(0, band, side, (band + 256).min(side));
        let (mut smooth, mut rough) = (Vec::new(), Vec::new());
        for y in rect.y0..rect.y1 {
            for x in 0..side {
                let (u, v) = (x as f32 / side as f32, y as f32 / side as f32);
                smooth.push(Rgba { r: u, g: v, b: 1.0 - u * v, a: 1.0 });
                rough.push(Rgba { r: random(), g: random(), b: random(), a: 0.5 + 0.5 * random() });
            }
        }
        stack.write(gradient, rect, &smooth).expect("written");
        stack.write(noise, rect, &rough).expect("written");
    }
    stack.set_blend(noise, BlendMode::Multiply).expect("set");
    stack.add_mask(noise, MaskDepth::U8, true).expect("masked");
    stack.fill_mask(noise, Rect::new(0, 0, side / 2, side), 0.25).expect("filled");
    stack.set_fill(noise, 0.8).expect("set");
    let quarter = side / 4;
    stack
        .fill_region(
            clipped,
            Rect::new(quarter, quarter, 3 * quarter, 3 * quarter),
            Rgba { r: 1.0, g: 0.2, b: 0.1, a: 1.0 },
        )
        .expect("filled");
    stack.set_clipped(clipped, true).expect("clipped");
    stack.set_opacity(clipped, 0.6).expect("set");
    stack.set_blend(clipped, BlendMode::Screen).expect("set");
    stack
        .fill_region(hidden, Rect::new(0, 0, quarter, quarter), Rgba { r: 0.0, g: 1.0, b: 0.0, a: 1.0 })
        .expect("filled");
    stack.set_visible(hidden, false).expect("hidden");
    stack
}
