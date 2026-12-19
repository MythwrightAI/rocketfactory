//! Independent checks of the large rings and of contours meeting at one point.
use rocketfactory_vector::{Contour, FillRule, Operation, Path, Point, Precision, combine, turn};

type Edge = (Point, Point);

fn edges(path: &Path, step: f64) -> Vec<Edge> {
    let mut edges = Vec::new();
    for line in path.flatten(Precision::default().tolerance / 4.0).expect("lines") {
        assert!(line.closed);
        for (&a, &b) in line.points.iter().zip(line.points.iter().cycle().skip(1)) {
            // Validation reads the quarter-tolerance lines at the reported grid precision.
            let snap = |p: Point| Point::new((p.x / step).round(), (p.y / step).round());
            let (a, b) = (snap(a), snap(b));
            edges.push(if a.x <= b.x { (a, b) } else { (b, a) });
        }
    }
    edges
}

// Sweep from left to right. Independent of the solver's tree and pair predicate.
fn crossings(mut edges: Vec<Edge>) -> usize {
    edges.sort_unstable_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let mut count = 0;
    for (i, &(a, b)) in edges.iter().enumerate() {
        for &(c, d) in &edges[i + 1..] {
            if c.x > b.x {
                break;
            }
            if a.y.max(b.y) < c.y.min(d.y) || c.y.max(d.y) < a.y.min(b.y) {
                continue;
            }
            if a == c || a == d || b == c || b == d {
                continue;
            }
            let opposite = |a: Point, b: Point, c: Point, d: Point| (b - a).cross(c - a) * (b - a).cross(d - a) < 0.0;
            if opposite(a, b, c, d) && opposite(c, d, a, b) {
                count += 1;
            }
        }
    }
    count
}

fn laws(a: f64, b: f64, [union, intersection, subtract, exclude]: [f64; 4], bound: f64) -> bool {
    [(union + intersection) - (a + b), subtract - (a - intersection), exclude - (union - intersection)]
        .into_iter()
        .all(|error| error.abs() <= bound)
}

// These operands are simple clockwise outlines with disjoint interiors within each operand.
// Their signed areas therefore give filled areas independently of the solver.
fn check(a: &Path, b: &Path, probes: &[Point], bound: f64, circles: bool, counts: Option<[usize; 4]>) {
    let precision = Precision::default();
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        let mut areas = [0.0; 4];
        for (i, op) in Operation::ALL.into_iter().enumerate() {
            let result = combine(a, b, rule, op, &precision).expect("an answer");
            let path = &result.path;
            areas[i] = path.area();
            if let Some(counts) = counts {
                assert_eq!(path.contours().len(), counts[i], "{op:?}");
            }
            let band = 2.0 * precision.tolerance + 4.0 * result.step;
            if circles {
                println!("{rule:?} {op:?} area {} flattened {}", areas[i], result.flattened);
                for curve in path.contours().iter().flat_map(Contour::curves) {
                    for t in [0.0, 0.2, 0.5, 0.8, 1.0] {
                        assert!([a, b].iter().any(|p| p.nearest(curve.at(t)).is_some_and(|n| n.distance <= band)));
                    }
                }
            } else {
                assert_eq!(crossings(edges(path, result.step)), 0, "{rule:?} {op:?}");
            }
            let mut checked = 0;
            for &at in probes {
                if [a, b].iter().any(|p| p.nearest(at).is_some_and(|n| n.distance <= band)) {
                    continue;
                }
                let (inside, other) = (a.contains(at, rule), b.contains(at, rule));
                let expected = match op {
                    Operation::Union => inside || other,
                    Operation::Intersect => inside && other,
                    Operation::Subtract => inside && !other,
                    Operation::Exclude => inside != other,
                };
                assert_eq!(path.winding(at), i32::from(expected), "{rule:?} {op:?} at {at:?}");
                checked += 1;
            }
            assert!(checked > probes.len() / 2);
        }
        if circles {
            println!("union loss {}", a.area() + b.area() - areas[0]);
        }
        assert!(laws(a.area(), b.area(), areas, bound), "{areas:?} vs {} and {}", a.area(), b.area());
    }
}

#[test]
fn touching_solids_and_holes() {
    let square = |x, y, w| Path::rectangle(x, y, w, w).expect("square");
    let diamond = Path::build()
        .move_to(4.5, 0.0)
        .line_to(6.0, 1.5)
        .line_to(4.5, 3.0)
        .line_to(3.0, 1.5)
        .close()
        .finish()
        .expect("diamond");
    let holes: Path =
        [square(1.0, 1.0, 2.0), square(3.0, 3.0, 2.0)].iter().flat_map(|p| p.contours().iter().cloned()).collect();
    let probes: Vec<_> =
        (0..1600).map(|i| Point::new(f64::from(i % 40) * 0.25 + 0.1, f64::from(i / 40) * 0.25 + 0.15)).collect();
    let large = square(0.0, 0.0, 9.0);
    check(&large, &diamond, &probes, 1e-8, false, Some([1, 1, 1, 1]));
    check(&large, &holes, &probes, 1e-8, false, Some([1, 2, 2, 2]));
    let small = square(0.0, 0.0, 4.0);
    check(&small, &square(4.0, 4.0, 4.0), &probes, 1e-8, false, Some([2, 0, 1, 2]));
    check(&small, &square(4.0, 0.0, 4.0), &probes, 1e-8, false, Some([1, 0, 1, 1]));
    // Losing the second square in the union must fail even with no probe inside it.
    assert!(!laws(16.0, 16.0, [small.area(), 0.0, 16.0, 32.0], 1e-8));
}

#[test]
fn touching_circles() {
    let a = Path::ellipse(Point::default(), 60.0, 60.0).expect("circle");
    let probes: Vec<_> =
        (0..900).map(|i| Point::new(f64::from(i % 30) * 7.0 - 64.8, f64::from(i / 30) * 4.5 - 65.2)).collect();
    for (angle, gap) in [(0.0, 0.0), (30.0, 0.0), (30.0, 0.001)] {
        let center = Point::new(100.0 + gap, 0.0);
        let b = Path::ellipse(center, 40.0, 40.0).expect("circle").transformed(&turn(angle, center)).expect("turned");
        println!("turn {angle} gap {gap}");
        check(&a, &b, &probes, 2.0, true, (angle == 0.0).then_some([2, 0, 1, 2]));
    }
}

fn polar(i: f64, r: f64) -> (f64, f64) {
    turn(360.0 * i / 10_000.0, Point::default()).apply((r, 0.0))
}

fn ring(wavy: bool, cubic: bool) -> Path {
    let radius = |i| {
        if !wavy {
            2000.0
        } else if i % 4 < 2 {
            1998.0
        } else {
            2002.0
        }
    };
    let mut path = Path::build().move_to(radius(0), 0.0);
    for i in 0..10_000 {
        let (x, y) = polar(f64::from((i + 1) % 10_000), radius(i + 1));
        path = if cubic {
            let control = |t: f64| polar(f64::from(i) + t, radius(i) * (1.0 - t) + radius(i + 1) * t + 0.02);
            path.cubic_to(control(0.33), control(0.67), (x, y))
        } else {
            path.line_to(x, y)
        };
    }
    path.close().finish().expect("ring")
}

#[test]
fn five_thousand_crossings() {
    let probes: Vec<_> = (0..24)
        .map(|i| {
            let (x, y) = polar(f64::from(i * 413) + 0.5, 1997.0 + f64::from(i % 7) + 0.25);
            Point::new(x, y)
        })
        .collect();
    for cubic in [false, true] {
        let (a, b) = (ring(true, cubic), ring(false, cubic));
        let step = Precision::default().tolerance / 256.0;
        let mut lines = edges(&a, step);
        lines.extend(edges(&b, step));
        assert_eq!(crossings(lines), 5000);
        let mut broken = edges(&b, step);
        broken.extend([
            (Point::new(-100.0, -1.0), Point::new(100.0, 1.0)),
            (Point::new(-100.0, 1.0), Point::new(100.0, -1.0)),
        ]);
        assert_eq!(crossings(broken), 1);
        check(&a, &b, &probes, 1.0, false, None);
    }
}
