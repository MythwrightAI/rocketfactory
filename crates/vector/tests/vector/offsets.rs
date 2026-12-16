//! Paths grown and shrunk, held to the distance of every point from the path's own outline.

use std::f64::consts::PI;

use rocketfactory_vector::{BooleanError, FillRule, Join, Path, Point, Precision, Segment};

use super::{near, noise, tangles};

const ROUND: Join = Join::Round;
const MITER: Join = Join::Miter { limit: 4.0 };

fn offset(path: &Path, distance: f64, join: Join) -> Path {
    path.offset(distance, join, FillRule::NonZero, &Precision::default()).expect("an answer").path
}

#[test]
fn every_point_nearer_than_the_distance_is_put_on_or_taken_off() {
    let mut next = noise(91);
    let mut asked = [0, 0];
    for seed in 0..10 {
        let path = tangles(seed, 2, 5);
        let solid = path.resolved(FillRule::NonZero, &Precision::default()).expect("an answer").path;
        for distance in [1.5, 12.0, -1.5, -8.0] {
            let moved = offset(&path, distance, ROUND);
            for _ in 0..150 {
                let at = Point::new((next() - 0.5) * 240.0, (next() - 0.5) * 240.0);
                let (within, off) =
                    (solid.contains(at, FillRule::NonZero), solid.nearest(at).expect("a path").distance);
                if (off - distance.abs()).abs() < 0.1 {
                    continue;
                }
                let kept = if distance > 0.0 { within || off < distance } else { within && off > -distance };
                assert_eq!(moved.contains(at, FillRule::NonZero), kept, "seed {seed} by {distance}: {at:?}");
                asked[usize::from(kept)] += 1;
            }
        }
    }
    assert!(asked.iter().all(|&n| n > 1_000), "{asked:?}");
}

#[test]
fn a_square_grows_by_its_join_and_shrinks_to_nothing() {
    let square = Path::rectangle(0.0, 0.0, 100.0, 100.0).expect("a square");
    for drawn in [square.clone(), square.reversed()] {
        near(offset(&drawn, 10.0, MITER).area(), 14_400.0, 1e-9, "mitered, whichever way it was drawn");
        near(offset(&drawn, 10.0, Join::Bevel).area(), 14_400.0 - 4.0 * 50.0, 1e-9, "beveled");
        near(offset(&drawn, 10.0, ROUND).area(), 14_000.0 + 100.0 * PI, 0.1, "rounded");
        for join in [MITER, ROUND, Join::Bevel] {
            let smaller = offset(&drawn, -10.0, join);
            near(smaller.area(), 6_400.0, 1e-9, "shrunk its corners stay sharp, whatever the join");
            assert_eq!(smaller.contours()[0].curves().count(), 4);
        }
        assert_eq!(offset(&drawn, -50.1, MITER), Path::default(), "nothing is left, and nothing is turned inside out");
        assert_eq!(offset(&drawn, 0.0, MITER).area(), 10_000.0);
    }
}

#[test]
fn a_neck_parts_a_gap_closes_and_a_hole_shrinks_as_it_grows() {
    // Two blocks joined by a neck 4 wide.
    let dumbbell = Path::build()
        .move_to(0.0, 0.0)
        .line_to(30.0, 0.0)
        .line_to(30.0, 13.0)
        .line_to(60.0, 13.0)
        .line_to(60.0, 0.0)
        .line_to(90.0, 0.0)
        .line_to(90.0, 30.0)
        .line_to(60.0, 30.0)
        .line_to(60.0, 17.0)
        .line_to(30.0, 17.0)
        .line_to(30.0, 30.0)
        .line_to(0.0, 30.0)
        .close()
        .finish()
        .expect("a path");
    assert_eq!(offset(&dumbbell, -1.9, MITER).contours().len(), 1);
    let parted = offset(&dumbbell, -2.1, MITER);
    assert_eq!(parted.contours().len(), 2);
    near(parted.area(), 2.0 * 25.8 * 25.8, 1e-9, "two blocks");
    // A ring: grown, its hole is smaller, then gone.
    let disc = |r: f64| Path::ellipse(Point::default(), r, r).expect("a circle");
    let ring: Path = disc(50.0).contours().iter().chain(disc(20.0).reversed().contours()).cloned().collect();
    // Within the tolerance all along two circles 440 units round.
    near(offset(&ring, 5.0, ROUND).area(), PI * (55.0 * 55.0 - 15.0 * 15.0), 440.0 / 64.0, "a ring grown");
    assert_eq!(offset(&ring, 5.0, ROUND).contours().len(), 2);
    assert_eq!(offset(&ring, 20.5, ROUND).contours().len(), 1, "its hole has closed");
    near(offset(&ring, -5.0, ROUND).area(), PI * (45.0 * 45.0 - 25.0 * 25.0), 440.0 / 64.0, "a ring shrunk");
}

#[test]
fn an_offset_is_curves_where_the_path_was() {
    let circle = Path::ellipse(Point::default(), 50.0, 50.0).expect("a circle");
    for distance in [10.0, -10.0] {
        let moved = offset(&circle, distance, ROUND);
        assert!(moved.contours()[0].segments().len() <= 48, "{}", moved.contours()[0].segments().len());
        assert!(moved.contours()[0].segments().iter().all(|s| matches!(s, Segment::Cubic(..))));
        for curve in moved.contours()[0].curves() {
            for i in 0..=8 {
                near(curve.at(f64::from(i) / 8.0).length(), 50.0 + distance, 0.04, "its radius");
            }
        }
    }
}

#[test]
fn what_cannot_be_offset_is_refused() {
    let square = Path::rectangle(0.0, 0.0, 9.0, 9.0).expect("a square");
    let refused = |distance, join| {
        square.offset(distance, join, FillRule::NonZero, &Precision::default()).expect_err("a refusal")
    };
    for error in [refused(f64::NAN, MITER), refused(1.0, Join::Miter { limit: 0.0 })] {
        assert!(matches!(error, BooleanError::Path(_)) && error.to_string().ends_with('.'), "{error}");
    }
    assert_eq!(offset(&Path::default(), 5.0, MITER), Path::default(), "nothing grown is nothing");
}

#[test]
fn what_is_grown_is_what_the_rule_fills_open_or_closed_and_parts_meet() {
    let precision = Precision::default();
    let rectangle = |x: f64, w: f64| Path::rectangle(x, 0.0, w, 20.0).expect("a rectangle").contours().to_vec();
    // Two that overlap, by the even-odd rule: what both fill is empty, so they are two parts.
    let crossed: Path = [rectangle(0.0, 30.0), rectangle(10.0, 10.0)].concat().into_iter().collect();
    let by = |rule, distance| crossed.offset(distance, MITER, rule, &precision).expect("an answer").path.area();
    near(by(FillRule::EvenOdd, 2.0), 34.0 * 24.0 - 6.0 * 24.0, 1e-9, "the gap between is narrower by 2 a side");
    near(by(FillRule::NonZero, 2.0), 34.0 * 24.0, 1e-9, "and is not there by the other rule");
    // An open contour is filled as if closed, and so is grown along the line that closes it.
    let open = Path::build().move_to(0.0, 0.0).line_to(10.0, 0.0).line_to(10.0, 10.0).line_to(0.0, 10.0).finish();
    near(offset(&open.expect("a path"), 1.0, MITER).area(), 144.0, 1e-9, "all four sides");
    // Two 5 apart.
    let pair: Path = [rectangle(0.0, 10.0), rectangle(15.0, 10.0)].concat().into_iter().collect();
    assert_eq!(offset(&pair, 2.4, ROUND).contours().len(), 2);
    assert_eq!(offset(&pair, 2.6, ROUND).contours().len(), 1, "they meet");
}

#[test]
fn a_miter_is_only_where_the_offset_moves_to() {
    let drawn = |points: &[(f64, f64)]| {
        let to = points[1..].iter().map(|&(x, y)| Segment::Line(Point::new(x, y))).collect();
        Path::new(vec![rocketfactory_vector::Contour::new(Point::new(points[0].0, points[0].1), to, true).expect("p")])
    };
    // A bar 60 by 8 with a notch 6 deep in its top, grown by 5: nothing of it can be lower than 8 + 5, whatever the join.
    let bar = drawn(&[(0.0, 0.0), (28.3, 0.0), (30.0, 6.0), (31.7, 0.0), (60.0, 0.0), (60.0, 8.0), (0.0, 8.0)]);
    for join in [MITER, Join::Bevel, ROUND] {
        near(
            offset(&bar, 5.0, join).bounds().expect("bounds").most.y,
            13.0,
            1e-9,
            &format!("the bar's lowest, {join:?}"),
        );
    }
    // A block, and a point of 30 degrees 2 from its side: shrunk, each is what it is alone.
    let block = drawn(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let tip = drawn(&[(-2.0, 50.0), (-102.0, 76.8), (-102.0, 23.2)]);
    let both: Path = block.contours().iter().chain(tip.contours()).cloned().collect();
    for join in [MITER, Join::Bevel, ROUND] {
        let alone = offset(&block, -5.0, join).area() + offset(&tip, -5.0, join).area();
        near(offset(&both, -5.0, join).area(), alone, 1e-6, &format!("each alone, {join:?}"));
    }
}

#[test]
fn a_shape_whose_sides_meet_going_back_is_shrunk_round_at_the_dip() {
    // A heart: both sides come to its dip going straight down, a half turn, whichever side is taken to be outside it.
    let heart = Path::build()
        .move_to(50.0, 30.0)
        .cubic_to((50.0, 0.0), (100.0, 0.0), (100.0, 40.0))
        .cubic_to((100.0, 70.0), (60.0, 80.0), (50.0, 100.0))
        .cubic_to((40.0, 80.0), (0.0, 70.0), (0.0, 40.0))
        .cubic_to((0.0, 0.0), (50.0, 0.0), (50.0, 30.0))
        .close()
        .finish()
        .expect("a heart");
    let mut next = noise(92);
    let mut asked = 0;
    for degrees in [0.0, 37.0, 90.0, 213.5] {
        for drawn in [heart.clone(), heart.reversed()] {
            let shape = drawn.transformed(&rocketfactory_vector::turn(degrees, Point::new(50.0, 50.0))).expect("near");
            for distance in [5.0, -5.0] {
                let moved = offset(&shape, distance, ROUND);
                for _ in 0..600 {
                    let at = Point::new(next() * 130.0 - 15.0, next() * 130.0 - 15.0);
                    let (within, off) =
                        (shape.contains(at, FillRule::NonZero), shape.nearest(at).expect("a path").distance);
                    if (off - 5.0).abs() < 0.1 {
                        continue;
                    }
                    let kept = if distance > 0.0 { within || off < 5.0 } else { within && off > 5.0 };
                    assert_eq!(moved.contains(at, FillRule::NonZero), kept, "turned {degrees}, by {distance}: {at:?}");
                    asked += 1;
                }
            }
        }
    }
    assert!(asked > 9_000, "{asked}");
}
