//! Polylines stay within their tolerance and read a curve the same from either end.

use rocketfactory_vector::{DEFAULT_TOLERANCE, Path, PathError, Point, Polyline};

use super::{alone, every_curve, tangles};

/// The distance from `p` to the polyline.
fn distance(line: &Polyline, p: Point) -> f64 {
    let close = line.closed.then(|| [line.points[line.points.len() - 1], line.points[0]]);
    let pairs = line.points.windows(2).map(|w| [w[0], w[1]]).chain(close);
    pairs
        .map(|[a, b]| {
            let along = b - a;
            let t = (along.dot(p - a) / along.dot(along)).clamp(0.0, 1.0);
            a.lerp(b, t).distance(p)
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn no_line_strays_past_the_tolerance() {
    for tolerance in [1.0, DEFAULT_TOLERANCE, 1e-3] {
        let mut furthest = 0.0f64;
        for curve in every_curve(21, 60) {
            let lines = alone(curve).flatten(tolerance).expect("lines");
            assert_eq!((lines[0].points[0], lines[0].points.last()), (curve.start(), Some(&curve.end())));
            if lines[0].points.len() > 1 {
                for i in 0..=997 {
                    furthest = furthest.max(distance(&lines[0], curve.at(f64::from(i) / 997.0)));
                }
            }
        }
        assert!(furthest <= tolerance, "{furthest} is past {tolerance}");
        assert!(furthest > tolerance / 4.0, "{furthest} of {tolerance}: far more lines than asked for");
    }
}

#[test]
fn a_curve_gives_the_same_points_from_either_end() {
    for curve in every_curve(22, 300) {
        let there = alone(curve).flatten(0.01).expect("lines");
        let mut back = alone(curve.reversed()).flatten(0.01).expect("lines");
        back[0].points.reverse();
        assert_eq!(there, back, "{curve:?}");
    }
}

#[test]
fn no_point_is_given_twice_running() {
    let path = Path::build()
        .move_to(0.0, 0.0)
        .line_to(0.0, 0.0)
        .line_to(5.0, 0.0)
        .cubic_to((5.0, 0.0), (5.0, 0.0), (5.0, 0.0))
        .line_to(5.0, 5.0)
        .line_to(0.0, 0.0)
        .close()
        .finish()
        .expect("a path");
    let p = Point::new;
    let lines = path.flatten(0.1).expect("lines");
    assert_eq!(lines, [Polyline { points: vec![p(0.0, 0.0), p(5.0, 0.0), p(5.0, 5.0)], closed: true }]);
}

#[test]
fn a_tolerance_is_a_number_above_0_and_lines_are_counted_first() {
    let path = tangles(2, 1, 9);
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(path.flatten(bad), Err(PathError::Tolerance { .. })), "{bad}");
    }
    for small in [1e-12, 1e-300, f64::MIN_POSITIVE] {
        let Err(PathError::TooManyLines { asked, most }) = path.flatten(small) else { panic!("{small} was let by") };
        assert!(asked > most);
    }
}
