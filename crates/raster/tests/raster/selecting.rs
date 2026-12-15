//! Selections: the marquees and lassos held to the exact area a shape encloses in each pixel, the four ways of
//! combining held to the laws of sets on the words, select all, none and invert, every change an undo step, and every
//! refusal before anything is allocated.

use rocketfactory_core::{Limits, Rect};
use rocketfactory_raster::{
    Combine, Document, EVERYWHERE, Format, MOST_COORDINATE, MaskDepth, Selection, SelectionError, Shape, TileSize,
};

use super::{noise, rgba, stack};

/// Nothing selected, in 16-bit words and tiles of `side`.
pub(super) fn selection(side: u32) -> Selection {
    Selection::new(MaskDepth::U16, TileSize::new(side).expect("a tile size"), Limits::DEFAULT)
}

/// The words of `rect`, row by row.
pub(super) fn words(selection: &Selection, rect: Rect) -> Vec<u16> {
    (rect.y0..rect.y1).flat_map(|y| (rect.x0..rect.x1).map(move |x| selection.word(x, y))).collect()
}

/// A star-shaped polygon about `centre`: points at evenly turning angles, each at its own distance, so it never
/// crosses itself.
pub(super) fn star(seed: u64, centre: (f64, f64), points: usize, near: f64, far: f64) -> Vec<(f64, f64)> {
    let mut random = noise(seed);
    (0..points)
        .map(|i| {
            let angle = std::f64::consts::TAU * (i as f64 + 0.5 * f64::from(random())) / points as f64;
            let r = near + (far - near) * f64::from(random());
            (centre.0 + r * angle.cos(), centre.1 + r * angle.sin())
        })
        .collect()
}

/// The area of `polygon` within the pixel `(x, y)`: the polygon clipped to the pixel's square, one side at a time
/// (Sutherland and Hodgman), and its area by the shoelace. Exact for a polygon that does not cross itself.
fn area_in_pixel(polygon: &[(f64, f64)], x: i32, y: i32) -> f64 {
    let (x0, y0, x1, y1) = (f64::from(x), f64::from(y), f64::from(x + 1), f64::from(y + 1));
    let mut points = polygon.to_vec();
    for side in 0..4 {
        let inside = |p: (f64, f64)| match side {
            0 => p.0 >= x0,
            1 => p.0 <= x1,
            2 => p.1 >= y0,
            _ => p.1 <= y1,
        };
        let crossing = |a: (f64, f64), b: (f64, f64)| {
            let t = match side {
                0 => (x0 - a.0) / (b.0 - a.0),
                1 => (x1 - a.0) / (b.0 - a.0),
                2 => (y0 - a.1) / (b.1 - a.1),
                _ => (y1 - a.1) / (b.1 - a.1),
            };
            (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
        };
        let mut kept = Vec::new();
        for i in 0..points.len() {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            match (inside(a), inside(b)) {
                (true, true) => kept.push(b),
                (true, false) => kept.push(crossing(a, b)),
                (false, true) => kept.extend([crossing(a, b), b]),
                (false, false) => {}
            }
        }
        points = kept;
        if points.is_empty() {
            return 0.0;
        }
    }
    shoelace(&points).abs()
}

fn shoelace(points: &[(f64, f64)]) -> f64 {
    (0..points.len())
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        / 2.0
}

/// How many times `polygon` winds around `(x, y)`.
fn winding(polygon: &[(f64, f64)], (x, y): (f64, f64)) -> i32 {
    let mut turns = 0;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        let left = (b.0 - a.0) * (y - a.1) - (x - a.0) * (b.1 - a.1);
        if a.1 <= y && b.1 > y && left > 0.0 {
            turns += 1;
        } else if b.1 <= y && a.1 > y && left < 0.0 {
            turns -= 1;
        }
    }
    turns
}

#[test]
fn a_rectangle_selects_its_pixels_whole_and_nothing_else() {
    let mut selection = selection(32);
    let rect = Rect::new(-40, 7, 75, 70);
    assert_eq!(selection.select(&Shape::Rectangle(rect), Combine::Replace), Ok(Rect::new(-64, 0, 96, 96)));
    let around = Rect::new(-50, 0, 90, 80);
    for (i, word) in words(&selection, around).into_iter().enumerate() {
        let (x, y) = (around.x0 + (i % 140) as i32, around.y0 + (i / 140) as i32);
        assert_eq!(word, if rect.contains(x, y) { u16::MAX } else { 0 }, "({x}, {y})");
    }
    assert_eq!(selection.bounds(), Rect::new(-64, 0, 96, 96));
    // Tiles the rectangle covers whole are kept as one word, so a large one costs only its edges.
    selection.select(&Shape::Rectangle(Rect::new(0, 0, 32 * 40, 32 * 40)), Combine::Replace).expect("selected");
    assert_eq!(selection.mask().tile_count(), 1600);
    assert_eq!(selection.get(700, 700), 1.0);
    assert!(!selection.is_none() && !selection.is_all());
}

#[test]
fn a_polygons_coverage_is_the_area_it_encloses_in_each_pixel() {
    for seed in 1..=6 {
        let points = star(seed, (40.3, 37.8), 5 + 4 * seed as usize, 9.0, 33.0);
        let mut selection = selection(32);
        selection.select(&Shape::Polygon { points: points.clone(), anti_alias: true }, Combine::Replace).expect("ok");
        let (mut sum, mut most) = (0.0, 0.0f64);
        for y in 0..80 {
            for x in 0..80 {
                let (got, want) = (f64::from(selection.get(x, y)), area_in_pixel(&points, x, y));
                most = most.max((got - want).abs());
                sum += got;
            }
        }
        // Each pixel is its area rounded to a word, 1/65535.
        assert!(most <= 1.0 / 65535.0 + 1e-9, "seed {seed}: a pixel {most} from its area");
        assert!((sum - shoelace(&points).abs()).abs() < 0.05, "seed {seed}: {sum} against the polygon's area");
    }
    // An axis-aligned rectangle with fractional edges covers each pixel by the product of its overlaps.
    let mut selection = selection(32);
    let points = vec![(2.25, 1.5), (5.75, 1.5), (5.75, 3.0), (2.25, 3.0)];
    selection.select(&Shape::Polygon { points, anti_alias: true }, Combine::Replace).expect("ok");
    assert_eq!(selection.get(2, 1), MaskDepth::U16.decode(MaskDepth::U16.encode(0.75 * 0.5)));
    let three_quarters = MaskDepth::U16.decode(MaskDepth::U16.encode(0.75));
    assert_eq!((selection.get(3, 2), selection.get(5, 2), selection.get(6, 2)), (1.0, three_quarters, 0.0));
}

#[test]
fn without_anti_aliasing_a_pixel_is_selected_whole_by_its_centre() {
    for seed in 1..=4 {
        let points = star(seed, (30.0, 30.0), 11, 6.0, 27.0);
        let mut selection = selection(32);
        selection.select(&Shape::Polygon { points: points.clone(), anti_alias: false }, Combine::Replace).expect("ok");
        for y in 0..64 {
            for x in 0..64 {
                let inside = winding(&points, (f64::from(x) + 0.5, f64::from(y) + 0.5)) != 0;
                assert_eq!(selection.word(x, y), if inside { u16::MAX } else { 0 }, "seed {seed} ({x}, {y})");
            }
        }
    }
}

#[test]
fn a_lasso_that_crosses_itself_selects_every_part_it_winds_around() {
    // A figure of eight winds once each way, and a path twice round winds twice: all of it is selected.
    let eight = vec![(0.0, 0.0), (20.0, 20.0), (40.0, 0.0), (40.0, 20.0), (20.0, 0.0), (0.0, 20.0)];
    let twice =
        vec![(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0), (0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)];
    for (points, inside) in [(eight, [(3, 10), (36, 10)]), (twice, [(5, 5), (25, 25)])] {
        for anti_alias in [true, false] {
            let mut selection = selection(32);
            selection.select(&Shape::Polygon { points: points.clone(), anti_alias }, Combine::Replace).expect("ok");
            for (x, y) in inside {
                assert_eq!(selection.get(x, y), 1.0, "({x}, {y}) anti-aliased {anti_alias}");
            }
        }
    }
}

#[test]
fn an_ellipse_covers_its_area_and_keeps_only_its_edge_tiles_pixel_by_pixel() {
    let bounds = Rect::new(0, 0, 200, 120);
    let mut selection = selection(32);
    selection.select(&Shape::Ellipse { bounds, anti_alias: true }, Combine::Replace).expect("selected");
    let sum: f64 =
        (0..120).flat_map(|y| (0..200).map(move |x| (x, y))).map(|(x, y)| f64::from(selection.get(x, y))).sum();
    let area = std::f64::consts::PI * 100.0 * 60.0;
    assert!((sum - area).abs() < 1.0, "{sum} against {area}");
    assert_eq!((selection.get(100, 60), selection.get(0, 0), selection.get(199, 119)), (1.0, 0.0, 0.0));
    // Its quarters are mirror images, to a word's rounding.
    for (x, y) in [(3, 50), (20, 11), (77, 2), (99, 0)] {
        let word = i32::from(selection.word(x, y));
        for mirrored in [selection.word(199 - x, y), selection.word(x, 119 - y), selection.word(199 - x, 119 - y)] {
            assert!((i32::from(mirrored) - word).abs() <= 1, "({x}, {y}): {word} and {mirrored}");
        }
    }
    // Without anti-aliasing, by centres.
    selection.select(&Shape::Ellipse { bounds, anti_alias: false }, Combine::Replace).expect("selected");
    for (x, y) in [(0, 60), (100, 0), (14, 20), (15, 20), (60, 3)] {
        let (dx, dy) = ((f64::from(x) + 0.5 - 100.0) / 100.0, (f64::from(y) + 0.5 - 60.0) / 60.0);
        let inside = dx * dx + dy * dy < 1.0 - 1e-3;
        if inside || dx * dx + dy * dy > 1.0 + 1e-3 {
            assert_eq!(selection.get(x, y), if inside { 1.0 } else { 0.0 }, "({x}, {y})");
        }
    }
    // A large ellipse: every tile wholly inside is one word.
    let large = Rect::new(0, 0, 32 * 64, 32 * 64);
    selection.select(&Shape::Ellipse { bounds: large, anti_alias: true }, Combine::Replace).expect("selected");
    let stored = selection.mask().tile_count();
    let solid = selection.mask().tile_count() - pixel_tiles(&selection);
    assert!(pixel_tiles(&selection) < 400 && solid > 2_500, "{stored} stored, {solid} one word");
}

/// Tiles of a selection kept pixel by pixel, counted through a document's memory.
fn pixel_tiles(selection: &Selection) -> usize {
    let mut document = Document::new(stack(Format::F16, selection.tile_size().side()));
    let copy = selection.clone();
    document
        .select("copy", |s, _| {
            *s = copy;
            Ok(Rect::EMPTY)
        })
        .expect("copied");
    document.memory().mask_tiles
}

/// What a way of combining does to a standing word and a shape's.
type Law = fn(u16, u16) -> u16;

#[test]
fn combining_keeps_the_laws_of_sets_to_the_word() {
    let region = Rect::new(0, 0, 70, 70);
    let a = Shape::Polygon { points: star(3, (30.0, 33.0), 9, 8.0, 30.0), anti_alias: true };
    let b = Shape::Polygon { points: star(8, (40.0, 36.0), 13, 10.0, 28.0), anti_alias: true };
    let alone = |shape: &Shape| {
        let mut s = selection(32);
        s.select(shape, Combine::Replace).expect("selected");
        words(&s, region)
    };
    let (wa, wb) = (alone(&a), alone(&b));
    let laws: [(Combine, Law); 4] = [
        (Combine::Replace, |_, b| b),
        (Combine::Add, u16::max),
        (Combine::Subtract, |a, b| a.min(u16::MAX - b)),
        (Combine::Intersect, u16::min),
    ];
    for (combine, law) in laws {
        let mut s = selection(32);
        s.select(&a, Combine::Replace).expect("a");
        s.select(&b, combine).expect("b");
        let want: Vec<u16> = wa.iter().zip(&wb).map(|(a, b)| law(*a, *b)).collect();
        assert_eq!(words(&s, region), want, "{combine:?}");
        // Adding or intersecting a shape with itself changes nothing. Subtracting it from itself leaves nothing where
        // it was whole, and of a soft pixel `a` keeps `min(a, 1 − a)`, at most half.
        let mut same = selection(32);
        same.select(&a, Combine::Replace).expect("a");
        let before = same.clone();
        let changed = same.select(&a, combine).expect("a again");
        match combine {
            Combine::Replace | Combine::Add | Combine::Intersect => {
                assert_eq!((&same, changed), (&before, Rect::EMPTY), "{combine:?}");
            }
            Combine::Subtract => {
                let left = words(&same, region);
                assert!(left.iter().zip(&wa).all(|(w, a)| *w == (*a).min(u16::MAX - a) && *w <= u16::MAX / 2));
                assert_eq!(same.get(30, 33), 0.0, "a whole pixel subtracted from itself");
            }
        }
    }
    // Subtracting is intersecting with the inverse: the same words.
    let mut subtracted = selection(32);
    subtracted.select(&a, Combine::Replace).expect("a");
    subtracted.select(&b, Combine::Subtract).expect("b");
    let mut inverse = selection(32);
    inverse.select(&b, Combine::Replace).expect("b");
    inverse.invert().expect("inverted");
    let mut intersected = selection(32);
    intersected.select(&a, Combine::Replace).expect("a");
    let held: Vec<u16> =
        words(&intersected, region).iter().zip(words(&inverse, region)).map(|(a, b)| (*a).min(b)).collect();
    assert_eq!(words(&subtracted, region), held);
}

#[test]
fn select_all_and_none_cost_nothing_and_inverting_twice_is_the_selection_to_the_word() {
    let mut selection = selection(64);
    assert!(selection.is_none());
    assert_eq!(selection.select_all(), EVERYWHERE);
    assert!(selection.is_all() && selection.mask().tile_count() == 0);
    assert_eq!((selection.get(i32::MIN, i32::MAX), selection.background()), (1.0, 1.0));
    assert_eq!(selection.select_all(), Rect::EMPTY, "already all");
    assert_eq!(selection.invert(), Ok(EVERYWHERE));
    assert!(selection.is_none());
    // A soft selection inverted twice is itself, and once is each word's complement, the background too.
    let star = Shape::Polygon { points: star(5, (50.0, 50.0), 17, 10.0, 45.0), anti_alias: true };
    selection.select(&star, Combine::Replace).expect("selected");
    let before = selection.clone();
    selection.invert().expect("inverted");
    let region = Rect::new(-10, -10, 110, 110);
    let flipped: Vec<u16> = words(&before, region).iter().map(|w| u16::MAX - w).collect();
    assert_eq!((words(&selection, region), selection.background()), (flipped, 1.0));
    assert_eq!(selection.get(100_000, -100_000), 1.0);
    selection.invert().expect("inverted again");
    assert_eq!(selection, before);
    assert_eq!(selection.select_none(), Rect::new(0, 0, 128, 128));
    assert!(selection.is_none());
    // An inverted selection meets a shape as any other does: a hole cut in everything.
    selection.select_all();
    selection.select(&Shape::Rectangle(Rect::new(10, 10, 20, 20)), Combine::Subtract).expect("cut");
    assert_eq!((selection.get(15, 15), selection.get(25, 15), selection.get(-5_000, 9_000)), (0.0, 1.0, 1.0));
    selection.select(&Shape::Rectangle(Rect::new(0, 0, 30, 30)), Combine::Intersect).expect("met");
    assert_eq!((selection.get(15, 15), selection.get(25, 15), selection.get(-5_000, 9_000)), (0.0, 1.0, 0.0));
}

#[test]
fn every_change_to_the_selection_is_a_step_undone_and_redone_beside_the_stack() {
    let mut document = Document::new(stack(Format::F16, 32));
    let layer = document.change("New layer", |s| s.insert(0, "paint").map(|_| Rect::EMPTY)).expect("inserted");
    assert_eq!(layer, Rect::EMPTY);
    let marquee = Shape::Rectangle(Rect::new(0, 0, 40, 40));
    document.select("Marquee", |s, _| s.select(&marquee, Combine::Replace)).expect("selected");
    let after_marquee = document.selection().clone();
    document.select("Feather", |s, _| s.feather(3.0)).expect("feathered");
    let id = document.stack().layers()[0].id();
    document.change("Paint", |s| s.fill_region(id, Rect::new(0, 0, 8, 8), rgba(1.0, 0.0, 0.0, 1.0))).expect("painted");
    document.select("Invert", |s, _| s.invert()).expect("inverted");
    assert_eq!(document.undo_labels().collect::<Vec<_>>(), ["New layer", "Marquee", "Feather", "Paint", "Invert"]);

    let feathered = {
        document.undo().expect("undo invert");
        document.selection().clone()
    };
    assert_eq!(document.undo().map(|u| u.label), Some("Paint".to_owned()));
    assert_eq!(document.selection(), &feathered, "a change to the stack leaves the selection as it was");
    assert_eq!(document.undo().map(|u| u.label), Some("Feather".to_owned()));
    assert_eq!(document.selection(), &after_marquee);
    assert_eq!(document.redo().map(|u| u.label), Some("Feather".to_owned()));
    assert_eq!(document.selection(), &feathered);
    // A refused change adds no step and changes nothing.
    let refused = document.select("Feather", |s, _| s.feather(-1.0));
    assert!(matches!(refused, Err(SelectionError::OutOfRange { .. })));
    assert_eq!((document.selection(), document.undo_labels().count()), (&feathered, 3));
    // A step of the selection keeps only what it changed: the tiles it wrote, the rest and the stack shared.
    let mut document = Document::new(stack(Format::F16, 32));
    document.select("Marquee", |s, _| s.select(&marquee, Combine::Replace)).expect("selected");
    let before = document.memory();
    let nudge = Shape::Rectangle(Rect::new(100, 100, 110, 110));
    document.select("Nudge", |s, _| s.select(&nudge, Combine::Add)).expect("added");
    let after = document.memory();
    assert_eq!((before.mask_tiles, after.mask_tiles, after.stacks), (3, 4, 3));
}

#[test]
fn every_change_is_refused_in_a_sentence_before_it_allocates_and_changes_nothing() {
    let size = TileSize::new(32).expect("a size");
    let small = Limits { pixels: 10_000, tiles: 40, decompressed_bytes: 40 * 1024, ..Limits::DEFAULT };
    let mut selection = Selection::new(MaskDepth::U16, size, small);
    selection.select(&Shape::Rectangle(Rect::new(0, 0, 20, 20)), Combine::Replace).expect("small enough");
    let before = selection.clone();
    let wide = Rect::new(0, 0, 200, 200);
    let refusals: Vec<Result<Rect, SelectionError>> = vec![
        selection.select(&Shape::Rectangle(wide), Combine::Add),
        selection.select(&Shape::Ellipse { bounds: wide, anti_alias: true }, Combine::Add),
        selection.select(&Shape::Polygon { points: vec![(0.0, 0.0), (1.0, 1.0)], anti_alias: true }, Combine::Add),
        selection.select(
            &Shape::Polygon { points: vec![(0.0, 0.0), (f64::NAN, 1.0), (3.0, 0.0)], anti_alias: true },
            Combine::Add,
        ),
        selection.select(&Shape::Rectangle(Rect::new(0, 0, 10, MOST_COORDINATE + 1)), Combine::Add),
        selection.feather(f32::INFINITY),
        selection.feather(251.0),
        selection.grow(-2.0),
        selection.shrink(501.0),
        selection.grow(60.0),
        selection.feather(40.0),
    ];
    for refusal in refusals {
        let error = refusal.expect_err("refused");
        let sentence = error.to_string();
        assert!(sentence.starts_with("The selection was not changed") && sentence.ends_with('.'), "{sentence}");
    }
    assert_eq!(selection, before);
    // The limits are the stack's in a document.
    let document = Document::new(stack(Format::F16, 32).with_limits(small));
    assert_eq!(document.selection().limits(), small);
    let mut noisy = noise(1);
    let points: Vec<(f64, f64)> = (0..2_000).map(|_| (f64::from(noisy()) * 90.0, f64::from(noisy()) * 90.0)).collect();
    let mut big = Selection::new(MaskDepth::U8, size, small);
    let refused = big.select(&Shape::Polygon { points, anti_alias: true }, Combine::Replace);
    assert!(matches!(refused, Err(SelectionError::PastLimit(_))), "{refused:?}");
}
