//! The vector crate's tests, one binary, which ./check runs natively and as WebAssembly.
//!
//! `booleans` holds them to the paths' own windings at thousands of points, to laws of areas and to cases by hand;
//! `building` holds a path to what it was drawn with and every refusal to its sentence; `curves` holds evaluating,
//! splitting, bounds and area to dense sampling and to each other; `flattening` holds polylines to their tolerance and
//! to the same points from either end; `measuring` holds lengths to circles, parabolas and long sums, and places to the
//! lengths they were asked at; `nearest` holds the nearest point to a search of every curve; `inside` holds windings to
//! turns counted by angle; `drawings` holds a drawing to the same
//! laid by hand, and arcs to their ellipses; `filling` holds each pixel's cover to a slow reading of the same lines, and `layers` what is
//! laid into a layer and a mask to its arithmetic by hand; `shapes` holds the shapes to their areas; `strokes` holds outlines to every point
//! within half the width of the path, and `offsets` to the distance; `everywhere` pins the numbers themselves, so a
//! machine that computes others fails.

mod booleans;
mod building;
mod contacts;
mod curves;
mod drawings;
mod everywhere;
mod filling;
mod flattening;
mod inside;
mod layers;
mod measuring;
mod nearest;
mod offsets;
mod shapes;
mod strokes;

use rocketfactory_vector::{Contour, Curve, Path, Point, Segment};

/// The same numbers on every machine: a linear congruential generator, uniform in 0..1.
fn noise(seed: u64) -> impl FnMut() -> f64 {
    let mut state = seed;
    move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A point of the square of side `reach` about the origin.
fn somewhere(next: &mut impl FnMut() -> f64, reach: f64) -> Point {
    Point::new((next() - 0.5) * reach, (next() - 0.5) * reach)
}

/// Curves of every kind at random, and the ones that go wrong: points one on another, a cusp, a loop, a line drawn as a
/// cubic, a curve that ends where it starts.
fn every_curve(seed: u64, count: usize) -> Vec<Curve> {
    let mut next = noise(seed);
    let p = Point::new;
    let mut all = vec![
        Curve::Cubic([p(0.0, 0.0), p(100.0, 100.0), p(0.0, 100.0), p(100.0, 0.0)]),
        Curve::Cubic([p(0.0, 0.0), p(150.0, 100.0), p(-50.0, 100.0), p(100.0, 0.0)]),
        Curve::Cubic([p(0.0, 0.0), p(10.0, 0.0), p(20.0, 0.0), p(30.0, 0.0)]),
        Curve::Cubic([p(0.0, 0.0), p(40.0, 0.0), p(-20.0, 0.0), p(30.0, 0.0)]),
        Curve::Cubic([p(5.0, 5.0), p(60.0, 40.0), p(-60.0, 40.0), p(5.0, 5.0)]),
        Curve::Cubic([p(5.0, 5.0), p(5.0, 5.0), p(60.0, 40.0), p(80.0, 0.0)]),
        Curve::Cubic([p(5.0, 5.0), p(60.0, 40.0), p(80.0, 0.0), p(80.0, 0.0)]),
        Curve::Cubic([p(5.0, 5.0), p(5.0, 5.0), p(80.0, 0.0), p(80.0, 0.0)]),
        Curve::Quadratic([p(0.0, 0.0), p(50.0, 80.0), p(0.0, 0.0)]),
        Curve::Quadratic([p(0.0, 0.0), p(90.0, 0.0), p(30.0, 0.0)]),
    ];
    for i in 0..count {
        let mut point = || somewhere(&mut next, 200.0);
        all.push(match i % 3 {
            0 => Curve::Line([point(), point()]),
            1 => Curve::Quadratic([point(), point(), point()]),
            _ => Curve::Cubic([point(), point(), point(), point()]),
        });
    }
    all
}

/// One open contour of a curve alone.
fn alone(curve: Curve) -> Path {
    Path::new(vec![Contour::new(curve.start(), vec![curve.into()], false).expect("a path's points")])
}

/// Closed contours at random, crossing themselves as they like.
fn tangles(seed: u64, contours: usize, segments: usize) -> Path {
    let mut next = noise(seed);
    (0..contours)
        .map(|_| {
            let start = somewhere(&mut next, 200.0);
            let drawn = (0..segments)
                .map(|_| {
                    let kind = next();
                    let mut point = || somewhere(&mut next, 200.0);
                    if kind < 0.3 {
                        Segment::Line(point())
                    } else if kind < 0.6 {
                        Segment::Quadratic(point(), point())
                    } else {
                        Segment::Cubic(point(), point(), point())
                    }
                })
                .collect();
            Contour::new(start, drawn, true).expect("a path's points")
        })
        .collect()
}

/// Whether two numbers are within `off` of each other.
#[track_caller]
fn near(a: f64, b: f64, off: f64, what: &str) {
    assert!((a - b).abs() <= off, "{what}: {a} and {b} are {} apart, more than {off}", (a - b).abs());
}
