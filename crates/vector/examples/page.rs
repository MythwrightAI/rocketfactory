//! What filling costs: a page of 10,000 shapes, and one shape as large as the page, on an 8k canvas and a 2k one,
//! whole and as much of it as a window shows.
//!
//! `cargo run --release --offline --locked -p rocketfactory-vector --example page`

use std::time::Instant;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba, parallel};
use rocketfactory_raster::{Format, Stack, TileSize};
use rocketfactory_vector::{Affine, Drawing, Fill, FillRule, Item, Path, Point, Shape, Stroke, fill};

/// The middle of seven runs, and the least and the most, in milliseconds.
fn timed(mut run: impl FnMut()) -> String {
    let mut took: Vec<f64> = (0..7)
        .map(|_| {
            let began = Instant::now();
            run();
            began.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    took.sort_by(f64::total_cmp);
    format!("{:8.1} ms ({:.1} to {:.1})", took[3], took[0], took[6])
}

fn main() {
    let mut state = 7u64;
    let mut next = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    println!("{} threads at most", parallel::workers());
    for side in [2048, 8192] {
        let canvas = Rect::new(0, 0, side, side);
        let reach = f64::from(side);
        let blank = || {
            let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
            let layer = stack.insert(0, "page").expect("a layer");
            (stack, layer)
        };
        let shapes: Vec<(Path, Rgba)> = (0..10_000)
            .map(|i| {
                let at = Point::new(next() * reach, next() * reach);
                let size = (8.0 + next() * 40.0) * reach / 4096.0;
                let path = match i % 4 {
                    0 => Path::ellipse(at, size, size * 0.7),
                    1 => Path::star(at, size, size * 0.4, 5, next() * 360.0),
                    2 => Path::rounded_rectangle(at.x, at.y, size * 1.5, size, size * 0.2),
                    _ => Path::polygon(at, size, 6, next() * 360.0),
                };
                let colour = Rgba::new(next() as f32, next() as f32, next() as f32, 0.5 + 0.5 * next() as f32);
                (path.expect("a shape"), colour)
            })
            .collect();
        let fills: Vec<Fill<'_>> =
            shapes.iter().map(|(path, colour)| Fill { path, rule: FillRule::NonZero, colour: *colour }).collect();
        let took = timed(|| {
            let (mut stack, layer) = blank();
            fill(&mut stack, layer, canvas, &fills).expect("a fill");
        });
        println!("{side} square, 10,000 shapes:             {took}");
        // The same page, a window of it drawn: what is off the canvas given is not made.
        let view = Rect::at((side / 4, side / 4), 1_920, 1_080).intersect(canvas);
        let took = timed(|| {
            let (mut stack, layer) = blank();
            fill(&mut stack, layer, view, &fills).expect("a fill");
        });
        println!("{side} square, of them what a window sees:  {took}, {} by {}", view.width(), view.height());
        let took = timed(|| {
            let (mut stack, layer) = blank();
            fill(&mut stack, layer, canvas, &fills[..1]).expect("a fill");
        });
        println!("{side} square, one shape of them:         {took}");
        let circle = Path::ellipse(Point::new(reach / 2.0, reach / 2.0), reach / 2.0, reach / 2.0).expect("a circle");
        let took = timed(|| {
            let (mut stack, layer) = blank();
            let whole = Fill { path: &circle, rule: FillRule::NonZero, colour: Rgba::WHITE };
            fill(&mut stack, layer, canvas, &[whole]).expect("a fill");
        });
        println!("{side} square, one circle across the page: {took}");
    }
    // Bars that begin part way along one row of pixels and run past its end, at heights in no order: each one's two
    // heights are kept for every pixel after it.
    for count in [10_000u32, 20_000, 40_000, 160_000, 640_000] {
        let bars: Path = (0..count)
            .flat_map(|_| {
                let (x, y) = (250.0 * next(), 0.9 * next());
                Path::rectangle(x, y, 300.0, 0.05).expect("a bar").contours().to_vec()
            })
            .collect();
        let row = Rect::new(0, 0, 256, 1);
        let took = timed(|| drop(rocketfactory_vector::coverage(&bars, FillRule::NonZero, row)));
        println!("{count} bars within one row of 256 pixels: {took}");
    }
    // A drawing of shapes each filled, stroked and half opaque, which makes each a group of its own.
    let items = (0..10_000).map(|i| {
        let at = Point::new(next() * 2_048.0, next() * 2_048.0);
        let path = Path::polygon(at, 4.0 + next() * 20.0, 5, f64::from(i)).expect("a polygon");
        let stroke = Some((Stroke::new(1.5), Rgba::BLACK));
        Item::Shape(Shape { opacity: 0.5, stroke, ..Shape::filled(path, Rgba::new(0.2, 0.4, 0.8, 1.0)) })
    });
    let drawing = Drawing { size: (2_048.0, 2_048.0), items: items.collect() };
    let took = timed(|| {
        let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
        let layer = stack.insert(0, "drawing").expect("a layer");
        drawing.render(&mut stack, layer, Rect::new(0, 0, 2_048, 2_048), &Affine::IDENTITY).expect("a drawing");
    });
    println!("10,000 shapes filled, stroked and half opaque on 2,048 square: {took}");
}
