//! CSS in a style sheet or a `style` attribute read as CSS reads it, against what the file said: a comment parts words,
//! strings and addresses end nothing, and whatever is cut from the council's cases and put before a rule, that rule is
//! drawn, or something is named, or CSS itself drops it for a reason written here.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_readers::svg::{Svg, SvgLimits, read};
use rocketfactory_vector::Item;

const LEFT_OPEN: &str = "a style sheet or style left open, or with text that makes no rule";

fn drawing(sheet: &str, style: &str) -> Svg {
    let style = style.replace('"', "&quot;");
    let text = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><style><![CDATA[{sheet}]]></style>\
         <rect width='9' height='9' style=\"{style}\"/></svg>"
    );
    read(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits::DEFAULT)
        .unwrap_or_else(|error| panic!("{error}: {text}"))
}

/// Whether the one rectangle is red, and what is named that changes the picture.
fn seen(svg: &Svg) -> (bool, Vec<String>) {
    let red = svg.drawing.items.iter().any(|item| {
        matches!(item, Item::Shape(shape) if shape.fill.is_some_and(|fill| fill.colour.r > 0.5 && fill.colour.b < 0.5))
    });
    (red, svg.left_out.iter().filter(|left| left.drawn).map(|left| left.what.clone()).collect())
}

#[test]
fn a_comment_parts_words_as_css_parts_them() {
    let rule = "a style rule of a kind not read here";
    for (sheet, style, red, named) in [
        // A name of two words is no name, and CSS drops the declaration: the rectangle is black, and rightly so.
        ("rect{fi/**/ll:#f00}", "", false, Vec::<&str>::new()),
        ("", "fi/**/ll:#f00", false, vec![]),
        // A selector of two words is one not read; a value of two words is one that cannot be read.
        ("re/**/ct{fill:#f00}", "", false, vec![rule]),
        ("rect{fill:re/**/d}", "", false, vec!["a value of fill that cannot be read"]),
        ("rect{fill:#f/**/00}", "", false, vec!["a value of fill that cannot be read"]),
        // Where a comment parts nothing, it is as a space.
        ("rect/**/{fill/**/:/**/#f00/**/}", "", true, vec![]),
        ("", "/**/fill/**/:/**/#f00/**/", true, vec![]),
    ] {
        let named: Vec<String> = named.into_iter().map(str::to_owned).collect();
        assert_eq!(seen(&drawing(sheet, style)), (red, named), "{sheet} | {style}");
    }
}

#[test]
fn strings_addresses_and_at_rules_end_nothing_and_a_rule_after_them_is_read() {
    for before in [
        "@font-face{font-family:\"a}b\";src:local(x)}",
        "@charset \"a;b\";",
        "@font-face{font-family:a;src:url(data:font/*;base64,AAAA)}",
        ".none{fill:url(data:image/*;base64,AAAA)}",
        "@font-face{font-family:a;src:url(it's.woff)}",
        ".none{fill:url(it's.png)}",
        ".none{fill:url( it's.png )}",
        ".none{stroke:'}';fill:\"{\"}",
        "@font-face{src:url(\"a)b\")}",
        // An escaped quote ends no string.
        ".none{content:\"a\\\"}\"}",
    ] {
        assert_eq!(seen(&drawing(&format!("{before} rect{{fill:#f00}}"), "")), (true, vec![]), "{before}");
    }
    // In a style of its own too.
    for before in ["font-family:\"a;b\"", "font-family:'}'", "--a:url(x;y)"] {
        assert_eq!(seen(&drawing("", &format!("{before};fill:#f00"))), (true, vec![]), "{before}");
    }
}

#[test]
fn what_is_left_open_or_over_is_named() {
    for (sheet, style) in [
        ("rect{fill:#f00", ""),
        ("rect{fill:#f00} x{", ""),
        ("rect{fill:#f00} \"a", ""),
        ("rect{fill:#f00} /* a", ""),
        ("rect{fill:#f00} x:not(.a", ""),
        ("rect{fill:#f00} left over", ""),
        ("rect{fill:#f00} @charset", ""),
        ("rect{fill:#f00}", "fill:url(a"),
        ("rect{fill:#f00}", "font-family:'a"),
        ("rect{fill:#f00}", "fill:#f00;stroke:rgb(1,2"),
        ("rect{fill:#f00}", "fill:#f00/* a"),
        ("rect{fill:#f00} x{font-family:'a\n}", ""),
        ("rect{fill:#f00} x{a:(]}", ""),
    ] {
        let (red, named) = seen(&drawing(sheet, style));
        assert!(named.iter().any(|what| what == LEFT_OPEN), "{sheet} | {style}: {named:?}");
        // What was read before is drawn: a block left open ends with its sheet, as CSS has it.
        assert!(red || !style.is_empty(), "{sheet} | {style}");
    }
    // Brackets nested past the most the scanner follows are not read whole.
    let deep = format!("x{{a:{}}} rect{{fill:#f00}}", "(".repeat(40) + &")".repeat(40));
    assert!(seen(&drawing(&deep, "")).1.iter().any(|what| what == LEFT_OPEN));
}

/// The council's cases (d624321), each cut at every place.
const CASES: &[&str] = &[
    "@font-face{font-family:\"a}b\";src:local(x)}",
    "@charset \"a;b\";",
    "@font-face{font-family:a;src:url(data:font/*;base64,AAAA)}",
    ".none{fill:url(data:image/*;base64,AAAA)}",
    "@font-face{font-family:a;src:url(it's.woff)}",
    ".none{fill:url(it's.png)}",
    "x{fi/**/ll:#00f}",
    "re/**/ct{fill:#00f}",
    ".no{stroke:'}';fill:\"{\"}",
];

/// Why CSS itself drops the rule after `cut`, where it does; each reason the rule's own, from CSS Syntax.
fn dropped_by_css(cut: &str) -> Option<&'static str> {
    let cut = cut.trim();
    // An at-rule's name with no block of its own and no `;` to end it takes the next block as its own.
    if cut.starts_with('@') && cut[1..].starts_with(|c: char| c.is_ascii_alphabetic()) && !cut.contains('{') {
        return (!cut.ends_with(';')).then_some("an at-rule with no block or end of its own takes the rule's block");
    }
    // A `;` outside every string, address and block before a selector makes the rule's prelude no selector. Told here
    // by quotes and brackets alone, which the council's cases are enough for.
    let (mut quote, mut deep, mut stray) = (None, 0u32, false);
    for c in cut.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '{' | '(' | '[') => deep += 1,
            (None, '}' | ')' | ']') => deep = deep.saturating_sub(1),
            (None, ';') => stray |= deep == 0,
            _ => {}
        }
    }
    if stray {
        return Some("a `;` before the selector, outside every string and block, is no selector");
    }
    None
}

#[test]
fn whatever_is_cut_from_the_councils_cases_the_rule_after_it_is_read_named_or_dropped_as_css_drops_it() {
    let (mut cuts, mut missed, mut dropped) = (0, Vec::new(), Vec::new());
    for case in CASES {
        for at in (0..=case.len()).filter(|at| case.is_char_boundary(*at)) {
            for cut in [&case[..at], &case[at..]] {
                cuts += 1;
                let sheet = format!("{cut} rect{{fill:#f00}}");
                let (red, named) = seen(&drawing(&sheet, ""));
                match dropped_by_css(cut) {
                    _ if red || !named.is_empty() => {}
                    Some(why) => dropped.push(format!("{cut} | {why}")),
                    None => missed.push(sheet),
                }
                // And as a style of its own, the declaration after it.
                let style = format!("{cut};fill:#f00");
                let (red, named) = seen(&drawing("", &style));
                if !(red || !named.is_empty()) {
                    missed.push(format!("style {style}"));
                }
            }
        }
    }
    assert_eq!(missed, [] as [String; 0]);
    let at_rules = dropped.iter().filter(|why| why.contains("at-rule")).count();
    // 586 cuts, each a sheet and a style. Of the sheets, CSS itself drops the rule after 71: six for an at-rule with no
    // block or end of its own, and 65 for a `;` before the selector. Every other is red or named.
    assert_eq!((cuts, dropped.len(), at_rules), (586, 71, 6), "{dropped:#?}");
}

#[test]
fn a_link_to_a_sheet_is_named_and_a_display_css_drops_is_not_taken() {
    let svg = |inner: &str| {
        let text = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>{inner}<rect width='9' height='9'/></svg>"
        );
        read(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits::DEFAULT).expect("read")
    };
    let link = "a link of other names, or within an element not read, which may load a style sheet";
    for inner in [
        "<link xmlns='http://www.w3.org/1999/xhtml' rel='stylesheet' href='a.css'/>",
        "<h:link xmlns:h='http://www.w3.org/1999/xhtml' rel='stylesheet' href='a.css'/>",
        "<metadata><h:link xmlns:h='http://www.w3.org/1999/xhtml' rel='stylesheet' href='a.css'/></metadata>",
    ] {
        assert!(seen(&svg(inner)).1.iter().any(|what| what == link), "{inner}");
    }
    // Two words of one kind are no value of display: as if not said, and named.
    for value in ["block block", "flex grid", "inline block inline", "list-item table", "inline-block flow"] {
        let read = drawing("", &format!("display:none;display:{value}"));
        assert!(read.drawing.items.is_empty(), "{value}");
        assert_eq!(read.left_out[0].what, "a value of display that cannot be read", "{value}");
    }
    for value in ["block flow", "inline flow-root", "list-item block flow", "run-in", "inline-table"] {
        assert_eq!(drawing("", &format!("display:{value}")).drawing.items.len(), 1, "{value}");
    }
}

/// The council's last three of round four (rocketfactory-100). `url(` opens an address only where `url` is a name of its
/// own once its escapes are read: not after `@` or `#`, nor where an escape makes it another name. A rule in a `style`
/// attribute, which CSS passes over and then reads on, is named. A `;` left over after the last rule changes nothing.
#[test]
fn the_start_of_an_address_a_block_in_a_style_and_a_last_semicolon_are_read_as_css_reads_them() {
    // An address holds a quote as any other character; anything else opens a string to the sheet's end.
    for (word, address) in [
        ("url", true),
        ("URL", true),
        ("\\75 rl", true),
        ("\\url", true),
        ("@url", false),
        ("#url", false),
        ("\\;url", false),
        ("\\40url", false),
        ("xurl", false),
        ("urlx", false),
        ("ur\\6c x", false),
        ("1url", false),
    ] {
        let sheet = format!(".x{{a:{word}(it's)}} rect{{fill:#f00}}");
        let wanted = if address { (true, vec![]) } else { (false, vec![LEFT_OPEN.to_owned()]) };
        assert_eq!(seen(&drawing(&sheet, "")), wanted, "{sheet}");
    }
    let rule = "a style rule of a kind not read here".to_owned();
    for style in ["@x{a:b}fill:#f00", "@x{a:b}fill:#f00;", "a{b:c}fill:#f00"] {
        assert_eq!(seen(&drawing("", style)), (false, vec![rule.clone()]), "{style}");
    }
    for sheet in ["rect{fill:#f00};", "rect{fill:#f00} ; ;\n", "rect{fill:#f00};/* a */"] {
        assert_eq!(seen(&drawing(sheet, "")), (true, vec![]), "{sheet:?}");
    }
    assert_eq!(seen(&drawing("rect{fill:#f00};x", "")), (true, vec![LEFT_OPEN.to_owned()]), "what is more is named");
}
