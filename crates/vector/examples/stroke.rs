//! What strokes and offsets cost: a curve of 500 pieces and one of 10,000 stroked, whole and in dashes, and shapes of 50
//! and 500 curves grown and shrunk.
//!
//! `cargo run --release --offline --locked -p rocketfactory-vector --example stroke`

use std::time::Instant;

use rocketfactory_vector::{Cap, FillRule, Join, Path, Point, Precision, Stroke, turn};

/// The middle of seven runs, and the least and the most, in milliseconds.
fn timed(mut run: impl FnMut() -> usize) -> String {
    let mut made = 0;
    let mut took: Vec<f64> = (0..7)
        .map(|_| {
            let began = Instant::now();
            made = run();
            began.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    took.sort_by(f64::total_cmp);
    format!("{:8.2} ms ({:.2} to {:.2}), {made} segments", took[3], took[0], took[6])
}

/// A wavy ring of `count` cubics, `reach` from the origin give or take, smooth at every knot but a little.
fn ring(count: usize, reach: f64) -> Path {
    let step = 360.0 / count as f64;
    let at = |degrees: f64, out: f64| turn(degrees, Point::default()).apply((out, 0.0));
    // Each knot out by up to a seventh of the way between two.
    let deep = reach * step.to_radians() / 7.0;
    let wave = |i: usize| reach + deep * f64::from((i % count * 7_919 % 101) as u32) / 101.0;
    let knot = |i: usize, off: f64| at(step * (i as f64 + off), wave(i));
    let mut drawn = Path::build().move_to(knot(0, 0.0).0, knot(0, 0.0).1);
    for i in 0..count {
        drawn = drawn.cubic_to(knot(i, 0.33), knot(i + 1, -0.33), knot(i + 1, 0.0));
    }
    drawn.close().finish().expect("a ring")
}

fn segments(path: &Path) -> usize {
    path.contours().iter().map(|contour| contour.segments().len()).sum()
}

fn main() {
    let round = Stroke { join: Join::Round, cap: Cap::Round, ..Stroke::new(6.0) };
    for (count, reach) in [(50, 300.0), (500, 2_000.0), (10_000, 20_000.0)] {
        let path = ring(count, reach);
        let stroked = |stroke: &Stroke| segments(&path.stroked(stroke, 1.0 / 64.0).expect("a stroke"));
        println!("{count} cubics, stroked 6 wide:       {}", timed(|| stroked(&round)));
        let dashed = Stroke { dashes: vec![12.0, 9.0], ..round.clone() };
        println!("{count} cubics, in dashes:            {}", timed(|| stroked(&dashed)));
        for distance in [3.0, -3.0] {
            let moved = || {
                let answer = path.offset(distance, Join::Round, FillRule::NonZero, &Precision::default());
                segments(&answer.expect("an answer").path)
            };
            println!("{count} cubics, offset by {distance:>2}:         {}", timed(moved));
        }
    }
}
