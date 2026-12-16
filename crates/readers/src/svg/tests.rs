//! What the reader keeps, charged to the byte: each kind of thing it keeps costs exactly its blocks, each with what the
//! allocator may round it up to, an empty one too, and each list's room as it grows. Two files that differ by one thing
//! differ in what is charged by exactly that thing's blocks.

use rocketfactory_timeline::BLOCK;
use rocketfactory_vector::{Contour, Item, Segment, quarter_cubics};

use super::draw::Work;
use super::sheet::{By, Rule};
use super::{Element, LeftOut, SvgLimits, read_kept};
use rocketfactory_colour::WorkingSpace;

fn file(body: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' width='200' height='100'>{body}</svg>")
}

/// The bytes charged for a body, read under the default limits.
fn kept(body: &str) -> u64 {
    let text = file(body);
    read_kept(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits::DEFAULT)
        .unwrap_or_else(|why| panic!("{why}: {body}"))
        .1
}

/// A block of `count` things of `T`.
fn blocks<T>(count: usize) -> u64 {
    (count * size_of::<T>() + BLOCK) as u64
}

/// The rooms a list of `T` grows through to hold `count`, one at a time: four, then twice the last.
fn rooms<T>(count: usize) -> u64 {
    let (mut room, mut all) = (0, 0);
    while room < count {
        room = (2 * room).max(4);
        all += blocks::<T>(room);
    }
    all
}

#[test]
fn an_attribute_kept_is_charged_where_it_is_read_and_where_it_is_kept_an_empty_one_too() {
    // Read from the file, kept by its element, and kept again as an id: three blocks of its bytes.
    assert_eq!(kept("<g id='abc'/>") - kept("<g id=''/>"), 9);
    // An empty one is three blocks all the same, with the room of the element's list of attributes and of the ids.
    let empty = 3 * BLOCK as u64 + blocks::<(&str, String)>(4) + blocks::<(String, u32)>(4);
    assert_eq!(kept("<g id=''/>") - kept("<g/>"), empty);
    // An attribute no reader keeps is read and let go: its block, and no more.
    assert_eq!(kept("<g data-id='abc'/>") - kept("<g/>"), (3 + BLOCK) as u64);
}

#[test]
fn an_element_is_charged_its_place_and_each_list_as_it_grows() {
    let groups = |n: usize| kept(&"<g/>".repeat(n));
    // Drawn, each is a copy of its painting's dashes and the two lists of the rules near it, all empty.
    let each = 3 * BLOCK as u64;
    assert_eq!(groups(3) - groups(2), each);
    // The fourth is the fifth element, past the room of four: the list of elements grows to eight.
    assert_eq!(groups(4) - groups(3), each + blocks::<Element>(8));
    // The fifth is the outermost's fifth child, and its drawing's fifth item.
    assert_eq!(groups(5) - groups(4), each + blocks::<u32>(8) + blocks::<Item>(8));
}

#[test]
fn a_path_is_charged_the_rooms_its_builder_takes() {
    // Data of one length, so its text costs the same: five segments take a room of eight where four took four.
    let path = |data: &str| kept(&format!("<path d='{data}'/>"));
    assert_eq!(path("M0 0h1h1h1h1h1") - path("M0 0h1h1h1h1  "), blocks::<Segment>(8));
    // An arc is counted at the most it may be drawn in: five quarters of its circle.
    let arc = 5 * quarter_cubics(5.0);
    assert_eq!(path("M0 0A5 5 0 0 1 10 0") - path("M0 0L10 0          "), rooms::<Segment>(arc) - rooms::<Segment>(1));
    // A circle is four quarters, each as many cubics as its radius asks.
    let circle = |r: &str| kept(&format!("<circle r='{r}'/>"));
    let (large, small) = (4 * quarter_cubics(1e6), 4 * quarter_cubics(1.0));
    assert!(large > small);
    assert_eq!(circle("1000000") - circle("0000001"), rooms::<Segment>(large) - rooms::<Segment>(small));
    // Each contour put down is a place in the list of them, and a move begins another, with a list of its own: five
    // contours (four moves and the end) grow the list of them to eight, and the fourth move's segment has a room of four.
    let more = rooms::<Contour>(5) - rooms::<Contour>(4) + blocks::<Segment>(4);
    assert_eq!(path("M0 0h1M0 0h1M0 0h1M0 0h1") - path("M0 0h1M0 0h1M0 0h1h1h1h1"), more);
}

#[test]
fn a_sheet_is_charged_its_text_its_rules_their_classes_and_their_index() {
    // Sheets of one length: five rules where there were four grow the lists of rules and of their classes to rooms of
    // eight, beside those of four they had, and the index by one.
    let sheet = |rules: &str| kept(&format!("<style>{rules}</style>"));
    let five = sheet(".a{}.b{}.c{}.d{}.e{}");
    let four = sheet(".a{}.b{}.c{}.d{}    ");
    assert_eq!(
        five - four,
        rooms::<Rule>(5) - rooms::<Rule>(4) + rooms::<(u32, u32)>(5) - rooms::<(u32, u32)>(4)
            + size_of::<(By, u32)>() as u64
    );
}

#[test]
fn a_list_of_dashes_is_charged_where_it_is_made_and_each_time_it_is_copied() {
    let dashed = |dashes: &str| kept(&format!("<path d='M0 0h9' stroke='red' stroke-dasharray='{dashes}'/>"));
    // Made as five where it was four, it grows to a room of eight beside its room of four; the pen's copy is one length
    // more.
    assert_eq!(dashed("1 2 3 4 5") - dashed("1 2 3 4  "), rooms::<f64>(5) - rooms::<f64>(4) + 8);
    // Handed down, each shape within copies its painting, and its pen copies that. Beside them a path is its data read
    // and kept, its list of attributes, the two lists of the rules near it, and its own two lists.
    let within =
        |n: usize| kept(&format!("<g stroke='red' stroke-dasharray='1 2'>{}</g>", "<path d='M0 0h9'/>".repeat(n)));
    let path = 2 * (6 + BLOCK) as u64 + blocks::<(&str, String)>(4) + 2 * BLOCK as u64;
    assert_eq!(within(2) - within(1), 2 * blocks::<f64>(2) + path + rooms::<Segment>(1) + rooms::<Contour>(2));
}

#[test]
fn what_is_left_out_is_charged_once_a_kind() {
    // An attribute not read is kept by its element by name; named the first time, its words are kept once.
    let named = "the attribute foo";
    let first = blocks::<String>(4) + (3 + BLOCK) as u64 + (named.len() + BLOCK) as u64;
    let book = blocks::<LeftOut>(4) + blocks::<u16>(4);
    assert_eq!(kept("<g foo='1'/>") - kept("<g role='1'/>"), first + book);
    // Named again, it is counted and nothing more is kept of it but its element's own name of it.
    assert_eq!(
        kept("<g foo='1'/><g foo='1'/>") - kept("<g foo='1'/><g role='1'/>"),
        blocks::<String>(4) + (3 + BLOCK) as u64
    );
}

#[test]
fn what_is_kept_is_held_to_its_most_before_it_is_made() {
    let body = "<style>.a{fill:red}</style><g class='a'><path d='M0 0h1v1z' stroke='red' stroke-dasharray='1 2'/></g>";
    let all = kept(body);
    let text = file(body);
    let read = |most: u64| {
        read_kept(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits { kept: most, ..SvgLimits::DEFAULT })
    };
    assert_eq!(read(all).expect("read at its own charge").1, all);
    let refused = read(all - 1).expect_err("a refusal").to_string();
    assert!(refused.contains("bytes of what is kept"), "{refused}");
}

#[test]
fn a_text_and_a_sheet_are_charged_as_read_as_gathered_and_as_kept_without_comments() {
    let ten = "x".repeat(10);
    // A second sheet of ten is read, gathered in the room the first left, and read by itself into the rules' text, which
    // grows to hold both.
    let one = kept(&format!("<style>{ten}</style>"));
    let two = kept(&format!("<style>{ten}</style><style>{ten}</style>"));
    assert_eq!(two - one, (10 + BLOCK) as u64 + (20 + BLOCK) as u64);
    // A sheet ten bytes longer is ten more where it is read, where it is gathered and in the rules' text.
    assert_eq!(kept(&format!("<style>{ten}{ten}</style>")) - one, 3 * 10);
    // A style of its own is its value read and kept, its element's list of attributes, and its text without comments.
    assert_eq!(
        kept("<g style='fill:red'/>") - kept("<g data-s='fill:red'/>"),
        2 * (8 + BLOCK) as u64 + blocks::<(&str, String)>(4)
    );
    // A section of plain text costs what the same text does.
    assert_eq!(kept("<style><![CDATA[abc]]></style>"), kept("<style>abc</style>"));
}

#[test]
fn the_names_said_and_the_elements_open_are_charged_as_their_lists_grow() {
    // Four prefixes more beside the outermost's one: each value kept, and the list grown to eight.
    let prefixed = kept("<g xmlns:a='u' xmlns:b='u' xmlns:c='u' xmlns:d='u'/>");
    let plain = kept("<g data-a='u' data-b='u' data-c='u' data-d='u'/>");
    assert_eq!(prefixed - plain, 4 * (1 + BLOCK) as u64 + blocks::<(usize, &str, String)>(8));
    // Five open at once where four were: the reader's list of them and the file's both grow to eight.
    let open = kept("<g><g><g><g></g></g></g></g>") - kept("<g><g><g><g/></g></g></g>");
    assert_eq!(open, blocks::<&str>(8) + blocks::<u32>(8));
    // An element's fifth attribute is read, and the reader's list of them grows to eight.
    let five = kept("<g data-a='1' data-b='1' data-c='1' data-d='1' data-e='1'/>");
    let four = kept("<g data-a='1' data-b='1' data-c='1' data-d='1'/>");
    assert_eq!(five - four, (1 + BLOCK) as u64 + blocks::<super::xml::Attribute<'_>>(8));
}

#[test]
fn a_use_a_symbol_and_the_outermost_box_are_charged_their_groups() {
    // A third use is its link read and kept, its painting and the rules near it, and the rectangle it draws again:
    // its painting, its lists, and the list of the one item the use holds.
    let uses =
        |n: usize| kept(&format!("<defs><rect id='r' width='9' height='9'/></defs>{}", "<use href='#r'/>".repeat(n)));
    let use_itself = 2 * (2 + BLOCK) as u64 + blocks::<(&str, String)>(4) + 3 * BLOCK as u64;
    let drawn = 3 * BLOCK as u64 + rooms::<Segment>(3) + rooms::<Contour>(1) + blocks::<Item>(1);
    assert_eq!(uses(3) - uses(2), use_itself + drawn);
    // A symbol's own opacity is a group of its own: its value read and kept, and the list of that one group.
    let symbol =
        |more: &str| kept(&format!("<symbol id='s'{more}><rect width='9' height='9'/></symbol><use href='#s'/>"));
    assert_eq!(symbol(" opacity='.5'") - symbol(" data-o='.5'"), (2 + BLOCK) as u64 + blocks::<Item>(1));
    // The outermost box brought to its size is a group too.
    let boxed = |more: &str| {
        let text = format!("<svg xmlns='http://www.w3.org/2000/svg' width='200' height='100' {more}><g/></svg>");
        read_kept(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits::DEFAULT).expect("read").1
    };
    assert_eq!(boxed("viewBox='0 0 100 50'") - boxed("data-v='0 0 100 50'"), (10 + BLOCK) as u64 + blocks::<Item>(1));
    // A path drawn within a symbol keeps its box while the symbol is asked: a fifth grows the list of them to eight,
    // where in a group it does not.
    let within = |kind: &str, n: usize| {
        let rects = "<rect width='9' height='9'/>".repeat(n);
        kept(&format!("<defs><{kind} id='s'>{rects}</{kind}></defs><use href='#s'/>"))
    };
    let symbol = within("symbol", 5) - within("symbol", 4);
    assert_eq!(symbol - (within("g", 5) - within("g", 4)), blocks::<Option<[rocketfactory_vector::Point; 2]>>(8));
}

#[test]
fn each_shape_is_charged_the_lists_its_path_is_made_in() {
    // A line is a move, a segment and its end, as a rectangle is three sides and one contour: the same rooms.
    assert_eq!(kept("<line x2='9' y2='9'/>"), kept("<rect width='9' height='9'/>"));
    // Points are as path data with the same points: a move, two lines and the end.
    assert_eq!(kept("<polyline points='0,0 1,1 2,2 '/>"), kept("<path d='M0 0L1 1L2 2'/>"));
    // A rectangle's rounded corners are each an arc of five quarters at the most, beside its four sides.
    let corner = 5 * quarter_cubics(1.0);
    let rounded = kept("<rect width='9' height='9' rx='1'/>") - kept("<rect width='9' height='9' role='1'/>");
    assert_eq!(rounded, (1 + BLOCK) as u64 + rooms::<Segment>(4 + 4 * corner) - rooms::<Segment>(3));
}

#[test]
fn a_painting_handed_down_is_copied_and_charged_as_it_is() {
    let dashes = |value: &str| {
        kept(&format!("<g stroke-dasharray='1 2'><path d='M0 0h9' stroke='red' stroke-dasharray='{value}'/></g>"))
    };
    // `inherit` copies the parent's two lengths, `initial` the none it has where nothing is said; and so the pen.
    assert_eq!(dashes("inherit") - dashes("initial"), 2 * (blocks::<f64>(2) - blocks::<f64>(0)));
    // Lengths with their units are read again from the start, in the room the numbers before them took.
    assert_eq!(kept_dashes("1px 2px 3px 4px 5px"), kept_dashes("1 2 3 4 5          "));
}

fn kept_dashes(dashes: &str) -> u64 {
    kept(&format!("<path d='M0 0h9' stroke='red' stroke-dasharray='{dashes}'/>"))
}

/// The work a body is read in, under the default limits.
fn work(body: &str) -> Work {
    let text = file(body);
    read_kept(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits::DEFAULT).unwrap_or_else(|why| panic!("{why}")).2
}

#[test]
fn telling_a_rule_is_for_an_element_compares_no_more_than_its_selector_and_the_elements_classes() {
    let rect = "<rect width='1' height='1' class=";
    for n in [1, 100, 4_000, 16_000] {
        for body in [
            // The council's: a class asked n times, of an element that has it last of n.
            format!("<style>{}{{fill:red}}</style>{rect}'{}a'/>", ".a".repeat(n), "b ".repeat(n)),
            // n classes asked, each one the element has, in the other order.
            format!(
                "<style>{}{{fill:red}}</style>{rect}'{}'/>",
                (0..n).map(|i| format!(".c{i}")).collect::<String>(),
                (0..n).rev().map(|i| format!("c{i} ")).collect::<String>()
            ),
            // One class missing, the last in the order of words.
            format!("<style>.a.z{{fill:red}}</style>{rect}'a {}'/>", "y ".repeat(n)),
        ] {
            let Work { compared, matched, .. } = work(&body);
            // Each byte compared is one of the rule's selector, or of the element's classes, or the step past it.
            assert!(compared > 0 && compared <= matched, "{n}: {compared} compared, {matched} charged");
        }
        // What is charged is the selector, the element's classes and sixteen, for each rule near it.
        let body = format!("<style>{}{{fill:red}}</style>{rect}'{}a'/>", ".a".repeat(n), "b ".repeat(n));
        assert_eq!(work(&body).matched, (2 * n + 2 * n + 1 + 16) as u64);
    }
}

#[test]
fn a_paths_box_is_found_once_however_many_symbols_it_is_in() {
    let d = format!("M0 0{}", (1..=1_000).map(|i| format!("L{} {}", i % 9, i * 7 % 9)).collect::<String>());
    for levels in [0, 1, 10, 60] {
        let mut body = format!("<symbol id='s0' viewBox='0 0 9 9'><path d='{d}'/></symbol>");
        for i in 1..=levels {
            body += &format!("<symbol id='s{i}' viewBox='0 0 9 9'><use href='#s{}'/></symbol>", i - 1);
        }
        body += &format!("<use href='#s{levels}' width='9' height='9'/>");
        let work = work(&body);
        assert_eq!(work.boxed, 1_000, "{levels}");
        // Each symbol's use looks at all beneath it: the path, and a group for each use between.
        assert_eq!(work.looked, ((levels + 1) * (levels + 2) / 2) as u64, "{levels}");
    }
}
