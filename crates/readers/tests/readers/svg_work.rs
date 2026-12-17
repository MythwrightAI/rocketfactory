//! SVG's work held to what is charged for it, counted and not timed: telling which rules are for an element, and whether
//! a symbol stays within its box; and every group a drawing read has held to what a renderer and a writer take.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_readers::ReadOptions;
use rocketfactory_readers::svg::{SvgLimits, picture, read};
use rocketfactory_vector::{Item, MOST_DEPTH};

const LINEAR: WorkingSpace = WorkingSpace::LinearSrgb;

fn file(body: &str) -> String {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"100\">{body}</svg>")
}

/// Read under `limits`, a refusal as its sentence.
fn read_with(text: &str, limits: SvgLimits) -> Result<rocketfactory_readers::svg::Svg, String> {
    read(text.as_bytes(), LINEAR, &limits).map_err(|error| error.to_string())
}

#[test]
fn a_rules_selector_and_an_elements_classes_are_charged_where_one_is_matched_to_the_other() {
    // The council's: one rule asking for a class n times, of an element that has it last of n classes. Telling whether
    // the rule is for it compares no more than the two, and both are charged as read.
    for n in [1, 1_000, 64_000] {
        let body = format!(
            "<style>{}{{fill:red}}</style><rect width='1' height='1' class='{}a'/>",
            ".a".repeat(n),
            "b ".repeat(n)
        );
        // The outermost element's two attributes, 16 bytes each and their values; the rectangle's three; and the rule
        // near it: its block and 16 for its one declaration, its selector, and the element's classes and 16.
        let (selector, classes) = (2 * n as u64, 2 * n as u64 + 1);
        let exact = (16 + 3) * 2 + (16 + 1) * 2 + (16 + classes) + (8 + 16 + selector + classes + 16);
        let svg = read_with(&file(&body), SvgLimits { text: exact, ..SvgLimits::DEFAULT }).expect("read at its charge");
        assert_eq!(svg.left_out, [], "{n}");
        let error =
            read_with(&file(&body), SvgLimits { text: exact - 1, ..SvgLimits::DEFAULT }).expect_err("a refusal");
        assert!(error.contains("bytes of text read"), "{n}: {error}");
    }
    // A style of its own is read at its length and 16, as each attribute, and 16 more for each declaration in it.
    let body = "<rect width='1' height='1' style='fill:red;stroke:blue'/>";
    let exact = (16 + 3) * 2 + (16 + 1) * 2 + (16 + 20) + 16 * 2;
    read_with(&file(body), SvgLimits { text: exact, ..SvgLimits::DEFAULT }).expect("read at its charge");
    let error = read_with(&file(body), SvgLimits { text: exact - 1, ..SvgLimits::DEFAULT }).expect_err("a refusal");
    assert!(error.contains("bytes of text read"), "{error}");
    // Every use of the element is charged again: a thousand uses of the council's 256 KB are past the limit of text read.
    let body = format!(
        "<style>{}{{fill:red}}</style><defs><rect id='r' width='1' height='1' class='{}a'/></defs>{}",
        ".a".repeat(64_000),
        "b ".repeat(64_000),
        "<use href='#r'/>".repeat(1_000)
    );
    assert!(read_with(&file(&body), SvgLimits::DEFAULT).expect_err("a refusal").contains("bytes of text read"));
}

/// How deep groups are nested in `items`.
fn depth(items: &[Item]) -> u64 {
    items.iter().map(|item| if let Item::Group(group) = item { 1 + depth(&group.items) } else { 0 }).max().unwrap_or(0)
}

/// `levels` uses, each of the one before, the first of `last`; each of a symbol of opacity `.9` where `symbols`.
fn chain(root: &str, levels: usize, symbols: bool, last: &str) -> String {
    let mut text = format!("<svg xmlns='http://www.w3.org/2000/svg' width='20' height='20' {root}><defs>{last}</defs>");
    for at in 1..levels {
        let of = at - 1;
        text += &if symbols {
            format!("<symbol id='u{at}' opacity='.9' overflow='visible'><use href='#u{of}'/></symbol>")
        } else {
            format!("<defs><use id='u{at}' href='#u{of}'/></defs>")
        };
    }
    text + &format!("<use href='#u{}'/></svg>", levels - 1)
}

#[test]
fn every_group_a_drawing_read_has_is_one_a_renderer_and_a_writer_take() {
    let (rect, group) = ("<rect id='u0' width='9' height='9'/>", "<g id='u0'/>");
    let mut files = Vec::new();
    for levels in [31, 32, 33, 62, 63, 64] {
        files.push(chain("", levels, true, rect));
    }
    for root in ["", "opacity='.5'", "viewBox='0 0 10 10'"] {
        for levels in [62, 63, 64] {
            files.push(chain(root, levels, false, rect));
            files.push(chain(root, levels, false, group));
        }
        // Groups within groups, the innermost empty, as deep as the file's own nesting allows.
        files.push(format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='20' height='20' {root}>{}<g/>{}</svg>",
            "<g>".repeat(63),
            "</g>".repeat(63)
        ));
    }
    let mut deepest = 0;
    for text in &files {
        match read(text.as_bytes(), LINEAR, &SvgLimits::DEFAULT) {
            Err(error) => assert!(error.to_string().contains("levels of groups"), "{error}"),
            Ok(svg) => {
                let deep = depth(&svg.drawing.items);
                assert!(deep <= MOST_DEPTH, "{deep} deep: {}", &text[..120]);
                deepest = deepest.max(deep);
                let mut written = Vec::new();
                rocketfactory_formats::svg(&svg.drawing, LINEAR, &mut written).expect("written");
                if let Err(error) = picture(text.as_bytes(), &ReadOptions::default()) {
                    assert!(!error.to_string().contains("levels"), "{error}");
                }
            }
        }
    }
    // As deep as a renderer takes is read, and no deeper, whatever the limit says.
    assert_eq!(deepest, MOST_DEPTH);
    let deep = chain("", 33, true, rect);
    let error = read(deep.as_bytes(), LINEAR, &SvgLimits { depth: 1_000, ..SvgLimits::DEFAULT }).expect_err("refused");
    assert!(error.to_string().contains("levels of groups"), "{error}");
}

#[test]
fn a_symbol_within_symbols_is_looked_at_once_for_each_and_counted() {
    // A path in a symbol, used through `levels` symbols, each cut to its box: the use of each looks at all beneath it.
    let d = format!("M0 0{}", (1..=1_000).map(|i| format!("L{} {}", i % 9, i * 7 % 9)).collect::<String>());
    for levels in [0_u64, 1, 10, 60] {
        let mut body = format!("<symbol id='s0' viewBox='0 0 9 9'><path d='{d}'/></symbol>");
        for i in 1..=levels {
            body += &format!("<symbol id='s{i}' viewBox='0 0 9 9'><use href='#s{}'/></symbol>", i - 1);
        }
        body += &format!("<use href='#s{levels}' width='9' height='9'/>");
        let looked = (levels + 1) * (levels + 2) / 2;
        let svg = read_with(&file(&body), SvgLimits { looked, ..SvgLimits::DEFAULT }).expect("read at its count");
        assert_eq!(svg.left_out, [], "{levels}");
        let error =
            read_with(&file(&body), SvgLimits { looked: looked - 1, ..SvgLimits::DEFAULT }).expect_err("refused");
        assert!(error.contains("items looked at"), "{levels}: {error}");
    }
}

#[test]
fn a_symbol_turned_within_a_symbol_turned_back_is_within_its_box() {
    // A square of 14 in a box of 20, turned an eighth about the middle, reaches to within 0.1 of the box; turned back by
    // the symbol it is used in, it is the square again. Neither is cut, and a box of boxes would have named the second.
    let body = "<symbol id='a' viewBox='0 0 20 20'><rect x='3' y='3' width='14' height='14' transform='rotate(45 10 10)'/>\
                </symbol><symbol id='b' viewBox='0 0 20 20'><use href='#a' transform='rotate(-45 10 10)'/></symbol>\
                <use href='#b' width='20' height='20'/>";
    assert_eq!(read_with(&file(body), SvgLimits::DEFAULT).expect("read").left_out, []);
    // Larger, it reaches past the first box, and is named.
    let past = body.replace("x='3' y='3' width='14' height='14'", "x='2' y='2' width='16' height='16'");
    let svg = read_with(&file(&past), SvgLimits::DEFAULT).expect("read");
    assert_eq!(
        svg.left_out.iter().map(|left| left.what.as_str()).collect::<Vec<_>>(),
        ["the cutting of a symbol to its box"]
    );
}

#[test]
fn a_symbol_is_asked_of_the_boxes_of_its_own_paths_alone() {
    // A path drawn before a symbol within a symbol is the outer one's to ask of, not the inner's: neither is cut here.
    let inner = "<symbol id='a'><rect width='5' height='5'/></symbol>";
    let outer = "<symbol id='b' viewBox='0 0 20 20'><rect x='15' y='15' width='4' height='4'/>\
                 <use href='#a' width='10' height='10'/></symbol><use href='#b' width='20' height='20'/>";
    assert_eq!(read_with(&file(&format!("{inner}{outer}")), SvgLimits::DEFAULT).expect("read").left_out, []);
    // What a use lets go of, its box past what a number holds, takes the boxes of its paths with it.
    let huge =
        "<symbol id='h' viewBox='0 0 1e-300 1e-300' overflow='visible'><rect x='-50' width='99' height='9'/></symbol>";
    let body = format!(
        "{huge}<symbol id='s' viewBox='0 0 20 20'><use href='#h' width='1e300' height='1e300'/>\
         <rect width='5' height='5'/></symbol><use href='#s' width='20' height='20'/>"
    );
    let svg = read_with(&file(&body), SvgLimits::DEFAULT).expect("read");
    let named: Vec<&str> = svg.left_out.iter().map(|left| left.what.as_str()).collect();
    assert_eq!(named, ["a transform that cannot be read, and what it is of"]);
}
