//! Evaluating, splitting, bounds and area, held to dense sampling and to each other.

use rocketfactory_vector::{Contour, Curve, Path, Point, Segment};

use super::{alone, every_curve, near, noise, tangles};

#[test]
fn a_part_of_a_curve_runs_along_it() {
    let mut next = noise(1);
    for curve in every_curve(11, 120) {
        let (t0, t1) = (next(), next());
        let part = curve.between(t0, t1);
        for i in 0..=8 {
            let u = f64::from(i) / 8.0;
            let off = part.at(u).distance(curve.at(t0 + (t1 - t0) * u));
            assert!(off < 1e-11, "{curve:?} from {t0} to {t1} is {off} off at {u}");
        }
        let (a, b) = curve.split(t0);
        assert_eq!((a.start(), b.end()), (curve.start(), curve.end()), "its ends are kept to the bit");
        assert_eq!(a.end(), b.start(), "and the parts meet to the bit");
        let cubic = Curve::Cubic(curve.to_cubic());
        assert!(cubic.at(t0).distance(curve.at(t0)) < 1e-11, "the same curve as a cubic");
    }
}

#[test]
fn velocity_is_how_the_point_moves() {
    for curve in every_curve(12, 60) {
        for t in [0.1, 0.45, 0.9] {
            let step = 1e-6;
            let moved = (curve.at(t + step) - curve.at(t - step)) * (0.5 / step);
            assert!(moved.distance(curve.velocity(t)) < 1e-5, "{curve:?} at {t}");
            let turned = (curve.velocity(t + step) - curve.velocity(t - step)) * (0.5 / step);
            assert!(turned.distance(curve.acceleration(t)) < 1e-4, "{curve:?} at {t}");
        }
    }
}

#[test]
fn a_curve_has_a_direction_wherever_it_goes_somewhere() {
    let p = Point::new;
    for curve in every_curve(13, 60) {
        for t in [0.0, 0.5, 1.0] {
            let way = curve.direction(t).unwrap_or_else(|| panic!("{curve:?} has no direction at {t}"));
            near(way.length(), 1.0, 1e-12, "its length");
        }
    }
    // Where control points stand on the ends, it sets off and arrives the way the curve does.
    let still = Curve::Cubic([p(0.0, 0.0), p(0.0, 0.0), p(10.0, 0.0), p(10.0, 0.0)]);
    assert_eq!((still.direction(0.0), still.direction(1.0)), (Some(p(1.0, 0.0)), Some(p(1.0, 0.0))));
    let late = Curve::Cubic([p(0.0, 0.0), p(0.0, 0.0), p(0.0, 0.0), p(0.0, 7.0)]);
    assert_eq!(late.direction(0.0), Some(p(0.0, 1.0)));
    // At a cusp it is the way it leaves.
    let cusp = Curve::Cubic([p(0.0, 0.0), p(100.0, 100.0), p(0.0, 100.0), p(100.0, 0.0)]);
    let way = cusp.direction(0.5).expect("a direction");
    assert!(way.y < -0.99, "{way:?}");
    assert_eq!(Curve::Line([p(3.0, 3.0); 2]).direction(0.5), None);
}

#[test]
fn bounds_hold_the_curve_and_touch_it() {
    for curve in every_curve(14, 200) {
        let bounds = curve.bounds();
        let hull = curve.hull();
        assert!(hull.union(bounds) == hull, "the control points' box holds it");
        let mut seen = rocketfactory_vector::Bounds::of(curve.start());
        for i in 0..=4_000 {
            seen = seen.with(curve.at(f64::from(i) / 4_000.0));
        }
        for (said, found) in [
            (bounds.least.x, seen.least.x),
            (bounds.least.y, seen.least.y),
            (-bounds.most.x, -seen.most.x),
            (-bounds.most.y, -seen.most.y),
        ] {
            assert!(said <= found + 1e-12, "{curve:?}: {bounds:?} leaves out {seen:?}");
            assert!(said >= found - 1e-4, "{curve:?}: {bounds:?} is larger than {seen:?}");
        }
    }
}

#[test]
fn bounds_are_pixels_outward() {
    let path = Path::rectangle(-0.5, 1.25, 2.0, 3.0).expect("a rectangle");
    let pixels = path.bounds().expect("bounds").pixels();
    assert_eq!(pixels, rocketfactory_core::Rect::new(-1, 1, 2, 5));
    let far = Path::rectangle(-4e9, 0.0, 8e9, 1.0).expect("a rectangle").bounds().expect("bounds").pixels();
    assert_eq!((far.x0, far.x1), (i32::MIN, i32::MAX), "past the canvas it stops at its ends");
}

#[test]
fn area_is_what_the_lines_enclose() {
    // A curve's share of the area, against the shoelace sum of its points: the sum's error falls as the square of the
    // steps, so two sums, one of twice the steps, give the area to far better than either.
    let shoelace = |path: &Path, steps: u32| {
        let mut sum = 0.0;
        for contour in path.contours() {
            for curve in contour.outline() {
                let mut from = curve.start();
                for i in 1..=steps {
                    let to = curve.at(f64::from(i) / f64::from(steps));
                    sum += from.cross(to);
                    from = to;
                }
            }
        }
        sum / 2.0
    };
    for seed in 0..20 {
        let path = tangles(seed, 2, 7);
        let (coarse, fine) = (shoelace(&path, 200), shoelace(&path, 400));
        near(path.area(), fine + (fine - coarse) / 3.0, 1e-4, "the area");
    }
    for curve in every_curve(15, 60) {
        let path = alone(curve);
        let (coarse, fine) = (shoelace(&path, 200), shoelace(&path, 400));
        near(path.area(), fine + (fine - coarse) / 3.0, 1e-4, "a curve closed by a line");
    }
}

#[test]
fn area_is_kept_far_from_the_origin() {
    // A shape 3 units wide, 4 billion units out: worked out about the origin its digits would be lost in those of the
    // distance. The corners there are quarters, which f64 still holds exactly.
    let far = Path::build().move_to(4e9, -4e9).line_to(4e9 + 3.0, -4e9).line_to(4e9 + 3.0, -4e9 + 0.25).close();
    assert_eq!(far.finish().expect("a path").area(), 0.375);
}

#[test]
fn what_is_asked_of_a_path_is_the_same_far_from_the_origin() {
    // Points on whole 1,024ths, which f64 holds as exactly out there, so the path is the same to the bit but for where it
    // is. f64 tells points apart by 2^-20 there, and what is worked out is out by a few of those.
    let far = Point::new(4_200_000_000.0, -4_100_000_000.0);
    let mut next = noise(15);
    for seed in 0..20 {
        let to = |by: Point| {
            let whole = |p: Point| Point::new((p.x * 1_024.0).round() / 1_024.0, (p.y * 1_024.0).round() / 1_024.0);
            let contours = tangles(seed, 1, 6);
            let contours = contours.contours().iter().map(|contour| {
                let segments = contour.segments().iter().map(|segment| match *segment {
                    Segment::Line(a) => Segment::Line(whole(a) + by),
                    Segment::Quadratic(a, b) => Segment::Quadratic(whole(a) + by, whole(b) + by),
                    Segment::Cubic(a, b, c) => Segment::Cubic(whole(a) + by, whole(b) + by, whole(c) + by),
                });
                Contour::new(whole(contour.start()) + by, segments.collect(), true).expect("near")
            });
            contours.collect::<Path>()
        };
        let (here, there) = (to(Point::default()), to(far));
        let out = 1e-5;
        let (a, b) = (here.bounds().expect("bounds"), there.bounds().expect("bounds"));
        assert!((b.least - far).distance(a.least) < out && (b.most - far).distance(a.most) < out, "seed {seed}");
        let measured = [&here, &there].map(|p| p.contours()[0].measure(1e-7).expect("a measure"));
        near(measured[0].length(), measured[1].length(), out, "the length");
        for i in 0..9 {
            let [a, b] = [0, 1].map(|k| measured[k].at(measured[0].length() * f64::from(i) / 9.0).point);
            assert!((b - far).distance(a) < out, "seed {seed}: the place {i} ninths along");
            let at = super::somewhere(&mut next, 240.0);
            let at = Point::new(at.x.round(), at.y.round());
            let distance = |path: &Path, at| path.nearest(at).expect("a path").distance;
            near(distance(&here, at), distance(&there, at + far), out, "how near");
        }
        let lines = [&here, &there].map(|p| p.flatten(1e-2).expect("lines").remove(0).points);
        assert_eq!(lines[0].len(), lines[1].len());
        assert!(lines[0].iter().zip(&lines[1]).all(|(&a, &b)| (b - far).distance(a) < out), "seed {seed}");
    }
}
