//! The shipped path held beside the gate's: `picture` at its own size, `picture_of` with its budgets on the size drawn,
//! a reference's way through the PNG reader, and what decides an outcome.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::Rect;
use rocketfactory_formats::{Adler32, Crc32};
use rocketfactory_raster::{Format, Stack, composite};
use rocketfactory_readers::svg;
use rocketfactory_vector::Affine;

use crate::manifest;
use crate::outcomes::{self, Outcome};
use crate::pictures::{self, Picture, options};

fn alpha(stack: &Stack, width: u32, height: u32) -> Vec<f32> {
    composite(stack, Rect::new(0, 0, width as i32, height as i32)).expect("composited").iter().map(|p| p.a).collect()
}

/// A file of a fractional size is drawn on a canvas of that size rounded up, unscaled, as before `picture_of` was split
/// out: a rect from 1 to `edge` is covered `edge`'s fraction in its last column, and nothing past it.
#[test]
fn picture_keeps_a_fractional_size_unscaled() {
    for (size, edge, canvas) in [(24.2, 23.2, 25), (10.5, 9.5, 11)] {
        let side = edge - 1.0;
        let file = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='{size}' height='{size}'><rect x='1' y='1' width='{side}' \
             height='{side}'/></svg>"
        );
        let stack = svg::picture(file.as_bytes(), &options()).expect("drawn");
        let a = alpha(&stack, canvas, canvas);
        // A row through the rect's middle.
        let at = |x: usize| a[5 * canvas as usize + x];
        let last = edge as usize;
        let fraction = (edge - f64::from(last as u32)) as f32;
        assert!((at(last) - fraction).abs() < 0.01, "{size}: column {last} covered {}, not {fraction}", at(last));
        assert_eq!((at(0), at(1), at(last - 1), at(last + 1)), (0.0, 1.0, 1.0, 0.0), "{size}: the rect's columns");
        // The same drawing laid by hand on the rounded-up canvas with no scaling, as `picture` drew it before.
        let read = svg::read(file.as_bytes(), WorkingSpace::LinearSrgb, &options().svg).expect("read");
        let mut by_hand = Stack::new(Format::F16, options().tile, options().space).with_limits(options().limits);
        let layer = by_hand.insert(0, "drawing").expect("a layer");
        let rect = Rect::new(0, 0, canvas as i32, canvas as i32);
        read.drawing.render(&mut by_hand, layer, rect, &Affine::IDENTITY).expect("rendered");
        assert_eq!(a, alpha(&by_hand, canvas, canvas), "{size}: picture is the drawing laid unscaled");
    }
}

/// Every file of the suite drawn and of a whole size: `picture` is `picture_of` at its own size through the identity.
#[test]
fn picture_is_picture_of_at_its_own_size() {
    let pinned = outcomes::pinned();
    let mut held = 0;
    for (index, entry) in manifest::entries().iter().enumerate() {
        let drawn = pinned.iter().find(|p| p.name == entry.name).is_some_and(|p| p.outcome != "refused");
        if !drawn || !manifest::drawn_here(index, false) {
            continue;
        }
        let read = svg::read(entry.svg, WorkingSpace::LinearSrgb, &options().svg).expect("a drawn file is read");
        let (w, h) = read.drawing.size;
        if w.fract() != 0.0 || h.fract() != 0.0 || read.left_out.iter().any(|one| one.drawn) {
            continue;
        }
        let (w, h) = (w as u32, h as u32);
        let Ok(shipped) = svg::picture(entry.svg, &options()) else { continue };
        let of = svg::picture_of(&read, &options(), w, h, &Affine::IDENTITY).expect("drawn as picture drew it");
        assert_eq!(alpha(&shipped, w, h), alpha(&of, w, h), "{}: picture and picture_of differ", entry.name);
        held += 1;
    }
    assert!(held > 0, "no drawn file of a whole size was found, so this held nothing");
}

/// `picture_of` refuses as `picture` does, on the size asked for: pixels past the stack's limit, and tiles past the
/// bytes allowed, each told by what it counted.
#[test]
fn picture_of_holds_its_budgets_to_the_size_drawn() {
    let file = "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'><rect width='5' height='5'/></svg>";
    let read = svg::read(file.as_bytes(), WorkingSpace::LinearSrgb, &options().svg).expect("read");
    let small = rocketfactory_readers::ReadOptions { stack_bytes: 1 << 20, ..options() };
    assert!(svg::picture(file.as_bytes(), &small).is_ok(), "ten pixels square fit a mebibyte of tiles");
    let big = Affine { xx: 100.0, yy: 100.0, ..Affine::IDENTITY };
    let tiles = svg::picture_of(&read, &small, 1000, 1000, &big).expect_err("a thousand square passes 1 MiB of tiles");
    assert!(tiles.to_string().contains("bytes of tiles"), "refused for its tiles: {tiles}");
    let side = 1 << 20;
    let pixels = svg::picture_of(&read, &options(), side, side, &big).expect_err("2^40 pixels pass the stack's limit");
    assert!(pixels.to_string().contains(" pixels,"), "refused for its pixels: {pixels}");
}

/// A PNG of 8-bit RGBA, rows unfiltered, deflated as stored blocks.
fn png(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    let mut raw = Vec::new();
    for row in pixels.chunks(width as usize) {
        raw.push(0);
        raw.extend(row.iter().flatten());
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let n = block.len() as u16;
        z.extend(n.to_le_bytes());
        z.extend((!n).to_le_bytes());
        z.extend(*block);
    }
    z.extend(Adler32::new().update(&raw).value().to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    for (kind, body) in [(*b"IHDR", ihdr), (*b"IDAT", z), (*b"IEND", Vec::new())] {
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(&body);
        out.extend(Crc32::new().update(&kind).update(&body).value().to_be_bytes());
    }
    out
}

/// A reference's way through the PNG reader's linear stack and back to 8-bit sRGB, premultiplied, moves no value by
/// more than 1 of 255: every value of each channel, at every alpha step of 17.
#[test]
fn a_reference_comes_back_from_a_stack_within_1() {
    let pixels: Vec<[u8; 4]> =
        (0..16u8).flat_map(|k| (0..=255u8).map(move |v| [v, 255 - v, v / 3 * 2, 17 * k])).collect();
    let back = pictures::reference(&png(256, 16, &pixels), 256, 16);
    for (p, b) in pixels.iter().zip(&back.pixels) {
        let want = [0, 1, 2].map(|c| (f32::from(p[c]) * f32::from(p[3]) / 255.0).round() as u8);
        let want = [want[0], want[1], want[2], p[3]];
        assert!(
            want.iter().zip(b).all(|(w, b)| w.abs_diff(*b) <= 1),
            "{p:?} came back {b:?}, not within 1 of {want:?}"
        );
    }
}

/// The size resvg's harness draws at: the drawing's size rounded, at least 1, then 300 wide and the height rounded up; or
/// the size rounded, for a file drawn at its own size.
#[test]
fn the_size_drawn_at_is_resvgs_own() {
    for (size, own, drawn) in [
        ((200.0, 200.0), false, (300, 300)),
        ((200.0, 100.0), false, (300, 150)),
        ((201.0, 100.0), false, (300, 150)),
        ((200.4, 100.4), false, (300, 150)),
        ((0.2, 5.0), false, (300, 1500)),
        ((24.4, 10.6), true, (24, 11)),
    ] {
        assert_eq!(pictures::resvg_size(size, own), drawn, "{size:?}, own size {own}");
    }
}

fn picture(width: usize, height: usize) -> Picture {
    Picture { width, height, pixels: vec![[0; 4]; width * height] }
}

const RECT: &str = "<rect x='50' y='50' width='100' height='100' fill='green'/>";

fn file(body: &str) -> String {
    format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 200 200'>{body}</svg>")
}

#[test]
fn a_drawn_file_with_no_reference_fails() {
    let outcome = outcomes::of(file(RECT).as_bytes(), None, false);
    assert!(matches!(&outcome, Outcome::Differs { figures, .. } if figures.starts_with("no reference")), "{outcome:?}");
}

#[test]
fn a_drawn_file_whose_size_is_not_its_references_fails() {
    let outcome = outcomes::of(file(RECT).as_bytes(), Some(&picture(300, 150)), false);
    let said = "differs\tsize 300x300 against 300x150";
    assert_eq!(outcome.said(), said, "a 200-unit square drawn 300 wide is 300 high");
}

/// A title, a script and a link's address are left out and draw nothing: the file is still drawn and compared, and a
/// reference missing its rect fails it.
#[test]
fn a_file_left_out_only_of_what_draws_nothing_is_still_compared() {
    let body = format!("<title>t</title><script>x()</script><a href='https://example.com/'>{RECT}</a>");
    let read = svg::read(file(&body).as_bytes(), WorkingSpace::LinearSrgb, &options().svg).expect("read");
    assert!(read.left_out.iter().any(|one| !one.drawn), "something left out that draws nothing: {:?}", read.left_out);
    assert!(read.left_out.iter().all(|one| !one.drawn), "nothing left out that draws: {:?}", read.left_out);
    let right = pictures::drawn(RECT, 0.0);
    assert!(matches!(outcomes::of(file(&body).as_bytes(), Some(&right), false), Outcome::Drawn));
    let outcome = outcomes::of(file(&body).as_bytes(), Some(&picture(300, 300)), false);
    assert!(matches!(outcome, Outcome::Differs { .. }), "a reference without the rect: {outcome:?}");
}

/// What a listed line is held to beside its figures: a `sampling` line to both its conditions, `blending` only through
/// `picture`, and `no-reference` only where there is none.
#[test]
fn a_listed_line_is_held_to_its_kind() {
    let figures = "failing 1/0, worst 9/0";
    let pin = |kind: &'static str| outcomes::Pinned {
        name: "a file",
        outcome: "differs",
        third: Some(kind),
        figures: Some("failing 1/0, worst 9/0"),
    };
    let differs = |sampling: Result<(), String>| Outcome::Differs { figures: figures.into(), sampling };
    assert!(outcomes::holds(&pin("sampling"), &differs(Ok(())), true, false).is_ok());
    let not =
        outcomes::holds(&pin("sampling"), &differs(Err("a failing pixel lies on flat ground".into())), true, false);
    assert!(not.is_err_and(|why| why.contains("listed as sampling")), "a sampling line that is not is refused");
    assert!(outcomes::holds(&pin("blending"), &differs(Err(String::new())), true, true).is_ok());
    assert!(
        outcomes::holds(&pin("blending"), &differs(Err(String::new())), true, false).is_err(),
        "only through picture"
    );
    assert!(outcomes::holds(&pin("no-reference"), &differs(Err(String::new())), true, false).is_err(), "it has one");
    assert!(outcomes::holds(&pin("reference"), &differs(Err(String::new())), true, false).is_ok());
}
