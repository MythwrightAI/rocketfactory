//! A path is what it was drawn with, and nothing a path may not hold gets into one.

use rocketfactory_core::HashContent;
use rocketfactory_vector::{Affine, Contour, Curve, MOST_COORDINATE, Path, PathError, Point, Segment, quarter_cubics};

#[test]
fn a_path_holds_what_was_drawn() {
    let path = Path::build()
        .move_to(1.0, 2.0)
        .line_to(3.0, 4.0)
        .quadratic_to((5.0, 6.0), (7.0, 8.0))
        .close()
        .move_to(0.0, 0.0)
        .cubic_to((1.0, 0.0), (2.0, 1.0), (2.0, 2.0))
        .finish()
        .expect("a path");
    let p = Point::new;
    assert_eq!(path.contours().len(), 2);
    let [first, second] = path.contours() else { panic!("two contours") };
    assert!(first.closed() && !second.closed());
    assert_eq!(first.segments(), [Segment::Line(p(3.0, 4.0)), Segment::Quadratic(p(5.0, 6.0), p(7.0, 8.0))]);
    // The line that closes it is drawn, and is no segment of it.
    let curves: Vec<Curve> = first.curves().collect();
    assert_eq!(curves.len(), 3);
    assert_eq!(curves[2], Curve::Line([p(7.0, 8.0), p(1.0, 2.0)]));
    assert_eq!(second.curves().count(), 1, "an open contour is not closed");
    assert_eq!(second.outline().count(), 2, "but is filled as if it were");
}

#[test]
fn a_close_leaves_the_pen_at_the_start() {
    let path = Path::build().move_to(5.0, 5.0).line_to(9.0, 5.0).line_to(9.0, 9.0).close().line_to(0.0, 0.0);
    let path = path.finish().expect("a path");
    assert_eq!(path.contours()[1].start(), Point::new(5.0, 5.0));
    // A move with nothing drawn leaves nothing, a move closed at once a point, and a second close nothing more.
    let path = Path::build().move_to(1.0, 1.0).move_to(2.0, 2.0).close().close().move_to(3.0, 3.0);
    let path = path.finish().expect("a path");
    assert_eq!(path.contours().len(), 1);
    assert_eq!(path.contours()[0].start(), Point::new(2.0, 2.0));
    assert!(path.is_empty(), "a point draws no segment");
    assert_eq!(path.bounds().map(|b| (b.width(), b.height())), Some((0.0, 0.0)), "and has a place");
    assert_eq!(Path::default().bounds(), None);
}

#[test]
fn what_no_path_may_hold_is_refused_in_a_sentence() {
    let refused = |path: rocketfactory_vector::PathBuilder| path.finish().expect_err("a refusal");
    assert_eq!(refused(Path::build().line_to(1.0, 1.0)), PathError::NoStart);
    assert_eq!(refused(Path::build().close()), PathError::NoStart);
    for bad in [f64::NAN, f64::INFINITY] {
        let nan = Path::build().move_to(0.0, 0.0).cubic_to((0.0, 0.0), (0.0, bad), (1.0, 1.0));
        assert_eq!(refused(nan), PathError::NotFinite { what: "a coordinate" });
    }
    let far = MOST_COORDINATE * 1.5;
    assert_eq!(refused(Path::build().move_to(-far, 0.0).line_to(0.0, 0.0)), PathError::OutOfRange { value: -far });
    // The first thing wrong is what is said.
    assert_eq!(refused(Path::build().line_to(1.0, 1.0).move_to(far, 0.0).close()), PathError::NoStart);
    assert!(Path::build().move_to(MOST_COORDINATE, -MOST_COORDINATE).line_to(0.0, 0.0).finish().is_ok());
    assert!(Contour::new(Point::new(0.0, f64::NAN), vec![], false).is_err());

    for (error, says) in [
        (PathError::NoStart, "it has to move to a first point"),
        (PathError::OutOfRange { value: 5e9 }, "5000000000"),
        (PathError::Tolerance { value: -1.0 }, "-1 was given"),
        (PathError::TooManyLines { asked: 9, most: 4 }, "9 lines"),
        (PathError::NotFinite { what: "a coordinate" }, "a coordinate is not a finite number"),
        (PathError::Shape { why: "a polygon has at least 3 sides" }, "a polygon has at least 3 sides."),
    ] {
        let said = error.to_string();
        assert!(said.contains(says) && said.ends_with('.'), "{said}");
    }
}

#[test]
fn a_transform_moves_the_points_and_refuses_to_leave_the_plane() {
    let path = super::tangles(3, 2, 5);
    let affine = Affine::scale(2.0, -3.0, (1.0, 1.0)).then(Affine::translate(10.0, 0.5));
    let moved = path.transformed(&affine).expect("near");
    for (was, is) in path.contours().iter().zip(moved.contours()) {
        for (a, b) in was.curves().zip(is.curves()) {
            for t in [0.0, 0.3, 0.8, 1.0] {
                let (x, y) = affine.apply((a.at(t).x, a.at(t).y));
                assert!(b.at(t).distance(Point::new(x, y)) < 1e-10, "a curve's points taken make the curve taken");
            }
        }
    }
    super::near(moved.area(), path.area() * -6.0, 1e-7, "the area is the determinant's times as much");
    let far = Affine::translate(MOST_COORDINATE, 0.0);
    assert!(matches!(path.transformed(&far).and_then(|p| p.transformed(&far)), Err(PathError::OutOfRange { .. })));
    let nothing = Affine { xx: f64::NAN, ..Affine::IDENTITY };
    assert!(matches!(path.transformed(&nothing), Err(PathError::NotFinite { .. })));
}

#[test]
fn a_path_run_backwards_is_the_same_path_the_other_way() {
    let path = super::tangles(5, 4, 6);
    let back = path.reversed();
    super::near(back.area(), -path.area(), 1e-9, "its area");
    assert_eq!(back.bounds(), path.bounds());
    let square = Path::build().move_to(0.0, 0.0).line_to(4.0, 0.0).line_to(4.0, 4.0).line_to(0.0, 4.0).close();
    let square = square.finish().expect("a square");
    let back = square.reversed();
    assert_eq!(back.contours()[0].segments().len(), 3, "the line that closes it stays unwritten");
    assert_eq!(back.reversed(), square);
    let drawn = Path::build().move_to(0.0, 0.0).line_to(4.0, 0.0).line_to(4.0, 4.0).line_to(0.0, 0.0).close();
    let back = drawn.finish().expect("a triangle").reversed();
    assert_eq!(back.contours()[0].segments().len(), 3, "and one that was drawn stays drawn");
    let open = Path::build().move_to(0.0, 0.0).quadratic_to((1.0, 5.0), (2.0, 0.0)).line_to(7.0, 1.0).finish();
    let open = open.expect("a path");
    assert_eq!(open.reversed().contours()[0].start(), Point::new(7.0, 1.0));
    assert_eq!(open.reversed().reversed(), open);
}

#[test]
fn a_paths_content_hash_is_what_it_draws() {
    let drawn = |x: f64| Path::build().move_to(x, 0.0).line_to(1.0, 1.0).line_to(2.0, 0.0).close().finish();
    let (a, b) = (drawn(0.0).expect("a path"), drawn(0.5).expect("a path"));
    assert_eq!(a.content_hash(), drawn(0.0).expect("a path").content_hash());
    assert_ne!(a.content_hash(), b.content_hash());
    let open = Path::build().move_to(0.0, 0.0).line_to(1.0, 1.0).line_to(2.0, 0.0).finish().expect("a path");
    assert_ne!(a.content_hash(), open.content_hash(), "closed or not is part of it");
}

#[test]
fn a_quarter_of_a_circle_is_as_many_cubics_as_said_and_an_arc_no_more() {
    for radius in [0.01, 1.0, 57.0, 58.0, 3_600.0, 3_700.0, 1e5, 1e7, 1e9, 1e12, 1e15, 1e300] {
        let quarters = quarter_cubics(radius);
        let Ok(ellipse) = Path::ellipse(Point::new(0.0, 0.0), radius, radius / 3.0) else { continue };
        assert_eq!(ellipse.contours()[0].segments().len(), 4 * quarters, "{radius}");
        // An arc of path data is five quarters or fewer of the same circle, or of one grown to reach its end.
        let arc = Path::build().move_to(0.0, 0.0).arc_to((radius, radius), 0.0, true, true, (radius, radius)).finish();
        assert!(arc.expect("an arc").contours()[0].segments().len() <= 5 * quarters, "{radius}");
    }
    assert_eq!((quarter_cubics(1.0), quarter_cubics(f64::NAN), quarter_cubics(f64::INFINITY)), (1, 256, 256));
}
