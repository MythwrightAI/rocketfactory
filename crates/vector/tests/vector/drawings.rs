//! A drawing rendered into a layer, against the same laid by hand; and arcs.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Limits, Rect, Refusal, Rgba};
use rocketfactory_raster::{Format, LayerId, Stack, TileSize};
use rocketfactory_vector::{
    Affine, Drawing, Fill, FillError, FillRule,
    GradientGeometry::{Linear, Radial},
    Group, Item, MOST_DEPTH, Paint, Path, PathError, Point, Shape, Stroke, fill, turn,
};

use super::near;

const CANVAS: Rect = Rect::new(0, 0, 120, 90);
const RED: Rgba = Rgba::new(1.0, 0.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::new(0.0, 0.0, 1.0, 1.0);
const CLEAR: Rgba = Rgba::new(0.0, 0.0, 0.0, 0.0);

fn page() -> (Stack, LayerId) {
    let mut stack = Stack::new(Format::F16, TileSize::new(32).expect("a tile size"), WorkingSpace::LinearSrgb);
    let layer = stack.insert(0, "drawing").expect("a layer");
    (stack, layer)
}

fn rendered(items: Vec<Item>) -> Vec<Rgba> {
    let (mut stack, layer) = page();
    let drawing = Drawing { size: (120.0, 90.0), items };
    drawing.render(&mut stack, layer, CANVAS, &Affine::IDENTITY).expect("a drawing");
    stack.read(layer, CANVAS).expect("pixels")
}

fn at(pixels: &[Rgba], x: usize, y: usize) -> Rgba {
    pixels[y * 120 + x]
}

fn block(x: f64, y: f64, colour: Rgba) -> Item {
    Item::Shape(Shape::filled(Path::rectangle(x, y, 40.0, 40.0).expect("a rectangle"), colour))
}

fn group(opacity: f32, items: Vec<Item>) -> Item {
    Item::Group(Group { transform: Affine::IDENTITY, opacity, items })
}

#[test]
fn a_group_is_drawn_together_and_then_laid_at_its_opacity() {
    let pair = || vec![block(10.0, 10.0, RED), block(30.0, 10.0, BLUE)];
    let together = rendered(vec![group(0.5, pair())]);
    assert_eq!(at(&together, 15, 20), Rgba { a: 0.5, ..RED });
    assert_eq!(at(&together, 40, 20), Rgba { a: 0.5, ..BLUE }, "where they overlap the lower does not show through");
    let apart = rendered(vec![
        Item::Shape(Shape { opacity: 0.5, ..shape(pair().remove(0)) }),
        Item::Shape(Shape { opacity: 0.5, ..shape(pair().remove(1)) }),
    ]);
    near(f64::from(at(&apart, 40, 20).a), 0.75, 1e-3, "each half shown, the overlap is three quarters covered");
    // A group wholly shown is as if it were not there, and one not at all draws nothing.
    assert_eq!(rendered(vec![group(1.0, pair())]), rendered(pair()));
    assert!(rendered(vec![group(0.0, pair())]).iter().all(|p| *p == CLEAR));
}

fn shape(item: Item) -> Shape {
    let Item::Shape(shape) = item else { panic!("a shape") };
    shape
}

#[test]
fn groups_within_groups_close_and_open_in_order() {
    // Two groups in one, and a shape after them in the outer: what is laid by hand in premultiplied numbers.
    let inner = |x: f64, colour| group(0.5, vec![block(x, 10.0, colour)]);
    let drawn = rendered(vec![
        block(0.0, 10.0, BLUE),
        group(0.5, vec![inner(10.0, RED), inner(30.0, BLUE), block(60.0, 10.0, RED)]),
        block(100.0, 10.0, BLUE),
    ]);
    let quarter = |over: Rgba, under: Rgba, a: f32| over.a * a + under.a * (1.0 - a);
    // The first inner group's block runs from 10 to 50, the second's from 30 to 70: past 50 the second is alone.
    near(f64::from(at(&drawn, 55, 20).a), 0.25, 1e-3, "a quarter: half of a half");
    near(f64::from(at(&drawn, 15, 20).r), 0.25, 1e-3, "a quarter red over blue");
    near(f64::from(at(&drawn, 15, 20).b), 0.75, 1e-3, "the rest of it blue");
    // Where the two overlap: 3/4 covered in the outer group, so 3/8 in all, two parts blue to one red.
    let both = at(&drawn, 41, 20);
    near(f64::from(both.a), 0.375, 1e-3, "covered");
    near(f64::from(both.b * both.a), 0.25, 1e-3, "blue");
    near(f64::from(both.r * both.a), 0.125, 1e-3, "red");
    near(f64::from(at(&drawn, 80, 20).a), f64::from(quarter(RED, CLEAR, 0.5)), 1e-3, "the shape after them");
    assert_eq!(at(&drawn, 110, 20), BLUE, "and what follows the group is whole");
}

#[test]
fn a_stroke_lies_over_its_fill_and_takes_the_opacity_with_it() {
    let circle = Path::ellipse(Point::new(60.0, 45.0), 30.0, 30.0).expect("a circle");
    let both = Shape { opacity: 0.5, stroke: Some((Stroke::new(8.0), BLUE)), ..Shape::filled(circle.clone(), RED) };
    let drawn = rendered(vec![Item::Shape(both.clone())]);
    assert_eq!(at(&drawn, 60, 45), Rgba { a: 0.5, ..RED });
    // 2 within the edge of the fill, under the stroke.
    assert_eq!(at(&drawn, 87, 45), Rgba { a: 0.5, ..BLUE }, "the fill does not show through the stroke");
    assert_eq!(at(&drawn, 92, 45), Rgba { a: 0.5, ..BLUE });
    assert_eq!(at(&drawn, 95, 45), CLEAR);
    let alone = Shape { fill: None, ..both };
    assert_eq!(at(&rendered(vec![Item::Shape(alone.clone())]), 60, 45), CLEAR);
    assert!(rendered(vec![Item::Shape(Shape { stroke: None, ..alone })]).iter().all(|p| *p == CLEAR));
}

#[test]
fn a_transform_holds_for_all_within_and_stretches_the_pen() {
    // A line stroked 2 wide, stretched 10 down: the pen is 20 wide down and 2 across.
    let line = Path::build().move_to(1.0, 0.0).line_to(5.0, 0.0).line_to(5.0, 3.0).finish().expect("a line");
    let stroked = Shape { fill: None, stroke: Some((Stroke::new(2.0), RED)), ..Shape::filled(line, RED) };
    let stretched = Affine::scale(10.0, 10.0, (0.0, 0.0)).then(Affine::scale(1.0, 1.0, (0.0, 0.0)));
    let grown = Group {
        transform: Affine::translate(10.0, 20.0),
        opacity: 1.0,
        items: vec![Item::Shape(Shape { transform: Affine { xx: 10.0, yy: 5.0, ..stretched }, ..stroked })],
    };
    let drawn = rendered(vec![Item::Group(grown)]);
    // Along x from 20 to 60 at y 20, half of 10 to each side; then down to y 35, half of 20 to each side of x 60.
    for (x, y, covered) in
        [(40, 16, true), (40, 14, false), (40, 24, true), (40, 26, false), (68, 30, true), (71, 30, false)]
    {
        assert_eq!(at(&drawn, x, y).a == 1.0, covered, "({x}, {y})");
    }
    // Brought to another size whole: the same drawing, twice as large.
    let circle = Shape::filled(Path::ellipse(Point::new(20.0, 20.0), 10.0, 10.0).expect("a circle"), RED);
    let drawing = Drawing { size: (40.0, 40.0), items: vec![Item::Shape(circle)] };
    let (mut stack, layer) = page();
    let changed = drawing.render(&mut stack, layer, CANVAS, &Affine::scale(2.0, 2.0, (0.0, 0.0))).expect("a drawing");
    assert_eq!(changed, Rect::new(20, 20, 60, 60));
    // One that flattens the plane leaves nothing to cover.
    let flat = Affine { xx: 0.0, yy: 0.0, ..Affine::IDENTITY };
    assert_eq!(drawing.render(&mut stack, layer, CANVAS, &flat), Ok(Rect::EMPTY));
}

#[test]
fn a_drawing_of_fills_is_those_fills() {
    let shapes: Vec<(Path, Rgba)> = (0..40u8)
        .map(|i| {
            let i = f64::from(i);
            let star = Path::star(Point::new(10.0 + 2.5 * i, 45.0), 20.0, 8.0, 5, i * 7.0).expect("a star");
            (star, Rgba::new(0.1, (i / 40.0) as f32, 0.5, 0.7))
        })
        .collect();
    let (mut stack, layer) = page();
    let fills: Vec<Fill<'_>> =
        shapes.iter().map(|(path, colour)| Fill { path, rule: FillRule::EvenOdd, colour: *colour }).collect();
    fill(&mut stack, layer, CANVAS, &fills).expect("a fill");
    let items = shapes.iter().map(|(path, colour)| {
        let fill = Some(Paint { rule: FillRule::EvenOdd, colour: *colour });
        Item::Shape(Shape { fill, ..Shape::filled(path.clone(), *colour) })
    });
    assert_eq!(rendered(items.collect()), stack.read(layer, CANVAS).expect("pixels"));
}

#[test]
fn what_cannot_be_drawn_is_refused() {
    let (mut stack, layer) = page();
    let was = stack.clone();
    let mut draw = |items| Drawing { size: (1.0, 1.0), items }.render(&mut stack, layer, CANVAS, &Affine::IDENTITY);
    let deep = |levels: u64| (0..levels).fold(block(0.0, 0.0, RED), |item, _| group(0.9, vec![item]));
    assert!(matches!(draw(vec![deep(MOST_DEPTH + 1)]), Err(FillError::PastLimit(_))));
    assert_eq!(draw(vec![group(f32::NAN, vec![block(0.0, 0.0, RED)])]), Err(FillError::Colour));
    let lost = Shape { transform: Affine { x0: f64::NAN, ..Affine::IDENTITY }, ..shape(block(0.0, 0.0, RED)) };
    assert!(matches!(draw(vec![Item::Shape(lost)]), Err(FillError::Path(PathError::NotFinite { .. }))));
    let thin = Shape { stroke: Some((Stroke::new(0.0), RED)), ..shape(block(0.0, 0.0, RED)) };
    assert!(matches!(draw(vec![Item::Shape(thin)]), Err(FillError::Path(PathError::Shape { .. }))));
    assert!(draw(vec![deep(MOST_DEPTH)]).is_ok());
    assert_ne!(stack, was);
}

#[test]
fn an_arc_is_of_the_ellipse_asked_for() {
    // The four arcs of a circle of radius 5 from (0, 0) to (6, 0), whose centres are (3, 4) and (3, -4).
    for (large, clockwise, centre) in [(false, true, 4.0), (true, true, -4.0), (false, false, -4.0), (true, false, 4.0)]
    {
        let arc = Path::build().move_to(0.0, 0.0).arc_to((5.0, 5.0), 0.0, large, clockwise, (6.0, 0.0)).finish();
        let arc = arc.expect("an arc");
        let curves: Vec<_> = arc.contours()[0].curves().collect();
        for curve in &curves {
            for i in 0..=10 {
                let off = curve.at(f64::from(i) / 10.0).distance(Point::new(3.0, centre)) - 5.0;
                assert!(off.abs() < 5.0 * 2.8e-4, "{off} off the circle");
            }
        }
        assert_eq!(curves[curves.len() - 1].end(), Point::new(6.0, 0.0), "to its end exactly");
        let length = arc.contours()[0].measure(1e-6).expect("a measure").length();
        let half = 2.0 * (3.0f64 / 5.0).asin() * 5.0;
        near(length, if large { 10.0 * std::f64::consts::PI - half } else { half }, 1e-2, "its length");
        // Clockwise arcs have their area on the right of the way they run.
        assert_eq!(arc.area() > 0.0, clockwise);
    }
    // Turned and flattened, against the same arc drawn round and then transformed.
    let place = Affine::scale(8.0, 3.0, (0.0, 0.0)).then(turn(30.0, Point::default()));
    let round = Path::build().move_to(1.0, 0.0).arc_to((1.0, 1.0), 0.0, true, true, (0.6, -0.8)).finish();
    let round = round.expect("an arc").transformed(&place).expect("near");
    let (start, end) = (place.apply((1.0, 0.0)), place.apply((0.6, -0.8)));
    let drawn = Path::build().move_to(start.0, start.1).arc_to((8.0, 3.0), 30.0, true, true, end).finish();
    for (a, b) in drawn.expect("an arc").contours()[0].curves().zip(round.contours()[0].curves()) {
        assert!(a.at(0.4).distance(b.at(0.4)) < 1e-12);
    }
    // A large one, where a quarter's cubic would stray 0.27: cut until each keeps to the tolerance, measured from the
    // ellipse itself (its implicit form over its gradient, which at these sizes is the distance to a billionth).
    let (a, b) = (1_000.0, 400.0);
    let (back, place) = (turn(-30.0, Point::default()), turn(30.0, Point::default()));
    for (large, clockwise) in [(false, true), (true, false), (false, false)] {
        let arc = Path::build()
            .move_to(place.apply((-a, 0.0)).0, place.apply((-a, 0.0)).1)
            .arc_to((a, b), 30.0, large, clockwise, place.apply((a, 0.0)))
            .finish()
            .expect("an arc");
        let curves: Vec<_> = arc.contours()[0].curves().collect();
        assert!(curves.len() > 2, "{} cubics", curves.len());
        for curve in &curves {
            for i in 0..=32 {
                let at = curve.at(f64::from(i) / 32.0);
                let (x, y) = back.apply((at.x, at.y));
                let off =
                    ((x / a).powi(2) + (y / b).powi(2) - 1.0).abs() / (2.0 * x / (a * a)).hypot(2.0 * y / (b * b));
                assert!(off <= rocketfactory_vector::DEFAULT_TOLERANCE, "{off} off the ellipse at ({x}, {y})");
            }
        }
    }
}

#[test]
fn an_arc_whose_radii_are_too_small_is_grown_and_of_none_a_line() {
    let arc = |radii, degrees, end| Path::build().move_to(0.0, 0.0).arc_to(radii, degrees, false, true, end).finish();
    let half = arc((1.0, 1.0), 0.0, (10.0, 0.0)).expect("an arc");
    near(half.bounds().expect("bounds").height(), 5.0, 1e-2, "half a circle of radius 5");
    let flat = arc((0.0, 4.0), 0.0, (10.0, 0.0)).expect("a line");
    assert_eq!(flat.contours()[0].segments(), [rocketfactory_vector::Segment::Line(Point::new(10.0, 0.0))]);
    assert!(arc((3.0, 3.0), 0.0, (0.0, 0.0)).expect("nothing").is_empty(), "to where it is, it draws nothing");
    assert!(matches!(arc((f64::NAN, 1.0), 0.0, (1.0, 0.0)), Err(PathError::NotFinite { .. })));
    assert_eq!(Path::build().arc_to((1.0, 1.0), 0.0, true, true, (1.0, 1.0)).finish(), Err(PathError::NoStart));
}

#[test]
fn what_a_drawing_makes_is_counted_before_it_is_held() {
    // One shape many times over, as a file of a few lines can ask for: 2,000 copies of a star of 200 corners, and one
    // line in 60,000 dots. Each is far more than itself once made.
    let star = Path::star(Point::new(60.0, 45.0), 40.0, 20.0, 100, 0.0).expect("a star");
    let many: Vec<Item> = vec![Item::Shape(Shape::filled(star, RED)); 2_000];
    let line = Path::build().move_to(0.0, 45.0).line_to(120.0, 45.0).finish().expect("a line");
    let dotted = Stroke { cap: rocketfactory_vector::Cap::Round, dashes: vec![0.0, 0.002], ..Stroke::new(1.0) };
    let dots = vec![Item::Shape(Shape { fill: None, stroke: Some((dotted, BLUE)), ..Shape::filled(line, RED) })];
    for items in [many, dots] {
        let drawing = Drawing { size: (120.0, 90.0), items };
        let (stack, layer) = page();
        let mut held = stack.with_limits(Limits { decompressed_bytes: 16 << 20, ..Limits::DEFAULT });
        let was = held.clone();
        let refused = drawing.render(&mut held, layer, CANVAS, &Affine::IDENTITY);
        let said = refused.expect_err("a refusal").to_string();
        assert!(said.contains("bytes held at once"), "{said}");
        assert_eq!(held, was);
        let (mut roomy, layer) = page();
        assert!(drawing.render(&mut roomy, layer, CANVAS, &Affine::IDENTITY).is_ok());
    }
}

#[test]
fn small_groups_on_one_tile_are_what_they_are_alone() {
    // Groups of their own part of a tile, in one another and beside, some over a tile's edge: against the same drawn each
    // into a layer of its own and laid by hand, which no tile of a group's own comes into.
    let place = |i: usize| (3.0 + (i * 37 % 101) as f64, 2.0 + (i * 23 % 71) as f64);
    let spot = |i: usize, size: f64, colour: Rgba| {
        let (x, y) = place(i);
        Item::Shape(Shape::filled(Path::ellipse(Point::new(x, y), size, size * 0.8).expect("an ellipse"), colour))
    };
    let pair = |i: usize| vec![spot(i, 9.0, RED), group(0.6, vec![spot(i + 1, 6.0, BLUE), spot(i + 2, 4.0, RED)])];
    let drawn = rendered((0..25).map(|i| group(0.5, pair(3 * i))).collect());
    let mut by_hand = vec![[0.0f32; 4]; drawn.len()];
    let lay = |under: &mut [[f32; 4]], over: &[[f32; 4]], opacity: f32| {
        for (below, above) in under.iter_mut().zip(over) {
            let rest = 1.0 - above[3] * opacity;
            *below = std::array::from_fn(|c| above[c] * opacity + below[c] * rest);
        }
    };
    let alone = |item: Item| -> Vec<[f32; 4]> {
        rendered(vec![item]).iter().map(|p| [p.r * p.a, p.g * p.a, p.b * p.a, p.a]).collect()
    };
    for i in (0..25).map(|i| 3 * i) {
        let mut outer = alone(spot(i, 9.0, RED));
        let mut inner = alone(spot(i + 1, 6.0, BLUE));
        lay(&mut inner, &alone(spot(i + 2, 4.0, RED)), 1.0);
        lay(&mut outer, &inner, 0.6);
        lay(&mut by_hand, &outer, 0.5);
    }
    for (i, (is, hand)) in drawn.iter().zip(&by_hand).enumerate() {
        let is = [is.r * is.a, is.g * is.a, is.b * is.a, is.a];
        assert!(is.iter().zip(hand).all(|(a, b)| (a - b).abs() < 2e-3), "pixel {i}: {is:?}, by hand {hand:?}");
    }
}

#[test]
fn an_alpha_past_one_is_all_of_a_colour_before_the_opacity_takes_its_share() {
    // Alone, with a stroke beside it, and in a group half opaque: half shown each way, as the writer says too.
    let bright = || shape(block(10.0, 10.0, Rgba { a: 2.0, ..RED }));
    let alone = rendered(vec![Item::Shape(Shape { opacity: 0.5, ..bright() })]);
    let stroked = Shape { opacity: 0.5, stroke: Some((Stroke::new(1.0), RED)), ..bright() };
    let stroked = rendered(vec![Item::Shape(stroked)]);
    let grouped = rendered(vec![group(0.5, vec![Item::Shape(bright())])]);
    for (pixels, how) in [(&alone, "alone"), (&stroked, "stroked"), (&grouped, "in a group")] {
        assert_eq!(at(pixels, 30, 30), Rgba { a: 0.5, ..RED }, "{how}");
    }
}

/// `drawing` rendered within `limit` bytes: the pixels, or the refusal with the stack as it was.
fn within(drawing: &Drawing, limit: u64) -> Result<Vec<Rgba>, FillError> {
    let (stack, layer) = page();
    let mut stack = stack.with_limits(Limits { decompressed_bytes: limit, ..Limits::DEFAULT });
    let was = stack.clone();
    match drawing.render(&mut stack, layer, CANVAS, &Affine::IDENTITY) {
        Ok(_) => Ok(stack.read(layer, CANVAS).expect("pixels")),
        Err(error) => {
            assert_eq!(stack, was, "refused, it changes nothing");
            Err(error)
        }
    }
}

fn dashed(path: Path, dashes: Vec<f64>) -> Drawing {
    let stroke = Some((Stroke { dashes, ..Stroke::new(2.0) }, RED));
    Drawing { size: (120.0, 90.0), items: vec![Item::Shape(Shape { fill: None, stroke, ..Shape::filled(path, RED) })] }
}

#[test]
fn too_many_dashes_are_refused_in_their_own_words() {
    // Three million dashes along a line, at the bytes allowed by default: the dashes are too many, not the bytes.
    let line = Path::build().move_to(0.0, 45.0).line_to(3_000_000.0, 45.0).finish().expect("a line");
    let refused = within(&dashed(line, vec![0.5, 0.5]), Limits::DEFAULT.decompressed_bytes).expect_err("a refusal");
    assert!(matches!(refused, FillError::Path(PathError::TooManyLines { most: 1_048_576, .. })), "{refused:?}");
}

#[test]
fn what_making_a_stroke_holds_is_charged_before_it_is_made() {
    // Charged before it is made, a refusal says how much was asked; one that ran out while making does not know.
    let charged = |refused: FillError, limit: u64| match refused {
        FillError::PastLimit(Refusal::PastLimit { asked: Some(asked), limit: said, .. }) => {
            assert!(asked > limit && said == limit, "{asked} asked of {said}");
        }
        other => panic!("not charged before it was made: {other:?}"),
    };
    // A line of one unit with 1,100,001 dashes: few to draw, and a copy of the round of them, twice over, is 17.6 MB.
    let line = Path::build().move_to(10.0, 45.0).line_to(11.0, 45.0).finish().expect("a line");
    let many = dashed(line, vec![1.0; 1_100_001]);
    charged(within(&many, 16 << 20).expect_err("past 16 MiB"), 16 << 20);
    within(&many, 64 << 20).expect("drawn with room");
    // One contour of 10,000 gentle cubics in one long dash: its outline is small, but its curves, measures and pieces
    // are many times its segments.
    let long = (0..10_000).fold(Path::build().move_to(10.0, 45.0), |path, i| {
        let x = 10.0 + f64::from(i) * 0.01;
        path.cubic_to((x + 0.003, 45.001), (x + 0.007, 44.999), (x + 0.01, 45.0))
    });
    let long = dashed(long.finish().expect("a long path"), vec![1e9, 1.0]);
    // At 8 MiB its own copies fit, and its outline would be cut short while being made, were the rest not charged first.
    charged(within(&long, 8 << 20).expect_err("past 8 MiB"), 8 << 20);
    within(&long, Limits::DEFAULT.decompressed_bytes).expect("drawn with room");
}

#[test]
fn a_colour_that_is_no_number_is_refused_wherever_it_is() {
    // Each channel is asked before an alpha is held to 1: infinities either way and no number, on the fill alone, the
    // stroke alone and both, as `fill` refuses them.
    let line = || Path::build().move_to(10.0, 45.0).line_to(100.0, 45.0).finish().expect("a line");
    for broken in [
        Rgba { a: f32::INFINITY, ..RED },
        Rgba { a: f32::NEG_INFINITY, ..RED },
        Rgba { a: f32::NAN, ..RED },
        Rgba { r: f32::INFINITY, ..RED },
    ] {
        let pen = |colour| Some((Stroke::new(4.0), colour));
        for (fill, stroke) in [(broken, None), (RED, pen(broken)), (broken, pen(broken))] {
            let mut shape = Shape { stroke, ..Shape::filled(line(), fill) };
            if fill == RED {
                shape.fill = None;
            }
            let drawing = Drawing { size: (120.0, 90.0), items: vec![Item::Shape(shape)] };
            assert_eq!(within(&drawing, Limits::DEFAULT.decompressed_bytes), Err(FillError::Colour), "{broken:?}");
        }
    }
}

fn ramp(stops: &[(f64, Rgba)]) -> rocketfactory_vector::Gradient {
    rocketfactory_vector::Gradient {
        geometry: Linear { start: Point::new(0.5, 0.5), end: Point::new(64.5, 0.5) },
        boxed: false,
        transform: Affine::IDENTITY,
        stops: stops.iter().map(|&(offset, colour)| rocketfactory_vector::Stop { offset, colour }).collect(),
    }
}
fn shaded(gradient: rocketfactory_vector::Gradient) -> Item {
    Item::Gradient {
        shape: Shape::filled(Path::rectangle(0., 0., 120., 90.).expect("rect"), Rgba::WHITE),
        fill: Some(gradient.into()),
        stroke: None,
    }
}

#[test]
fn gradient_centres_cross_tiles_and_ties() {
    let grey = rendered(vec![shaded(ramp(&[(0., Rgba::BLACK), (1., Rgba::WHITE)]))]);
    let mid = at(&grey, 32, 10).r;
    assert!((mid - 0.21398926).abs() <= 0.00012208);
    assert!(at(&grey, 31, 10).r < mid && mid < at(&grey, 33, 10).r);
    assert_eq!(at(&grey, 90, 10), Rgba::WHITE);
    for offset in [0.25, 0.5, 0.75] {
        let mut g = ramp(&[(offset, RED), (offset, BLUE)]);
        let x = (offset * 64.) as usize;
        let pixels = rendered(vec![shaded(g.clone())]);
        assert_eq!(at(&pixels, x - 1, 0), RED);
        assert_eq!(at(&pixels, x, 0), BLUE);
        let Linear { start, end } = &mut g.geometry else { unreachable!() };
        std::mem::swap(start, end);
        let pixels = rendered(vec![shaded(g)]);
        assert_eq!(at(&pixels, 64 - x, 0), BLUE);
        assert_eq!(at(&pixels, 65 - x, 0), RED);
    }
}

#[test]
fn gradient_alpha_coverage_and_group_each_apply_once() {
    let mut item = shaded(ramp(&[(0., Rgba { a: 0., ..RED }), (1., BLUE)]));
    if let Item::Gradient { shape, .. } = &mut item {
        shape.path = Path::rectangle(32.5, 0., 20., 30.).expect("block");
    }
    let pixels = rendered(vec![group(0.5, vec![item])]);
    let c = at(&pixels, 32, 10);
    assert_eq!(c.a, 0.125);
    assert_eq!(c.r, c.b);
    assert!((c.r - 0.214).abs() < 0.0002);
}

#[test]
fn gradient_validity_and_small_axes() {
    let good = ramp(&[(0., RED), (1., BLUE)]);
    let mut singular = good.clone();
    singular.transform.xx = 0.;
    for g in [
        singular,
        ramp(&[]),
        ramp(&[(0., RED)]),
        ramp(&[(0., RED); 257]),
        ramp(&[(0.9, RED), (0.7, BLUE)]),
        ramp(&[(f64::NAN, RED), (1., BLUE)]),
        ramp(&[(0., RED), (1., Rgba { b: 1.1, ..BLUE })]),
        rocketfactory_vector::Gradient {
            geometry: Linear { start: Point::default(), end: Point::default() },
            ..good.clone()
        },
    ] {
        assert!(g.check().is_err());
    }
    let tiny = rocketfactory_vector::Gradient {
        geometry: Linear { start: Point::new(0., 0.), end: Point::new(1e-190, 0.) },
        ..good.clone()
    };
    assert_eq!(at(&rendered(vec![shaded(tiny)]), 0, 0), BLUE);
    let mut thin = good;
    thin.transform.xx = 1e-180;
    assert_eq!(at(&rendered(vec![shaded(thin)]), 0, 0), BLUE);
}

#[test]
fn gradient_preflight_counts_both_paints_and_leaves_the_layer_untouched() {
    let mut stack = Stack::new(Format::F16, TileSize::new(256).expect("tiles"), WorkingSpace::LinearSrgb);
    let layer = stack.insert(0, "kept").expect("layer");
    stack.fill_region(layer, CANVAS, RED).expect("red");
    let shape = Shape {
        stroke: Some((Stroke::new(2.), Rgba::WHITE)),
        ..Shape::filled(Path::rectangle(0., 0., 8192., 8192.).expect("square"), Rgba::WHITE)
    };
    let linear = ramp(&[(0., RED), (1., BLUE)]);
    for paint in [
        linear.clone(),
        rocketfactory_vector::Gradient { geometry: Radial { centre: Point::default(), radius: 1. }, ..linear },
    ] {
        let g = std::sync::Arc::new(paint);
        let item = Item::Gradient { shape: shape.clone(), fill: Some(g.clone()), stroke: Some(g) };
        let drawing = Drawing { size: (8192., 8192.), items: vec![item; 3] };
        let why = drawing
            .render(&mut stack, layer, Rect::new(0, 0, 8192, 8192), &Affine::IDENTITY)
            .expect_err("six full paints");
        assert!(why.to_string().contains("gradient pixels"), "{why}");
        assert!(stack.read(layer, CANVAS).expect("pixels").iter().all(|&p| p == RED));
    }
}

#[test]
fn gradient_coordinates_undo_box_shear_and_groups() {
    let mut g = ramp(&[(0., Rgba::BLACK), (1., Rgba::WHITE)]);
    g.boxed = true;
    g.geometry = Linear { start: Point::new(0., 0.), end: Point::new(1., 1.) };
    g.transform.xy = 0.5;
    for (width, height) in [(40., 20.), (20., 40.)] {
        let mut item = shaded(g.clone());
        if let Item::Gradient { shape, .. } = &mut item {
            shape.path = Path::rectangle(0., 0., width, height).expect("rect");
            shape.stroke = Some((Stroke::new(4.), RED));
        }
        let nested = Item::Group(Group {
            transform: Affine { xx: -1., x0: 80.5, y0: 0.5, ..Affine::IDENTITY },
            opacity: 1.,
            items: vec![group(1., vec![item])],
        });
        let pixels = rendered(vec![nested]);
        // Local (1/4,1/2) maps to (1/2,1/2) of the box, and projects to 3/8.
        let c = at(&pixels, 80 - width as usize / 2, height as usize / 2);
        assert!((c.r - 0.116016).abs() < 0.00007, "{c:?}");
    }
}

#[test]
fn gradient_constant_matches_solid_in_every_space_through_a_hole() {
    let path = Path::build()
        .move_to(0., 0.)
        .line_to(80., 0.)
        .line_to(80., 70.)
        .line_to(0., 70.)
        .close()
        .move_to(10., 10.)
        .line_to(30., 10.)
        .line_to(30., 20.)
        .line_to(10., 20.)
        .close()
        .finish()
        .expect("hole");
    for space in WorkingSpace::ALL {
        let red = WorkingSpace::LinearSrgb.conversion_to(space).apply(RED);
        let shape =
            Shape { fill: Some(Paint { rule: FillRule::EvenOdd, colour: red }), ..Shape::filled(path.clone(), red) };
        let draw = |item| {
            let mut stack = Stack::new(Format::F16, TileSize::new(32).expect("tiles"), space);
            let layer = stack.insert(0, "layer").expect("layer");
            Drawing { size: (120., 90.), items: vec![item] }
                .render(&mut stack, layer, CANVAS, &Affine::IDENTITY)
                .expect("render");
            stack.read(layer, CANVAS).expect("pixels")
        };
        let gradient =
            Item::Gradient { shape: shape.clone(), fill: Some(ramp(&[(0., RED), (1., RED)]).into()), stroke: None };
        let pixels = draw(gradient);
        assert_eq!(at(&pixels, 15, 15), CLEAR);
        assert!(pixels == draw(Item::Shape(shape)), "{space:?}");
    }
}

#[test]
fn radial_gradient_centres_rim_and_box_are_in_local_coordinates() {
    let mut g = ramp(&[(0., Rgba::BLACK), (1., Rgba::WHITE)]);
    g.geometry = Radial { centre: Point::new(32.5, 32.5), radius: 20. };
    let pixels = rendered(vec![shaded(g.clone())]);
    assert_eq!(at(&pixels, 32, 32), Rgba::BLACK);
    for (x, y) in [(26, 40), (42, 32), (32, 22)] {
        assert!((at(&pixels, x, y).r - 0.21398926).abs() <= 0.00012208);
    }
    assert!(at(&pixels, 31, 32).r > 0.);
    for x in [52, 53, 95] {
        assert_eq!(at(&pixels, x, 32), Rgba::WHITE);
    }
    g.geometry = Radial { centre: Point::new(0.5, 0.5), radius: 0.5 };
    g.boxed = true;
    let mut item = shaded(g);
    if let Item::Gradient { shape, .. } = &mut item {
        shape.path = Path::rectangle(0.5, 0.5, 96., 48.).expect("rect");
    }
    let pixels = rendered(vec![item]);
    assert_eq!(at(&pixels, 48, 24), Rgba::BLACK);
    assert_eq!(at(&pixels, 72, 24), at(&pixels, 48, 36));
    assert!((at(&pixels, 72, 24).r - 0.21398926).abs() <= 0.00012208);
}

#[test]
fn radial_gradient_rejects_invalid_radii_and_respects_straight_alpha_and_ties() {
    let mut g = ramp(&[(0.25, RED), (0.25, Rgba { a: 0., ..RED }), (0.75, BLUE)]);
    let centre = Point::new(20.5, 20.5);
    for radius in [0., -1., f64::NAN, f64::INFINITY, 5e9] {
        g.geometry = Radial { centre, radius };
        assert!(g.check().is_err());
    }
    g.geometry = Radial { centre, radius: 32. };
    g.transform.xx = 2.;
    g.transform.x0 = -0.5;
    let pixels = rendered(vec![shaded(g)]);
    assert_eq!(at(&pixels, 55, 20), RED);
    assert_eq!(at(&pixels, 56, 20), CLEAR);
    let mid = at(&pixels, 72, 20);
    assert_eq!(mid.a, 0.5);
    assert_eq!(mid.r, mid.b);
    assert!((mid.r - 0.214).abs() < 0.0002);
    assert_eq!(at(&pixels, 88, 20), BLUE);
}
