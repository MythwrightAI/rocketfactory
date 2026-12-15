//! What a selection's operations cost on an 8192 × 8192 layer: the figures decision 0012 gives, measured.
//!
//! `cargo run --release --offline --locked -p rocketfactory-raster --example selection [threads]`
//!
//! One layer in 16-bit floats, 256-pixel tiles: a sky of a gentle gradient above a wavy horizon and ground of noise
//! below it, so the wand has a region to flood and an edge as long as the canvas is wide. Each operation runs as a
//! step of a document, from the selection named, and is undone before the next unless it says it builds on it. Times
//! are one run each on this machine, in one thread; "kept" is the selection's tiles held pixel by pixel after it, and
//! "allowed" what the change was held to before it allocated, at the default limits.

use std::time::Instant;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba, parallel};
use rocketfactory_raster::{
    Affine, Combine, Document, Format, LayerId, MaskDepth, Sample, Selection, SelectionError, Shape, Stack, TileSize,
    Wand,
};

const SIDE: i32 = 8192;

fn main() {
    let (mut document, layer) = picture();
    // Threads for the slow changes: the first argument, or the machine's count.
    let workers = std::env::args().nth(1).map_or_else(parallel::workers, |n| n.parse().expect("a count of threads"));
    document
        .select("Threads", |s, _| {
            *s = s.clone().with_workers(workers);
            Ok(Rect::EMPTY)
        })
        .expect("set");
    println!("On {workers} threads.");
    println!();
    let canvas = Rect::new(0, 0, SIDE, SIDE);
    println!("| operation | from | time | kept tiles | kept MiB |");
    println!("|---|---|---|---|---|");
    let ellipse = Shape::Ellipse { bounds: Rect::new(512, 512, SIDE - 512, SIDE - 512), anti_alias: true };
    let centre = (f64::from(SIDE) / 2.0, f64::from(SIDE) / 2.0);
    let lasso: Vec<(f64, f64)> = (0..10_000)
        .map(|i| {
            let angle = std::f64::consts::TAU * f64::from(i) / 10_000.0;
            let r = 3000.0 + 400.0 * (angle * 7.0).sin() + 37.0 * (angle * 131.0).cos();
            (centre.0 + r * angle.cos(), centre.1 + r * angle.sin())
        })
        .collect();
    let wand = |sample, contiguous| Wand { at: (4096, 1000), within: canvas, tolerance: 0.15, contiguous, sample };

    measure(&mut document, "rectangle marquee", "none", true, |s, _| {
        s.select(&Shape::Rectangle(Rect::new(300, 300, SIDE - 300, SIDE - 300)), Combine::Replace)
    });
    measure(&mut document, "ellipse marquee, anti-aliased", "none", false, |s, _| s.select(&ellipse, Combine::Replace));
    measure(&mut document, "ellipse added, not anti-aliased", "ellipse", true, |s, _| {
        s.select(&Shape::Ellipse { bounds: Rect::new(0, 0, 4096, 4096), anti_alias: false }, Combine::Add)
    });
    for radius in [4.0, 32.0, 250.0] {
        measure(&mut document, &format!("feather {radius}"), "ellipse", true, |s, _| s.feather(radius));
    }
    for (what, radius) in [("grow", 16.0), ("grow", 100.0), ("shrink", 16.0)] {
        measure(&mut document, &format!("{what} {radius}"), "ellipse", true, |s, _| {
            if what == "grow" { s.grow(radius) } else { s.shrink(radius) }
        });
    }
    measure(&mut document, "invert", "ellipse", true, |s, _| s.invert());
    measure(&mut document, "move by (100, 37)", "ellipse", true, |s, _| s.transform(Affine::translate(100.0, 37.0)));
    measure(&mut document, "rotate 10 degrees", "ellipse", true, |s, _| {
        s.transform(Affine::rotate(10f64.to_radians(), centre))
    });
    measure(&mut document, "scale 0.5", "ellipse", true, |s, _| s.transform(Affine::scale(0.5, 0.5, centre)));
    measure(&mut document, "scale 1.5", "ellipse", true, |s, _| s.transform(Affine::scale(1.5, 1.5, centre)));
    document.undo();
    measure(&mut document, "free lasso of 10,000 points", "none", true, |s, _| {
        s.select(&Shape::Polygon { points: lasso.clone(), anti_alias: true }, Combine::Replace)
    });
    measure(&mut document, "wand, layer, non-contiguous", "none", true, |s, stack| {
        s.wand(stack, &wand(Sample::Layer(layer), false), Combine::Replace)
    });
    measure(&mut document, "wand, merged, contiguous", "none", false, |s, stack| {
        s.wand(stack, &wand(Sample::Merged, true), Combine::Replace)
    });
    for radius in [4.0, 32.0] {
        measure(&mut document, &format!("feather {radius}"), "the wand's sky", true, |s, _| s.feather(radius));
    }
    measure(&mut document, "grow 16", "the wand's sky", true, |s, _| s.grow(16.0));
    // Today's single-thread results are the oracle: the slow changes on these threads, to the word.
    if workers > 1 {
        let stack = document.stack().clone();
        let ellipse_alone = {
            let mut s = Selection::new(MaskDepth::U16, TileSize::DEFAULT, stack.limits());
            s.select(&ellipse, Combine::Replace).expect("selected");
            s
        };
        let runs: [(&str, &Change); 4] = [
            ("feather 250", &|s| s.feather(250.0)),
            ("grow 100", &|s| s.grow(100.0)),
            ("wand, merged, contiguous", &|s| s.wand(&stack, &wand(Sample::Merged, true), Combine::Replace)),
            ("wand, layer, non-contiguous", &|s| s.wand(&stack, &wand(Sample::Layer(layer), false), Combine::Replace)),
        ];
        for (what, run) in runs {
            let (mut one, mut many) =
                (ellipse_alone.clone().with_workers(1), ellipse_alone.clone().with_workers(workers));
            run(&mut one).expect("one thread");
            run(&mut many).expect("many");
            println!("{what}: {workers} threads equal one thread's to the word: {}", one == many);
            assert!(one == many, "{what}");
        }
    }
    let memory = document.memory();
    println!();
    println!(
        "The document after: {} steps, {} mask tiles held pixel by pixel, {:.1} MiB counted in all.",
        document.undo_labels().count(),
        memory.mask_tiles,
        memory.bytes() as f64 / 1024.0 / 1024.0
    );
}

/// A change to a selection, as the example runs it on one thread and on many.
type Change<'a> = dyn Fn(&mut Selection) -> Result<Rect, SelectionError> + 'a;

/// Runs `change` as a step, prints its time and what the selection then keeps, and undoes it when `undo` says so.
fn measure(
    document: &mut Document,
    what: &str,
    from: &str,
    undo: bool,
    change: impl FnOnce(&mut Selection, &Stack) -> Result<Rect, SelectionError>,
) {
    let began = Instant::now();
    let result = document.select(what, change);
    let took = began.elapsed().as_secs_f64();
    let (tiles, bytes) = kept(document.selection());
    match result {
        Ok(_) => println!("| {what} | {from} | {took:.3} s | {tiles} | {:.1} |", bytes as f64 / 1024.0 / 1024.0),
        Err(why) => println!("| {what} | {from} | refused: {why} | | |"),
    }
    if undo {
        document.undo();
    }
}

/// The selection's tiles kept pixel by pixel, and their bytes, counted by a document of its own.
fn kept(selection: &Selection) -> (usize, u64) {
    let mut alone = Document::new(Stack::new(Format::F16, selection.tile_size(), WorkingSpace::LinearSrgb));
    let copy = selection.clone();
    alone
        .select("copy", |s, _| {
            *s = copy;
            Ok(Rect::EMPTY)
        })
        .expect("copied");
    let memory = alone.memory();
    (memory.mask_tiles, memory.mask_bytes)
}

/// The picture: sky above a wavy horizon, ground below, written a band of tile rows at a time.
fn picture() -> (Document, LayerId) {
    let mut document = Document::new(Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb));
    let mut layer = None;
    document
        .change("New layer", |s| {
            layer = Some(s.insert(0, "picture")?);
            Ok(Rect::EMPTY)
        })
        .expect("inserted");
    let layer = layer.expect("a layer");
    let mut state = 7u64;
    let mut noise = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    };
    for band in (0..SIDE).step_by(256) {
        let rect = Rect::new(0, band, SIDE, band + 256);
        let mut pixels = Vec::with_capacity(rect.area() as usize);
        for y in rect.y0..rect.y1 {
            for x in 0..SIDE {
                let horizon = 4096.0 + 300.0 * (x as f32 / 500.0).sin();
                let t = y as f32 / SIDE as f32;
                pixels.push(if (y as f32) < horizon {
                    Rgba { r: 0.30 + 0.1 * t, g: 0.50 + 0.1 * t, b: 0.90 + 0.05 * t, a: 1.0 }
                } else {
                    let n = noise();
                    Rgba { r: 0.2 + 0.15 * n, g: 0.12 + 0.1 * n, b: 0.05 + 0.05 * noise(), a: 1.0 }
                });
            }
        }
        document.change("Paint", |s| s.write(layer, rect, &pixels)).expect("written");
    }
    (document.with_history(100), layer)
}
