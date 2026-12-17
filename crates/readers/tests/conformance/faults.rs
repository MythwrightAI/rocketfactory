//! The comparison held to what it is for: planted faults it must find, each tolerance held by one just past it, right
//! drawings a little off it must let by, and the `sampling` conditions, which must refuse a wrong colour.

use crate::manifest;
use crate::outcomes;
use crate::pictures::{self, Picture, drawn};
use crate::rule::{EDGE, FLAT, Figures, compare, sampling};

const STAR: &str = "M100 20L150 180L20 80H180L50 180Z";

fn star(colour: &str, width: &str, opacity: &str) -> String {
    format!("<path d='{STAR}' fill='none' stroke='{colour}' stroke-width='{width}' stroke-opacity='{opacity}'/>")
}

/// Shapes drawn right, which a little shift must not fail (the council's seven).
const RIGHTS: [&str; 7] = [
    "<circle cx='100' cy='100' r='80' fill='green'/>",
    "<ellipse cx='100' cy='100' rx='80' ry='50' fill='none' stroke='green' stroke-width='10'/>",
    "<path d='M100 20L150 180L20 80H180L50 180Z' fill='green'/>",
    "<circle cx='100' cy='100' r='90' fill='yellow'/><circle cx='100' cy='100' r='70' fill='green'/>",
    "<rect x='-9' y='-9' width='220' height='220' fill='#ccf'/><path d='M100 20L150 180L20 80H180L50 180Z' fill='green' \
     stroke='red' stroke-width='3'/>",
    "<path d='M100 20L150 180L20 80H180L50 180Z' fill='none' stroke='black'/>",
    "<g fill-opacity='.5'><circle cx='80' cy='80' r='50' fill='red'/><circle cx='120' cy='80' r='50' fill='blue'/>\
     <circle cx='80' cy='120' r='50' fill='lime'/><circle cx='120' cy='120' r='50'/></g>",
];

#[test]
fn the_comparison_lets_by_what_is_right() {
    for body in RIGHTS {
        let right = drawn(body, 0.0);
        for shift in [0.05, 0.15] {
            let figures = compare(&drawn(body, shift), &right);
            assert!(figures.passes(), "{body} moved {shift} px fails: {figures}");
        }
    }
}

/// A thin white line on black, and the same with one of its pixels red.
fn red_pixel() -> (Picture, Picture) {
    let lined =
        drawn("<rect width='200' height='200'/><rect x='20' y='100' width='160' height='.66667' fill='white'/>", 0.0);
    let mut red = lined.clone();
    let at = (0..lined.pixels.len()).find(|&at| at % 300 == 150 && lined.pixels[at][0] > 100).expect("the line");
    red.pixels[at] = [255, 0, 0, 255];
    (red, lined)
}

/// Each wrong drawing, and the right one it is compared with.
fn wrongs() -> Vec<(&'static str, Picture, Picture)> {
    let base = "<circle cx='60' cy='60' r='30' fill='green'/>";
    let green = |c: &str| format!("<rect x='20' y='20' width='160' height='160' fill='{c}'/>");
    let pair = |what, wrong: String, right: String| (what, drawn(&wrong, 0.0), drawn(&right, 0.0));
    let (red, lined) = red_pixel();
    vec![
        pair("a flat fill 9 off, which holds the 8", green("#008900"), green("#008000")),
        pair("a flat fill 24 off", green("#189800"), green("#008000")),
        pair("a hairline #303030 for black, which holds the 40", star("#303030", "1", "1"), star("black", "1", "1")),
        pair(
            "a diagonal line 1 wide missing",
            base.into(),
            format!("{base}<path d='M100 100L180 180' stroke='black'/>"),
        ),
        pair("a black dot of r 1 missing", base.into(), format!("{base}<circle cx='150' cy='150' r='1'/>")),
        pair("a #999 box 12 wide missing", base.into(), format!("{base}<path d='M150 150h12v12h-12z' fill='#999'/>")),
        pair(
            "a white box on nothing missing",
            base.into(),
            format!("{base}<path d='M150 150h12v12h-12z' fill='white'/>"),
        ),
        pair("everything moved 2 px", format!("<g transform='translate(1.3334 0)'>{base}</g>"), base.into()),
        pair(
            "a round cap for a square, width 8",
            "<path d='M40 100H160' stroke='green' stroke-width='8' stroke-linecap='round'/>".into(),
            "<path d='M40 100H160' stroke='green' stroke-width='8' stroke-linecap='square'/>".into(),
        ),
        ("one pixel of a thin white line on black, red", red, lined),
    ]
}

#[test]
fn the_comparison_finds_what_it_is_for() {
    for (what, wrong, right) in wrongs() {
        let figures = compare(&wrong, &right);
        assert!(!figures.passes(), "{what} was let by with the tolerances {FLAT} and {EDGE}");
    }
}

/// Each ceiling is held by a fault just past it: raised to the fault's distance, the fault would pass.
#[test]
fn each_tolerance_is_held_by_a_fault_just_past_it() {
    let worst = |f: &Figures| f.worst[0].max(f.worst[1]);
    let all = wrongs();
    let fill = compare(&all[0].1, &all[0].2);
    assert_eq!(worst(&fill), u32::from(FLAT) + 1, "the flat fill is one step past the 8: {fill}");
    let hair = compare(&all[2].1, &all[2].2);
    assert!(!hair.passes() && worst(&hair) <= 48, "the #303030 hairline fails, at most 48 off: {hair}");
}

#[test]
fn sampling_admits_a_hairline_moved_and_refuses_a_wrong_colour() {
    let right = drawn(&star("black", "1", "1"), 0.0);
    let mut failed = 0;
    for shift in [0.2, 0.3, 0.5] {
        let moved = drawn(&star("black", "1", "1"), shift);
        if !compare(&moved, &right).passes() {
            failed += 1;
            assert_eq!(sampling(&moved, &right), Ok(()), "a right hairline moved {shift} px is sampling");
        }
    }
    assert!(failed > 0, "no moved hairline failed, so sampling was asked nothing");
    let grey = drawn(&star("#303030", "1", "1"), 0.0);
    assert!(sampling(&grey, &right).is_err(), "a hairline #303030 for black is no sampling difference");
    let (red, lined) = red_pixel();
    assert!(sampling(&red, &lined).is_err(), "a red pixel on a white line is no sampling difference");
    // On flat ground, a pixel far along the line two near colours make, which the whole line holds and the segment does
    // not: refused for being on flat ground alone.
    let ground = Picture {
        width: 5,
        height: 5,
        pixels: (0..25).map(|at| if at % 2 == 0 { [0, 128, 0, 255] } else { [0, 136, 0, 255] }).collect(),
    };
    let mut off = ground.clone();
    off.pixels[12] = [0, 160, 0, 255];
    assert!(!compare(&off, &ground).passes(), "24 past the two near colours fails");
    assert!(sampling(&off, &ground).is_err(), "a failing pixel on flat ground is no sampling difference");
}

/// Three files of the suite drawn as their references: a dot erased, a pixel made red and the whole moved 2 px in
/// each reference must each fail, so resvg's own antialiasing is in the test.
#[test]
fn faults_planted_in_the_suites_own_references_are_found() {
    let pinned = outcomes::pinned();
    let mut planted = 0;
    for entry in manifest::entries() {
        if planted == 3 {
            break;
        }
        if entry.own_size() || !pinned.iter().any(|p| p.name == entry.name && p.outcome == "drawn") {
            continue;
        }
        let (png, width, height) = entry.reference.expect("a drawn file has its reference");
        let reference = pictures::reference(png, width, height);
        let w = reference.width;
        // A spot of five opaque pixels, where a dot erased shows; a file with none is passed over.
        let Some(opaque) = (w + 1..reference.pixels.len() - w - 1)
            .find(|&at| [at - w - 1, at - w, at, at + 1, at + w].iter().all(|&n| reference.pixels[n][3] == 255))
        else {
            continue;
        };
        planted += 1;
        let read = pictures::read(entry.svg).expect("read");
        let ours = pictures::ours(&read, width, height, 0.0).expect("drawn");
        assert!(compare(&ours, &reference).passes(), "{} is drawn as its reference", entry.name);
        let mut dot = reference.clone();
        for at in [opaque, opaque + 1, opaque + w, opaque + w + 1] {
            dot.pixels[at] = [0; 4];
        }
        let mut red = reference.clone();
        let on_frame = (0..5).map(|y| y * w + w / 2).max_by_key(|&at| reference.pixels[at][3]).expect("a column");
        red.pixels[on_frame] =
            if reference.pixels[on_frame] == [255, 0, 0, 255] { [0, 0, 255, 255] } else { [255, 0, 0, 255] };
        let mut moved = reference.clone();
        for y in 0..reference.height {
            for x in 0..w {
                moved.pixels[y * w + x] = if x < 2 { [0; 4] } else { reference.pixels[y * w + x - 2] };
            }
        }
        for (what, fault) in [("a dot erased", dot), ("a pixel red", red), ("moved 2 px", moved)] {
            assert!(!compare(&ours, &fault).passes(), "{}: {what} in its reference was let by", entry.name);
        }
    }
    assert_eq!(planted, 3, "three files of the suite drawn as their references, each with an opaque spot");
}
