//! Strokes, held to what a pen covers: every point within half its width of the path. With round joins and caps that is
//! all there is to say, so the outline is asked at thousands of points against the nearest point of the path; the other
//! joins and caps are held to the same and to their shapes by hand.

use std::f64::consts::PI;

use rocketfactory_vector::{
    Cap, Curve, FillRule, Join, MOST_COORDINATE, Path, PathError, Point, Precision, Stroke, turn,
};

use super::{alone, every_curve, near, noise, tangles};

const TOLERANCE: f64 = 1.0 / 64.0;

fn round(width: f64) -> Stroke {
    Stroke { join: Join::Round, cap: Cap::Round, ..Stroke::new(width) }
}

fn inside(outline: &Path, at: Point) -> bool {
    outline.contains(at, FillRule::NonZero)
}

/// Asks `outline` at `count` points about `path` whether they are covered, against their distance from it.
fn covers_what_is_near(path: &Path, outline: &Path, half: f64, count: usize, what: &str) {
    let bounds = path.bounds().expect("bounds");
    let mut next = noise(81);
    for _ in 0..count {
        let spread = |least: f64, most: f64, s: f64| least - half * 1.2 + (most - least + half * 2.4) * s;
        let at =
            Point::new(spread(bounds.least.x, bounds.most.x, next()), spread(bounds.least.y, bounds.most.y, next()));
        let off = path.nearest(at).expect("a path").distance - half;
        if off.abs() > 2.0 * TOLERANCE {
            assert_eq!(inside(outline, at), off < 0.0, "{what}: {at:?} is {off} from its edge");
        }
    }
}

#[test]
fn a_round_pen_covers_every_point_within_half_its_width() {
    // Thin, and thick enough to fold over every bend: cusps, loops, curves folded on a line, controls on their ends.
    for width in [0.5, 6.0, 40.0, 150.0] {
        for curve in every_curve(82, 36) {
            let path = alone(curve);
            let outline = path.stroked(&round(width), TOLERANCE).expect("a stroke");
            covers_what_is_near(&path, &outline, width / 2.0, 120, &format!("{curve:?} by {width}"));
        }
        for seed in 0..6 {
            let path = tangles(seed, 2, 5);
            let outline = path.stroked(&round(width), TOLERANCE).expect("a stroke");
            covers_what_is_near(&path, &outline, width / 2.0, 300, &format!("seed {seed} by {width}"));
        }
    }
}

#[test]
fn an_outline_is_within_the_tolerance_said_all_the_way_along() {
    // Asked of the path itself and at the tolerance itself: no point of the outline is further than half the width and
    // it, and every point as far out as half the width less it, square to the path or round its ends, is covered.
    for (width, tolerance) in [(5.0, 1.0 / 64.0), (5.0, 1e-4), (60.0, 0.5), (60.0, 1e-3)] {
        let half = width / 2.0;
        for curve in every_curve(89, 40) {
            let path = alone(curve);
            let outline = path.stroked(&round(width), tolerance).expect("a stroke");
            for piece in outline.contours().iter().flat_map(|c| c.curves().collect::<Vec<_>>()) {
                for i in 0..=12 {
                    let at = piece.at(f64::from(i) / 12.0);
                    let off = path.nearest(at).expect("a path").distance - half;
                    assert!(off <= tolerance + 1e-9, "{curve:?} by {width} within {tolerance}: {at:?} is {off} out");
                }
            }
            let reach = half - tolerance - 1e-9;
            let covered = |from: Point, degrees: f64| {
                let (x, y) = turn(degrees, Point::default()).apply((reach, 0.0));
                let at = from + Point::new(x, y);
                assert!(inside(&outline, at), "{curve:?} by {width} within {tolerance}: {at:?} from {from:?} is bare");
            };
            for i in 0..=150 {
                let t = f64::from(i) / 150.0;
                let way = curve.direction(t).expect("a direction") * reach;
                for side in [Point::new(-way.y, way.x), Point::new(way.y, -way.x)] {
                    let at = curve.at(t) + side;
                    assert!(inside(&outline, at), "{curve:?} by {width} within {tolerance}: {at:?} at {t} is bare");
                }
            }
            for i in 0..24 {
                covered(curve.start(), 15.0 * f64::from(i));
                covered(curve.end(), 15.0 * f64::from(i));
            }
        }
    }
}

#[test]
fn an_outline_is_as_far_as_half_the_width() {
    let circle = Path::ellipse(Point::new(0.0, 0.0), 50.0, 30.0).expect("an ellipse");
    let outline = circle.stroked(&Stroke::new(8.0), 1e-3).expect("a stroke");
    assert_eq!(outline.contours().len(), 2, "a ring: the outer side, and the inner run the other way");
    for curve in outline.contours().iter().flat_map(|c| c.curves().collect::<Vec<_>>()) {
        for i in 0..=8 {
            let at = curve.at(f64::from(i) / 8.0);
            near(circle.nearest(at).expect("a path").distance, 4.0, 1e-3, "its distance from the path");
        }
    }
    let segments: usize = outline.contours().iter().map(|c| c.segments().len()).sum();
    assert!(segments < 80, "{segments} cubics for two sides of four");
    assert!(!inside(&outline, Point::new(0.0, 0.0)), "hollow");
}

/// An L: along x to a corner at (50, 50), then up (toward less y) or down.
fn corner(to: (f64, f64)) -> Path {
    Path::build().move_to(20.0, 50.0).line_to(50.0, 50.0).line_to(to.0, to.1).finish().expect("a path")
}

#[test]
fn each_join_has_its_shape_on_either_side() {
    for to in [(50.0, 20.0), (50.0, 80.0)] {
        let up = to.1 < 50.0;
        let out = |x: f64, y: f64| Point::new(50.0 + x, if up { 50.0 + y } else { 50.0 - y });
        let joined = |join| corner(to).stroked(&Stroke { join, ..Stroke::new(10.0) }, TOLERANCE).expect("a stroke");
        let (miter, bevel, arc) = (joined(Join::Miter { limit: 4.0 }), joined(Join::Bevel), joined(Join::Round));
        assert!(inside(&miter, out(4.9, 4.9)) && !inside(&miter, out(5.1, 4.9)), "the miter keeps the point");
        assert!(inside(&bevel, out(2.4, 2.4)) && !inside(&bevel, out(2.6, 2.6)), "the bevel cuts it at half");
        assert!(inside(&arc, out(3.5, 3.5)) && !inside(&arc, out(3.6, 3.6)), "the round one is a circle");
        for outline in [&miter, &bevel, &arc] {
            assert!(inside(outline, out(-4.9, -20.0)) && !inside(outline, out(-5.1, -20.0)), "the side within");
            assert!(inside(outline, out(0.0, 0.0)) && inside(outline, out(-4.0, -4.0)));
        }
    }
}

#[test]
fn a_miter_past_its_limit_is_a_bevel() {
    // A turn whose miter is 1 / sin(half the angle between the arms) half widths long: for 60 degrees, 2.
    let (x, y) = turn(120.0, Point::default()).apply((30.0, 0.0));
    let sharp = corner((50.0 + x, 50.0 + y));
    let tip = |limit| {
        let outline = sharp.stroked(&Stroke { join: Join::Miter { limit }, ..Stroke::new(10.0) }, TOLERANCE);
        let bounds = outline.expect("a stroke").bounds().expect("bounds");
        // Out along the middle of the corner, 60 degrees above x.
        bounds.most.x
    };
    let whole = 50.0 + 10.0 * (PI / 6.0).cos();
    near(tip(2.001), whole, 1e-9, "a limit of 2 and a little lets it stand");
    assert!(tip(1.999) < whole - 2.0, "and one under 2 does not");
    // A path that turns straight back has no point to reach.
    let back = Path::build().move_to(0.0, 0.0).line_to(50.0, 0.0).line_to(10.0, 0.0).finish().expect("a path");
    let outline = back.stroked(&Stroke { join: Join::Miter { limit: 1e9 }, ..Stroke::new(10.0) }, TOLERANCE);
    near(outline.expect("a stroke").bounds().expect("bounds").most.x, 50.0, 1e-6, "cut straight");
    let rounded = back.stroked(&Stroke { join: Join::Round, ..Stroke::new(10.0) }, TOLERANCE).expect("a stroke");
    assert!(inside(&rounded, Point::new(54.9, 0.0)), "and round it is half a circle");
}

#[test]
fn each_cap_has_its_shape_at_both_ends() {
    let line = Path::build().move_to(30.0, 50.0).line_to(70.0, 50.0).finish().expect("a path");
    let capped = |cap| line.stroked(&Stroke { cap, ..Stroke::new(10.0) }, TOLERANCE).expect("a stroke");
    near(capped(Cap::Butt).area(), 400.0, 1e-9, "butt");
    near(capped(Cap::Square).area(), 500.0, 1e-9, "square");
    near(capped(Cap::Round).area(), 400.0 + 25.0 * PI, 0.1, "round");
    for (x, way) in [(30.0, -1.0), (70.0, 1.0)] {
        let at = |out: f64, y: f64| Point::new(x + way * out, 50.0 + y);
        assert!(!inside(&capped(Cap::Butt), at(0.1, 0.0)) && inside(&capped(Cap::Butt), at(-0.1, 4.9)));
        assert!(inside(&capped(Cap::Square), at(4.9, 4.9)) && !inside(&capped(Cap::Square), at(5.1, 0.0)));
        assert!(inside(&capped(Cap::Round), at(4.9, 0.0)) && !inside(&capped(Cap::Round), at(3.6, 3.6)));
    }
    for outline in [Cap::Butt, Cap::Square, Cap::Round].map(capped) {
        assert_eq!(outline.contours().len(), 1);
    }
}

#[test]
fn a_point_is_a_dot_as_its_caps_are() {
    let point = Path::build().move_to(5.0, 5.0).close().move_to(20.0, 5.0).line_to(20.0, 5.0).finish().expect("a path");
    let dots = |cap| point.stroked(&Stroke { cap, ..Stroke::new(4.0) }, 1e-4).expect("a stroke");
    assert!(dots(Cap::Butt).is_empty());
    near(dots(Cap::Square).area(), 2.0 * 16.0, 1e-9, "two squares");
    near(dots(Cap::Round).area(), 2.0 * 4.0 * PI, 1e-2, "two circles");
}

#[test]
fn a_closed_contour_has_no_ends() {
    let square = Path::rectangle(0.0, 0.0, 20.0, 20.0).expect("a square");
    let outline = square.stroked(&Stroke::new(4.0), TOLERANCE).expect("a stroke");
    let solid = outline.resolved(FillRule::NonZero, &Precision::default()).expect("an answer").path;
    assert_eq!(solid.contours().len(), 2);
    near(solid.area(), 24.0 * 24.0 - 16.0 * 16.0, 1e-9, "a frame, its first corner as whole as the others");
}

#[test]
fn dashes_run_by_length_along_the_path() {
    let dashed = |path: &Path, dashes: &[f64], dash_offset: f64| {
        let stroke = Stroke { dashes: dashes.to_vec(), dash_offset, ..Stroke::new(2.0) };
        path.stroked(&stroke, 1e-4).expect("a stroke")
    };
    let line = Path::build().move_to(0.0, 0.0).line_to(60.0, 0.0).line_to(60.0, 40.0).finish().expect("a path");
    // From where to where each dash of a stroke along the first line is.
    let spans = |outline: &Path| -> Vec<(f64, f64)> {
        let mut all: Vec<_> =
            outline.contours().iter().map(|c| Path::new(vec![c.clone()]).bounds().expect("b")).collect();
        all.sort_by(|a, b| a.least.x.total_cmp(&b.least.x));
        all.iter().filter(|b| b.most.y < 1.5).map(|b| (b.least.x, b.most.x)).collect()
    };
    assert_eq!(spans(&dashed(&line, &[10.0, 5.0], 0.0)), [(0.0, 10.0), (15.0, 25.0), (30.0, 40.0), (45.0, 55.0)]);
    assert_eq!(spans(&dashed(&line, &[10.0, 5.0], 4.0))[..2], [(0.0, 6.0), (11.0, 21.0)], "starting 4 in");
    assert_eq!(spans(&dashed(&line, &[10.0, 5.0], -4.0))[..2], [(4.0, 14.0), (19.0, 29.0)], "or 4 before");
    assert_eq!(spans(&dashed(&line, &[7.0], 0.0))[..2], [(0.0, 7.0), (14.0, 21.0)], "one length is dash and gap");
    assert_eq!(spans(&dashed(&line, &[10.0, 5.0], 34.0)), spans(&dashed(&line, &[10.0, 5.0], 4.0)), "rounds are alike");
    assert_eq!(spans(&dashed(&line, &[7.0], 7.0))[..2], [(7.0, 14.0), (21.0, 28.0)], "7 in, it is in the gap");
    // One that ends at the corner ends as any does, and what starts there starts there.
    let up_to = dashed(&line, &[60.0, 500.0], 0.0);
    assert_eq!(up_to.bounds().map(|b| b.most.x), Some(60.0), "it has nothing past the corner");
    let from = dashed(&line, &[5.0, 55.0], 0.0);
    assert!(inside(&from, Point::new(60.9, 0.1)) && !inside(&from, Point::new(60.0, -0.1)), "down from the corner");
    // One that runs over the corner is joined there.
    let over = dashed(&line, &[10.0, 45.0], 0.0);
    assert!(inside(&over, Point::new(60.9, -0.9)), "its miter");
    assert_eq!(dashed(&line, &[0.0, 0.0], 0.0), line.stroked(&Stroke::new(2.0), 1e-4).expect("a stroke"), "no dashes");

    // Each contour begins them anew, and one that is a point is its dot whatever they say.
    let two: Path = line.contours().iter().cycle().take(2).cloned().collect();
    let both = dashed(&two, &[10.0, 45.0], 4.0).contours().to_vec();
    assert_eq!(both[..both.len() / 2], both[both.len() / 2..], "the second as the first");
    let point = Path::build().move_to(5.0, 5.0).close().finish().expect("a path");
    let dot = Stroke { dashes: vec![1.0, 9.0], dash_offset: 5.0, ..round(2.0) };
    assert_eq!(point.stroked(&dot, 1e-4), point.stroked(&round(2.0), 1e-4));

    // On a closed contour a dash over the start is one dash.
    let square = Path::rectangle(0.0, 0.0, 30.0, 30.0).expect("a square");
    let around = dashed(&square, &[20.0, 10.0], 10.0);
    assert_eq!(around.contours().len(), 4);
    assert!(inside(&around, Point::new(-0.9, -0.9)), "joined at the corner it started from");
    assert_eq!(dashed(&square, &[500.0, 1.0], 0.0), square.stroked(&Stroke::new(2.0), 1e-4).expect("a stroke"));
}

#[test]
fn dashes_on_curves_cover_what_a_round_pen_does_between_their_ends() {
    let mut next = noise(83);
    for curve in every_curve(84, 18) {
        let path = alone(curve);
        let measured = path.contours()[0].measure(1e-4).expect("a measure");
        let (dash, gap, width) = (11.0, 23.0, 5.0);
        let stroke = Stroke { dashes: vec![dash, gap], dash_offset: 3.0, ..round(width) };
        let outline = path.stroked(&stroke, TOLERANCE).expect("a stroke");
        // Every place a pen touches, by steps far shorter than its width.
        let steps = (measured.length() / 0.05) as usize;
        let touched: Vec<Point> = (0..=steps)
            .map(|i| i as f64 * 0.05)
            .filter(|s| (s + 3.0) % (dash + gap) < dash)
            .map(|s| measured.at(s).point)
            .collect();
        let bounds = path.bounds().expect("bounds");
        for _ in 0..150 {
            let at = Point::new(
                bounds.least.x - 3.0 + (bounds.width() + 6.0) * next(),
                bounds.least.y - 3.0 + (bounds.height() + 6.0) * next(),
            );
            let off = touched.iter().map(|p| p.distance(at)).fold(f64::INFINITY, f64::min) - width / 2.0;
            if off.abs() > 0.1 {
                assert_eq!(inside(&outline, at), off < 0.0, "{curve:?}: {at:?} is {off} from the edge of a dash");
            }
        }
    }
}

#[test]
fn dots_are_dashes_of_no_length() {
    let circle = Path::ellipse(Point::new(0.0, 0.0), 50.0, 50.0).expect("a circle");
    let length = circle.contours()[0].measure(1e-6).expect("a measure").length();
    let dotted = |cap| {
        let stroke = Stroke { cap, dashes: vec![0.0, length / 12.0], ..Stroke::new(6.0) };
        circle.stroked(&stroke, 1e-3).expect("a stroke")
    };
    let dots = dotted(Cap::Round);
    assert!((12..=13).contains(&dots.contours().len()), "{} dots", dots.contours().len());
    assert!(inside(&dots, Point::new(50.0, 2.9)) && !inside(&dots, Point::new(50.0, 3.1)));
    // Square ones stand along the path, not along x: an eighth round, one leans by 45 degrees.
    let (x, y) = turn(30.0, Point::default()).apply((50.0, 0.0));
    let (dx, dy) = turn(30.0, Point::default()).apply((2.9, 2.9));
    assert!(inside(&dotted(Cap::Square), Point::new(x + dx, y + dy)), "its corner");
    assert_eq!(dotted(Cap::Butt).area(), 0.0);
}

#[test]
fn what_no_stroke_can_have_is_refused() {
    let line = Path::build().move_to(0.0, 0.0).line_to(9.0, 0.0).finish().expect("a path");
    let refused = |stroke: Stroke| line.stroked(&stroke, TOLERANCE).expect_err("a refusal");
    for (stroke, says) in [
        (Stroke::new(0.0), "width has to be above 0"),
        (Stroke::new(-1.0), "width has to be above 0"),
        (Stroke::new(f64::NAN), "a number of the stroke is not a finite number"),
        (Stroke { join: Join::Miter { limit: 0.5 }, ..Stroke::new(1.0) }, "a miter limit is 1 at least"),
        (Stroke { dashes: vec![1.0, -1.0], ..Stroke::new(1.0) }, "never shorter than 0"),
        (Stroke { dash_offset: f64::INFINITY, ..Stroke::new(1.0) }, "not a finite number"),
        (Stroke { dashes: vec![1e-9], ..Stroke::new(1.0) }, "9000000000 lines"),
    ] {
        let said = refused(stroke).to_string();
        assert!(said.contains(says) && said.ends_with('.'), "{said}");
    }
    assert!(matches!(line.stroked(&Stroke::new(1.0), 0.0), Err(PathError::Tolerance { .. })));
    // Along the plane's edge a pen goes over it; square to the edge, its width is all within.
    let from_the_edge = |x: f64, y: f64| {
        let line = Path::build().move_to(MOST_COORDINATE, 0.0).line_to(x, y).finish().expect("a path");
        line.stroked(&Stroke::new(100.0), TOLERANCE)
    };
    assert!(matches!(from_the_edge(MOST_COORDINATE, 9.0), Err(PathError::OutOfRange { .. })));
    assert!(from_the_edge(0.0, 0.0).is_ok());
}

#[test]
fn a_thick_stroke_of_a_tight_bend_has_no_hole() {
    // A hairpin far tighter than the pen: past the bend's centres one side runs backward and takes off what the rest put
    // on. Every point within half the width is covered all the same, and the folds are what does it.
    let p = Point::new;
    let bend = alone(Curve::Cubic([p(0.0, 0.0), p(60.0, 2.0), p(60.0, 8.0), p(0.0, 10.0)]));
    let outline = bend.stroked(&round(50.0), TOLERANCE).expect("a stroke");
    covers_what_is_near(&bend, &outline, 25.0, 3_000, "a hairpin");
    assert!(outline.contours().len() > 1, "it has folds");
}

#[test]
fn pieces_of_no_length_are_passed_over_wherever_they_are() {
    // As many files write them: points said twice at a start, a corner and an end, and a curve that goes nowhere.
    let still = |path: rocketfactory_vector::PathBuilder, x: f64, y: f64| {
        path.line_to(x, y).cubic_to((x, y), (x, y), (x, y)).quadratic_to((x, y), (x, y))
    };
    let said = Path::build().move_to(5.0, 5.0);
    let said = still(still(still(said, 5.0, 5.0).line_to(60.0, 5.0), 60.0, 5.0).line_to(60.0, 50.0), 60.0, 50.0);
    let plain = Path::build().move_to(5.0, 5.0).line_to(60.0, 5.0).line_to(60.0, 50.0);
    for (said, plain) in [(said.clone(), plain.clone()), (said.close(), plain.close())] {
        let (said, plain) = (said.finish().expect("a path"), plain.finish().expect("a path"));
        for stroke in [round(8.0), Stroke::new(8.0), Stroke { dashes: vec![7.0, 3.0], ..Stroke::new(8.0) }] {
            assert_eq!(said.stroked(&stroke, TOLERANCE), plain.stroked(&stroke, TOLERANCE), "{stroke:?}");
        }
    }
}

#[test]
fn an_outline_of_too_many_segments_is_refused_as_it_grows() {
    let refused = |path: &Path, stroke: &Stroke| match path.stroked(stroke, TOLERANCE) {
        Err(PathError::TooManyLines { asked, most }) => (asked, most),
        other => panic!("{:?}", other.map(|p| p.contours().len())),
    };
    // Dots on a line, each of two round caps and no piece of the path: 500,000 a line, which is as many dashes as may be.
    let lines: Path = (0..9)
        .flat_map(|i| {
            let y = 10.0 * f64::from(i);
            Path::build().move_to(0.0, y).line_to(5e5, y).finish().expect("a line").contours().to_vec()
        })
        .collect();
    let (asked, most) = refused(&lines, &Stroke { dashes: vec![0.0, 1.0], ..round(0.5) });
    assert!(most == 1 << 22 && asked > most && asked < most + 100, "{asked}: refused at the first dot too many");
    // And one contour of more than a million corners, refused before it is whole: each a line and a join a side.
    let mut zigzag = Path::build().move_to(0.0, 0.0);
    for i in 1..1_200_000u32 {
        zigzag = zigzag.line_to(f64::from(i), f64::from(i % 2));
    }
    let (asked, _) = refused(&zigzag.finish().expect("a zigzag"), &Stroke::new(0.1));
    assert!(asked > most && asked < most + 100, "{asked}");
}

/// Whether the pen's own line, square to the path and half its width to each side, passes over `at` as it runs along
/// `path`: told by where `at` goes from ahead of the line to behind it. `None` where that is within a few tolerances of
/// being otherwise.
fn swept(path: &Path, half: f64, at: Point) -> Option<bool> {
    let near = 3.0 * TOLERANCE;
    let mut doubtful = false;
    for curve in path.contours().iter().flat_map(|c| c.curves().collect::<Vec<_>>()) {
        // Which side of the line it was last plainly on, and how far off when the line came nearest it since.
        let (mut side, mut least) = (0.0, (f64::INFINITY, f64::INFINITY));
        for i in 0..=1_500 {
            let t = f64::from(i) / 1_500.0;
            let Some(way) = curve.direction(t) else { continue };
            let off = at - curve.at(t);
            let ahead = off.dot(way);
            if ahead.abs() < least.0 {
                least = (ahead.abs(), off.length());
            }
            if ahead.abs() > near {
                if side * ahead < 0.0 {
                    if least.1 < half - near {
                        return Some(true);
                    }
                    doubtful |= least.1 < half + near;
                }
                (side, least) = (ahead, (ahead.abs(), off.length()));
            } else {
                doubtful |= off.length() < half + near;
            }
        }
    }
    if doubtful { None } else { Some(false) }
}

#[test]
fn a_stroke_with_butt_ends_covers_what_the_pens_line_sweeps() {
    // With no caps nothing hides what the sides make of themselves: where the pen's line passes over a point going
    // backward alone, or once each way, what was taken off there has to be put on, and once more to be there at all.
    let mut next = noise(86);
    let (mut covered, mut bare) = (0, 0);
    for width in [8.0, 60.0, 200.0] {
        let stroke = Stroke { join: Join::Bevel, ..Stroke::new(width) };
        // The first ten have cusps, or lie folded on a line: there the line turns about at once, and is joined as at a
        // corner.
        for curve in every_curve(87, 40).into_iter().skip(10) {
            let path = alone(curve);
            let outline = path.stroked(&stroke, TOLERANCE).expect("a stroke");
            for _ in 0..120 {
                let at = super::somewhere(&mut next, 200.0 + width);
                match swept(&path, width / 2.0, at) {
                    Some(true) => {
                        assert!(inside(&outline, at), "{curve:?} by {width}: {at:?} is passed over and bare");
                        covered += 1;
                    }
                    Some(false) => {
                        assert!(!inside(&outline, at), "{curve:?} by {width}: {at:?} is never passed over");
                        bare += 1;
                    }
                    None => {}
                }
            }
        }
    }
    assert!(covered > 1_500 && bare > 1_500, "{covered} covered, {bare} bare");
}

#[test]
fn a_stroke_with_butt_ends_is_covered_right_up_to_the_centres_it_turns_about() {
    // The pen's line turns about the centre of the path's bend, and passes over all of it short of there. What lies
    // between that and the next place it passes over is no wider than a hair, where no random point falls.
    let mut asked = 0;
    for width in [60.0, 200.0] {
        for curve in every_curve(90, 70).into_iter().skip(10) {
            let outline = alone(curve).stroked(&Stroke::new(width), TOLERANCE).expect("a stroke");
            for i in 1..400 {
                let t = f64::from(i) / 400.0;
                let velocity = curve.velocity(t);
                let bend = velocity.cross(curve.acceleration(t)) / velocity.length().powi(3);
                // Within the pen's reach, and not so near an end of it that the line has only just come past.
                if bend.abs() * width / 2.0 > 1.01 {
                    let way = curve.direction(t).expect("a direction");
                    let centre = curve.at(t) + Point::new(-way.y, way.x) * (1.0 / bend);
                    let at = curve.at(t).lerp(centre, 1.0 - 1e-6);
                    assert!(inside(&outline, at), "{curve:?} by {width}: {at:?}, by the centre it turns about at {t}");
                    asked += 1;
                }
            }
        }
    }
    assert!(asked > 1_000, "{asked}");
}

#[test]
fn short_pieces_round_sharp_corners_cover_what_each_does() {
    // A thick pen round corners nearer each other than it is wide: each piece covers all it would alone, whichever way
    // the others turn, and nothing is covered that is further than half the width.
    let mut next = noise(88);
    let mut covered = 0;
    for case in 0..60 {
        let mut drawn = Path::build().move_to(0.0, 0.0);
        for _ in 0..5 {
            let to = super::somewhere(&mut next, 60.0);
            drawn = drawn.line_to(to.x, to.y);
        }
        let path = drawn.finish().expect("a path");
        for join in [Join::Bevel, Join::Round, Join::Miter { limit: 1.0 }] {
            let outline = path.stroked(&Stroke { join, ..Stroke::new(50.0) }, TOLERANCE).expect("a stroke");
            for _ in 0..80 {
                let at = super::somewhere(&mut next, 130.0);
                if swept(&path, 25.0, at) == Some(true) {
                    assert!(inside(&outline, at), "case {case}, {join:?}: {at:?} is bare");
                    covered += 1;
                }
                let off = path.nearest(at).expect("a path").distance;
                assert!(off < 25.0 + 2.0 * TOLERANCE || !inside(&outline, at), "case {case}, {join:?}: {at:?}, {off}");
            }
        }
    }
    assert!(covered > 2_000, "{covered} covered");
}

#[test]
fn a_stroke_made_one_shape_has_no_specks() {
    // Where the sides fold over, what is put back lies against what was taken off: a hair between the two would be a hole
    // no random point finds, and is found here as a contour thinner than the tolerance.
    let solid = |path: &Path, width: f64, join: Join| {
        let outline = path.stroked(&Stroke { join, ..round(width) }, TOLERANCE).expect("a stroke");
        outline.resolved(FillRule::NonZero, &Precision::default()).expect("an answer").path
    };
    let mut holes = 0;
    for width in [6.0, 40.0, 150.0] {
        let curves = every_curve(85, 30).into_iter().map(alone);
        for path in curves.chain((0..8).map(|seed| tangles(seed, 1, 5))) {
            for contour in solid(&path, width, Join::Round).contours() {
                let length = contour.measure(1e-3).expect("a measure").length();
                let wide = 2.0 * contour.area().abs() / length;
                assert!(wide > TOLERANCE, "{path:?} by {width}: a speck {wide} wide and {length} round");
                holes += usize::from(contour.area() < 0.0);
            }
        }
    }
    assert!(holes > 20, "{holes}: the strokes had holes of their own to tell apart");
}

/// How far past its edge the outline of `curve` covers, and how far within it it is bare, against the lines between 8,000
/// places on the curve worked out here, which are far nearer it than the tolerance: at points spread over it and as far
/// again around.
fn against_the_curve(curve: Curve, stroke: &Stroke, seed: u64) -> (f64, f64) {
    let points = curve.points();
    let at = |t: f64| {
        let s = 1.0 - t;
        let weights = match points.len() {
            2 => vec![s, t],
            3 => vec![s * s, 2.0 * s * t, t * t],
            _ => vec![s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t],
        };
        points.iter().zip(weights).fold(Point::default(), |sum, (p, w)| sum + *p * w)
    };
    let places: Vec<Point> = (0..=8_000).map(|i| at(f64::from(i) / 8_000.0)).collect();
    let to_line = |a: Point, b: Point, p: Point| {
        let along = b - a;
        let whole = along.dot(along);
        if whole == 0.0 { a.distance(p) } else { a.lerp(b, (along.dot(p - a) / whole).clamp(0.0, 1.0)).distance(p) }
    };
    let path = alone(curve);
    let outline = path.stroked(stroke, TOLERANCE).expect("a stroke");
    let (half, bounds) = (stroke.width / 2.0, path.bounds().expect("bounds"));
    let mut next = noise(seed);
    let (mut past, mut bare) = (0.0f64, 0.0f64);
    for _ in 0..400 {
        let spread = |least: f64, most: f64, s: f64| least - stroke.width + (most - least + 2.0 * stroke.width) * s;
        let p =
            Point::new(spread(bounds.least.x, bounds.most.x, next()), spread(bounds.least.y, bounds.most.y, next()));
        let off = places.windows(2).map(|w| to_line(w[0], w[1], p)).fold(f64::INFINITY, f64::min) - half;
        if inside(&outline, p) { past = past.max(off) } else { bare = bare.max(-off) }
    }
    (past, bare)
}

#[test]
fn a_curve_that_turns_about_in_a_hair_is_stroked_within_the_tolerance() {
    // Handles from a hundred thousandth to one long, and cusps missed by as little, as files written to a few decimals
    // have them: each turns about within a stretch far shorter than its length.
    let p = Point::new;
    let mut curves = Vec::new();
    for handle in [1e-5, 1e-4, 1e-3, 0.01, 0.03, 0.1, 1.0] {
        curves.push(Curve::Cubic([p(0.0, 0.0), p(-handle, 0.0), p(80.0, 10.0), p(100.0, 70.0)]));
        curves.push(Curve::Cubic([p(0.0, 0.0), p(0.0, handle), p(80.0, 0.0), p(100.0, 70.0)]));
        curves.push(Curve::Quadratic([p(0.0, 0.0), p(handle, -handle), p(100.0, 70.0)]));
    }
    for miss in [1e-4, 0.01, 0.3] {
        // Its cusp, were the middle points as they are rounded from, is at t = 0.37 or so; and one by a turn of the first.
        curves.push(Curve::Cubic([p(0.0, 0.0), p(100.0, 100.0), p(-37.58 + miss, -26.67), p(60.0, 20.0)]));
        curves.push(Curve::Cubic([p(0.0, 0.0), p(100.0, 100.0 + miss), p(0.0, 100.0), p(100.0, 0.0)]));
    }
    for (i, curve) in curves.into_iter().enumerate() {
        // A round pen: what it covers is all within half its width, and nothing more. (With butt ends a point within that
        // of an end may be bare as it should; those are held by what the pen's line sweeps, above.)
        for width in [10.0, 40.0] {
            let (past, bare) = against_the_curve(curve, &round(width), i as u64);
            assert!(past <= 2.0 * TOLERANCE, "{curve:?} by {width}: covered {past} past its edge");
            assert!(bare <= 2.0 * TOLERANCE, "{curve:?} by {width}: bare {bare} within its edge");
        }
    }
}

#[test]
fn what_one_curve_makes_is_counted_as_it_is_made() {
    // A hairpin far tighter than the pen, to a tolerance f64 hardly tells: the sides and folds of that one piece would be
    // millions of segments, and are refused as they pass the limit, in a sentence.
    let bend = alone(Curve::Cubic([
        Point::new(0.0, 0.0),
        Point::new(60.0, 2.0),
        Point::new(60.0, 8.0),
        Point::new(0.0, 10.0),
    ]));
    let refused = bend.stroked(&Stroke::new(50.0), 1e-13).expect_err("a refusal");
    // Refused at the one past the limit, as it was made: not once a piece of millions was whole.
    assert_eq!(refused, PathError::TooManyLines { asked: 4_194_305, most: 4_194_304 });
    assert!(refused.to_string().ends_with('.'));
    assert!(bend.stroked(&Stroke::new(50.0), 1e-6).is_ok());
    // And a wave of curves no pen this thin folds over: the sides alone are refused as they pass it.
    let mut wave = Path::build().move_to(0.0, 0.0);
    for i in 0..4_000 {
        let x = f64::from(i) * 10.0;
        wave = wave.cubic_to((x + 3.0, 6.0), (x + 7.0, -6.0), (x + 10.0, 0.0));
    }
    let refused = wave.finish().expect("a wave").stroked(&Stroke::new(0.5), 1e-15).expect_err("a refusal");
    assert_eq!(refused, PathError::TooManyLines { asked: 4_194_305, most: 4_194_304 });
}

#[test]
fn a_short_handle_on_a_large_shape_is_followed_in_few_pieces() {
    // A handle a thousandth long: the curve turns about at its start, and is followed there by what it does, not by
    // halving to the bottom. Before, at 4,000 across, its stroke was 120,649 segments.
    for size in [1_000.0, 4_000.0, 10_000.0] {
        let shape = Path::build()
            .move_to(0.0, 0.0)
            .cubic_to((-0.001, 0.0), (0.8 * size, 0.1 * size), (size, 0.7 * size))
            .line_to(0.0, size)
            .close()
            .finish()
            .expect("a shape");
        let edge = shape.stroked(&round(0.1 * size), TOLERANCE).expect("a stroke");
        let segments: usize = edge.contours().iter().map(|c| c.segments().len()).sum();
        assert!(segments < 2_000, "{segments} segments at {size}");
    }
}

#[test]
fn dashes_whatever_their_size_start_where_the_offset_says() {
    let line = Path::build().move_to(0.0, 0.0).line_to(10.0, 0.0).finish().expect("a line");
    let dashed =
        |dashes: Vec<f64>, dash_offset| line.stroked(&Stroke { dashes, dash_offset, ..Stroke::new(2.0) }, 1e-3);
    // A gap of 2^60 that ends one unit in: the dash after it begins there, and nothing before it is drawn.
    let huge = 2f64.powi(60);
    let late = dashed(vec![huge, huge], -1.0).expect("a stroke");
    assert_eq!(late.bounds().map(|b| b.least.x), Some(1.0));
    let early = dashed(vec![huge, huge], 1.0).expect("a stroke");
    assert_eq!(early.bounds().map(|b| (b.least.x, b.most.x)), Some((0.0, 10.0)));
    // A dot and a dash, a whole round apart: the same, the dot at the start drawn either way.
    let long = Path::build().move_to(0.0, 0.0).line_to(100.0, 0.0).finish().expect("a line");
    let dotted = |dash_offset| {
        let stroke = Stroke { dashes: vec![10.0, 5.0, 0.0, 5.0], dash_offset, ..round(2.0) };
        long.stroked(&stroke, 1e-3).expect("a stroke")
    };
    let (after, before) = (dotted(15.0), dotted(-5.0));
    assert_eq!(after.contours().len(), 10);
    assert_eq!(after, before, "an offset and the same less a round");
    assert!(inside(&before, Point::new(0.5, 0.0)), "the dot at the start");
    // Lengths that add up to more than a number holds are refused, and nothing is left waiting on them; an odd number of
    // them as they are taken, twice over. The last is summed once and doubled to f64::MAX, and added one length after
    // another, as the dashes are taken, to more than a number holds: it is the second sum that is asked.
    let rounded = vec![8.988_465_674_311_577e307, 1.247_400_193_459_199_9e292, 9.979_201_547_673_6e291];
    for dashes in [vec![1e308, 1e308], vec![f64::MAX, 1.0, f64::MAX], vec![1e308], vec![1e308, 1.0, 1.0], rounded] {
        let refused = dashed(dashes, -1.0).expect_err("a refusal");
        assert!(refused.to_string().contains("add up to more than a number holds"), "{refused}");
    }
}
