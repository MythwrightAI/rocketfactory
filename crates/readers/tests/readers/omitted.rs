//! SVG read against what the file said: every attribute, property and value not read is named, and a picture of it is
//! refused; symbols drawn as their own viewports; a style sheet read as CSS reads it, in work its own length bounds,
//! counted and not timed; and every prefix of a file refused or read as the whole. The fuzzer cannot ask these, since it holds a drawing to
//! itself written again and never to what the file said.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::Rgba;
use rocketfactory_readers::svg::{Svg, SvgLimits, read as read_drawing};
use rocketfactory_readers::{ReadError, ReadOptions, read};
use rocketfactory_vector::{Affine, Item, Path, Shape};

const LINEAR: WorkingSpace = WorkingSpace::LinearSrgb;

fn file(body: &str) -> String {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"100\">{body}</svg>")
}

fn svg(body: &str) -> Svg {
    read_drawing(file(body).as_bytes(), LINEAR, &SvgLimits::DEFAULT).unwrap_or_else(|error| panic!("{error}: {body}"))
}

/// What is left out of a body, by what it is.
fn named(body: &str) -> Vec<String> {
    svg(body).left_out.into_iter().map(|left| left.what).collect()
}

/// Each shape of a drawing with the opacity of the groups it is in, and where they put it.
fn shapes(svg: &Svg) -> Vec<(Shape, f32)> {
    fn open(items: &[Item], to: Affine, opacity: f32, out: &mut Vec<(Shape, f32)>) {
        for item in items {
            match item {
                Item::Shape(shape) | Item::Gradient { shape, .. } => {
                    out.push((Shape { transform: shape.transform.then(to), ..shape.clone() }, opacity * shape.opacity));
                }
                Item::Group(group) => open(&group.items, group.transform.then(to), opacity * group.opacity, out),
            }
        }
    }
    let mut out = Vec::new();
    open(&svg.drawing.items, Affine::IDENTITY, 1.0, &mut out);
    out
}

/// The one shape of a body read whole, with nothing left out.
fn one(body: &str) -> (Shape, f32) {
    let svg = svg(body);
    assert_eq!(svg.left_out, [], "{body}");
    let mut all = shapes(&svg);
    assert_eq!(all.len(), 1, "{body}");
    all.remove(0)
}

const RECT: &str = "<rect width='10' height='10'";

#[test]
fn every_attribute_property_and_value_not_read_is_named_and_its_picture_refused() {
    for (body, what) in [
        // Values CSS allows that are not read here.
        (format!("{RECT} fill='lab(50% 40 59)'/>"), "a value of fill that cannot be read"),
        (format!("{RECT} fill='var(--red)'/>"), "a value of fill that cannot be read"),
        (format!("{RECT} fill='#ggg'/>"), "a value of fill that cannot be read"),
        (format!("{RECT} fill='hsl(1e308turn 50% 50%)'/>"), "a value of fill that cannot be read"),
        (format!("{RECT} stroke='red' stroke-width='1em'/>"), "a value of stroke-width that cannot be read"),
        (format!("{RECT} style='stroke-width:2ex;stroke:red'/>"), "a value of stroke-width that cannot be read"),
        (format!("{RECT} opacity='inherit'/>"), "a value of opacity that cannot be read"),
        (format!("{RECT} visibility='sometimes'/>"), "a value of visibility that cannot be read"),
        (format!("{RECT} fill-rule='odd'/>"), "a value of fill-rule that cannot be read"),
        (format!("{RECT} stroke='red' stroke-linejoin='arcs'/>"), "a value of stroke-linejoin that cannot be read"),
        // Properties and attributes that may draw and are not read.
        (format!("{RECT} style='transform:rotate(9deg)'/>"), "the property transform"),
        (format!("<style>rect{{width:5px}}</style>{RECT}/>"), "the property width"),
        (format!("{RECT} style='transform-origin:5px 5px'/>"), "the property transform-origin"),
        (format!("{RECT} style='-x-fill:red'/>"), "the property -x-fill"),
        (format!("{RECT} systemLanguage='en'/>"), "the attribute systemLanguage"),
        (format!("{RECT} requiredExtensions='x'/>"), "the attribute requiredExtensions"),
        (format!("{RECT} Fill='red'/>"), "the attribute Fill"),
        (format!("{RECT} clip='rect(0 1 1 0)'/>"), "the attribute clip"),
        (
            format!("{RECT} stroke='red' stroke-dasharray='.5' pathLength='1'/>"),
            "a pathLength, by which dashes are measured",
        ),
        // Style sheets that hold for some screens or media alone, or are no CSS.
        (
            format!("<style media='print'>rect{{fill:red}}</style>{RECT}/>"),
            "a style sheet for some screens alone, or not in CSS",
        ),
        (
            format!("<style media='screen and (min-width: 9px)'>rect{{fill:red}}</style>{RECT}/>"),
            "a style sheet for some screens alone, or not in CSS",
        ),
        (
            format!("<style type='text/x-other'>rect{{fill:red}}</style>{RECT}/>"),
            "a style sheet for some screens alone, or not in CSS",
        ),
        (format!("<style>@media print{{rect{{fill:red}}}}</style>{RECT}/>"), "a style rule of a kind not read here"),
        // Sizes, boxes and fits that cannot be read.
        (
            format!("<use href='#r' x='1vw'/><defs>{RECT} id='r'/></defs>"),
            "a place or size of a use that cannot be read",
        ),
        (
            format!("<symbol id='s' viewBox='0 0 0 10'>{RECT}/></symbol><use href='#s'/>"),
            "a box or fit of a symbol that cannot be read",
        ),
        (
            "<symbol id='s' viewBox='0 0 9 9' preserveAspectRatio='xMidYMid sometimes'/><use href='#s'/>".to_owned(),
            "a box or fit of a symbol that cannot be read",
        ),
        (
            format!("<symbol id='s' width='5'>{RECT}/></symbol><use href='#s'/>"),
            "the place or size a symbol gives itself",
        ),
    ] {
        let svg = svg(&body);
        let first = svg.left_out.first().unwrap_or_else(|| panic!("{body}: nothing named"));
        assert_eq!((first.what.as_str(), first.drawn), (what, true), "{body}: {:?}", svg.left_out);
        let refused = read(file(&body).as_bytes(), &ReadOptions::default()).expect_err("a refusal");
        assert!(matches!(refused, ReadError::LeftOut { .. }) && refused.to_string().contains(what), "{refused}");
    }
    // The outermost element's own.
    for (attributes, what) in [
        ("width='1em' height='9'", "a size, box or fit of the svg element that cannot be read"),
        ("width='0' height='9'", "a size, box or fit of the svg element that cannot be read"),
        ("viewBox='0 0 -1 9'", "a size, box or fit of the svg element that cannot be read"),
        (
            "viewBox='0 0 9 9' preserveAspectRatio='xMaxYMoo'",
            "a size, box or fit of the svg element that cannot be read",
        ),
        ("width='9' height='9' transform='scale(2)'", "a transform of the outermost svg element"),
    ] {
        let text = format!("<svg xmlns='http://www.w3.org/2000/svg' {attributes}>{RECT}/></svg>");
        let svg = read_drawing(text.as_bytes(), LINEAR, &SvgLimits::DEFAULT).expect("a drawing");
        assert_eq!(svg.left_out.iter().map(|l| l.what.as_str()).collect::<Vec<_>>(), [what], "{attributes}");
    }
    // A sheet for every screen is read, and a rule of a sheet not read draws nothing.
    for media in ["all", "screen", "only screen", "print, screen", " "] {
        let (shape, _) = one(&format!("<style media='{media}' type='text/css'>rect{{fill:red}}</style>{RECT}/>"));
        assert_eq!(shape.fill.expect("a fill").colour, Rgba::new(1.0, 0.0, 0.0, 1.0), "{media}");
    }
    let Item::Shape(black) = &svg(&format!("<style media='print'>rect{{fill:red}}</style>{RECT}/>")).drawing.items[0]
    else {
        panic!("a shape")
    };
    assert_eq!(black.fill.expect("a fill").colour, Rgba::BLACK);
}

#[test]
fn what_draws_nothing_is_passed_over_and_what_is_read_is_read_whatever_its_capitals() {
    // Attributes and properties that draw nothing on shapes, and words CSS has for another's value.
    for quiet in [
        format!("{RECT} data-id='7' aria-label='a square' role='img' version='1.1' title='a square'/>"),
        format!("{RECT} font-family='serif' shape-rendering='crispEdges' pointer-events='none' stop-color='red'/>"),
        format!("{RECT} style='--accent: red; font: 9px serif; text-anchor: middle; clip-path: none; fill: initial'/>"),
        format!("{RECT} style='/* a note */ fill: /* red */ black'/>"),
        format!("{RECT} filter='none' mask='none' style='mix-blend-mode: normal; overflow: hidden'/>"),
    ] {
        one(&quiet);
    }
    // CSS's keywords are read in any capitals; `hsl()` in each way it is written.
    let (none, _) = one(&format!("{RECT} style='fill:NONE; STROKE: Red; Stroke-Linejoin: ROUND'/>"));
    assert_eq!(
        (none.fill, none.stroke.map(|(stroke, _)| stroke.join)),
        (None, Some(rocketfactory_vector::Join::Round))
    );
    let near = |a: Rgba, b: [f32; 4]| [a.r, a.g, a.b, a.a].iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    let linear = |v: f32| rocketfactory_core::srgb_to_linear(v);
    for (written, is) in [
        ("hsl(120,100%,50%)", [0.0, 1.0, 0.0, 1.0]),
        ("hsl(120deg 100% 25%)", [0.0, linear(0.5), 0.0, 1.0]),
        ("HSLA(0.5turn, 100%, 50%, .5)", [0.0, 1.0, 1.0, 0.5]),
        ("hsl(-120 100% 50% / 25%)", [0.0, 0.0, 1.0, 0.25]),
        ("hsl(3.14159265358979rad 0% 100%)", [1.0, 1.0, 1.0, 1.0]),
        ("hsl(400grad 100% 50%)", [1.0, 0.0, 0.0, 1.0]),
    ] {
        let (shape, _) = one(&format!("{RECT} fill='{written}'/>"));
        let colour = shape.fill.expect("a fill").colour;
        assert!(near(colour, is), "{written} is {colour:?}");
    }
    // `color` of `currentColor` is the parent's.
    let (shape, _) = one(&format!("<g color='lime'><g color='currentColor'>{RECT} fill='currentColor'/></g></g>"));
    assert_eq!(shape.fill.expect("a fill").colour.g, 1.0);
}

#[test]
fn visibility_is_read_wherever_it_is_said_and_hides_paint_alone() {
    for body in [
        format!("{RECT} stroke='red' visibility='hidden'/>"),
        format!("{RECT} stroke='red' style='visibility:collapse'/>"),
        format!("<style>.h{{visibility:hidden}}</style>{RECT} stroke='red' class='h'/>"),
        format!("<g visibility='hidden'>{RECT} stroke='red'/></g>"),
        format!("<g visibility='hidden'><g style='visibility:inherit'>{RECT} stroke='red'/></g></g>"),
    ] {
        let (shape, _) = one(&body);
        assert_eq!((shape.fill, shape.stroke), (None, None), "{body}");
    }
    let (shown, _) = one(&format!("<g visibility='hidden'>{RECT} visibility='visible'/></g>"));
    assert!(shown.fill.is_some(), "a shape may show itself within one hidden");
}

#[test]
fn a_dash_pattern_past_its_limit_is_named_and_never_cut_short() {
    for (count, unit) in [(1_025, ""), (1_026, ""), (3_000, ""), (1_025, "px"), (3_000, "mm")] {
        let list = vec![format!("1{unit}"); count].join(" ");
        let body = format!("<path d='M0 0h50' stroke='red' stroke-dasharray='{list}'/>");
        let read = svg(&body);
        assert_eq!(read.left_out[0].what, "a stroke-dasharray of more than 1024 lengths", "{count}{unit}");
        let Item::Shape(shape) = &read.drawing.items[0] else { panic!("a shape") };
        assert_eq!(shape.stroke.as_ref().expect("a stroke").0.dashes, [] as [f64; 0], "{count}{unit}: as if not there");
        // Lengths run together with no space are as many, and are no list of lengths here.
        let joined = svg(&format!("<path d='M0 0h50' stroke='red' stroke-dasharray='{}'/>", ".1".repeat(count)));
        assert!(joined.left_out[0].what.contains("stroke-dasharray"), "{count}: {:?}", joined.left_out);
    }
    let (shape, _) =
        one(&format!("<path d='M0 0h50' stroke='red' stroke-dasharray='{}'/>", vec!["1"; 1_024].join(",")));
    assert_eq!(shape.stroke.expect("a stroke").0.dashes.len(), 1_024);
}

#[test]
fn a_symbol_is_drawn_as_its_own_viewport() {
    // Its own opacity, under the use's.
    let (_, opacity) =
        one(&format!("<symbol id='s' opacity='.5' viewBox='0 0 10 10'>{RECT}/></symbol><use href='#s' opacity='.5'/>"));
    assert!((opacity - 0.25).abs() < 1e-6, "{opacity}");
    // A percentage within it is of its own box, or of its viewport where it has none.
    let (shape, _) = one(
        "<symbol id='s' viewBox='0 0 40 40'><rect width='4%' height='4%'/></symbol><use href='#s' width='40' height='40'/>",
    );
    assert_eq!(shape.path, Path::rectangle(0.0, 0.0, 1.6, 1.6).expect("a rectangle"));
    let (shape, _) =
        one("<symbol id='s'><rect width='10%' height='50%'/></symbol><use href='#s' width='40' height='20'/>");
    assert_eq!(shape.path, Path::rectangle(0.0, 0.0, 4.0, 10.0).expect("a rectangle"));
    // One said outside and handed in was of the viewport outside, and is named where the two differ.
    let handed = "<g stroke='red' stroke-width='1%'><use href='#s' width='40' height='40'/></g>";
    let symbol = "<symbol id='s' viewBox='0 0 40 40'><rect x='10' y='10' width='10' height='10'/></symbol>";
    assert_eq!(named(&format!("{symbol}{handed}")), ["a percentage of a stroke handed into a symbol's box"]);
    one(&format!("{symbol}{}", handed.replace("1%", "4")));

    // It is cut to its viewport, box or none, and it is named where what it draws reaches past.
    let cut = |symbol: &str, using: &str| named(&format!("<symbol id='s' {symbol}</symbol><use href='#s' {using}/>"));
    let cutting = ["the cutting of a symbol to its box"];
    assert_eq!(cut("><circle r='5'/>", "x='10' y='10' width='20' height='20'"), cutting, "no box: cut at its origin");
    assert_eq!(cut("overflow='visible'><circle r='5'/>", "width='20' height='20'"), [] as [&str; 0], "not cut");
    assert_eq!(cut("><circle cx='10' cy='10' r='5'/>", "x='10' y='10' width='20' height='20'"), [] as [&str; 0]);
    assert_eq!(cut("><rect width='9' height='9'/>", ""), [] as [&str; 0], "the viewport it is in, whole");
    // A box sliced into a narrower viewport is cut to the viewport, within the box or not.
    let sliced = "viewBox='0 0 20 10' preserveAspectRatio='xMidYMid slice'><rect width='20' height='10'/>";
    assert_eq!(cut(sliced, "width='10' height='10'"), cutting);
    let met = "viewBox='0 0 20 10'><rect y='-2' width='20' height='14'/>";
    assert_eq!(cut(met, "width='20' height='20'"), [] as [&str; 0], "a box met is drawn within its viewport");
    // A stroke reaches out by its mitres and square caps, not only half its width: each of these reaches past its box
    // (the mitre's tip to 0.3 above it, the cap's corner to 0.21), where half the width alone stays within.
    let mitred = "viewBox='0 0 10 10'><path d='M1 9L5 .8L9 9' fill='none' stroke='red'";
    assert_eq!(cut(&format!("{mitred}/>"), "width='10' height='10'"), cutting);
    assert_eq!(cut(&format!("{mitred} stroke-linejoin='round'/>"), "width='10' height='10'"), [] as [&str; 0]);
    let capped = "viewBox='0 0 10 10'><path d='M1.2 1.2L8.8 8.8' stroke='red' stroke-width='2'";
    assert_eq!(cut(&format!("{capped} stroke-linecap='square'/>"), "width='10' height='10'"), cutting);
    assert_eq!(cut(&format!("{capped}/>"), "width='10' height='10'"), [] as [&str; 0]);
}

#[test]
fn a_sheet_is_read_in_work_its_own_length_bounds() {
    // Every selector is counted against the limit on rules, those not read among them.
    let unread = format!("<style>{}{{fill:red}}</style>", vec!["a b"; 100_001].join(","));
    let error = read_drawing(file(&unread).as_bytes(), LINEAR, &SvgLimits::DEFAULT).expect_err("a refusal");
    assert!(error.to_string().contains("style rules"), "{error}");
    let mixed = format!("<style>{}{{fill:red}}</style>", ["a b", "rect", "g c"].repeat(3).join(","));
    let error = read_drawing(file(&mixed).as_bytes(), LINEAR, &SvgLimits { rules: 8, ..SvgLimits::DEFAULT });
    assert!(error.expect_err("a refusal").to_string().contains("style rules"));
    read_drawing(file(&mixed).as_bytes(), LINEAR, &SvgLimits { rules: 9, ..SvgLimits::DEFAULT }).expect("nine");

    // Whether a block says anything is asked once, however many selectors not read share it, and that is counted as
    // read: its length, and 16 for each of its declarations. The outermost element's attributes are read once more as
    // it is drawn, 16 bytes each and their values: 38 here.
    let block = "x;".repeat(500_000) + "fill: red";
    let limits = |text| SvgLimits { text, ..SvgLimits::DEFAULT };
    for selectors in [1, 4_000] {
        let sheet = format!("<style>{}{{{block}}}</style>", vec!["g > rect"; selectors].join(","));
        let exact = block.len() as u64 + 16 * 500_001 + 38;
        let svg = read_drawing(file(&sheet).as_bytes(), LINEAR, &limits(exact)).expect("read in its own length");
        assert_eq!(svg.left_out[0].what, "a style rule of a kind not read here");
        let error = read_drawing(file(&sheet).as_bytes(), LINEAR, &limits(exact - 1)).expect_err("a refusal");
        assert!(error.to_string().contains("bytes of text read"), "{selectors}: {error}");
    }
    // A block that says nothing (no declaration, or one that draws nothing) is no rule left out.
    for quiet in ["x;".repeat(1_000), "font-size: 9px; --a: 1".to_owned(), String::new()] {
        let sheet = format!("<style>{}{{{quiet}}}</style>", vec!["g > rect"; 4_000].join(","));
        assert_eq!(named(&sheet), [] as [&str; 0]);
    }
    // A list with a stray `;` is no list, and CSS drops the rule whole.
    assert_eq!(
        one(&format!("<style>rect{{}}; rect, g{{fill:red}}</style>{RECT}/>")).0.fill.expect("a fill").colour,
        Rgba::BLACK
    );
}

#[test]
fn every_prefix_of_a_file_is_refused_or_read_as_the_whole() {
    let mut files: Vec<String> = [
        include_str!("../../fuzz/corpus/svg/paths.svg"),
        include_str!("../../fuzz/corpus/svg/shapes.svg"),
        include_str!("../../fuzz/corpus/svg/styles.svg"),
        include_str!("../../fuzz/corpus/svg/uses.svg"),
    ]
    .map(str::to_owned)
    .to_vec();
    files.push(format!(
        "<?xml version='1.0'?>\n<!-- a note -->\n{}\n<!-- after -->\n",
        file(&format!("<style>rect{{fill:red}}</style>{RECT}/><![CDATA[ x ]]>"))
    ));
    for whole in &files {
        let all = read_drawing(whole.as_bytes(), LINEAR, &SvgLimits::DEFAULT).expect("the whole");
        for end in (0..whole.len()).filter(|end| whole.is_char_boundary(*end)) {
            if let Ok(part) = read_drawing(&whole.as_bytes()[..end], LINEAR, &SvgLimits::DEFAULT) {
                assert_eq!(part, all, "{:?}", &whole[..end]);
            }
        }
    }
}

#[test]
fn a_number_past_what_a_number_holds_is_named_and_never_held_to_a_range() {
    for (attribute, name) in [
        ("fill-opacity='1e309'", "fill-opacity"),
        ("opacity='-1e999'", "opacity"),
        ("stroke='red' stroke-width='inf'", "stroke-width"),
        ("stroke='red' stroke-opacity='NaN'", "stroke-opacity"),
        ("fill='rgb(1e309 0 0)'", "fill"),
        ("fill='rgba(0 0 0 / 1e309)'", "fill"),
        ("fill='hsl(0 1e309% 50%)'", "fill"),
        ("stroke='red' stroke-miterlimit='1e309'", "stroke-miterlimit"),
        ("stroke='red' stroke-dashoffset='-1e309'", "stroke-dashoffset"),
        ("stroke='red' stroke-dasharray='1 1e309'", "stroke-dasharray"),
    ] {
        let body = format!("{RECT} {attribute}/>");
        assert_eq!(named(&body), [format!("a value of {name} that cannot be read")], "{body}");
    }
    // Within what a number holds and past the range, a fraction is held to it, as CSS has it.
    let (shape, opacity) = one(&format!("{RECT} opacity='1e300' fill-opacity='-1e300'/>"));
    assert_eq!((opacity, shape.fill.expect("a fill").colour.a), (1.0, 0.0));
}

#[test]
fn what_else_may_change_a_picture_is_named_and_its_picture_refused() {
    let style_not_read = "a style element of other names, or within an element not read";
    for (text, what) in [
        (
            format!(
                "<?xml version='1.0'?><?xml-stylesheet type='text/css' href='a.css'?>{}",
                file(&format!("{RECT}/>"))
            ),
            "a style sheet in another file",
        ),
        (file(&format!("{RECT} rx='1em'/>")), "part of a rect whose numbers cannot be read"),
        (file(&format!("{RECT} rx='-5' ry='4'/>")), "part of a rect whose numbers cannot be read"),
        (
            file(&format!("<symbol id='s' transform='scale(2)'>{RECT}/></symbol><use href='#s'/>")),
            "a transform of a symbol",
        ),
        (file(&format!("{RECT} display='none' style='display:var(--d)'/>")), "a value of display that cannot be read"),
        (file(&format!("{RECT} display='sometimes'/>")), "a value of display that cannot be read"),
        (file(&format!("{RECT} display='contents'/>")), "a value of display that cannot be read"),
        (file(&format!("<metadata><style>rect{{fill:red}}</style></metadata>{RECT}/>")), style_not_read),
        (file(&format!("<desc><x:style xmlns:x='u'/></desc>{RECT}/>")), style_not_read),
        (
            file(&format!("<style xmlns='http://www.w3.org/1999/xhtml'>rect{{fill:red}}</style>{RECT}/>")),
            style_not_read,
        ),
        (
            file(&format!("<style>rect{{fill:red; g{{fill:blue}}}}</style>{RECT}/>")),
            "a style rule of a kind not read here",
        ),
        (file(&format!("<style>.1a{{fill:red}}</style>{RECT} class='1a'/>")), "a style rule of a kind not read here"),
        (file(&format!("<style>#-1{{fill:red}}</style>{RECT} id='-1'/>")), "a style rule of a kind not read here"),
    ] {
        let svg = read_drawing(text.as_bytes(), LINEAR, &SvgLimits::DEFAULT).unwrap_or_else(|e| panic!("{e}: {text}"));
        assert!(svg.left_out.iter().any(|left| left.what == what && left.drawn), "{text}: {:?}", svg.left_out);
        let refused = read(text.as_bytes(), &ReadOptions::default()).expect_err("a refusal");
        assert!(matches!(refused, ReadError::LeftOut { .. }), "{refused}");
    }
}

#[test]
fn what_svg_draws_of_these_is_what_is_drawn() {
    let path = |body: &str| shapes(&svg(body)).into_iter().map(|(shape, _)| shape.path).collect::<Vec<_>>();
    let rounded = path(&format!("{RECT} rx='4' ry='4'/>"));
    // A radius below 0, or one that cannot be read, is as if not said: the other is taken, or none.
    assert_eq!(path(&format!("{RECT} rx='-5' ry='4'/>")), rounded);
    assert_eq!(path(&format!("{RECT} rx='1em'/>")), path(&format!("{RECT}/>")));
    // `auto` is not said, of a rectangle or an ellipse.
    assert_eq!(one(&format!("{RECT} rx='auto' ry='4'/>")).0.path, rounded[0]);
    let circle = one("<circle cx='5' cy='5' r='4'/>").0.path;
    assert_eq!(one("<ellipse cx='5' cy='5' rx='AUTO' ry='4'/>").0.path, circle);
    // A value of display not read is as if not there; every value CSS has but none shows the shape.
    assert_eq!(path(&format!("{RECT} display='none' style='display:var(--d)'/>")), []);
    assert_eq!(path(&format!("{RECT} display='sometimes'/>")).len(), 1);
    for shown in ["inline", "BLOCK", "inline flow-root", "list-item", "inherit", "initial"] {
        one(&format!("<g display='{shown}'>{RECT} style='display:{shown}'/></g>"));
    }
    // `display` does not apply to a symbol: one hidden is drawn where it is used.
    one(&format!("<symbol id='s' display='none'>{RECT}/></symbol><use href='#s'/>"));
}

#[test]
fn a_style_sheet_is_read_as_css_reads_it() {
    let fill = |body: &str| one(body).0.fill.expect("a fill").colour;
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    // A `}` or a `;` in a string ends nothing.
    let (shape, _) = one(&format!("<style>rect{{font-family:\"a}}b\";fill:red}} rect{{stroke:red}}</style>{RECT}/>"));
    assert_eq!((shape.fill.expect("a fill").colour, shape.stroke.is_some()), (red, true));
    assert_eq!(fill(&format!("<style>rect{{font-family:'x;fill:red'}}</style>{RECT}/>")), Rgba::BLACK);
    assert_eq!(fill(&format!("<style>rect{{font-family:'/*'; fill:red}}</style>{RECT}/>")), red);
    // A comment or a block left open ends with its sheet, and is named.
    for open in ["/* a", "g{fill:blue"] {
        let svg = svg(&format!("<style>{open}</style><style>rect{{fill:red}}</style>{RECT}/>"));
        let Item::Shape(shape) = &svg.drawing.items[0] else { panic!("a shape") };
        assert_eq!(shape.fill.expect("a fill").colour, red, "{open}");
        assert_eq!(svg.left_out[0].what, "a style sheet or style left open, or with text that makes no rule", "{open}");
    }
    // A sheet in two parts, a section of plain text among them, is one sheet.
    assert_eq!(fill(&format!("<style>rect{{fill:<![CDATA[red}}]]></style>{RECT}/>")), red);
    // A rule of several classes is for an element that has them all, in whatever order each says them, once or again.
    for (asked, has, is) in [
        (".z.a", "a z", red),
        (".a.z", "z q a", red),
        (".b.a.b", "c b a", red),
        (".a.a", "a", red),
        (".a.b", "a", Rgba::BLACK),
        (".b.c", "a b", Rgba::BLACK),
    ] {
        assert_eq!(fill(&format!("<style>{asked}{{fill:red}}</style>{RECT} class='{has}'/>")), is, "{asked} of {has}");
    }
    // Names CSS allows are read, a hyphen or a line first, or a letter of any script.
    for name in ["-a", "_a", "--a", "\u{e9}t\u{e9}", "a1"] {
        assert_eq!(fill(&format!("<style>.{name}{{fill:red}}</style>{RECT} class='{name}'/>")), red, "{name}");
        assert_eq!(fill(&format!("<style>#{name}{{fill:red}}</style>{RECT} id='{name}'/>")), red, "{name}");
    }
    // And one CSS does not allow is no selector: its rule is not read, and is named.
    for name in ["1a", "-1", "-"] {
        let svg = svg(&format!("<style>.{name}{{fill:red}}</style>{RECT} class='{name}'/>"));
        let Item::Shape(shape) = &svg.drawing.items[0] else { panic!("a shape") };
        assert_eq!(shape.fill.expect("a fill").colour, Rgba::BLACK, "{name}");
        assert_eq!(svg.left_out[0].what, "a style rule of a kind not read here", "{name}");
    }
}
