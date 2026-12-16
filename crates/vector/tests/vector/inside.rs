//! Windings, against the turns a point sees the path make, and rules.

use rocketfactory_vector::{FillRule, Path, Point};

use super::{noise, somewhere, tangles};

/// The winding by angle: the turn from each step of the path to the next as seen from `at`, summed. Slow, and a way of
/// counting that shares nothing with a ray.
fn turns(path: &Path, at: Point) -> i32 {
    let mut sum = 0.0;
    for contour in path.contours() {
        for curve in contour.outline() {
            let mut from = curve.start() - at;
            for i in 1..=2_000 {
                let to = curve.at(f64::from(i) / 2_000.0) - at;
                sum += from.cross(to).atan2(from.dot(to));
                from = to;
            }
        }
    }
    (sum / std::f64::consts::TAU).round() as i32
}

#[test]
fn a_winding_is_the_turns_seen_from_the_point() {
    let mut next = noise(51);
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..40 {
        let path = tangles(seed, 2, 6);
        for _ in 0..12 {
            let at = somewhere(&mut next, 220.0);
            // On the path itself either side's count will do, so a point that near says nothing.
            if path.nearest(at).expect("a path").distance > 0.5 {
                let winding = path.winding(at);
                assert_eq!(winding, turns(&path, at), "seed {seed} at {at:?}");
                seen.insert(winding);
            }
        }
    }
    assert!(seen.len() >= 5, "only {seen:?} were met");
}

#[test]
fn a_ray_through_corners_counts_each_once() {
    // Every corner of these stands level with the point asked about, or another corner does.
    let star = Path::star(Point::new(0.0, 0.0), 10.0, 4.0, 6, 0.0).expect("a star");
    let diamond = Path::polygon(Point::new(0.0, 0.0), 10.0, 4, 0.0).expect("a diamond");
    let round = Path::ellipse(Point::new(0.0, 0.0), 10.0, 10.0).expect("a circle");
    for shape in [&star, &diamond, &round] {
        for contour in shape.contours() {
            for curve in contour.curves() {
                let corner = curve.start();
                for x in [corner.x - 1e-3, corner.x + 1e-3, 50.0, -50.0] {
                    let at = Point::new(x, corner.y);
                    let inside = i32::from(turns(shape, at) != 0);
                    assert_eq!(shape.winding(at), inside, "{at:?}");
                }
            }
        }
    }
}

#[test]
fn the_rules_fill_what_they_say() {
    let rectangle = |x: f64, w: f64| Path::rectangle(x, 0.0, w, 10.0).expect("a rectangle").contours()[0].clone();
    let nested = Path::new(vec![rectangle(0.0, 30.0), rectangle(10.0, 10.0)]);
    let at = |x: f64| Point::new(x, 5.0);
    assert_eq!((nested.winding(at(5.0)), nested.winding(at(15.0)), nested.winding(at(35.0))), (1, 2, 0));
    assert!(nested.contains(at(15.0), FillRule::NonZero) && !nested.contains(at(15.0), FillRule::EvenOdd));
    let hole = Path::new(vec![rectangle(0.0, 30.0), rectangle(10.0, 10.0).reversed()]);
    assert!(!hole.contains(at(15.0), FillRule::NonZero) && hole.contains(at(5.0), FillRule::NonZero));
    assert!(FillRule::EvenOdd.fills(-3) && !FillRule::EvenOdd.fills(-2) && FillRule::NonZero.fills(-2));
    // An open contour is filled as if closed.
    let open = Path::build().move_to(0.0, 0.0).line_to(10.0, 0.0).line_to(10.0, 10.0).finish().expect("a path");
    assert_eq!(open.winding(Point::new(8.0, 2.0)), 1);
}

#[test]
fn it_holds_far_from_the_origin() {
    let far = Path::ellipse(Point::new(4e9, -4e9), 8.0, 8.0).expect("a circle");
    assert_eq!(far.winding(Point::new(4e9 + 7.0, -4e9)), 1);
    assert_eq!(far.winding(Point::new(4e9 + 9.0, -4e9)), 0);
    assert_eq!(far.winding(Point::new(4e9 + 6.0, -4e9 + 6.0)), 0);
}

#[test]
fn on_the_path_it_is_the_count_of_one_side_or_the_other() {
    for seed in 0..60 {
        let path = tangles(seed, 2, 6);
        for curve in path.contours().iter().flat_map(|c| c.curves().collect::<Vec<_>>()) {
            for t in [0.0, 0.37, 0.5, 0.81] {
                let (at, way) = (curve.at(t), curve.direction(t).expect("a direction"));
                let aside = Point::new(-way.y, way.x) * 1e-6;
                // At a corner there are more than two sides.
                let beside = [path.winding(at + aside), path.winding(at - aside)];
                let count = path.winding(at);
                assert!(t == 0.0 || beside.contains(&count), "seed {seed}, {at:?}: {count}, beside it {beside:?}");
            }
        }
    }
}
