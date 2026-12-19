//! Booleans, held three ways: to the windings of the paths themselves at thousands of points, to laws of areas that hold
//! whatever the shapes, and to cases made by hand of what breaks them.

use rocketfactory_vector::{
    BooleanError, BooleanLimits, Combined, Contour, Curve, FillRule, Operation, Path, PathError, Point, Precision,
    Segment, combine, turn,
};

use super::{near, noise, somewhere, tangles};

const RULES: [FillRule; 2] = [FillRule::NonZero, FillRule::EvenOdd];

fn combined(a: &Path, b: &Path, rule: FillRule, operation: Operation) -> Path {
    let answer = combine(a, b, rule, operation, &Precision::default()).expect("an answer");
    lawful(&answer, &[a, b], &Precision::default());
    answer.path
}

/// Both operands by the nonzero rule.
fn both(a: &Path, b: &Path, operation: Operation) -> Path {
    combined(a, b, FillRule::NonZero, operation)
}

fn resolved(path: &Path, rule: FillRule) -> Path {
    let answer = path.resolved(rule, &Precision::default()).expect("an answer");
    lawful(&answer, &[path], &Precision::default());
    answer.path
}

/// How far the curve of `answer` that strays most is from every curve of `paths`, asked at five places of each. Where
/// the two are so many that every place would take long, of evenly spread ones.
fn strays(answer: &Path, paths: &[&Path]) -> f64 {
    let curves: Vec<Curve> = answer.contours().iter().flat_map(Contour::curves).collect();
    // An open contour is filled as if closed, so the line that closes it is one of those given.
    let closed = |c: &Contour| Contour::new(c.start(), c.segments().to_vec(), true).expect("a contour");
    let paths: Vec<Path> = paths.iter().map(|path| path.contours().iter().map(closed).collect()).collect();
    let given: usize = paths.iter().flat_map(Path::contours).map(|c| c.segments().len() + 1).sum();
    let every = (curves.len() * given).div_ceil(40_000).max(1);
    let places = curves.iter().step_by(every).flat_map(|curve| [0.0, 0.2, 0.5, 0.8, 1.0].map(|t| curve.at(t)));
    let off = |at: Point| paths.iter().filter_map(|p| p.nearest(at)).map(|n| n.distance).fold(f64::INFINITY, f64::min);
    places.map(off).fold(0.0, f64::max)
}

/// What every answer keeps, asked again from outside. Each of its curves lies within two tolerances of a curve of
/// `paths`, whether it was kept as lines or not. And, every pair of its lines compared, no two cross by more than half
/// the tolerance, but at an end they share: that for answers of a few hundred curves.
fn lawful(answer: &Combined, paths: &[&Path], precision: &Precision) {
    let off = strays(&answer.path, paths);
    assert!(off <= 2.0 * precision.tolerance + 4.0 * answer.step, "a curve of the answer is {off} from all given");
    let lines: Vec<(Point, Point)> = answer
        .path
        .flatten(precision.tolerance / 8.0)
        .expect("lines")
        .iter()
        .flat_map(|line| {
            assert!(line.closed, "every contour is closed");
            let next = line.points.iter().copied().cycle().skip(1);
            line.points.iter().copied().zip(next).collect::<Vec<_>>()
        })
        .collect();
    // Every pair grows as the square: contacts checks the large rings separately with a sweep.
    if lines.len() > 2_500 {
        return;
    }
    // No stretch is gone over twice, either way round, but one shorter than the grid's step, which to it is a point.
    let key = |p: Point| [p.x.to_bits(), p.y.to_bits()];
    let mut once = std::collections::BTreeSet::new();
    for &(a, b) in lines.iter().filter(|(a, b)| a.distance(*b) >= answer.step) {
        let (a, b) = (key(a), key(b));
        assert!(once.insert((a.min(b), a.max(b))), "two edges of the answer lie along one another");
    }
    let depth = precision.tolerance / 2.0;
    for (i, &(a, b)) in lines.iter().enumerate() {
        for &(c, d) in &lines[i + 1..] {
            if a.x.max(b.x) < c.x.min(d.x) || c.x.max(d.x) < a.x.min(b.x) {
                continue;
            }
            // How far each end of one is from the line of the other: crossed where they are on both sides, by the least.
            let off = |a: Point, b: Point, p: Point| (b - a).cross(p - a) / (b - a).length();
            let (p, q, r, s) = (off(a, b, c), off(a, b, d), off(c, d, a), off(c, d, b));
            let crossed = p * q < 0.0 && r * s < 0.0;
            let by = [p, q, r, s].map(f64::abs).into_iter().fold(f64::INFINITY, f64::min);
            assert!(!crossed || by < depth, "{a:?} to {b:?} crosses {c:?} to {d:?} by {by}");
        }
    }
}

/// `path` filled as `expected` says at every one of `count` points further than a few tolerances from `paths`, by
/// either rule; returns how many were asked.
fn filled_as(path: &Path, paths: &[&Path], count: usize, expected: impl Fn(Point) -> bool) -> usize {
    let mut next = noise(count as u64);
    let mut asked = 0;
    for _ in 0..count {
        let at = somewhere(&mut next, 240.0);
        if paths.iter().any(|p| p.nearest(at).is_some_and(|n| n.distance < 0.05)) {
            continue;
        }
        asked += 1;
        for rule in RULES {
            assert_eq!(path.contains(at, rule), expected(at), "at {at:?} by {rule:?}");
        }
        let winding = path.winding(at);
        assert!(winding == 0 || winding == 1, "wound {winding} times at {at:?}");
    }
    asked
}

#[test]
fn every_operation_fills_what_it_says() {
    let mut asked = 0;
    for seed in 0..16 {
        let (a, b) = (tangles(seed, 2, 5), tangles(seed + 100, 1, 8));
        for rule in RULES {
            for operation in Operation::ALL {
                let path = combined(&a, &b, rule, operation);
                asked +=
                    filled_as(&path, &[&a, &b], 200, |at| operation.keeps(a.contains(at, rule), b.contains(at, rule)));
            }
            let one = resolved(&a, rule);
            asked += filled_as(&one, &[&a], 200, |at| a.contains(at, rule));
        }
    }
    assert!(asked > 20_000, "{asked} points asked");
}

#[test]
fn areas_add_up_whatever_the_shapes() {
    // Each law to the tolerance along the length of what is nearer than it, or kept as lines; and, since crossings are found on the curves
    // themselves, nearly always to f64's rounding, which a grid's or a line's error would not be.
    let (mut asked, mut to_rounding) = (0, 0);
    let mut law = |a: f64, b: f64, what: &str| {
        near(a, b, 0.5, what);
        asked += 1;
        to_rounding += i32::from((a - b).abs() < 1e-9);
    };
    for seed in 200..230 {
        let (a, b) = (tangles(seed, 2, 6), tangles(seed + 1_000, 2, 6));
        for rule in RULES {
            let area = |operation| combined(&a, &b, rule, operation).area();
            let (either, both) = (area(Operation::Union), area(Operation::Intersect));
            let (one, two) = (resolved(&a, rule).area(), resolved(&b, rule).area());
            law(either + both, one + two, &format!("seed {seed}: what either and both fill is what each does"));
            law(area(Operation::Subtract), one - both, &format!("seed {seed}: the first less what both fill"));
            law(area(Operation::Exclude), either - both, &format!("seed {seed}: either less both"));
        }
    }
    assert!(to_rounding * 10 > asked * 8, "only {to_rounding} of {asked} to f64's rounding");
}

#[test]
fn an_answer_is_made_of_the_paths_own_curves() {
    let circle = Path::ellipse(Point::new(0.0, 0.0), 100.0, 100.0).expect("a circle");
    let bar = Path::rectangle(-150.0, -10.0, 300.0, 20.0).expect("a bar").transformed(&turn(17.0, Point::default()));
    let bar = bar.expect("near");
    let cut = both(&circle, &bar, Operation::Subtract);
    assert_eq!(cut.contours().len(), 2, "two caps");
    let segments: usize = cut.contours().iter().map(|c| c.curves().count()).sum();
    assert!(segments <= 8 + 2 + 4, "{segments} segments: a curve is cut, not made many");
    for curve in cut.contours().iter().flat_map(|c| c.curves().collect::<Vec<_>>()) {
        for i in 0..=10 {
            let at = curve.at(f64::from(i) / 10.0);
            let off = [&circle, &bar].map(|p| p.nearest(at).expect("a path").distance).into_iter().fold(1.0, f64::min);
            assert!(off < 1e-9, "{at:?} is {off} from the curves it is of, not the tolerance");
        }
    }
    let corner =
        cut.contours()[0].curves().map(|c| c.start()).find(|p| bar.nearest(*p).expect("a bar").distance < 1e-9);
    assert!((circle.nearest(corner.expect("a corner")).expect("a circle").distance) < 1e-9, "the corners are on both");
}

#[test]
fn a_shape_with_itself_is_itself_or_nothing() {
    let shapes = [
        Path::ellipse(Point::new(3.3, 4.4), 50.0, 31.0).expect("an ellipse"),
        Path::star(Point::new(-1.0, 2.0), 70.0, 20.0, 7, 12.3).expect("a star"),
        Path::rounded_rectangle(0.1, 0.2, 80.0, 40.0, 9.0).expect("a rectangle"),
    ];
    for shape in &shapes {
        for other in [shape.clone(), shape.reversed()] {
            for same in [Operation::Union, Operation::Intersect] {
                let path = both(shape, &other, same);
                assert_eq!(path.contours().len(), 1);
                let curves = |p: &Path| {
                    let mut all: Vec<[u64; 4]> = p.contours()[0]
                        .curves()
                        .map(|c| [c.start().x, c.start().y, c.end().x, c.end().y].map(f64::to_bits))
                        .collect();
                    all.sort_unstable();
                    all
                };
                assert_eq!(curves(&path), curves(shape), "the same curves, their ends to the bit");
            }
            for none in [Operation::Subtract, Operation::Exclude] {
                assert_eq!(both(shape, &other, none), Path::default());
            }
        }
    }
}

#[test]
fn what_was_cut_joins_again_without_a_seam() {
    let mut next = noise(71);
    for case in 0..60 {
        let spun = |next: &mut dyn FnMut() -> f64| turn(next() * 360.0, Point::new(next() * 9.0, next() * 9.0));
        let whole = match case % 3 {
            0 => Path::ellipse(Point::new(0.0, 0.0), 80.0, 50.0),
            1 => Path::star(Point::new(0.0, 0.0), 90.0, 40.0, 5, 0.0),
            _ => Path::rounded_rectangle(-60.0, -40.0, 120.0, 80.0, 25.0),
        };
        let whole = whole.expect("a shape").transformed(&spun(&mut next)).expect("near");
        let knife = match case % 2 {
            0 => Path::rectangle(-10.0, -200.0, 55.0, 400.0),
            _ => Path::ellipse(Point::new(30.0, 20.0), 45.0, 60.0),
        };
        let knife = knife.expect("a shape").transformed(&spun(&mut next)).expect("near");
        let (left, right) = (both(&whole, &knife, Operation::Subtract), both(&whole, &knife, Operation::Intersect));
        near(left.area() + right.area(), whole.area(), 1e-6, "the parts are the whole");
        let joined = both(&left, &right, Operation::Union);
        assert_eq!(joined.contours().len(), 1, "case {case}: no sliver is left between, and no hole");
        near(joined.area(), whole.area(), 1e-6, "joined");
        assert_eq!(both(&left, &right, Operation::Intersect), Path::default(), "case {case}: they share an edge alone");
    }
}

#[test]
fn sides_shared_in_part_are_shared() {
    let rectangle = |x: f64, y: f64, w: f64, h: f64| Path::rectangle(x, y, w, h).expect("a rectangle");
    // Beside it whole, beside part of it, and over a corner's edge; level, and turned so no side is.
    for degrees in [0.0, 7.3, 45.0, 81.0] {
        let turned = |p: Path| p.transformed(&turn(degrees, Point::new(1.0, 2.0))).expect("near");
        let block = turned(rectangle(0.0, 0.0, 10.0, 10.0));
        for (other, corners) in [
            (rectangle(10.0, 0.0, 7.0, 10.0), 6),
            (rectangle(10.0, 3.0, 5.0, 4.0), 8),
            (rectangle(3.0, 10.0, 12.0, 5.0), 8),
        ] {
            let area = other.area();
            let other = turned(other);
            let union = both(&block, &other, Operation::Union);
            assert_eq!(union.contours().len(), 1);
            assert_eq!(union.contours()[0].curves().count(), corners, "at {degrees}: {union:?}");
            near(union.area(), 100.0 + area, 1e-9, "both areas");
            assert_eq!(both(&block, &other, Operation::Intersect), Path::default(), "an edge has no inside");
            near(both(&block, &other, Operation::Subtract).area(), 100.0, 1e-9, "nothing to take");
        }
    }
}

/// The path as a file with four decimals keeps it.
fn filed(path: &Path) -> Path {
    let p = |p: Point| Point::new((p.x * 1e4).round() / 1e4, (p.y * 1e4).round() / 1e4);
    let contours = path.contours().iter().map(|contour| {
        let segments = contour.segments().iter().map(|segment| match *segment {
            Segment::Line(to) => Segment::Line(p(to)),
            Segment::Quadratic(c, to) => Segment::Quadratic(p(c), p(to)),
            Segment::Cubic(c, d, to) => Segment::Cubic(p(c), p(d), p(to)),
        });
        Contour::new(p(contour.start()), segments.collect(), contour.closed()).expect("near")
    });
    contours.collect()
}

#[test]
fn a_shared_side_is_shared_wherever_it_lies() {
    // A block and one beside part of its side, at every slant and place: the corners of the one are on the line of the
    // other only as near as f64 rounds, or as a file's decimals do, and on the grid each is rounded again.
    let mut next = noise(72);
    for case in 0..250 {
        let (kept, off): (fn(&Path) -> Path, f64) = if case % 2 == 0 { (Path::clone, 1e-9) } else { (filed, 0.05) };
        let (x, w, h) = (90.0 * next(), 1.0 + 9.0 * next(), 20.0 * next() + 1.0);
        let place = turn(360.0 * next(), Point::new(200.0 * next(), 300.0 * next()));
        let turned = |p: Result<Path, PathError>| kept(&p.expect("a block").transformed(&place).expect("near"));
        let block = turned(Path::rectangle(0.0, -50.0, 100.0, 50.0));
        let other = turned(Path::rectangle(x, 0.0, w, h));
        let union = both(&block, &other, Operation::Union);
        assert_eq!(union.contours().len(), 1, "case {case}: no slit and no sliver");
        assert_eq!(union.contours()[0].curves().count(), 8, "case {case}: {union:?}");
        near(union.area(), 5_000.0 + w * h, off, "both areas");
        assert_eq!(both(&block, &other, Operation::Intersect), Path::default(), "case {case}");
        near(both(&block, &other, Operation::Subtract).area(), 5_000.0, off, "nothing to take");
    }
}

#[test]
fn a_shape_and_the_same_read_from_a_file_are_one() {
    // Every number of the second is rounded to four decimals: no end and no curve is where the first's is.
    let count = |path: &Path| path.contours().iter().map(|c| c.curves().count()).sum::<usize>();
    for seed in 0..40 {
        let place = turn(9.1 * f64::from(seed), Point::new(31.0, 17.0));
        for shape in [
            Path::ellipse(Point::new(3.3, 4.4), 50.0, 31.0),
            Path::star(Point::new(-1.0, 2.0), 70.0, 20.0, 7, 12.3),
            Path::rounded_rectangle(0.1, 0.2, 80.0, 40.0, 9.0),
        ] {
            let shape = shape.expect("a shape").transformed(&place).expect("near");
            let again = filed(&shape);
            for same in [Operation::Union, Operation::Intersect] {
                assert_eq!(count(&both(&shape, &again, same)), count(&shape), "seed {seed}, {same:?}");
            }
            assert_eq!(both(&shape, &again, Operation::Exclude), Path::default(), "seed {seed}");
        }
    }
}

#[test]
fn arcs_of_one_curve_cut_in_different_places_are_one_curve() {
    // Parts of a shape cut by two knives overlap along its side, each cut elsewhere; moved away and back, or
    // through a file, each number of the two is also rounded its own way.
    let mut next = noise(73);
    for case in 0..300 {
        let whole = Path::ellipse(Point::new(3.0 * next(), 2.0), 70.0 + 9.0 * next(), 50.0).expect("an ellipse");
        let mut part = || {
            let knife = Path::rectangle(-200.0, -200.0, 200.0 + 60.0 * (next() - 0.5), 400.0).expect("a knife");
            let knife = knife.transformed(&turn(360.0 * next(), Point::default())).expect("near");
            let there = turn(360.0 * next(), Point::new(50.0, 9.0));
            let back = there.inverse().expect("a turn");
            let moved = both(&whole, &knife, Operation::Intersect).transformed(&there).expect("near");
            let moved = moved.transformed(&back).expect("near");
            if case % 2 == 0 { moved } else { filed(&moved) }
        };
        let (a, b) = (part(), part());
        let of = |operation| {
            let answer = combine(&a, &b, FillRule::NonZero, operation, &Precision::default()).expect("an answer");
            assert!(strays(&answer.path, &[&a, &b]) <= 2.0 * Precision::default().tolerance, "case {case}");
            answer.path
        };
        let (union, shared) = (of(Operation::Union), of(Operation::Intersect));
        near(union.area() + shared.area(), a.area() + b.area(), 0.02, &format!("case {case}"));
        let curves = |path: &Path| path.contours().iter().map(|c| c.curves().count()).sum::<usize>();
        assert!(
            curves(&union) + curves(&shared) <= curves(&a) + curves(&b) + 3,
            "case {case}: hopping from one to the other"
        );
        for path in [&union, &shared, &of(Operation::Subtract), &of(Operation::Exclude)] {
            for contour in path.contours() {
                let length = contour.measure(1e-3).expect("a measure").length();
                assert!(contour.area().abs() > 1e-3 * length, "case {case}: a sliver {length} long: {contour:?}");
            }
        }
    }
}

#[test]
fn touching_at_a_point_joins_nothing_and_nested_makes_a_hole() {
    let square = |x: f64, y: f64, w: f64| Path::rectangle(x, y, w, w).expect("a square");
    let corner = both(&square(0.0, 0.0, 5.0), &square(5.0, 5.0, 5.0), Operation::Union);
    assert_eq!(corner.contours().len(), 2, "two that touch at a corner are two contours");
    let ring = both(&square(0.0, 0.0, 9.0), &square(3.0, 3.0, 3.0), Operation::Subtract);
    let areas: Vec<f64> = ring.contours().iter().map(|c| c.area()).collect();
    assert_eq!(areas, [81.0, -9.0], "the hole runs the other way");
    let within = both(&square(0.0, 0.0, 9.0), &square(3.0, 3.0, 3.0), Operation::Union);
    assert_eq!((within.contours().len(), within.area(), within.bounds()), (1, 81.0, square(0.0, 0.0, 9.0).bounds()));
    let apart = both(&square(0.0, 0.0, 2.0), &square(5.0, 0.0, 2.0), Operation::Union);
    assert_eq!((apart.contours().len(), apart.area()), (2, 8.0));
    assert_eq!(both(&square(0.0, 0.0, 2.0), &square(5.0, 0.0, 2.0), Operation::Intersect), Path::default());
    // Rings within rings, each a piece of its own whose winding comes from those around it.
    let rings: Path =
        (0..9).map(|i| square(f64::from(i), f64::from(i), 30.0 - 2.0 * f64::from(i)).contours()[0].clone()).collect();
    let striped = resolved(&rings, FillRule::EvenOdd);
    assert_eq!(striped.contours().len(), 9);
    let expected: f64 = (0..9).map(|i| (30.0 - 2.0 * f64::from(i)).powi(2) * if i % 2 == 0 { 1.0 } else { -1.0 }).sum();
    near(striped.area(), expected, 1e-9, "every second ring");
    assert_eq!(resolved(&rings, FillRule::NonZero).contours().len(), 1);
}

#[test]
fn a_path_that_crosses_itself_is_resolved_by_its_rule() {
    let p = Point::new;
    let bow = Path::build().move_to(0.0, 0.0).line_to(4.0, 4.0).line_to(4.0, 0.0).line_to(0.0, 4.0).close();
    let bow = resolved(&bow.finish().expect("a path"), FillRule::NonZero);
    assert_eq!((bow.contours().len(), bow.area()), (2, 8.0), "both lobes run clockwise now");
    // A five-pointed star drawn in one stroke: its middle is wound twice.
    let tips = Path::polygon(p(0.0, 0.0), 10.0, 5, 0.0).expect("a pentagon");
    let tips: Vec<Point> = tips.contours()[0].curves().map(|c| c.start()).collect();
    let star = [0usize, 2, 4, 1, 3].iter().map(|&i| tips[i]);
    let mut drawn = Path::build().move_to(tips[0].x, tips[0].y);
    for tip in star.skip(1) {
        drawn = drawn.line_to(tip.x, tip.y);
    }
    let star = drawn.close().finish().expect("a star");
    let solid = resolved(&star, FillRule::NonZero);
    assert_eq!((solid.contours().len(), solid.contours()[0].curves().count()), (1, 10));
    assert_eq!(resolved(&star, FillRule::EvenOdd).contours().len(), 5, "five points about a middle left empty");
    // One cubic that crosses itself: its loop alone is inside, and the two ends are closed by a line.
    let looped = super::alone(Curve::Cubic([p(0.0, 0.0), p(150.0, 100.0), p(-50.0, 100.0), p(100.0, 0.0)]));
    let solid = resolved(&looped, FillRule::NonZero);
    filled_as(&solid, &[&looped], 400, |at| looped.contains(at, FillRule::NonZero));
    let crossing = solid.contours().iter().flat_map(|c| c.curves().collect::<Vec<_>>()).map(|c| c.start());
    let crossing = crossing.filter(|p| p.distance(Point::new(50.0, p.y)) < 1e-9).count();
    assert!(crossing > 0, "the crossing is on the curve's own line of symmetry, to f64's rounding");
}

#[test]
fn slivers_are_kept_down_to_the_grid() {
    let block = Path::rectangle(0.0, 0.0, 100.0, 100.0).expect("a block");
    for wide in [0.5, 1e-2, 1e-3] {
        let sliver = Path::rectangle(99.999 - wide, -5.0, wide, 50.0).expect("a sliver");
        let kept = both(&block, &sliver, Operation::Intersect);
        near(kept.area(), 45.0 * wide, 1e-9, "a sliver");
        near(both(&block, &sliver, Operation::Subtract).area(), 10_000.0 - 45.0 * wide, 1e-9, "a slit");
        // And overhanging: a side a hair past the other's is not the other's.
        let over = Path::rectangle(0.0, 0.0, 100.0 + wide, 100.0).expect("a block");
        near(both(&over, &block, Operation::Subtract).area(), 100.0 * wide, 1e-9, "what hangs over");
    }
    // What lies between two drawings of one shape is thinner than the grid tells apart: a small circle, and the same
    // turned, whose cubics stray from it elsewhere.
    let circle = Path::ellipse(Point::new(40.0, 7.0), 0.3, 0.3).expect("a circle");
    let turned = circle.transformed(&turn(45.0, Point::new(40.0, 7.0))).expect("near");
    for operation in [Operation::Exclude, Operation::Subtract] {
        assert_eq!(both(&circle, &turned, operation), Path::default(), "{operation:?}");
    }
    // Thinner than the grid's step, it is the same side.
    let over = Path::rectangle(0.0, 0.0, 100.0 + 1e-6, 100.0).expect("a block");
    assert_eq!(both(&over, &block, Operation::Subtract), Path::default());
}

#[test]
fn it_holds_far_out_and_across_great_distances() {
    let shapes = |x: f64, y: f64| {
        let circle = Path::ellipse(Point::new(x, y), 40.0, 40.0).expect("a circle");
        (circle, Path::star(Point::new(x + 20.0, y), 50.0, 20.0, 6, 5.0).expect("a star"))
    };
    let (circle, star) = shapes(0.0, 0.0);
    let here = both(&circle, &star, Operation::Union).area();
    for (x, y) in [(4e9, -4e9), (-1e6, 3e7)] {
        let (circle, star) = shapes(x, y);
        // Out there f64 tells points apart by 2^-20, over a length of a few hundred.
        near(both(&circle, &star, Operation::Union).area(), here, 1e-2, "the same shapes far away");
    }
    // A shape beside one four billion away: the grid is coarser, the answer says so, and both are there.
    let far = Path::rectangle(4e9, 0.0, 100.0, 100.0).expect("a square");
    let pair: Path = circle.contours().iter().chain(far.contours()).cloned().collect();
    let answer = combine(&pair, &star, FillRule::NonZero, Operation::Union, &Precision::default()).expect("an answer");
    assert!(answer.step > 2f64.powi(-14), "{}", answer.step);
    near(answer.path.area(), here + 1e4, 1.0, "near and far");
    let wide = Path::rectangle(-4e9, -4e9, 8e9, 8e9).expect("a square");
    let hole = both(&wide, &star, Operation::Subtract);
    assert_eq!(hole.contours().len(), 2);
    near(hole.contours()[1].area(), -star.area(), 0.5, "a hole in the whole plane");
}

#[test]
fn curves_that_nearly_touch_are_settled() {
    // Two circles apart by a hair, touching, and into each other by a hair.
    let circle = |x: f64, r: f64| Path::ellipse(Point::new(x, 0.0), r, r).expect("a circle");
    for gap in [1e-1, 1e-3, 1e-5, 1e-9, 0.0, -1e-9, -1e-5, -1e-3, -1e-1] {
        let (a, b) = (circle(0.0, 60.0), circle(100.0 + gap, 40.0));
        let areas = a.area() + b.area();
        let union = both(&a, &b, Operation::Union);
        // For some units along the touch the two are nearer than the tolerance: what is decided there is within that.
        near(union.area() + both(&a, &b, Operation::Intersect).area(), areas, 0.1, &format!("apart by {gap}"));
        // And one inside the other, touching its side or past it by as much.
        let inner = circle(20.0 - gap, 40.0);
        let (left, shared) = (both(&a, &inner, Operation::Subtract), both(&a, &inner, Operation::Intersect));
        near(left.area() + shared.area(), a.area(), 0.1, &format!("inside by {gap}"));
        near(both(&inner, &a, Operation::Subtract).area() + shared.area(), inner.area(), 0.1, "and the other way");
    }
}

#[test]
fn many_edges_through_one_point_are_sorted_round_it() {
    let spokes = 500;
    let blade = |i: usize, way: f64| {
        let degrees = 360.0 * (i as f64 + way) / spokes as f64;
        turn(degrees, Point::default()).apply((100.0, 0.0))
    };
    let mut fan = Path::build();
    for i in 0..spokes {
        fan = fan
            .move_to(0.0, 0.0)
            .line_to(blade(i, 0.0).0, blade(i, 0.0).1)
            .line_to(blade(i, 0.5).0, blade(i, 0.5).1)
            .close();
    }
    let fan = fan.finish().expect("a fan");
    let answer = resolved(&fan, FillRule::NonZero);
    assert_eq!(answer.contours().len(), spokes);
    near(answer.area(), fan.area(), 1e-6, "every blade");
    let disc = Path::ellipse(Point::default(), 50.0, 50.0).expect("a disc");
    let (inner, outer) = (both(&fan, &disc, Operation::Intersect), both(&fan, &disc, Operation::Subtract));
    near(inner.area() + outer.area(), fan.area(), 1e-6, "cut across");
}

#[test]
fn what_bounds_nothing_is_nothing() {
    let square = Path::rectangle(0.0, 0.0, 5.0, 5.0).expect("a square");
    let line = Path::build().move_to(-9.0, 2.0).line_to(9.0, 3.0).close().finish().expect("a line");
    let point = Path::build().move_to(2.0, 2.0).close().finish().expect("a point");
    let still = Path::new(vec![
        Contour::new(Point::new(1.0, 1.0), vec![Segment::Line(Point::new(1.0, 1.0)); 3], true).expect("a point"),
    ]);
    for nothing in [&Path::default(), &line, &point, &still] {
        near(both(&square, nothing, Operation::Union).area(), 25.0, 1e-9, "nothing is added");
        near(both(&square, nothing, Operation::Subtract).area(), 25.0, 1e-9, "or taken");
        assert_eq!(both(&square, nothing, Operation::Intersect), Path::default());
        assert_eq!(both(nothing, nothing, Operation::Union), Path::default());
    }
}

#[test]
fn an_answer_that_would_break_the_law_as_curves_is_kept_as_lines() {
    // So coarse a tolerance that curves stray far from their lines: what the lines parted the curves may cross, or run
    // along, and a crossing sought on them may lie past a piece's other end.
    let mut flattened = 0;
    for tolerance in [0.5, 8.0] {
        let coarse = Precision { tolerance, ..Precision::default() };
        for seed in 300..360 {
            let (a, b) = (tangles(seed, 2, 6), tangles(seed + 500, 2, 6));
            for operation in [Operation::Exclude, Operation::Union] {
                let answer = combine(&a, &b, FillRule::NonZero, operation, &coarse).expect("an answer");
                lawful(&answer, &[&a, &b], &coarse);
                flattened += answer.flattened;
                let curves = answer.path.contours().iter().flat_map(|c| c.curves().collect::<Vec<_>>());
                let curved = curves.filter(|c| !matches!(c, Curve::Line(_))).count();
                assert!(curved > 0, "seed {seed}: what breaks nothing stays curves");
            }
        }
    }
    assert!(flattened > 0, "nothing was put to the proof");
}

#[test]
fn a_corner_of_a_path_stays_where_it_is_to_the_bit() {
    // Its neighbours are cut, and it lies on the other shape's side or near it: it is the path's own point all the same.
    let mut next = noise(74);
    for case in 0..200 {
        let place = turn(360.0 * next(), Point::new(200.0 * next(), 300.0 * next()));
        let x = 10.0 + 70.0 * next();
        let turned = |p: Path| p.transformed(&place).expect("near");
        let block = turned(Path::rectangle(0.0, -50.0, 100.0, 50.0).expect("a block"));
        // A tooth whose two corners stand on the block's side, and whose third is a curve's end.
        let tooth = Path::build().move_to(x, 0.0).line_to(x + 9.0, 0.0).quadratic_to((x + 9.0, 9.0), (x + 4.0, 12.0));
        let tooth = turned(tooth.close().finish().expect("a tooth"));
        let union = both(&block, &tooth, Operation::Union);
        let has = |p: Point| union.contours()[0].curves().any(|c| c.start() == p);
        for corner in tooth.contours()[0].curves().chain(block.contours()[0].curves()).map(|c| c.start()) {
            assert!(has(corner), "case {case}: {corner:?} was moved in {union:?}");
        }
    }
}

#[test]
fn ends_on_many_curves_are_counted_as_they_split_them() {
    // 300 slivers along one line, each starting where another runs: every end is on every side, which is 90,000 splits
    // of 900 lines.
    let slivers = |n: u32| -> Path {
        (0..n)
            .flat_map(|i| {
                let x = f64::from(i);
                let drawn = Path::build().move_to(x, 0.0).line_to(x + 1_000.0, 0.0).line_to(x + 500.0, -1.0 - x);
                drawn.close().finish().expect("a sliver").contours().to_vec()
            })
            .collect()
    };
    let resolved = |lines| {
        let limits = BooleanLimits { lines, ..BooleanLimits::DEFAULT };
        slivers(300).resolved(FillRule::NonZero, &Precision { limits, ..Precision::default() })
    };
    assert_eq!(resolved(50_000), Err(BooleanError::TooMany { what: "lines", most: 50_000 }));
    let answer = resolved(1 << 20).expect("an answer");
    lawful(&answer, &[&slivers(300)], &Precision::default());
}

#[test]
fn a_nearest_place_is_counted_as_the_work_it_is() {
    // 200 cubics crowded together, each hull over most of the others' ends: forty thousand nearest places, each of them
    // some hundreds of times the work of asking one box.
    let mut next = noise(3);
    let mut knot = move || Point::new(0.05 * next(), 0.05 * next());
    let start = knot();
    let drawn = (0..200).map(|i| {
        let (by, to) = (knot(), knot());
        let (low, high) = (Point::new(-0.1, -0.1), Point::new(0.15, 0.15));
        let (low, high) = if i % 2 == 0 { (low, high) } else { (Point::new(0.15, -0.1), Point::new(-0.1, 0.15)) };
        Segment::Cubic(low + by, high + by, to)
    });
    let crowd: Path = [Contour::new(start, drawn.collect(), true).expect("a crowd")].into_iter().collect();
    let within = |tests| {
        let limits = BooleanLimits { tests, ..BooleanLimits::DEFAULT };
        crowd.resolved(FillRule::NonZero, &Precision { limits, ..Precision::default() })
    };
    let most = 5_000_000;
    assert_eq!(within(most), Err(BooleanError::TooMany { what: "comparisons of two edges", most }));
    lawful(&within(1 << 30).expect("an answer"), &[&crowd], &Precision::default());
}

#[test]
fn no_limit_is_too_large_to_count_to() {
    let circle = |x: f64| Path::ellipse(Point::new(x, 0.0), 40.0, 40.0).expect("a circle");
    let united = both(&circle(0.0), &circle(20.0), Operation::Union);
    for most in [1 << 62, u64::MAX / 4, u64::MAX] {
        let limits = BooleanLimits { lines: most, crossings: most, tests: most };
        let precision = Precision { limits, ..Precision::default() };
        let answer = combine(&circle(0.0), &circle(20.0), FillRule::NonZero, Operation::Union, &precision);
        assert_eq!(answer.expect("an answer").path, united, "limits of {most}");
    }
}

#[test]
fn a_path_at_the_edge_of_the_plane_is_answered_or_refused_in_a_sentence() {
    // Cubics whose points are the plane's own corners: a corner of the answer may round to just past the edge.
    let most = rocketfactory_vector::MOST_COORDINATE;
    let mut next = noise(9);
    let (mut answered, mut refused) = (0, 0);
    let coarse = Precision { tolerance: 1e6, ..Precision::default() };
    for _ in 0..150 {
        let mut number = || match next() {
            v if v < 0.35 => -most,
            v if v < 0.7 => most,
            v => (v - 0.85) * 6.0 * most,
        };
        let mut p = || Point::new(number(), number());
        let start = p();
        let drawn = (0..4).map(|_| Segment::Cubic(p(), p(), p())).collect();
        let path: Path = [Contour::new(start, drawn, true).expect("on the plane")].into_iter().collect();
        match path.resolved(FillRule::EvenOdd, &coarse) {
            Ok(answer) => {
                lawful(&answer, &[&path], &coarse);
                answered += 1;
            }
            Err(BooleanError::Path(PathError::OutOfRange { .. })) => refused += 1,
            Err(other) => panic!("{other}"),
        }
    }
    assert!(answered > 100 && refused > 0, "{answered} answered, {refused} refused");
}

#[test]
fn too_much_is_refused_in_a_sentence() {
    let (a, b) = (tangles(1, 1, 4), tangles(2, 1, 4));
    let refused = |limits| {
        let precision = Precision { limits, ..Precision::default() };
        combine(&a, &b, FillRule::NonZero, Operation::Union, &precision).expect_err("a refusal")
    };
    let all = BooleanLimits::DEFAULT;
    for (limits, says) in [
        (BooleanLimits { lines: 20, ..all }, "more than 20 lines"),
        (BooleanLimits { crossings: 1, ..all }, "more than 1 crossings"),
        (BooleanLimits { tests: 30, ..all }, "more than 30 comparisons of two edges"),
    ] {
        let said = refused(limits).to_string();
        assert!(said.contains(says) && said.ends_with('.'), "{said}");
    }
    for tolerance in [0.0, f64::NAN] {
        let refused = a.resolved(FillRule::NonZero, &Precision { tolerance, ..Precision::default() });
        assert!(matches!(refused, Err(BooleanError::Path(PathError::Tolerance { .. }))));
    }
    // The paths' own lines are counted first of all, before anything is asked of them.
    assert!(matches!(refused(BooleanLimits { lines: 20, tests: 0, ..all }), BooleanError::TooMany { .. }));
    // A few lines that cross often make an answer of many: those read for its law are counted too.
    let grid: Path = (0..20)
        .flat_map(|i| {
            let (at, long) = (2.0 * f64::from(i % 10), 40.0);
            let bar = if i < 10 { Path::rectangle(at, -9.0, 1.0, long) } else { Path::rectangle(-9.0, at, long, 1.0) };
            bar.expect("a bar").contours().to_vec()
        })
        .collect();
    let limits = BooleanLimits { lines: 100, ..all };
    let answer = grid.resolved(FillRule::EvenOdd, &Precision { limits, ..Precision::default() });
    assert_eq!(answer, Err(BooleanError::TooMany { what: "lines in the answer", most: 400 }));
    // Each of the 400 crossings splits two of 80 sides. All 880 pieces separate odd and even.
    for _ in 0..3 {
        let run = |lines| {
            grid.resolved(
                FillRule::EvenOdd,
                &Precision { limits: BooleanLimits { lines, ..all }, ..Precision::default() },
            )
        };
        assert!(run(220).is_ok());
        assert_eq!(run(219), Err(BooleanError::TooMany { what: "lines in the answer", most: 876 }));
    }
    // Two combs of 3,000 teeth across one another: nine million crossings from twelve thousand edges.
    let comb = |sideways: bool| {
        let mut drawn = Path::build();
        for i in 0..3_000 {
            let (x, w) = (f64::from(i), 0.5);
            let corners = [(x, 0.0), (x + w, 0.0), (x + w, 3_000.0), (x, 3_000.0)];
            let at = corners.map(|(x, y)| if sideways { (y, x) } else { (x, y) });
            drawn = drawn.move_to(at[0].0, at[0].1).line_to(at[1].0, at[1].1).line_to(at[2].0, at[2].1);
            drawn = drawn.line_to(at[3].0, at[3].1).close();
        }
        drawn.finish().expect("a comb")
    };
    let refused = combine(&comb(false), &comb(true), FillRule::NonZero, Operation::Union, &Precision::default());
    assert_eq!(refused, Err(BooleanError::TooMany { what: "crossings", most: 1 << 20 }));
}

#[test]
fn many_segments_are_right() {
    // Two wavy rings of 800 cubics each, crossing some hundreds of times.
    let ring = |seed: u64, at: Point| {
        let mut next = noise(seed);
        let count = 800;
        let knot = |i: usize, out: f64| {
            let (x, y) = turn(360.0 * i as f64 / count as f64, Point::default()).apply((out, 0.0));
            at + Point::new(x, y)
        };
        let reach: Vec<f64> = (0..count).map(|_| 80.0 + 6.0 * next()).collect();
        let mut drawn = Path::build().move_to(knot(0, reach[0]).x, knot(0, reach[0]).y);
        for i in 0..count {
            let (from, to) = (knot(i, reach[i]), knot(i + 1, reach[(i + 1) % count]));
            let (c, d) = (knot(i, reach[i] + 3.0), knot(i + 1, reach[(i + 1) % count] - 3.0));
            drawn = drawn.cubic_to((c.x, c.y), (d.x, d.y), (to.x, to.y));
            assert!(from != to);
        }
        drawn.close().finish().expect("a ring")
    };
    let (a, b) = (ring(1, Point::default()), ring(2, Point::new(1.5, 0.7)));
    let area = |operation| both(&a, &b, operation).area();
    let (either, shared) = (area(Operation::Union), area(Operation::Intersect));
    let (one, two) = (resolved(&a, FillRule::NonZero).area(), resolved(&b, FillRule::NonZero).area());
    near(either + shared, one + two, 0.02, "the areas");
    near(area(Operation::Exclude), either - shared, 0.02, "the areas");
    let union = both(&a, &b, Operation::Union);
    assert!(union.contours().iter().map(|c| c.segments().len()).sum::<usize>() > 300);
}

/// Discs, bars and polygons at round places, through shared points and touching, three turned together.
fn designed(seed: u64) -> [Path; 2] {
    let mut next = noise(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let spin = turn([0.0, 45.0, 30.0, 17.3][(seed % 4) as usize], Point::default());
    let mut shape = || {
        let mut round = || (next() * 8.0).floor() * 10.0 - 40.0;
        let at = Point::new(round(), round());
        let size = ((next() * 4.0).floor() + 1.0) * 10.0;
        let own = turn((next() * 8.0).floor() * 45.0, at);
        let shape = match (next() * 5.0) as u32 {
            0 | 1 => Path::ellipse(at, size, size),
            2 => Path::rectangle(at.x, at.y, size, 20.0),
            3 => Path::rectangle(at.x - size, at.y, 2.0 * size, 0.001 * (1.0 + (next() * 20.0).floor())),
            _ => Path::polygon(at, size, 3 + (next() * 4.0) as u32, 0.0),
        };
        shape.and_then(|p| p.transformed(&own)).and_then(|p| p.transformed(&spin)).expect("a shape")
    };
    [0, 1].map(|_| (0..3).flat_map(|_| shape().contours().to_vec()).collect())
}

/// Circles of near sizes, or ellipses (`oval`), several passing near one point, most of them nearly along each other
/// there.
fn bundles(seed: u64, oval: bool) -> [Path; 2] {
    let mut next = noise(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let spread = [0.0, 0.002, 0.02, 0.1][(seed % 4) as usize];
    let flat = [0.002, 0.02, 0.2][(seed % 3) as usize];
    [0, 1].map(|_| {
        (0..2 + (next() * if oval { 3.0 } else { 2.0 }) as usize)
            .flat_map(|_| {
                let size = 10.0 + next() * 60.0;
                let angle = if next() < 0.6 { (next() - 0.5) * flat } else { next() * std::f64::consts::TAU };
                let mut about = |way: f64| way * size + (next() - 0.5) * spread;
                let at = Point::new(about(angle.cos()), about(angle.sin()));
                let tall = if oval { size * (0.8 + 0.4 * next()) } else { size };
                Path::ellipse(at, size, tall).expect("an ellipse").contours().to_vec()
            })
            .collect()
    })
}

/// Every operation by every rule of two paths, each answer held to what every answer keeps.
fn every_answer(what: &str, seed: u64, [a, b]: &[Path; 2]) {
    for operation in Operation::ALL {
        for rule in RULES {
            let answer = combine(a, b, rule, operation, &Precision::default()).expect("an answer");
            let off = strays(&answer.path, &[a, b]);
            assert!(off <= 2.0 / 64.0, "{what} {seed}, {operation:?} by {rule:?}: a curve is {off} from all given");
            lawful(&answer, &[a, b], &Precision::default());
        }
    }
}

#[test]
fn a_corner_put_back_on_the_grid_takes_the_ends_of_its_curves_back_with_it() {
    // Each end is where on its curve a piece ends and the point it ends at. Where the second alone went back, the piece
    // drawn was another stretch of the curve, and ten tolerances from where it should be.
    for seed in [837, 186] {
        every_answer("designed", seed, &designed(seed));
    }
}

#[test]
fn a_piece_turned_about_by_one_corner_put_back_has_its_other_put_back_too() {
    // Both corners of a short piece had moved the same way along its curve, and one went back past the other: the piece
    // lies on its curve still, and runs it the wrong way. Every answer is asked for that as it is made.
    for seed in [44, 1211, 1257, 1489] {
        every_answer("bundle", seed, &bundles(seed, false));
    }
}

#[test]
fn a_curve_kept_as_lines_is_not_drawn_through_a_corner_another_moved() {
    // Its lines pass a spot where pieces of other contours meet, and their corner was moved along nearly level curves to
    // where they cross: by 26 tolerances in the first. The lines were the grid's and have to stay there, all along.
    for seed in [51_435, 50_634, 51_027] {
        every_answer("ovals", seed, &bundles(seed, true));
    }
}

#[test]
fn a_crossing_is_taken_only_where_it_suits_every_curve_that_ends_there() {
    // Four pieces end at one spot, and two of their curves cross nearly flat, far along: the others do not come by there.
    every_answer("bundle", 822, &bundles(822, false));
}

#[test]
fn shapes_people_draw_and_circles_nearly_along_each_other_stay_on_their_curves() {
    for seed in 0..20 {
        every_answer("designed", seed, &designed(seed));
        every_answer("bundle", seed, &bundles(seed, false));
    }
}

#[test]
fn a_hair_however_long_takes_nothing_wide_with_it() {
    // A square with a square hole, and on its side a hair as wide as a few grid steps. All round it is as narrow, on the
    // whole, as a thing to be let go; it is the solid it was, and the hole a hole.
    let drawn = |points: &[(f64, f64)]| {
        let to = points[1..].iter().map(|&(x, y)| Segment::Line(Point::new(x, y))).collect();
        Contour::new(Point::new(points[0].0, points[0].1), to, true).expect("a contour")
    };
    for hair in [1e3, 1e5, 1e6] {
        for bent in [false, true] {
            let side = [(0.0, 0.0), (1.0, 0.0), (1.0, 0.5), (1.0 + hair, 0.5), (1.0, 0.500_2), (1.0, 1.0), (0.0, 1.0)];
            let outer = if bent {
                // Curves, so that it is asked again once they are back.
                let (far, third) = (1.0 + hair, hair / 3.0);
                let drawn = Path::build().move_to(0.0, 0.0).line_to(1.0, 0.0).line_to(1.0, 0.5);
                let drawn = drawn.cubic_to((1.0 + third, 0.49), (far - third, 0.49), (far, 0.5));
                let drawn = drawn.cubic_to((far - third, 0.490_2), (1.0 + third, 0.490_2), (1.0, 0.500_2));
                let drawn = drawn.line_to(1.0, 1.0).line_to(0.0, 1.0).close().finish().expect("a square with a hair");
                drawn.contours()[0].clone()
            } else {
                drawn(&side)
            };
            let hole = drawn(&[(0.2, 0.2), (0.2, 0.8), (0.8, 0.8), (0.8, 0.2)]);
            let whole: Path = [outer.clone(), hole].into_iter().collect();
            for rule in RULES {
                let path = resolved(&whole, rule);
                for (x, y, solid) in [(0.1, 0.1, true), (0.9, 0.9, true), (0.5, 0.5, false), (-0.1, 0.5, false)] {
                    assert_eq!(path.contains(Point::new(x, y), rule), solid, "hair {hair}, bent {bent}, at {x}, {y}");
                }
            }
            near(resolved(&[outer].into_iter().collect(), FillRule::NonZero).area(), 1.0, hair * 3e-4, "the square");
        }
    }
    // And a block a hundredth across, which is 160 grid steps, its hair one step wide.
    let (low, high) = (2f64.powi(-8), 2f64.powi(-8) + 2f64.powi(-14));
    let hair = [(0.01, low), (1e3, low), (1e3, high), (0.01, high)];
    let side = [&[(0.0, 0.0), (0.01, 0.0)], &hair[..], &[(0.01, 0.01), (0.0, 0.01)]].concat();
    let small: Path = [drawn(&side)].into_iter().collect();
    assert!(resolved(&small, FillRule::NonZero).contains(Point::new(0.005, 0.005), FillRule::NonZero), "a small block");
}
