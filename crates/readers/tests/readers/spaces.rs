//! Only CSS's five spaces are trimmed (space, tab, line feed, carriage return, form feed). Any other, U+00A0 or U+2003
//! among them, is part of a name or a value, as CSS and the DOM have it: a class `c` followed by U+00A0 is another class,
//! and a value with one at either end is one that cannot be read. So pasted text is never read as if it were not there.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_readers::svg::{Svg, SvgLimits, read};
use rocketfactory_vector::Item;

const NBSP: char = '\u{a0}';
const EM: char = '\u{2003}';

/// A file of `sheet` (with `attributes` on its `style` element) and one rectangle with `own` attributes.
fn file(sheet: &str, attributes: &str, own: &str) -> Svg {
    let text = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><style {attributes}><![CDATA[{sheet}]]></style>\
         <rect width='9' height='9' {own}/></svg>"
    );
    read(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits::DEFAULT)
        .unwrap_or_else(|error| panic!("{error}: {text}"))
}

/// Whether the rectangle is drawn, whether it is red, and what is named that changes the picture.
fn seen(svg: &Svg) -> (bool, bool, Vec<String>) {
    let shapes: Vec<_> =
        svg.drawing.items.iter().filter_map(|item| if let Item::Shape(s) = item { Some(s) } else { None }).collect();
    let red = shapes.iter().any(|s| s.fill.is_some_and(|fill| fill.colour.r > 0.5 && fill.colour.b < 0.5));
    (!shapes.is_empty(), red, svg.left_out.iter().filter(|left| left.drawn).map(|left| left.what.clone()).collect())
}

fn named(what: &[&str]) -> Vec<String> {
    what.iter().map(|w| (*w).to_owned()).collect()
}

/// The council's rectangle, both ways: `.c` with U+00A0 is not the class `c`, and is the class `c` with U+00A0.
#[test]
fn a_class_with_a_no_break_space_is_another_class_both_ways() {
    let sheet = format!(".c{NBSP}{{display:none}}");
    assert_eq!(seen(&file(&sheet, "", "class='c'")), (true, false, named(&[])), "the rectangle stays, as CSS draws it");
    assert_eq!(seen(&file(&sheet, "", &format!("class='c{NBSP}'"))), (false, false, named(&[])), "the rule is for it");
    let plain = ".c{display:none}";
    assert_eq!(
        seen(&file(plain, "", &format!("class='c{NBSP}'"))),
        (true, false, named(&[])),
        "c and U+00A0 is one class"
    );
    assert_eq!(seen(&file(".c{fill:#f00}", "", &format!("class='c{NBSP}d'"))), (true, false, named(&[])), "one class");
}

/// The council's pasted cases: none is red with nothing named.
#[test]
fn a_no_break_or_em_space_in_a_rule_is_part_of_what_it_is_in() {
    let value = "a value of fill that cannot be read";
    for (sheet, own, wanted) in [
        (format!("rect{{fill:{NBSP}#f00}}"), String::new(), (true, false, named(&[value]))),
        (format!("{NBSP}rect{{fill:#f00}}"), String::new(), (true, false, named(&[]))),
        (format!(".c{NBSP}{{fill:#f00}}"), "class='c'".into(), (true, false, named(&[]))),
        (String::new(), format!("style='fill:red{EM}'"), (true, false, named(&[value]))),
    ] {
        assert_eq!(seen(&file(&sheet, "", &own)), wanted, "{sheet} | {own}");
    }
}

/// `!important` is parted from its value by CSS's spaces alone.
#[test]
fn important_is_parted_by_css_spaces_alone() {
    let value = "a value of fill that cannot be read";
    // Said first, it holds over the rule after it only as important.
    assert_eq!(seen(&file("rect{fill:#f00 !important} rect{fill:#00f}", "", "")), (true, true, named(&[])));
    for sheet in [format!("rect{{fill:#f00{NBSP}!important}}"), format!("rect{{fill:#f00 !{NBSP}important}}")] {
        assert_eq!(seen(&file(&sheet, "", "")), (true, false, named(&[value])), "{sheet}");
    }
}

/// A presentation attribute, a `use`'s address and a sheet's `media` and `type` are trimmed of CSS's spaces alone.
#[test]
fn attributes_are_trimmed_of_css_spaces_alone() {
    let value = "a value of fill that cannot be read";
    assert_eq!(seen(&file("", "", " fill=' #f00\t'")), (true, true, named(&[])), "CSS's spaces are trimmed");
    assert_eq!(seen(&file("", "", &format!("fill='{NBSP}#f00'"))), (true, false, named(&[value])));
    assert!(seen(&file("", "", &format!("display='{NBSP}none'"))).0, "a display that cannot be read hides nothing");
    let sheet = "rect{fill:#f00}";
    let screens = "a style sheet for some screens alone, or not in CSS";
    assert_eq!(seen(&file(sheet, "media=' all '", "")), (true, true, named(&[])), "all, with CSS's spaces");
    for attributes in [format!("media='{NBSP}'"), format!("media='{NBSP}all'"), format!("type='text/css{NBSP}'")] {
        assert_eq!(seen(&file(sheet, &attributes, "")), (true, false, named(&[screens])), "{attributes}");
    }
    let text = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><defs><rect id='r' width='9' height='9'/></defs>\
         <use href='{NBSP}#r'/><use href=' #r '/></svg>"
    );
    let svg = read(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits::DEFAULT).expect("read");
    assert_eq!(svg.drawing.items.len(), 1, "the use with CSS's spaces draws, and the other does not");
    let what: Vec<&str> = svg.left_out.iter().filter(|l| l.drawn).map(|l| l.what.as_str()).collect();
    assert_eq!(what, ["a use of something in another file"]);
}

/// Within a value of its own grammar, path data and a list of points, only CSS's spaces part numbers and commands: one
/// U+00A0 among them ends what is read, and is named.
#[test]
fn a_no_break_space_within_path_data_or_points_ends_what_is_read() {
    for (shape, what) in [
        (format!("<path d='M0 0 L9 0{NBSP}L9 9 Z'/>"), "part of a path whose numbers cannot be read"),
        (format!("<polygon points='0 0 9 0{NBSP}9 9'/>"), "part of a polygon whose numbers cannot be read"),
        ("<path d=' M0 0\tL9 0\nL9 9 Z '/>".to_owned(), ""),
    ] {
        let text = format!("<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>{shape}</svg>");
        let svg = read(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits::DEFAULT).expect("read");
        let named: Vec<&str> = svg.left_out.iter().filter(|l| l.drawn).map(|l| l.what.as_str()).collect();
        let wanted: Vec<&str> = [what].into_iter().filter(|w| !w.is_empty()).collect();
        assert_eq!(named, wanted, "{shape}");
    }
}
