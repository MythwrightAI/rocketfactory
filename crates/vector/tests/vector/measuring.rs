//! Lengths, against circles, a parabola's own formula and long sums; and places, against the lengths asked at.

use rocketfactory_vector::{Curve, Path, PathError, Point};

use super::{alone, every_curve, near, tangles};

#[test]
fn a_length_is_the_sum_of_its_steps() {
    for curve in every_curve(31, 80) {
        // The sum of chords falls short by the square of the step, so two sums give it to far better than either.
        let sum = |steps: u32| {
            let mut from = curve.start();
            (1..=steps)
                .map(|i| {
                    let to = curve.at(f64::from(i) / f64::from(steps));
                    let step = from.distance(to);
                    from = to;
                    step
                })
                .sum::<f64>()
        };
        let (coarse, fine) = (sum(4_000), sum(8_000));
        let length = alone(curve).contours()[0].measure(1e-9).expect("a measure").length();
        near(length, fine + (fine - coarse) / 3.0, 1e-5, &format!("{curve:?}"));
    }
}

#[test]
fn a_parabola_and_a_cusp_are_their_formulas() {
    let p = Point::new;
    // y = x² from 0 to 1: √5/2 + asinh(2)/4.
    let parabola = alone(Curve::Quadratic([p(0.0, 0.0), p(0.5, 0.0), p(1.0, 1.0)]));
    let length = parabola.contours()[0].measure(1e-12).expect("a measure").length();
    near(length, 1.478_942_857_544_597_4, 1e-12, "the parabola");
    // A line that runs out and back as a quadratic, 0 to 90 to 30 at its control: it turns where 0.6 of t has run, at
    // 54, and comes back 24.
    let back = alone(Curve::Quadratic([p(0.0, 0.0), p(90.0, 0.0), p(30.0, 0.0)]));
    near(back.contours()[0].measure(1e-9).expect("a measure").length(), 54.0 + 24.0, 1e-9, "out and back");
}

#[test]
fn a_tolerance_is_kept() {
    for curve in every_curve(32, 90) {
        let exact = alone(curve).contours()[0].measure(1e-10).expect("a measure").length();
        for tolerance in [1.0, 1e-2, 1e-5] {
            let length = alone(curve).contours()[0].measure(tolerance).expect("a measure").length();
            near(length, exact, tolerance, &format!("{curve:?}"));
        }
    }
    assert!(matches!(tangles(1, 1, 3).contours()[0].measure(0.0), Err(PathError::Tolerance { .. })));
}

#[test]
fn a_place_is_as_far_along_as_was_asked() {
    for seed in 0..12 {
        let path = tangles(seed, 1, 8);
        let contour = &path.contours()[0];
        let measured = contour.measure(1e-7).expect("a measure");
        let curves: Vec<Curve> = contour.curves().collect();
        let mut before = 0.0;
        let ends: Vec<f64> = curves
            .iter()
            .map(|curve| {
                before += alone(*curve).contours()[0].measure(1e-8).expect("a measure").length();
                before
            })
            .collect();
        for i in 0..=40 {
            let distance = measured.length() * f64::from(i) / 40.0;
            let place = measured.at(distance);
            let so_far = if place.segment == 0 { 0.0 } else { ends[place.segment - 1] };
            let part = alone(curves[place.segment].between(0.0, place.t));
            let run = so_far + part.contours()[0].measure(1e-8).expect("a measure").length();
            near(run, distance, 1e-6, "the length run to the place");
            assert_eq!(place.point, curves[place.segment].at(place.t));
        }
    }
}

#[test]
fn a_distance_past_the_ends_is_the_end() {
    let path = Path::rectangle(0.0, 0.0, 3.0, 4.0).expect("a rectangle");
    let measured = path.contours()[0].measure(1e-6).expect("a measure");
    near(measured.length(), 14.0, 1e-12, "the line that closes it counts");
    assert_eq!(measured.at(-5.0).point, Point::new(0.0, 0.0));
    assert_eq!(measured.at(f64::NAN).point, Point::new(0.0, 0.0));
    assert_eq!(measured.at(99.0).point, Point::new(0.0, 0.0));
    let corner = measured.at(3.0);
    assert_eq!((corner.segment, corner.point), (1, Point::new(3.0, 0.0)), "a corner belongs to what leaves it");
    assert_eq!(corner.direction, Some(Point::new(0.0, 1.0)));
    let point = Path::build().move_to(2.0, 2.0).close().finish().expect("a point");
    let measured = point.contours()[0].measure(1e-6).expect("a measure");
    assert_eq!((measured.length(), measured.at(1.0).point), (0.0, Point::new(2.0, 2.0)));
    assert_eq!(measured.at(0.0).direction, None);
}

#[test]
fn a_tolerance_finer_than_f64_tells_is_met_as_near_as_it_does() {
    // A cusp, and curves at random, asked for what no arithmetic here can give: each ends, and is as right as a tolerance
    // it can meet. The first did not end in five seconds, nor one of these in ten.
    let p = Point::new;
    let cusp = Curve::Cubic([p(0.0, 0.0), p(100.0, 100.0), p(0.0, 100.0), p(100.0, 0.0)]);
    for curve in std::iter::once(cusp).chain(every_curve(33, 600)) {
        let path = alone(curve);
        let contour = &path.contours()[0];
        let length = contour.measure(1e-9).expect("a measure").length();
        for tolerance in [1e-16, 1e-17, 1e-300] {
            let measured = contour.measure(tolerance).expect("a measure");
            near(measured.length(), length, 1e-9, &format!("{curve:?} to {tolerance}"));
            let half = measured.at(length / 2.0);
            let run = alone(curve.between(0.0, half.t)).contours()[0].measure(1e-9).expect("a measure").length();
            near(run, length / 2.0, 1e-8, &format!("the place half way along {curve:?}"));
        }
    }
    // Ten thousand segments share one tolerance, each a ten thousandth of it.
    let path = tangles(8, 1, 10_000);
    assert!(path.contours()[0].measure(1e-12).is_ok());
    let said = PathError::TooManyPieces { most: 4_096 }.to_string();
    assert!(said.contains("4096 pieces") && said.ends_with('.'), "{said}");
}

#[test]
fn the_end_has_the_direction_of_what_came_to_it() {
    // A last segment of no length, as many files have, is no way to run.
    let path = Path::build().move_to(0.0, 0.0).line_to(3.0, 0.0).line_to(3.0, 0.0).line_to(3.0, 0.0).finish();
    let measured = path.expect("a path").contours()[0].measure(1e-6).expect("a measure");
    let end = measured.at(3.0);
    assert_eq!((end.segment, end.t, end.direction), (0, 1.0, Some(Point::new(1.0, 0.0))));
}
