//! The nearest point, against a search of every curve.

use rocketfactory_vector::{Path, Point};

use super::{near, noise, somewhere, tangles};

#[test]
fn it_is_as_near_as_a_search_finds() {
    let mut next = noise(41);
    for seed in 0..30 {
        let path = tangles(seed, 2, 6);
        for _ in 0..8 {
            let to = somewhere(&mut next, 300.0);
            let found = path.nearest(to).expect("a path");
            let mut searched = f64::INFINITY;
            for contour in path.contours() {
                for curve in contour.curves() {
                    for i in 0..=2_000 {
                        searched = searched.min(curve.at(f64::from(i) / 2_000.0).distance(to));
                    }
                }
            }
            assert!(found.distance <= searched, "{} found, {searched} searched", found.distance);
            assert!(found.distance >= searched - 0.1, "nearer than the path comes");
            let curve = path.contours()[found.contour].curves().nth(found.segment).expect("its curve");
            assert!(curve.at(found.t).distance(found.point) < 1e-12, "its t is its point's");
            near(found.point.distance(to), found.distance, 1e-12, "its distance is its point's");
        }
    }
}

#[test]
fn a_point_of_the_path_is_its_own() {
    for seed in 0..20 {
        let path = tangles(seed, 1, 6);
        for (segment, curve) in path.contours()[0].curves().enumerate() {
            let found = path.nearest(curve.at(0.37)).expect("a path");
            assert!(found.distance < 1e-7, "segment {segment}: {}", found.distance);
        }
    }
}

#[test]
fn the_first_of_several_is_given_and_nothing_has_none() {
    let square = Path::rectangle(0.0, 0.0, 2.0, 2.0).expect("a square");
    let found = square.nearest(Point::new(1.0, 1.0)).expect("a square");
    assert_eq!((found.segment, found.point), (0, Point::new(1.0, 0.0)), "of four sides as near");
    let found = square.nearest(Point::new(-1.0, 1.5)).expect("a square");
    assert_eq!((found.segment, found.point), (3, Point::new(0.0, 1.5)), "the line that closes it counts");
    assert_eq!(Path::default().nearest(Point::new(0.0, 0.0)), None);
    assert_eq!(square.nearest(Point::new(f64::NAN, 0.0)), None);
    let point = Path::build().move_to(3.0, 4.0).close().finish().expect("a point");
    assert_eq!(point.nearest(Point::new(0.0, 0.0)).map(|n| n.distance), Some(5.0));
}

#[test]
fn a_point_where_three_places_fall_together_finds_it() {
    // The centre of the bend of y = x² at its foot: the three places where the line to it stands square are one, at
    // t = 1/2 exactly, where the distance's slope and the slope's slope are both 0.
    let (a, b, c) = (Point::new(-1.0, 1.0), Point::new(0.0, -1.0), Point::new(1.0, 1.0));
    let found = super::alone(rocketfactory_vector::Curve::Quadratic([a, b, c])).nearest(Point::new(0.0, 0.5));
    assert_eq!(found.map(|n| (n.t, n.distance)), Some((0.5, 0.5)));
}

#[test]
fn a_place_that_falls_at_the_end_of_a_stretch_is_not_lost() {
    // The same three places as one, at a t that f64 does not hold: the polynomial comes to exactly 0 where a stretch of
    // it ends. Its ends alone were compared, and gave 5.2498.
    let y = |x: f64| 0.1 * x * x;
    let parabola = |from: f64, to: f64| {
        let middle = 0.5 * (from + to);
        let control = Point::new(middle, y(from) + 0.2 * from * (middle - from));
        super::alone(rocketfactory_vector::Curve::Quadratic([
            Point::new(from, y(from)),
            control,
            Point::new(to, y(to)),
        ]))
    };
    let found = parabola(-4.0, 7.0).nearest(Point::new(0.0, 5.0)).expect("a path");
    near(found.distance, 5.0, 1e-12, "its foot is nearest the centre of its bend");
    for from in 1..60 {
        for to in 1..34 {
            let (from, to) = (-0.25 * f64::from(from), 0.5 * f64::from(to));
            let found = parabola(from, to).nearest(Point::new(0.0, 5.0)).expect("a path");
            near(found.distance, 5.0, 1e-12, &format!("from {from} to {to}"));
        }
    }
    // And turned and moved about, where the zero is met by rounding alone.
    let mut next = noise(43);
    for case in 0..3_000 {
        let (from, to) = (-9.0 * next() - 0.1, 9.0 * next() + 0.1);
        let place = rocketfactory_vector::turn(360.0 * next(), Point::new(50.0 * next(), 50.0 * next()));
        let (x, y) = place.apply((0.0, 5.0));
        let found = parabola(from, to).transformed(&place).expect("near").nearest(Point::new(x, y)).expect("a path");
        near(found.distance, 5.0, 1e-9, &format!("case {case}"));
    }
}
