//! SVG read: what each element and property comes to, what is left out and named, what is refused, and the writer's
//! files read back.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Limits, Rect, Rgba};
use rocketfactory_formats::svg as write;
use rocketfactory_raster::{Format, Stack, TileSize};
use rocketfactory_readers::svg::{Svg, SvgLimits, read as read_drawing};
use rocketfactory_readers::{ReadError, ReadOptions, read};
use rocketfactory_vector::{
    Affine, Cap, Contour, Drawing, FillRule,
    GradientGeometry::{Linear, Radial},
    Group, Item, Join, Paint, Path, Point, Segment, Shape, Stroke, turn,
};

const LINEAR: WorkingSpace = WorkingSpace::LinearSrgb;

fn file(body: &str) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"200\" \
         height=\"100\">{body}</svg>"
    )
}

fn svg(body: &str) -> Svg {
    read_drawing(file(body).as_bytes(), LINEAR, &SvgLimits::DEFAULT).unwrap_or_else(|error| panic!("{error}: {body}"))
}

/// The shapes of a body all of which is read, groups opened.
fn shapes(body: &str) -> Vec<Shape> {
    fn open(items: Vec<Item>, to: Affine, out: &mut Vec<Shape>) {
        for item in items {
            match item {
                Item::Shape(shape) | Item::Gradient { shape, .. } => {
                    out.push(Shape { transform: shape.transform.then(to), ..shape })
                }
                Item::Group(group) => open(group.items, group.transform.then(to), out),
            }
        }
    }
    let svg = svg(body);
    assert_eq!(svg.left_out, [], "{body}");
    let mut out = Vec::new();
    open(svg.drawing.items, Affine::IDENTITY, &mut out);
    out
}

fn one(body: &str) -> Shape {
    let mut all = shapes(body);
    assert_eq!(all.len(), 1, "{body}: {all:?}");
    all.remove(0)
}

fn filled(body: &str) -> Rgba {
    one(body).fill.expect("a fill").colour
}

#[test]
fn what_the_writer_wrote_is_the_drawing_again() {
    let p = |x: f64, y: f64| (x, y);
    let path = Path::build()
        .move_to(1.0 / 3.0, -2e-7)
        .quadratic_to(p(5.5, 1e9), p(3.0, 4.0))
        .cubic_to(p(0.1, 0.2), p(-0.3, 1e-300), p(7.0, 8.0))
        .line_to(9.0, 9.0)
        .close()
        .move_to(-4.0, -4.0)
        .line_to(5.0, 5.0)
        .finish()
        .expect("a path");
    let stroke = Stroke {
        width: 0.1,
        join: Join::Miter { limit: 1.5 },
        cap: Cap::Square,
        dashes: vec![3.0, 0.0, 1.0 / 7.0],
        dash_offset: -2.5,
    };
    let red = Rgba::new(1.0, 0.0, 0.0, 0.3);
    let shape = Shape {
        path,
        transform: turn(33.0, Point::new(1.0, 2.0)),
        opacity: 0.7,
        fill: Some(Paint { rule: FillRule::EvenOdd, colour: red }),
        stroke: Some((stroke, Rgba::WHITE)),
    };
    let bare =
        Shape { fill: None, stroke: Some((Stroke { join: Join::Round, ..Stroke::new(2.0) }, red)), ..shape.clone() };
    let plain = Shape::filled(Path::ellipse(Point::new(5.0, 5.0), 3.0, 2.0).expect("an ellipse"), Rgba::BLACK);
    let group = |opacity, items| Item::Group(Group { transform: Affine::translate(0.1, 0.2), opacity, items });
    let drawing = Drawing {
        size: (640.0, 479.5),
        items: vec![Item::Shape(shape), group(0.9, vec![Item::Shape(bare), group(1.0, vec![Item::Shape(plain)])])],
    };
    let mut bytes = Vec::new();
    write(&drawing, LINEAR, &mut bytes).expect("a file");
    let again = read_drawing(&bytes, LINEAR, &SvgLimits::DEFAULT).expect("its drawing");
    assert_eq!(again, Svg { drawing, left_out: Vec::new() }, "to the bit: its colours are ones 8 bits hold");
    let mut twice = Vec::new();
    write(&again.drawing, LINEAR, &mut twice).expect("a file");
    assert_eq!(bytes, twice);
    // A dot, an open contour of one point, is written as a line of no length, since no reader draws a move alone. Read
    // again it is that line and not the dot, with nothing left out: the same picture, so it is asked by its pixels.
    let pixels = |drawing: &Drawing| {
        let mut stack = Stack::new(Format::F16, TileSize::new(32).expect("a size"), LINEAR);
        let layer = stack.insert(0, "dot").expect("a layer");
        drawing.render(&mut stack, layer, Rect::new(0, 0, 64, 64), &Affine::IDENTITY).expect("drawn");
        stack.read(layer, Rect::new(0, 0, 64, 64)).expect("pixels")
    };
    for cap in [Cap::Round, Cap::Square] {
        let dot = Path::new(vec![Contour::new(Point::new(30.0, 30.0), Vec::new(), false).expect("a dot")]);
        let stroke = Some((Stroke { cap, ..Stroke::new(10.0) }, Rgba::BLACK));
        let dotted = Drawing {
            size: (64.0, 64.0),
            items: vec![Item::Shape(Shape { fill: None, stroke, ..Shape::filled(dot, Rgba::BLACK) })],
        };
        let mut bytes = Vec::new();
        write(&dotted, LINEAR, &mut bytes).expect("a file");
        let back = read_drawing(&bytes, LINEAR, &SvgLimits::DEFAULT).expect("its drawing");
        assert_eq!(back.left_out, []);
        assert_ne!(back.drawing, dotted, "{cap:?}: a line of no length, not the same value");
        let drawn = pixels(&dotted);
        assert!(drawn.iter().filter(|p| p.a > 0.0).count() > 50, "{cap:?}: a dot is drawn");
        assert_eq!(drawn, pixels(&back.drawing), "{cap:?}: the same picture");
    }
}

#[test]
fn each_shape_is_its_path() {
    let path = |body: &str| one(body).path;
    assert_eq!(path("<rect x='1' y='2' width='30' height='40'/>"), Path::rectangle(1.0, 2.0, 30.0, 40.0).expect("r"));
    let round = Path::ellipse(Point::new(5.0, 6.0), 7.0, 7.0).expect("a circle");
    assert_eq!(path("<circle cx='5' cy='6' r='7'/>"), round);
    assert_eq!(path("<ellipse cx='5' cy='6' ry='7'/>"), round, "a radius unsaid is the other");
    let line = Path::build().move_to(1.0, 2.0).line_to(3.0, 4.0);
    assert_eq!(path("<line x1='1' y1='2' x2='3' y2='4'/>"), line.clone().finish().expect("a line"));
    assert_eq!(path("<polyline points='1,2 3,4'/>"), line.clone().finish().expect("a line"));
    assert_eq!(path("<polygon points='1 2,3 4'/>"), line.close().finish().expect("a line"));
    let cornered = path("<rect width='30' height='20' rx='5'/>");
    assert_eq!(cornered.contours()[0].segments().len(), 8);
    let whole = Path::rounded_rectangle(0.0, 0.0, 30.0, 20.0, 5.0).expect("a rectangle");
    assert!((cornered.area() - whole.area()).abs() < 1e-9);
    assert_eq!(path("<rect width='30' height='20' rx='99' ry='99'/>").contours()[0].segments().len(), 4, "an ellipse");
    // What has no size draws nothing, and nothing is amiss.
    for none in ["<rect width='0' height='5'/>", "<circle r='0'/>", "<rect/>", "<path/>", "<path d=''/>", "<polygon/>"]
    {
        assert_eq!(shapes(none), [], "{none}");
    }
}

#[test]
fn path_data_is_read_as_people_and_programs_write_it() {
    let drawn = |data: &str| one(&format!("<path d='{data}'/>")).path;
    let p = Point::new;
    let path = drawn("M10,20 L30 40 50 60 h10 v-10 Z");
    assert_eq!(path.contours()[0].segments().len(), 4);
    assert_eq!(path.contours()[0].end(), p(60.0, 50.0));
    // Relative, carried on, and the sign or the point alone between two numbers.
    let curves = drawn("m0 0c10 0 20 10 20 20s10 20 30 20q10-10 20 0t20 0");
    assert_eq!(
        curves.contours()[0].segments(),
        [
            Segment::Cubic(p(10.0, 0.0), p(20.0, 10.0), p(20.0, 20.0)),
            Segment::Cubic(p(20.0, 30.0), p(30.0, 40.0), p(50.0, 40.0)),
            Segment::Quadratic(p(60.0, 30.0), p(70.0, 40.0)),
            Segment::Quadratic(p(80.0, 50.0), p(90.0, 40.0)),
        ]
    );
    assert_eq!(drawn("M1e2-.5.5 0"), Path::build().move_to(100.0, -0.5).line_to(0.5, 0.0).finish().expect("a path"));
    // A curve carried on from no curve of its kind sets off from its own start.
    assert_eq!(drawn("M1 1T5 5").contours()[0].segments(), [Segment::Quadratic(p(1.0, 1.0), p(5.0, 5.0))]);
    // After a close the pen is at the contour's start.
    assert_eq!(drawn("M3 3h4v4zl1 1").contours()[1].segments(), [Segment::Line(p(4.0, 4.0))]);
    // An arc's flags may stand against what follows them.
    let arc = Path::build().move_to(0.0, 0.0).arc_to((5.0, 5.0), 0.0, true, false, (6.0, 1.0)).finish();
    assert_eq!(drawn("M0 0a5 5 0 106 1"), arc.expect("an arc"));
}

#[test]
fn path_data_is_drawn_as_far_as_it_is_read_and_that_is_said() {
    for (data, segments) in [("M0 0L5 5L9", 1), ("M0 0L5 5 x 9 9", 1), ("M0 0L5 5L1e999 0", 1), ("M0 0h5 5z7", 2)] {
        let svg = svg(&format!("<path d='{data}'/>"));
        let Some(Item::Shape(shape)) = svg.drawing.items.first() else { panic!("{data} draws nothing") };
        assert_eq!(shape.path.contours()[0].segments().len(), segments, "{data}");
        assert!(svg.left_out[0].drawn && svg.left_out[0].what.contains("path"), "{data}: {:?}", svg.left_out);
    }
    for data in ["5 5", "L5 5", "M9e9 0L0 0", "M0 0A5 5 0 2 0 1 1"] {
        let svg = svg(&format!("<path d='{data}'/>"));
        assert_eq!((svg.drawing.items.len(), svg.left_out.len()), (0, 1), "{data}");
    }
}

#[test]
fn colours_are_read_in_every_way_css_writes_them() {
    let linear = |v: f32| rocketfactory_core::srgb_to_linear(v);
    let near = |a: Rgba, b: [f32; 4]| [a.r, a.g, a.b, a.a].iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    for (written, is) in [
        ("#f00", [1.0, 0.0, 0.0, 1.0]),
        ("#FF0000", [1.0, 0.0, 0.0, 1.0]),
        ("#0f08", [0.0, 1.0, 0.0, 8.0 / 15.0]),
        ("#0000ff80", [0.0, 0.0, 1.0, 128.0 / 255.0]),
        ("rgb(255, 0, 255)", [1.0, 0.0, 1.0, 1.0]),
        ("rgb(100% 0% 50%)", [1.0, 0.0, linear(0.5), 1.0]),
        ("rgba(0,0,0,.25)", [0.0, 0.0, 0.0, 0.25]),
        ("rgb(0 0 0 / 50%)", [0.0, 0.0, 0.0, 0.5]),
        ("White", [1.0, 1.0, 1.0, 1.0]),
        ("rebeccapurple", [linear(0.4), linear(0.2), linear(0.6), 1.0]),
    ] {
        let colour = filled(&format!("<rect width='1' height='1' fill='{written}'/>"));
        assert!(near(colour, is), "{written} is {colour:?}");
    }
    let half = filled("<rect width='1' height='1' fill='#fff8' fill-opacity='50%'/>");
    assert!((half.a - 4.0 / 15.0).abs() < 1e-6, "the two are multiplied");
    // One that is none is as if it were not said, black, and named, since it cannot be told from one not read.
    let ggg = svg("<rect width='1' height='1' fill='#ggg'/>");
    assert_eq!(ggg.left_out[0].what, "a value of fill that cannot be read");
    let Item::Shape(shape) = &ggg.drawing.items[0] else { panic!("a shape") };
    assert_eq!(shape.fill.expect("a fill").colour, Rgba::BLACK);
    assert_eq!(filled("<g color='lime'><rect width='1' height='1' fill='currentColor'/></g>").g, 1.0);
    // Each of CSS's two ways whole, never the two mixed (rocketfactory-100, found by the conformance gate of
    // rocketfactory-96): with commas, the channels all numbers or all percentages, and no slash; with spaces, three, and
    // the alpha after a slash.
    for (written, is) in [
        ("rgba(0, 127, 0, 50%)", [0.0, linear(127.0 / 255.0), 0.0, 0.5]),
        ("rgb(0 50% 0 / 0.5)", [0.0, linear(0.5), 0.0, 0.5]),
        ("rgb( 0 , 0 , 255 )", [0.0, 0.0, 1.0, 1.0]),
        ("hsl(120 100 50)", [0.0, 1.0, 0.0, 1.0]),
    ] {
        let colour = filled(&format!("<rect width='1' height='1' fill='{written}'/>"));
        assert!(near(colour, is), "{written} is {colour:?}");
    }
    for refused in [
        "rgba(0, 50%, 0, 0.5)",
        "rgb(0, 0 0)",
        "rgb(0, 0, 0 / 1)",
        "rgb(0 0 0, 1)",
        "rgb(0 0 / 0 1)",
        "rgb(0 0 0 0)",
        "hsl(120, 100, 50)",
    ] {
        let read = svg(&format!("<rect width='1' height='1' fill='{refused}'/>"));
        assert_eq!(read.left_out[0].what, "a value of fill that cannot be read", "{refused}");
    }
}

#[test]
fn painting_is_handed_down_and_the_closest_word_holds() {
    let width = |body: &str| one(body).stroke.expect("a stroke").0.width;
    let rect = "<rect class='a b' id='r' width='1' height='1'";
    assert_eq!(width(&format!("<g stroke='red' stroke-width='3'>{rect}/></g>")), 3.0);
    assert_eq!(width(&format!("<g stroke='red' stroke-width='3'>{rect} stroke-width='4'/></g>")), 4.0);
    let rule = |rules: &str, more: &str| width(&format!("<style>{rules}</style><g stroke='red'>{rect} {more}/></g>"));
    assert_eq!(rule("rect{stroke-width:5}", "stroke-width='4'"), 5.0, "a rule over an attribute");
    assert_eq!(rule(".b{stroke-width:6}rect{stroke-width:5}", ""), 6.0, "a class over a name, wherever it stands");
    assert_eq!(rule("#r{stroke-width:7} .a.b{stroke-width:6}", ""), 7.0, "an id over classes");
    assert_eq!(rule(".a{stroke-width:6}.b{stroke-width:8}", ""), 8.0, "the later of two as close");
    assert_eq!(rule("#r{stroke-width:7}", "style='stroke-width:9'"), 9.0, "its own style over any");
    assert_eq!(rule(".a{stroke-width:6!important}", "style='stroke-width:9'"), 6.0, "but what is important");
    assert_eq!(rule("/* .a{} */ *{stroke-width:2px;}; .c{stroke-width:1}", ""), 2.0);
    assert_eq!(rule("<![CDATA[ .a > b{} ]]>", "stroke-width='10%'").round(), 16.0, "a tenth of the diagonal");
}

#[test]
fn every_property_of_a_stroke_is_read() {
    let (stroke, colour) =
        one("<line x2='9' stroke='#fff' stroke-opacity='.5' stroke-width='1mm' stroke-linejoin='round' \
         stroke-linecap='square' stroke-dasharray='1, 2 3' stroke-dashoffset='4'/>")
        .stroke
        .expect("a stroke");
    assert!((stroke.width - 96.0 / 25.4).abs() < 1e-12);
    assert_eq!((stroke.join, stroke.cap), (Join::Round, Cap::Square));
    assert_eq!((stroke.dashes, stroke.dash_offset, colour.a), (vec![1.0, 2.0, 3.0], 4.0, 0.5));
    let miter = one("<line x2='9' stroke='red' stroke-miterlimit='7'/>").stroke.expect("a stroke").0;
    assert_eq!((miter.join, miter.width), (Join::Miter { limit: 7.0 }, 1.0));
    assert!(one("<line x2='9' stroke='red' stroke-width='0'/>").stroke.is_none());
    let hidden = one("<rect width='1' height='1' visibility='hidden'/>");
    assert_eq!((hidden.fill, hidden.stroke), (None, None));
    assert_eq!(shapes("<g display='none'><rect width='1' height='1'/></g>"), []);
    assert_eq!(one("<rect width='1' height='1' fill-rule='evenodd'/>").fill.expect("a fill").rule, FillRule::EvenOdd);
}

#[test]
fn transforms_and_boxes_put_things_in_place() {
    let place = |body: &str| one(body).transform;
    let rect = "width='10' height='10'/>";
    let same = |a: Affine, b: Affine| {
        let off = [a.xx - b.xx, a.xy - b.xy, a.yx - b.yx, a.yy - b.yy, a.x0 - b.x0, a.y0 - b.y0];
        assert!(off.iter().all(|v| v.abs() < 1e-12), "{a:?} is not {b:?}");
    };
    same(
        place(&format!("<rect transform='translate(5) scale(2,3)' {rect}")),
        Affine { xx: 2.0, yy: 3.0, x0: 5.0, ..Affine::IDENTITY },
    );
    same(place(&format!("<rect transform='rotate(90 1 1)' {rect}")), turn(90.0, Point::new(1.0, 1.0)));
    same(
        place(&format!("<rect transform='matrix(1,2,3,4,5,6)' {rect}")),
        Affine { xx: 1.0, yx: 2.0, xy: 3.0, yy: 4.0, x0: 5.0, y0: 6.0 },
    );
    same(place(&format!("<rect transform='skewX(45)' {rect}")), Affine { xy: 1.0, ..Affine::IDENTITY });
    same(
        place(&format!(
            "<defs><rect id='d' {rect}</defs><g transform='scale(2)'><use xlink:href='#d' x='3' y='4'/></g>"
        )),
        Affine { xx: 2.0, yy: 2.0, x0: 6.0, y0: 8.0, ..Affine::IDENTITY },
    );
    same(
        place(&format!(
            "<symbol id='s' viewBox='0 0 20 10'><rect {rect}</symbol><use href='#s' x='1' width='40' height='40'/>"
        )),
        Affine { xx: 2.0, yy: 2.0, x0: 1.0, y0: 10.0, ..Affine::IDENTITY },
    );
    let boxed = |attributes: &str| {
        let text = format!("<svg xmlns='http://www.w3.org/2000/svg' {attributes}><rect {rect}</svg>");
        let svg = read_drawing(text.as_bytes(), LINEAR, &SvgLimits::DEFAULT).expect("a drawing");
        let to = match &svg.drawing.items[0] {
            Item::Group(group) => group.transform,
            Item::Shape(_) | Item::Gradient { .. } => Affine::IDENTITY,
        };
        (svg.drawing.size, to)
    };
    let scaled = |by: f64, x0: f64, y0: f64| Affine { xx: by, yy: by, x0, y0, ..Affine::IDENTITY };
    assert_eq!(boxed("viewBox='0 0 10 20'"), ((10.0, 20.0), Affine::IDENTITY));
    assert_eq!(boxed("width='20' viewBox='0 0 10 20'"), ((20.0, 40.0), scaled(2.0, 0.0, 0.0)));
    assert_eq!(boxed("width='60' height='40' viewBox='5 0 10 20'"), ((60.0, 40.0), scaled(2.0, 10.0, 0.0)));
    let filled = "width='60' height='40' viewBox='0 0 10 20' preserveAspectRatio=";
    assert_eq!(boxed(&format!("{filled}'xMinYMin meet'")).1, scaled(2.0, 0.0, 0.0));
    assert_eq!(boxed(&format!("{filled}'xMidYMax slice'")).1, scaled(6.0, 0.0, -80.0));
    assert_eq!(boxed(&format!("{filled}'none'")).1, Affine { xx: 6.0, yy: 2.0, ..Affine::IDENTITY });
    assert_eq!(boxed("width='1in' height='50%'").0, (96.0, 50.0));
    assert_eq!(boxed("").0, (300.0, 150.0), "what a browser gives one that says nothing");
}

#[test]
fn nothing_active_reaches_the_drawing_and_what_is_left_out_is_named() {
    let rect = "<rect width='1' height='1'/>";
    let body = format!(
        "<script href='https://example.invalid/a.js'>while(1){{}}</script>{rect}<a href='https://example.invalid/'>\
         <g onclick='steal()' onload='steal()'>{rect}</g></a><title>a title &amp; more</title>"
    );
    let svg = svg(&body);
    assert_eq!(svg.drawing.items.len(), 2, "what a link holds is drawn");
    let said: Vec<(&str, bool, u64)> = svg.left_out.iter().map(|l| (l.what.as_str(), l.drawn, l.count)).collect();
    assert_eq!(
        said,
        [("a script element", false, 1), ("the address of a link", false, 1), ("a handler of events", false, 2)]
    );
    let kept = format!("{:?}", svg.drawing);
    assert!(!kept.contains("example") && !kept.contains("steal") && !kept.contains("title"));

    for (body, what) in [
        ("<image href='file:///etc/passwd' width='9' height='9'/>", "a image element"),
        ("<text>words</text>", "a text element"),
        ("<foreignObject><body xmlns='http://www.w3.org/1999/xhtml'/></foreignObject>", "a foreignObject element"),
        ("<linearGradient id='g' href='#g'/>", "gradient inheritance by href"),
        ("<rect width='1' height='1' filter='url(#f)'/>", "the property filter"),
        ("<rect width='1' height='1' style='mask:url(https://example.invalid/m.svg#m)'/>", "the property mask"),
        ("<rect width='1' height='1' fill='url(other.svg#g) red'/>", "a fill that is no plain colour"),
        ("<use href='other.svg#thing'/>", "a use of something in another file"),
        ("<use href='#missing'/>", "a use of something that is not in the file"),
        ("<svg><rect width='1' height='1'/></svg>", "an svg element within another"),
        ("<style>@import url(https://example.invalid/a.css);</style>", "a style rule of a kind not read here"),
        ("<style>g rect{fill:red}</style>", "a style rule of a kind not read here"),
        ("<rect width='2em' height='1'/>", "part of a rect whose numbers cannot be read"),
        ("<g transform='spin(9)'/>", "a transform that cannot be read, and what it is of"),
        (
            "<symbol id='s' viewBox='0 0 5 5'><rect width='9' height='1'/></symbol><use href='#s'/>",
            "the cutting of a symbol to its box",
        ),
    ] {
        let svg = self::svg(body);
        assert_eq!((svg.left_out[0].what.as_str(), svg.left_out[0].drawn), (what, true), "{body}");
        // As a picture it would be another than the file's, so it is refused, saying why.
        let refused = read(file(body).as_bytes(), &ReadOptions::default()).expect_err("a refusal");
        assert!(refused.to_string().contains(what), "{refused}");
    }
    let red = self::svg("<rect width='1' height='1' fill='url(#g) red'/>");
    let Item::Shape(shape) = &red.drawing.items[0] else { panic!("a shape") };
    assert_eq!(shape.fill.expect("a fill").colour.r, 1.0, "the colour given for where a gradient cannot be");
}

#[test]
fn another_programs_notes_are_passed_over() {
    let body = "<e:view xmlns:e='https://example.invalid/editor' e:zoom='2'><rect width='1' height='1'/></e:view>\
                <metadata><rect width='1' height='1'/></metadata><rect width='1' height='1' data-e='1'/>";
    assert_eq!(shapes(body).len(), 1);
    // SVG's own names under a prefix are SVG's, and a plain name under another's is not.
    let prefixed = "<s:svg xmlns:s='http://www.w3.org/2000/svg'><s:rect width='1' height='1'/>\
                    <rect width='1' height='1'/></s:svg>";
    let svg = read_drawing(prefixed.as_bytes(), LINEAR, &SvgLimits::DEFAULT).expect("a drawing");
    assert_eq!(svg.drawing.items.len(), 1);
}

#[test]
fn what_is_no_whole_svg_is_refused_in_a_sentence() {
    let refused = |text: &str| {
        let error = read_drawing(text.as_bytes(), LINEAR, &SvgLimits::DEFAULT).expect_err(text);
        let said = error.to_string();
        assert!(said.ends_with('.') && !said.contains('\n'), "{said}");
        error
    };
    let head = "<svg xmlns='http://www.w3.org/2000/svg'";
    for cut in
        ["", "<", "<svg", head, &format!("{head}>"), &format!("{head}><g a='"), &format!("{head}><!-- "), "<?xml "]
    {
        assert!(matches!(refused(cut), ReadError::Truncated { .. } | ReadError::Corrupt { .. }), "{cut}");
    }
    for broken in [
        "<html xmlns='http://www.w3.org/1999/xhtml'/>",
        "<svg/>",
        "words",
        &format!("{head}></g>"),
        &format!("{head}/><svg/>"),
        &format!("{head}/>words"),
        &format!("{head}><g a='1' a='2'/></svg>"),
        &format!("{head}><g a=1/></svg>"),
        &format!("{head}><g a='1'b='2'/></svg>"),
        &format!("{head}><g a='<'/></svg>"),
        &format!("{head}>&nbsp;</svg>"),
        &format!("{head}>&#0;</svg>"),
        &format!("{head}>&#x110000;</svg>"),
        &format!("{head}>a & b</svg>"),
        &format!("{head}><!DOCTYPE svg></svg>"),
        &format!("<!DOCTYPE svg [<!ENTITY a 'b'>]>{head}/>"),
        &format!("<!DOCTYPE svg SYSTEM 'a' [<!ENTITY a SYSTEM 'file:///etc/passwd'>]>{head}>&a;</svg>"),
    ] {
        assert!(matches!(refused(broken), ReadError::Corrupt { .. }), "{broken}");
    }
    // A document type that declares anything is refused for that, whatever follows it, an empty list of them too.
    for declared in [format!("<!DOCTYPE svg [<!ENTITY a 'b'>]>{head}/>"), format!("<!DOCTYPE svg [ ]>{head}/>")] {
        let said = refused(&declared).to_string();
        assert!(said.contains("declares"), "{declared}: {said}");
    }
    let latin = [file("").as_bytes(), b"<!-- \xe9 -->"].concat();
    assert!(matches!(read_drawing(&latin, LINEAR, &SvgLimits::DEFAULT), Err(ReadError::Corrupt { .. })));
    // A document type that declares nothing is passed over, whatever address it has.
    let typed = format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \
         \"https://example.invalid/[svg11>.dtd\">\n<!-- made by hand -->\n{}\n",
        file("")
    );
    assert!(read_drawing(typed.as_bytes(), LINEAR, &SvgLimits::DEFAULT).is_ok());
}

#[test]
fn every_limit_is_held_before_what_it_bounds_is_made() {
    let all = SvgLimits::DEFAULT;
    let refused = |body: &str, limits: SvgLimits| {
        let error = read_drawing(file(body).as_bytes(), LINEAR, &limits).expect_err(body);
        assert!(matches!(error, ReadError::Refused(_)), "{error}");
        error.to_string()
    };
    assert!(refused("", SvgLimits { bytes: 50, ..all }).contains("bytes of file"));
    let deep = format!("{}{}", "<g>".repeat(70), "</g>".repeat(70));
    assert!(refused(&deep, all).contains("levels of elements"));
    assert!(refused(&format!("<metadata>{deep}</metadata>"), all).contains("levels"), "passed over or not");
    assert!(refused("<g/><g/><g/>", SvgLimits { elements: 3, ..all }).contains("elements"));
    assert!(refused("<path d='M0 0h1h1h1h1h1h1h1h1h1'/>", SvgLimits { segments: 8, ..all }).contains("segments"));
    assert!(refused("<style>a{}b{}c{}</style>", SvgLimits { rules: 2, ..all }).contains("style rules"));
    let many: String = (0..200).map(|i| format!(" a{i}='1'")).collect();
    assert!(refused(&format!("<g{many}/>"), all).contains("attributes"));
    // Ten uses of ten uses of ten: each level ten times the last, from a few hundred bytes.
    let mut laughs = String::from("<defs><g id='l0'><rect width='1' height='1'/></g>");
    for level in 1..12 {
        laughs += &format!("<g id='l{level}'>{}</g>", format!("<use href='#l{}'/>", level - 1).repeat(10));
    }
    laughs += "</defs><use href='#l11'/>";
    assert!(refused(&laughs, all).contains("elements drawn"));
    assert!(refused("<g id='a'><use href='#b'/></g><g id='b'><use href='#a'/></g>", all).contains("levels"));
    assert!(refused("<symbol id='s'><use href='#s'/></symbol><use href='#s'/>", all).contains("levels"));
}

#[test]
fn what_a_file_has_read_again_and_again_is_counted_each_time() {
    let all = SvgLimits::DEFAULT;
    let refused = |body: &str, limits: SvgLimits| {
        let error = read_drawing(file(body).as_bytes(), LINEAR, &limits).expect_err("a refusal");
        assert!(matches!(error, ReadError::Refused(_)), "{error}");
        error.to_string()
    };
    // Five megabytes of spaces, drawn a thousand times: a file of 5 MB that would read 5 GB.
    let spaces = " ".repeat(5 << 20);
    let uses = "<use href='#p'/>".repeat(1_000);
    let path = format!("<defs><path id='p' d='M0 0h1v1{spaces}'/></defs>{uses}");
    assert!(refused(&path, all).contains("bytes of text read"));
    let classes = format!("<defs><rect id='p' width='1' height='1' class='{spaces}'/></defs>{uses}");
    assert!(refused(&classes, all).contains("bytes of text read"));
    // A block of a megabyte that 4,000 selectors share is kept once, and read each time one of them holds.
    let block = "fill:red;".repeat(100_000);
    let shared: Vec<String> = (0..4_000).map(|i| format!(".c{i}")).collect();
    let style = format!("<style>{}{{{block}}}</style>", shared.join(","));
    assert_eq!(svg(&format!("{style}<rect width='1' height='1' class='c7'/>")).drawing.items.len(), 1);
    let every = format!("{style}<rect width='1' height='1' class='{}'/>", shared.join(" ").replace('.', ""));
    assert!(refused(&every, all).contains("bytes of text read"));
    // Dashes are handed down, and each shape has its own copy.
    let dashed = format!("<g stroke='red' stroke-dasharray='{}'>", "1 ".repeat(1_000));
    let dashed = format!("{dashed}{}</g>", "<path d='M0 0h1'/>".repeat(100));
    assert!(refused(&dashed, SvgLimits { segments: 50_000, ..all }).contains("segments"));
    let names: String = (0..70).map(|i| format!(" xmlns:n{i}='u'")).collect();
    assert!(refused(&format!("<g{names}/>"), all).contains("prefixes"));
}

#[test]
fn a_picture_is_the_drawing_at_its_own_size() {
    let body = "<rect width='200' height='100' fill='red'/><circle cx='100' cy='50' r='40' fill='#00f'/>";
    let options = ReadOptions { tile: TileSize::new(64).expect("a tile size"), ..ReadOptions::default() };
    let stack = read(file(body).as_bytes(), &options).expect("a picture");
    let [layer] = stack.layers()[..] else { panic!("one layer") };
    assert_eq!(layer.pixels().bounds().intersect(Rect::new(0, 0, 200, 100)), Rect::new(0, 0, 200, 100));
    assert_eq!(layer.pixels().get(0, 0), Rgba::new(1.0, 0.0, 0.0, 1.0));
    assert_eq!(layer.pixels().get(100, 50), Rgba::new(0.0, 0.0, 1.0, 1.0));
    assert_eq!(layer.pixels().get(200, 50).a, 0.0, "nothing past its size");

    let large = "<svg xmlns='http://www.w3.org/2000/svg' width='100000' height='100000'/>";
    let refused = read(large.as_bytes(), &options).expect_err("a refusal");
    assert!(refused.to_string().contains("10000000000 pixels"), "{refused}");
    let thin = "<svg xmlns='http://www.w3.org/2000/svg' width='1' height='200000000'/>";
    let refused = read(thin.as_bytes(), &options).expect_err("a refusal");
    assert!(refused.to_string().contains("bytes of tiles"), "{refused}");
    let held = ReadOptions { limits: Limits { pixels: 10, ..Limits::DEFAULT }, ..options };
    assert!(matches!(read(file("").as_bytes(), &held), Err(ReadError::Refused(_))));
}

/// Numbers a file may hold where a number goes, at the ends of what each kind is and past them.
const EXTREMES: &[&str] = &[
    "0",
    "-0",
    "1e-320",
    "-1e-320",
    "1",
    "-1",
    "0.5",
    "4294967295",
    "4294967296",
    "4294967297",
    "-4294967297",
    "1e9",
    "1e15",
    "9007199254740993",
    "1e300",
    "-1e300",
    "1.7976931348623157e308",
    "-1.7976931348623157e308",
    "1e309",
    "-1e309",
    "NaN",
    "inf",
    "1e",
    "--1",
    ".",
    "50%",
    "1e999%",
    "-50%",
    "1in",
    "1e300mm",
];

/// Where each number goes, `#` its place.
const PLACES: &[&str] = &[
    "<svg xmlns='http://www.w3.org/2000/svg' width='#' height='100'><rect width='9' height='9'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg' viewBox='# 0 # 10'><rect width='9' height='9'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10' viewBox='0 0 10 #'><rect width='9' height='9'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10' viewBox='# 0 1 1' preserveAspectRatio='none'><rect width='9' height='9'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><rect x='#' y='#' width='#' height='9' rx='#'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><circle cx='5' cy='#' r='#'/><ellipse rx='#' ry='1'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><line x1='#' y1='0' x2='9' y2='#' stroke='red'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><polygon points='0 0 # 5 9 #'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><path d='M# 0L9 #C# 1 2 # 4 5Q1 # 2 2A# 5 # 1 0 9 9z'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><path d='m0 0l# #h#v#s# 1 2 3t# #a5 5 0 0 1 # #'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><g transform='matrix(# 0 0 # # #)'><rect width='9' height='9'/></g></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><g transform='rotate(# 5 #) skewX(#) scale(#)'><rect width='9' height='9'/></g></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><path d='M0 0h50v9' stroke='red' stroke-width='#' stroke-miterlimit='#'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><path d='M0 0h50v9' stroke='red' stroke-dasharray='# 1 #' stroke-dashoffset='#'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><g opacity='#'><rect width='9' height='9' fill-opacity='#' fill='rgb(# 0 0 / #)'/></g></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><rect width='9' height='9' fill='hsl(# #% 50% / #)' stroke='hsl(#turn 50 #)'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><defs><rect id='r' width='9' height='9'/></defs><use href='#r' x='#' y='#'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><symbol id='s' viewBox='0 0 # #'><rect width='9' height='9'/></symbol><use href='#s' width='#' height='#'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><symbol id='s' viewBox='# # 9 9'><rect width='9' height='9'/></symbol><use href='#s' width='20' height='30'/></svg>",
    "<svg xmlns='http://www.w3.org/2000/svg'><style>rect{stroke:red;stroke-width:#}</style><rect width='#' height='9'/></svg>",
];

#[test]
fn every_number_at_its_extremes_is_read_and_drawn_or_refused_in_a_sentence() {
    let limits = SvgLimits::DEFAULT;
    let mut read = 0;
    for place in PLACES {
        for value in EXTREMES {
            // The href's '#' is its own.
            let text = place.replace("'#r'", "'@r'").replace("'#s'", "'@s'").replace('#', value).replace('@', "#");
            match read_drawing(text.as_bytes(), LINEAR, &limits) {
                Ok(svg) => {
                    if let Some(why) = crate::asked::asked(&svg, &limits) {
                        panic!("{text}: {why}");
                    }
                    read += 1;
                }
                Err(error) => {
                    let said = error.to_string();
                    assert!(said.ends_with('.') && !said.contains('\n'), "{text}: {said}");
                }
            }
        }
    }
    assert!(read > PLACES.len() * EXTREMES.len() / 2, "{read} read");
}

/// An SVG opened as a picture has its canvas, as every reader's has: its drawing's size, each side rounded up, which it
/// is drawn on unscaled, and the stack `read` gives is that picture's.
#[test]
fn an_svg_opened_has_its_drawings_size_rounded_up_as_its_canvas() {
    for (attributes, canvas) in [
        ("width='24.2' height='10.5'", (25, 11)),
        ("viewBox='0 0 30 20'", (30, 20)),
        ("width='3' height='2' viewBox='0 0 300 200'", (3, 2)),
    ] {
        let file = format!("<svg xmlns='http://www.w3.org/2000/svg' {attributes}><rect width='1' height='1'/></svg>");
        let opened = rocketfactory_readers::read_sized(file.as_bytes(), &ReadOptions::default()).expect("opened");
        assert_eq!((opened.width, opened.height), canvas, "{attributes}");
        let alone = read(file.as_bytes(), &ReadOptions::default()).expect("read");
        let rect = Rect::new(0, 0, canvas.0 as i32, canvas.1 as i32);
        let pixels = |stack: &Stack| rocketfactory_raster::composite(stack, rect).expect("composited");
        assert_eq!(pixels(&opened.stack), pixels(&alone), "{attributes}: read gives the same picture");
    }
}

/// A side that follows by the box's shape from the one given can underflow to 0, and a canvas is a pixel a side at
/// least: such a file is refused in a sentence, as a drawing and as a picture (the fuzzer's kept crash
/// `a-height-of-its-box-shape-underflowing-to-nothing.svg` is the first).
#[test]
fn an_svg_whose_side_comes_to_nothing_by_its_boxs_shape_is_refused_in_a_sentence() {
    for (attributes, side) in [
        ("width='10' viewBox='0 0 1e300 1e-300'", "10 × 0"),
        ("height='10' viewBox='0 0 1e-300 1e300'", "0 × 10"),
        ("width='2000000000' viewBox='0 0 1e300 1e-300'", "2000000000 × 0"),
    ] {
        let file = format!("<svg xmlns='http://www.w3.org/2000/svg' {attributes}><rect width='1' height='1'/></svg>");
        let said = "The file was not read: in SVG, its width or height is not finite or not above 0.";
        let drawing = read_drawing(file.as_bytes(), LINEAR, &SvgLimits::DEFAULT).expect_err(side);
        assert_eq!(drawing.to_string(), said, "{side}: as a drawing");
        let opened = rocketfactory_readers::read_sized(file.as_bytes(), &ReadOptions::default()).expect_err(side);
        assert_eq!(opened.to_string(), said, "{side}: opened");
        let picture = read(file.as_bytes(), &ReadOptions::default()).expect_err(side);
        assert_eq!(picture.to_string(), said, "{side}: as a picture");
    }
}

const RAMP: &str = "<stop stop-color='red'/><stop offset='1' stop-color='blue'/>";
fn gradient_body(attrs: &str, stops: &str) -> String {
    format!(
        "<linearGradient id='g' {attrs}>{stops}</linearGradient><rect width='20' height='40' fill='url(#g)' stroke='url(#g)'/>"
    )
}

#[test]
fn gradient_round_trip_preserves_stops_transform_and_both_paints() {
    for (style, attrs, first) in [
        ("", "stop-color='red' stop-opacity='.25'", "stop-color='inherit' stop-opacity='inherit'"),
        (
            "<style>#g{stop-color:red;stop-opacity:.25}.first{stop-color:inherit;stop-opacity:inherit}</style>",
            "",
            "class='first'",
        ),
    ] {
        let body = gradient_body(attrs, &format!("<stop {first}/><stop offset='1'/>"));
        let read = svg(&format!("{style}{body}"));
        assert!(read.left_out.is_empty(), "{:?}", read.left_out);
        let Item::Gradient { fill: Some(g), .. } = &read.drawing.items[0] else { panic!("gradient") };
        assert_eq!(g.stops[0].colour, Rgba::new(1., 0., 0., 0.25));
        assert_eq!(g.stops[1].colour, Rgba::BLACK);
    }

    let body = gradient_body(
        "gradientTransform='matrix(-1 0.1 0.25 1 1 0)' color-interpolation='sRGB'",
        "<stop offset='-2' stop-color='red'/><stop offset='33.25%' class='t'/><stop offset='0' stop-color='blue'/><stop offset='2'/>",
    );
    let picture = svg(&format!("<style>.t {{stop-color:currentColor; color:white; stop-opacity:.375}}</style>{body}"));
    assert_eq!(picture.left_out, []);
    let Item::Gradient { fill: Some(g), stroke: Some(s), .. } = &picture.drawing.items[0] else {
        panic!("both paints")
    };
    assert!(std::sync::Arc::ptr_eq(g, s));
    assert!(g.boxed);
    let Linear { end, .. } = g.geometry else { panic!() };
    assert_eq!(end, Point::new(1., 0.));
    assert_eq!(g.stops.iter().map(|s| s.offset).collect::<Vec<_>>(), [0., 0.3325, 0.3325, 1.]);
    assert_eq!(g.stops[1].colour, Rgba::new(1., 1., 1., 0.375));
    let mut bytes = vec![];
    write(&picture.drawing, LINEAR, &mut bytes).expect("written");
    assert_eq!(String::from_utf8_lossy(&bytes).matches("<linearGradient").count(), 1);
    let back = read_drawing(&bytes, LINEAR, &SvgLimits::DEFAULT).expect("read");
    assert_eq!(back.left_out, []);
    assert_eq!(picture.drawing, back.drawing);
    let picture = svg(&gradient_body("gradientUnits='userSpaceOnUse' y2='50%'", RAMP));
    let Item::Gradient { fill: Some(g), .. } = &picture.drawing.items[0] else { panic!("a gradient") };
    let Linear { end, .. } = g.geometry else { panic!() };
    assert_eq!(end, Point::new(200., 50.));
}

#[test]
fn gradient_degenerate_paint_and_fallback_are_distinct() {
    assert!(one(&gradient_body("", "")).fill.is_none());
    let blue = Rgba::new(0., 0., 1., 1.);
    assert_eq!(filled(&gradient_body("", "<stop stop-color='blue'/>")), blue);
    assert_eq!(filled(&gradient_body("x2='0'", RAMP)), blue);
    for id in ["g", "missing", "wrong"] {
        for fallback in ["", " blue"] {
            let shape = one(&format!(
                "<defs><rect id='wrong'/><linearGradient id='g'>{RAMP}</linearGradient></defs><path d='M1 3H90' stroke='url(#{id}){fallback}'/>"
            ));
            assert_eq!(shape.stroke.map(|(_, c)| c), (!fallback.is_empty()).then_some(blue));
        }
    }
}

#[test]
fn gradient_links_and_unsupported_paint_always_name_the_loss() {
    for attrs in [
        "href='#g'",
        "xlink:href='#g'",
        "spreadMethod='repeat'",
        "color-interpolation='linearRGB'",
        "gradientTransform='scale(0)'",
    ] {
        let body = gradient_body(attrs, RAMP).replace("url(#g)", "url(#g) red");
        assert!(svg(&body).left_out.iter().any(|l| l.drawn), "{attrs}");
        assert!(read(file(&body).as_bytes(), &ReadOptions::default()).is_err(), "{attrs}");
    }
    let chain = (0..500).map(|i| format!("<linearGradient id='g{i}' href='#g{}'/>", (i + 1) % 500)).collect::<String>();
    assert!(svg(&chain).left_out.iter().any(|l| l.count == 500 && l.what.contains("href")));
}

#[test]
fn gradient_stops_and_offscreen_uses_are_bounded() {
    let many = "<stop/>".repeat(256);
    for tag in ["linearGradient", "radialGradient"] {
        let over = file(&gradient_body("", &format!("{many}<stop/>")).replace("linearGradient", tag));
        assert!(
            read_drawing(over.as_bytes(), LINEAR, &SvgLimits::DEFAULT).expect_err("257").to_string().contains("256")
        );
        let text = file(&format!(
            "<{tag} id='g'>{many}</{tag}>{}",
            "<rect x='500' width='1' height='1' fill='url(#g)'/>".repeat(100)
        ));
        let open = |kept| read_drawing(text.as_bytes(), LINEAR, &SvgLimits { kept, ..SvgLimits::DEFAULT });
        let (mut lo, mut hi) = (0, SvgLimits::DEFAULT.kept);
        while hi - lo > 1 {
            let mid = (hi + lo) / 2;
            if open(mid).is_ok() { hi = mid } else { lo = mid }
        }
        assert!(open(lo).is_err());
        let drawing = open(hi).expect("exactly enough").drawing;
        assert_eq!(drawing.items.len(), 100);
        let [Item::Gradient { fill: Some(a), .. }, .., Item::Gradient { fill: Some(b), .. }] = drawing.items.as_slice()
        else {
            panic!("gradient uses")
        };
        assert!(std::sync::Arc::ptr_eq(a, b));
    }
}

fn radial_body(attrs: &str, stops: &str) -> String {
    gradient_body(attrs, stops).replace("linearGradient", "radialGradient")
}

#[test]
fn radial_gradient_defaults_percentages_and_output() {
    for (attrs, centre, radius) in [
        ("", Point::new(0.5, 0.5), 0.5),
        (
            "gradientUnits='userSpaceOnUse' fx='100' fy='50' fr='0%'",
            Point::new(100., 50.),
            200f64.hypot(100.) / std::f64::consts::SQRT_2 / 2.,
        ),
        (
            "cx='.2' cy='.3' r='40%' fx='20%' fy='.3' gradientTransform='matrix(-1 0 0.25 1 1 0)'",
            Point::new(0.2, 0.3),
            0.4,
        ),
    ] {
        let body = radial_body(attrs, RAMP);
        let picture = svg(&body);
        assert!(picture.left_out.is_empty(), "{:?}", picture.left_out);
        let Item::Gradient { fill: Some(g), stroke: Some(s), .. } = &picture.drawing.items[0] else { panic!("paint") };
        assert_eq!(g.geometry, Radial { centre, radius });
        assert!(std::sync::Arc::ptr_eq(&g.stops, &s.stops));
        let mut bytes = vec![];
        write(&picture.drawing, LINEAR, &mut bytes).expect("written");
        assert!(String::from_utf8_lossy(&bytes).contains("<radialGradient"));
        let back = read_drawing(&bytes, LINEAR, &SvgLimits::DEFAULT).expect("read");
        assert!(back.left_out.is_empty());
        assert_eq!(picture.drawing, back.drawing);
    }
}

#[test]
fn radial_gradient_zero_is_solid_and_unsupported_geometry_refuses_the_picture() {
    assert_eq!(filled(&radial_body("r='0'", RAMP)), Rgba::new(0., 0., 1., 1.));
    assert!(one(&radial_body("", "")).fill.is_none());
    for (attrs, reason) in [
        ("r='-1'", "negative"),
        ("fr='0.1'", "start radius"),
        ("fx='40%'", "focus"),
        ("fy='.6'", "focus"),
        ("href='#g'", "href"),
        ("spreadMethod='reflect'", "spread"),
        ("gradientTransform='scale(0)'", "invalid radial"),
    ] {
        let body = radial_body(attrs, RAMP).replace("url(#g)", "url(#g) red");
        assert!(svg(&body).left_out.iter().any(|l| l.drawn && l.what.contains(reason)), "{attrs}");
        assert!(read(file(&body).as_bytes(), &ReadOptions::default()).is_err());
    }
}

#[test]
fn radial_focus_compares_exactly_in_viewport_units() {
    for (centre, focus, scale, adjacent) in
        [("cx", "fx", 2, "14.000000000000002"), ("cy", "fy", 1, "7.000000000000001")]
    {
        let body = |a: &str, b: &str| {
            radial_body(&format!("gradientUnits='userSpaceOnUse' {centre}='{a}' {focus}='{b}'"), RAMP)
        };
        for percent in 1..100 {
            let relative = format!("{percent}%");
            let absolute = (scale * percent).to_string();
            for equal in [body(&relative, &absolute), body(&absolute, &relative)] {
                assert!(svg(&equal).left_out.is_empty(), "{equal}");
            }
        }
        for different in [body("7%", adjacent), body(adjacent, "7%")] {
            assert!(svg(&different).left_out.iter().any(|l| l.drawn && l.what.contains("focus")));
            assert!(read(file(&different).as_bytes(), &ReadOptions::default()).is_err());
        }
    }
}

#[test]
fn singular_gradients_cannot_become_solid_paint() {
    for (kind, zero) in [("linear", "x2='0'"), ("radial", "r='0'")] {
        for (attr, stops) in [(zero, RAMP), ("", "<stop stop-color='blue'/>")] {
            let body = gradient_body(&format!("{attr} gradientTransform='scale(0)'"), stops)
                .replace("linearGradient", &format!("{kind}Gradient"))
                .replace("url(#g)", "url(#g) red");
            assert!(
                svg(&body).left_out.iter().any(|l| l.drawn && l.what.contains(&format!("invalid {kind}"))),
                "{body}"
            );
            assert!(read(file(&body).as_bytes(), &ReadOptions::default()).is_err());
        }
    }
}
