//! SVG written: what each thing in a drawing is written as, to the letter.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_formats::{WriteError, svg};
use rocketfactory_raster::{Format, Stack, TileSize};
use rocketfactory_vector::{
    Affine, Cap, Contour, Drawing, FillRule, Group, Item, Join, MOST_DEPTH, Paint, Path, Point, Shape, Stroke,
};

fn written(items: Vec<Item>) -> String {
    let mut file = Vec::new();
    let drawing = Drawing { size: (100.0, 50.5), items };
    let bytes = svg(&drawing, WorkingSpace::LinearSrgb, &mut file).expect("a file");
    assert_eq!(bytes, file.len() as u64);
    String::from_utf8(file).expect("text")
}

/// What is within the outermost element.
fn within(items: Vec<Item>) -> String {
    let file = written(items);
    let (first, rest) = file.split_once('\n').expect("a first line");
    assert_eq!(
        first,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"50.5\" viewBox=\"0 0 100 50.5\">"
    );
    rest.strip_suffix("</svg>\n").expect("its end").to_owned()
}

fn triangle() -> Path {
    Path::build().move_to(0.0, 0.0).line_to(10.0, 0.0).line_to(5.0, -7.5).close().finish().expect("a triangle")
}

#[test]
fn a_shape_is_a_path_with_what_is_said_of_it() {
    let white = Shape::filled(triangle(), Rgba::WHITE);
    assert_eq!(within(vec![Item::Shape(white.clone())]), "<path fill=\"#ffffff\" d=\"M0 0L10 0L5-7.5Z\"/>\n");
    let all = Shape {
        transform: Affine { xx: 1.0, xy: -0.5, yx: 0.25, yy: 2.0, x0: 3.0, y0: 1e-9 },
        opacity: 0.1,
        fill: Some(Paint { rule: FillRule::EvenOdd, colour: Rgba::new(1.0, 0.0, 0.0, 0.5) }),
        stroke: Some((
            Stroke {
                width: 2.5,
                join: Join::Miter { limit: 10.0 },
                cap: Cap::Round,
                dashes: vec![4.0, 0.5],
                dash_offset: -1.0,
            },
            Rgba::new(0.0, 0.0, 0.0, 1.0),
        )),
        ..white.clone()
    };
    assert_eq!(
        within(vec![Item::Shape(all)]),
        "<path transform=\"matrix(1 .25 -.5 2 3 1e-9)\" opacity=\".1\" fill=\"#ff0000\" fill-opacity=\".5\" \
         fill-rule=\"evenodd\" stroke=\"#000000\" stroke-width=\"2.5\" stroke-miterlimit=\"10\" \
         stroke-linecap=\"round\" stroke-dasharray=\"4 .5\" stroke-dashoffset=\"-1\" d=\"M0 0L10 0L5-7.5Z\"/>\n"
    );
    let bare =
        Shape { fill: None, stroke: Some((Stroke { join: Join::Bevel, ..Stroke::new(1.0) }, Rgba::WHITE)), ..white };
    assert_eq!(
        within(vec![Item::Shape(bare)]),
        "<path fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1\" stroke-linejoin=\"bevel\" d=\"M0 0L10 0L5-7.5Z\"/>\n"
    );
}

#[test]
fn curves_open_contours_and_points_keep_what_they_are() {
    let path = Path::build()
        .move_to(-1.0, -2.0)
        .quadratic_to((0.5, 1e21), (3.0, 1.0 / 3.0))
        .cubic_to((1.0, 2.0), (-3.0, 4.0), (5.0, -0.0))
        .move_to(7.0, 7.0)
        .close();
    let path = path.finish();
    assert!(path.is_err(), "a number no path may have is no path's");
    let path = Path::build()
        .move_to(-1.0, -2.0)
        .quadratic_to((0.5, 4e9), (3.0, 1.0 / 3.0))
        .cubic_to((1.0, 2.0), (-3.0, 4.0), (5.0, -0.0))
        .move_to(7.0, 7.0)
        .close()
        .finish()
        .expect("a path");
    let file = within(vec![Item::Shape(Shape::filled(path, Rgba::BLACK))]);
    assert_eq!(file, "<path fill=\"#000000\" d=\"M-1-2Q.5 4e9 3 .3333333333333333C1 2-3 4 5 0M7 7Z\"/>\n");
}

#[test]
fn groups_nest_and_say_nothing_they_need_not() {
    let shape = || Item::Shape(Shape::filled(triangle(), Rgba::BLACK));
    let plain = Group { transform: Affine::IDENTITY, opacity: 1.0, items: vec![shape()] };
    let moved =
        Group { transform: Affine::translate(1.0, 2.0), opacity: 0.25, items: vec![Item::Group(plain), shape()] };
    let path = "<path fill=\"#000000\" d=\"M0 0L10 0L5-7.5Z\"/>\n";
    assert_eq!(
        within(vec![Item::Group(moved)]),
        format!("<g transform=\"matrix(1 0 0 1 1 2)\" opacity=\".25\">\n<g>\n{path}</g>\n{path}</g>\n")
    );
    assert_eq!(within(Vec::new()), "");
}

#[test]
fn colours_leave_the_working_space_for_srgb() {
    let of = |space: WorkingSpace, colour: Rgba| {
        let mut file = Vec::new();
        let items = vec![Item::Shape(Shape::filled(triangle(), colour))];
        svg(&Drawing { size: (1.0, 1.0), items }, space, &mut file).expect("a file");
        let file = String::from_utf8(file).expect("text");
        file.split("fill=\"").nth(1).and_then(|rest| rest.split('"').next()).map(str::to_owned).expect("a fill")
    };
    // sRGB 128 is 0.2158 in linear light; and a colour past what sRGB holds is held to it.
    let grey = Rgba::new(0.215_86, 0.215_86, 0.215_86, 1.0);
    assert_eq!(of(WorkingSpace::LinearSrgb, grey), "#808080");
    assert_eq!(of(WorkingSpace::Rec2020, grey), "#808080", "grey is grey in every space");
    assert_eq!(of(WorkingSpace::LinearSrgb, Rgba::new(7.0, -1.0, 1.0, 1.0)), "#ff00ff");
    assert_eq!(of(WorkingSpace::Rec2020, Rgba::new(0.0, 1.0, 0.0, 1.0)), "#00ff00", "a green no sRGB screen shows");
}

#[test]
fn what_no_file_can_hold_is_refused_before_a_byte() {
    let shape = || Shape::filled(triangle(), Rgba::BLACK);
    let refused = |size, items| {
        let mut file = Vec::new();
        let error = svg(&Drawing { size, items }, WorkingSpace::LinearSrgb, &mut file).expect_err("a refusal");
        assert!(file.is_empty() && error.to_string().ends_with('.'), "{error}");
        error
    };
    let nan = f64::NAN;
    for size in [(0.0, 1.0), (1.0, -1.0), (nan, 1.0), (f64::INFINITY, 1.0)] {
        assert!(matches!(refused(size, Vec::new()), WriteError::Drawing(_)));
    }
    for broken in [
        Shape { transform: Affine { xy: nan, ..Affine::IDENTITY }, ..shape() },
        Shape { opacity: f32::NAN, ..shape() },
        Shape::filled(triangle(), Rgba::new(f32::INFINITY, 0.0, 0.0, 1.0)),
        Shape { stroke: Some((Stroke { dashes: vec![nan], ..Stroke::new(1.0) }, Rgba::BLACK)), ..shape() },
        Shape {
            stroke: Some((Stroke { join: Join::Miter { limit: nan }, ..Stroke::new(1.0) }, Rgba::BLACK)),
            ..shape()
        },
    ] {
        assert!(matches!(refused((1.0, 1.0), vec![Item::Shape(broken)]), WriteError::Drawing(_)));
    }
    // Numbers a file holds, but which a reader takes as another stroke or none: refused as the stroke refuses them.
    for stroke in [
        Stroke::new(0.0),
        Stroke::new(-1.0),
        Stroke { join: Join::Miter { limit: 0.5 }, ..Stroke::new(1.0) },
        Stroke { dashes: vec![2.0, -1.0], ..Stroke::new(1.0) },
        Stroke { dashes: vec![f64::MAX, f64::MAX], ..Stroke::new(1.0) },
    ] {
        let why = stroke.check().expect_err("a stroke no pen has").to_string();
        let shape = Shape { stroke: Some((stroke, Rgba::BLACK)), ..shape() };
        // Within a group, so that what is in one is asked too.
        let group = Group { transform: Affine::IDENTITY, opacity: 1.0, items: vec![Item::Shape(shape)] };
        let error = refused((1.0, 1.0), vec![Item::Group(group)]);
        assert!(matches!(error, WriteError::Drawing(_)), "{error}");
        let said = error.to_string();
        let said = said.trim_start_matches("Nothing was written: in the drawing, ").trim_end_matches('.');
        assert!(why.contains(said), "{said} / {why}");
    }
    let deep = (0..=MOST_DEPTH).fold(Item::Shape(shape()), |item, _| {
        Item::Group(Group { transform: Affine::IDENTITY, opacity: 1.0, items: vec![item] })
    });
    assert!(matches!(refused((1.0, 1.0), vec![deep]), WriteError::PastLimit(_)));
}

#[test]
fn a_destination_that_fails_is_said_to_have() {
    struct Full(usize);
    impl std::io::Write for Full {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.0 < bytes.len() {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            self.0 -= bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let items =
        vec![Item::Shape(Shape::filled(Path::ellipse(Point::default(), 5.0, 5.0).expect("a circle"), Rgba::BLACK))];
    let drawing = Drawing { size: (10.0, 10.0), items };
    for room in [0, 100, 200] {
        assert!(
            matches!(svg(&drawing, WorkingSpace::LinearSrgb, &mut Full(room)), Err(WriteError::Io { .. })),
            "{room}"
        );
    }
}

#[test]
fn a_file_goes_out_an_element_at_a_time() {
    // A destination that keeps what it is given and how much at once.
    struct Watched(Vec<u8>, usize);
    impl std::io::Write for Watched {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.extend_from_slice(bytes);
            self.1 = self.1.max(bytes.len());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let star = |i: u32| {
        let at = Point::new(f64::from(i % 40) * 10.0, f64::from(i / 40) * 10.0);
        Item::Shape(Shape::filled(rocketfactory_vector::Path::star(at, 5.0, 2.0, 7, 0.0).expect("a star"), Rgba::BLACK))
    };
    let drawing = Drawing { size: (400.0, 400.0), items: (0..1_600).map(star).collect() };
    let mut file = Watched(Vec::new(), 0);
    svg(&drawing, WorkingSpace::LinearSrgb, &mut file).expect("a file");
    let longest = String::from_utf8(file.0.clone()).expect("text").lines().map(str::len).max().expect("lines");
    assert!(file.0.len() > 100 * longest, "{} bytes", file.0.len());
    assert!(file.1 <= longest + 1, "{} bytes at once, the longest element {longest}", file.1);
}

#[test]
fn a_dot_is_written_as_a_line_of_no_length_which_draws_the_same() {
    // An open contour of one point, which round and square caps draw as a dot: a move alone is drawn by no reader.
    let at = Point::new(30.0, 30.0);
    let dot = Path::new(vec![Contour::new(at, Vec::new(), false).expect("a dot")]);
    let pen = |path: Path, cap: Cap| Shape {
        fill: None,
        stroke: Some((Stroke { cap, ..Stroke::new(10.0) }, Rgba::BLACK)),
        ..Shape::filled(path, Rgba::BLACK)
    };
    assert_eq!(
        within(vec![Item::Shape(pen(dot.clone(), Cap::Round))]),
        "<path fill=\"none\" stroke=\"#000000\" stroke-width=\"10\" stroke-linecap=\"round\" d=\"M30 30L30 30\"/>\n"
    );
    // What the file says, built as a reader builds it: kept, and drawn as the dot was, upright and skewed. Not the same
    // value, a contour with a line in it, but the same picture.
    let line = Path::build().move_to(30.0, 30.0).line_to(30.0, 30.0).finish().expect("a line of no length");
    assert_eq!(line.contours().len(), 1);
    assert_ne!(line, dot);
    let drawn = |path: &Path, cap: Cap, to: &Affine| {
        let mut stack = Stack::new(Format::F16, TileSize::new(32).expect("a size"), WorkingSpace::LinearSrgb);
        let layer = stack.insert(0, "dot").expect("a layer");
        let drawing = Drawing { size: (64.0, 64.0), items: vec![Item::Shape(pen(path.clone(), cap))] };
        drawing.render(&mut stack, layer, Rect::new(0, 0, 64, 64), to).expect("drawn");
        stack.read(layer, Rect::new(0, 0, 64, 64)).expect("pixels")
    };
    let skewed = Affine { xx: 0.9, xy: -0.5, yx: 0.3, yy: 0.8, x0: 10.0, y0: -2.0 };
    for cap in [Cap::Round, Cap::Square] {
        for to in [Affine::IDENTITY, skewed] {
            let pixels = drawn(&dot, cap, &to);
            assert!(pixels.iter().filter(|p| p.a > 0.0).count() > 50, "{cap:?}: a dot is drawn");
            assert_eq!(pixels, drawn(&line, cap, &to), "{cap:?} under {to:?}");
        }
    }
}
