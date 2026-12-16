//! The shapes, held to their areas and to where they reach.

use std::f64::consts::PI;

use rocketfactory_vector::{DEFAULT_TOLERANCE, Path, PathError, Point, turn};

use super::near;

const ORIGIN: Point = Point::new(0.0, 0.0);

#[test]
fn each_has_its_area_and_runs_clockwise() {
    let area = |path: Result<Path, PathError>| path.expect("a shape").area();
    assert_eq!(area(Path::rectangle(3.0, 4.0, 5.0, 6.0)), 30.0);
    // Four cubics are a circle to 3 parts in 10,000 of its radius, always outside it, so a little over in area.
    let circle = area(Path::ellipse(Point::new(7.0, -2.0), 10.0, 10.0));
    near(circle, 100.0 * PI, 0.1, "a circle");
    assert!(circle > 100.0 * PI);
    near(area(Path::ellipse(ORIGIN, 4.0, 10.0)), circle * 0.4, 1e-9, "an ellipse is a circle stretched");
    let rounded = area(Path::rounded_rectangle(0.0, 0.0, 100.0, 50.0, 8.0));
    near(rounded, 5_000.0 - (4.0 - circle / 100.0) * 64.0, 1e-9, "corners rounded off");
    for sides in [3, 4, 7, 40] {
        let n = f64::from(sides);
        let whole = n / 2.0 * 100.0 * (2.0 * PI / n).sin();
        near(area(Path::polygon(ORIGIN, 10.0, sides, 12.0)), whole, 1e-10, "a polygon");
    }
    near(area(Path::star(ORIGIN, 10.0, 4.0, 5, 0.0)), 5.0 * 40.0 * (PI / 5.0).sin(), 1e-10, "a star");
}

#[test]
fn a_circle_is_round() {
    // As round as the tolerance whatever its size, by as many arcs as that takes and no more.
    let round = |circle: Path, radius: f64, tolerance: f64, arcs: usize| {
        assert_eq!(circle.contours()[0].segments().len(), arcs, "of radius {radius}");
        for curve in circle.contours()[0].curves() {
            for i in 0..=100 {
                let out = curve.at(f64::from(i) / 100.0).length() - radius;
                assert!((-radius * 1e-12..=tolerance).contains(&out), "{out} out of {radius}");
            }
        }
    };
    for (radius, arcs) in [(1.0, 4), (57.0, 4), (58.0, 8), (3_600.0, 8), (3_700.0, 16), (10_000.0, 16), (1e6, 32)] {
        round(Path::ellipse(ORIGIN, radius, radius).expect("a circle"), radius, DEFAULT_TOLERANCE, arcs);
    }
    round(Path::ellipse_within(ORIGIN, 1.0, 1.0, 1e-9).expect("a circle"), 1.0, 1e-9, 64);
    assert!(matches!(Path::ellipse_within(ORIGIN, 1.0, 1.0, 0.0), Err(PathError::Tolerance { .. })));
    let circle = Path::ellipse(ORIGIN, 1_000.0, 1_000.0).expect("a circle");
    let bounds = circle.bounds().expect("bounds");
    assert_eq!((bounds.least, bounds.most), (Point::new(-1_000.0, -1_000.0), Point::new(1_000.0, 1_000.0)));
}

#[test]
fn a_radius_is_held_to_half_the_side() {
    let pill = Path::rounded_rectangle(0.0, 0.0, 30.0, 10.0, 99.0).expect("a pill");
    assert_eq!(pill.contours()[0].segments().len(), 6, "its short sides have no straight part");
    assert_eq!(pill.bounds().map(|b| (b.width(), b.height())), Some((30.0, 10.0)));
    let sharp = Path::rounded_rectangle(0.0, 0.0, 30.0, 10.0, 0.0);
    assert_eq!(sharp, Path::rectangle(0.0, 0.0, 30.0, 10.0));
}

#[test]
fn the_first_corner_is_up_and_a_turn_is_clockwise() {
    let start = |degrees| Path::polygon(ORIGIN, 10.0, 4, degrees).expect("a polygon").contours()[0].start();
    assert_eq!(start(0.0), Point::new(0.0, -10.0));
    assert_eq!(start(90.0), Point::new(10.0, 0.0), "a quarter turn is exact");
    assert_eq!(start(-270.0), start(90.0));
    assert_eq!(start(360_090.0), start(90.0));
    let (x, y) = turn(90.0, Point::new(5.0, 5.0)).apply((6.0, 5.0));
    assert_eq!((x, y), (5.0, 6.0));
    for degrees in [-700.5, -45.0, -1.0, 0.1, 30.0, 44.9, 45.1, 133.0, 1e6 + 0.5] {
        let (x, y) = turn(degrees, ORIGIN).apply((1.0, 0.0));
        let (sin, cos) = (degrees % 360.0).to_radians().sin_cos();
        near(x, cos, 1e-15, "the cosine");
        near(y, sin, 1e-15, "the sine");
    }
}

#[test]
fn a_shape_of_no_size_is_refused() {
    for path in [
        Path::rectangle(0.0, 0.0, 0.0, 1.0),
        Path::rectangle(0.0, 0.0, 1.0, -1.0),
        Path::rounded_rectangle(0.0, 0.0, 9.0, 9.0, -1.0),
        Path::ellipse(ORIGIN, 0.0, 1.0),
        Path::polygon(ORIGIN, 1.0, 2, 0.0),
        Path::polygon(ORIGIN, 1.0, u32::MAX, 0.0),
        Path::star(ORIGIN, 1.0, 1.0, 1, 0.0),
        Path::star(ORIGIN, 1.0, 0.0, 5, 0.0),
    ] {
        assert!(matches!(path, Err(PathError::Shape { .. })), "{path:?}");
    }
    assert!(matches!(Path::ellipse(ORIGIN, f64::NAN, 1.0), Err(PathError::NotFinite { .. })));
    assert!(matches!(Path::polygon(ORIGIN, 1.0, 5, f64::INFINITY), Err(PathError::NotFinite { .. })));
    assert!(matches!(Path::rectangle(0.0, 0.0, 1e300, 1.0), Err(PathError::OutOfRange { .. })));
}

#[test]
fn every_curve_of_a_shape_lies_where_its_shape_does() {
    // Round corners: on a circle of the radius about the point that far in from both sides, and its sides on the box's.
    let (wide, tall, radius) = (100.0, 50.0, 8.0);
    let rounded = Path::rounded_rectangle(3.0, 4.0, wide, tall, radius).expect("a rectangle");
    let mut round = 0;
    for curve in rounded.contours()[0].curves() {
        for i in 0..=20 {
            let at = curve.at(f64::from(i) / 20.0) - Point::new(3.0 + wide / 2.0, 4.0 + tall / 2.0);
            // Past the corner's centre both ways, or on a side.
            let (x, y) = (at.x.abs() - (wide / 2.0 - radius), at.y.abs() - (tall / 2.0 - radius));
            let out = Point::new(x.max(0.0), y.max(0.0)).length() - radius;
            assert!((-1e-9..=radius / 3_600.0).contains(&out), "{at:?} is {out} out of {curve:?}");
            round += i32::from(x > 1e-9 && y > 1e-9);
        }
    }
    assert_eq!(round, 4 * 19, "four round corners");
    let ellipse = Path::ellipse(Point::new(5.0, -7.0), 40.0, 9.0).expect("an ellipse");
    for curve in ellipse.contours()[0].curves() {
        for i in 0..=20 {
            let at = curve.at(f64::from(i) / 20.0) - Point::new(5.0, -7.0);
            let out = Point::new(at.x / 40.0, at.y / 9.0).length() - 1.0;
            assert!((-1e-12..=1.0 / 3_600.0).contains(&out), "{at:?} is {out} out");
        }
    }
    // A polygon's corners and a star's: each as far out as was said, and the same turn on from the one before.
    let about = Point::new(-2.0, 11.0);
    let polygon = Path::polygon(about, 10.0, 7, 12.0).expect("a polygon");
    let star = Path::star(about, 10.0, 4.0, 5, 12.0).expect("a star");
    for (shape, reach) in [(polygon, vec![10.0; 7]), (star, [10.0, 4.0].repeat(5))] {
        let corners: Vec<Point> = shape.contours()[0].curves().map(|c| c.start() - about).collect();
        assert_eq!(corners.len(), reach.len());
        let step = 360.0 / reach.len() as f64;
        for (i, (corner, reach)) in corners.iter().zip(&reach).enumerate() {
            let (x, y) = turn(12.0 + step * i as f64, ORIGIN).apply((0.0, -reach));
            assert!(corner.distance(Point::new(x, y)) < 1e-12, "corner {i} at {corner:?}");
        }
    }
}
