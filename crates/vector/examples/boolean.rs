//! What a boolean costs: two paths of 10,000 cubics each that cross many times, every operation; the same of lines;
//! two of the size people draw; ten thousand small shapes united; and cubics crowded together until it is refused.
//!
//! `cargo run --release --offline --locked -p rocketfactory-vector --example boolean`

use std::time::Instant;

use rocketfactory_core::parallel;
use rocketfactory_vector::{Contour, FillRule, Operation, Path, Point, Precision, Segment, combine, turn};

/// The middle of five runs, and the least and the most, in milliseconds.
fn timed(mut run: impl FnMut()) -> String {
    let mut took: Vec<f64> = (0..5)
        .map(|_| {
            let began = Instant::now();
            run();
            began.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    took.sort_by(f64::total_cmp);
    format!("{:8.1} ms ({:.1} to {:.1})", took[2], took[0], took[4])
}

/// A wavy ring of `count` segments about `at`, `reach` from it give or take.
fn ring(seed: u64, count: usize, at: Point, reach: f64, curved: bool) -> Path {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let knot = |i: usize, out: f64| {
        let (x, y) = turn(360.0 * i as f64 / count as f64, Point::default()).apply((out, 0.0));
        (at.x + x, at.y + y)
    };
    let wave: Vec<f64> = (0..count).map(|_| reach * (1.0 + 0.01 * next())).collect();
    let mut drawn = Path::build().move_to(knot(0, wave[0]).0, knot(0, wave[0]).1);
    for i in 0..count {
        let (from, to) = (wave[i], wave[(i + 1) % count]);
        let end = knot(i + 1, to);
        drawn = if curved {
            drawn.cubic_to(knot(i, from + reach * 0.004), knot(i + 1, to - reach * 0.004), end)
        } else {
            drawn.line_to(end.0, end.1)
        };
    }
    drawn.close().finish().expect("a ring")
}

/// One contour of `count` cubics whose ends are all within a twentieth of a unit, every hull over most of the others':
/// the nearest place to every end is sought on nearly every curve.
fn crowd(count: usize) -> Path {
    let mut state = 3u64;
    let mut next = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        0.05 * (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut knot = move || Point::new(next(), next());
    let start = knot();
    let drawn = (0..count).map(|i| {
        let (by, to) = (knot(), knot());
        let left = if i % 2 == 0 { -0.1 } else { 0.15 };
        Segment::Cubic(Point::new(left, -0.1) + by, Point::new(0.05 - left, 0.15) + by, to)
    });
    [Contour::new(start, drawn.collect(), true).expect("a crowd")].into_iter().collect()
}

fn main() {
    println!("{} threads at most", parallel::workers());
    let precision = Precision::default();
    for (what, curved) in [("cubics", true), ("lines", false)] {
        let a = ring(1, 10_000, Point::new(0.0, 0.0), 2_000.0, curved);
        let b = ring(2, 10_000, Point::new(11.0, 7.0), 2_000.0, curved);
        for operation in Operation::ALL {
            let mut answer = None;
            let took = timed(|| {
                answer = combine(&a, &b, FillRule::NonZero, operation, &precision).ok();
            });
            let answer = answer.expect("an answer");
            let segments: usize = answer.path.contours().iter().map(|c| c.segments().len()).sum();
            println!(
                "two of 10,000 {what}, {operation:?}: {took}, {} contours of {segments} segments, {} kept as lines",
                answer.path.contours().len(),
                answer.flattened
            );
        }
    }
    // What a hand on a mouse waits for: two shapes of the size people draw.
    for count in [50, 500] {
        let a = ring(3, count, Point::new(0.0, 0.0), 300.0, true);
        let b = ring(4, count, Point::new(90.0, 40.0), 300.0, true);
        let took = timed(|| drop(combine(&a, &b, FillRule::NonZero, Operation::Union, &precision)));
        println!("two of {count} cubics, 300 across, Union: {took}");
    }
    let shapes: Path = (0..10_000u32)
        .flat_map(|i| {
            let at = Point::new(f64::from(i % 100) * 20.0, f64::from(i / 100) * 20.0);
            let shape =
                if i % 2 == 0 { Path::ellipse(at, 12.0, 9.0) } else { Path::polygon(at, 13.0, 6, f64::from(i)) };
            shape.expect("a shape").contours().to_vec()
        })
        .collect();
    let mut answer = None;
    let took = timed(|| answer = shapes.resolved(FillRule::NonZero, &precision).ok());
    println!("10,000 shapes united: {took}, {} contours", answer.map_or(0, |a| a.path.contours().len()));
    // Ten thousand rings one within the next, each a piece whose winding is sought from all those around it.
    let nested: Path = (0..10_000u32)
        .flat_map(|i| {
            let half = 11_000.0 - f64::from(i);
            Path::rectangle(-half, -half, 2.0 * half, 2.0 * half).expect("a square").contours().to_vec()
        })
        .collect();
    let took = timed(|| drop(nested.resolved(FillRule::EvenOdd, &precision)));
    println!("10,000 squares each within the last: {took}");
    for count in [1_000, 2_000, 8_000, 32_000] {
        let crowd = crowd(count);
        let mut answer = None;
        let took = timed(|| answer = Some(crowd.resolved(FillRule::NonZero, &precision)));
        let said = answer.expect("run").map_or_else(|refused| refused.to_string(), |_| "answered".to_string());
        println!("{count} cubics crowded in a twentieth of a unit: {took}, {said}");
    }
}
