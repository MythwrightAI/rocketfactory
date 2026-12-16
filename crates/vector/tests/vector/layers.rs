//! Shapes filled into a layer and a mask: laid in order, within the canvas, whole or not at all.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Limits, Rect, Refusal, Rgba};
use rocketfactory_raster::{Document, Format, LayerId, MaskDepth, Stack, TileSize};
use rocketfactory_vector::{Fill, FillError, FillRule, Path, PathError, Point, coverage, fill, fill_mask};

const CANVAS: Rect = Rect::new(0, 0, 200, 160);
const RED: Rgba = Rgba::new(1.0, 0.0, 0.0, 1.0);
const BLUE: Rgba = Rgba::new(0.0, 0.0, 1.0, 0.5);

/// A stack of one layer in tiles of `side`.
fn page(side: u32) -> (Stack, LayerId) {
    let mut stack = Stack::new(Format::F16, TileSize::new(side).expect("a tile size"), WorkingSpace::LinearSrgb);
    let layer = stack.insert(0, "shapes").expect("a layer");
    (stack, layer)
}

fn solid(path: &Path, colour: Rgba) -> Fill<'_> {
    Fill { path, rule: FillRule::NonZero, colour }
}

#[test]
fn shapes_are_laid_in_order_over_what_is_there() {
    let (mut stack, layer) = page(64);
    stack.fill_region(layer, CANVAS, Rgba::WHITE).expect("a fill");
    let low = Path::rectangle(10.0, 10.0, 100.0, 100.0).expect("a rectangle");
    let high = Path::rectangle(50.5, 50.0, 100.0, 100.0).expect("a rectangle");
    let changed = fill(&mut stack, layer, CANVAS, &[solid(&low, RED), solid(&high, BLUE)]).expect("a fill");
    assert_eq!(changed, Rect::new(10, 10, 151, 150));
    let at = |x, y| stack.layer(layer).expect("the layer").pixels().get(x, y);
    assert_eq!(at(5, 5), Rgba::WHITE);
    assert_eq!(at(20, 20), RED);
    assert_eq!(at(60, 60), Rgba::new(0.5, 0.0, 0.5, 1.0), "half blue over red");
    assert_eq!(at(120, 120), Rgba::new(0.5, 0.5, 1.0, 1.0), "half blue over white");
    assert_eq!(at(50, 60), Rgba::new(0.75, 0.0, 0.25, 1.0), "half a pixel of it");
}

#[test]
fn it_is_the_coverage_laid_by_hand_in_any_tiles() {
    let circle = Path::ellipse(Point::new(101.3, 77.7), 61.0, 52.0).expect("an ellipse");
    let star = Path::star(Point::new(90.0, 80.0), 70.0, 30.0, 9, 11.0).expect("a star");
    let mut first = None;
    for side in [32, 64, 256] {
        let (mut stack, layer) = page(side);
        fill(&mut stack, layer, CANVAS, &[solid(&circle, RED), solid(&star, BLUE)]).expect("a fill");
        let pixels = stack.read(layer, CANVAS).expect("pixels");
        let covers = [&circle, &star].map(|p| coverage(p, FillRule::NonZero, CANVAS).expect("a cover"));
        for (i, pixel) in pixels.iter().enumerate() {
            let (red, blue) = (covers[0][i], covers[1][i] * 0.5);
            let (left, alpha) = (red * (1.0 - blue), blue + red * (1.0 - blue));
            assert!((pixel.a - alpha).abs() < 1e-3, "pixel {i}: {pixel:?}");
            assert!((pixel.r * pixel.a - left).abs() < 1e-3 && (pixel.b * pixel.a - blue).abs() < 1e-3, "pixel {i}");
        }
        assert_eq!(first.get_or_insert_with(|| pixels.clone()), &pixels, "tiles of {side} give other words");
    }
}

#[test]
fn what_is_not_covered_keeps_its_words() {
    let (mut stack, layer) = page(64);
    // Colours past white and below black, with every alpha, none of it among them: each is taken through its alpha and
    // back, and has to come back to the word.
    let mut next = super::noise(5);
    let mut any = || {
        Rgba::new(next() as f32 * 9.0, next() as f32 - 0.5, next() as f32, (next() * 1.4 - 0.2).clamp(0.0, 1.0) as f32)
    };
    let pixels: Vec<Rgba> = (0..CANVAS.area()).map(|_| any()).collect();
    stack.write(layer, CANVAS, &pixels).expect("a write");
    let before = stack.read(layer, CANVAS).expect("pixels");
    let dot = Path::ellipse(Point::new(40.0, 40.0), 12.0, 12.0).expect("a circle");
    fill(&mut stack, layer, CANVAS, &[solid(&dot, RED)]).expect("a fill");
    let cover = coverage(&dot, FillRule::NonZero, CANVAS).expect("a cover");
    for ((was, is), covered) in before.iter().zip(stack.read(layer, CANVAS).expect("pixels")).zip(cover) {
        assert!(covered > 0.0 || *was == is, "{was:?} became {is:?} where nothing was laid");
    }
}

#[test]
fn nothing_is_drawn_off_the_canvas() {
    let (mut stack, layer) = page(64);
    let wide = Path::rectangle(-1e6, 20.0, 3e6, 30.0).expect("a rectangle");
    let changed = fill(&mut stack, layer, CANVAS, &[solid(&wide, RED)]).expect("a fill");
    assert_eq!(changed, Rect::new(0, 20, 200, 50));
    let at = |x, y| stack.layer(layer).expect("the layer").pixels().get(x, y).a;
    assert_eq!((at(0, 30), at(199, 30), at(200, 30), at(-1, 30)), (1.0, 1.0, 0.0, 0.0));
    // A shape off it altogether, and none at all, change nothing.
    let was = stack.clone();
    let off = Path::rectangle(500.0, 20.0, 30.0, 30.0).expect("a rectangle");
    assert_eq!(fill(&mut stack, layer, CANVAS, &[solid(&off, RED)]), Ok(Rect::EMPTY));
    assert_eq!(fill(&mut stack, layer, CANVAS, &[]), Ok(Rect::EMPTY));
    assert_eq!(stack, was);
}

#[test]
fn a_fill_is_one_step_of_the_document() {
    let (stack, layer) = page(64);
    let mut document = Document::new(stack);
    let was = document.stack().clone();
    let circle = Path::ellipse(Point::new(100.0, 80.0), 50.0, 50.0).expect("a circle");
    let changed = document.change("Fill", |stack| {
        fill(stack, layer, CANVAS, &[solid(&circle, RED)]).map_err(|error| match error {
            FillError::Layer(why) => why,
            other => panic!("{other}"),
        })
    });
    assert_eq!(changed.expect("a change"), Rect::new(50, 30, 150, 130));
    assert_ne!(*document.stack(), was);
    document.undo().expect("a step");
    assert_eq!(*document.stack(), was);
}

#[test]
fn a_mask_takes_the_paths_cover() {
    let (mut stack, layer) = page(64);
    stack.add_mask(layer, MaskDepth::U16, true).expect("a mask");
    let circle = Path::ellipse(Point::new(100.3, 80.0), 50.0, 41.0).expect("a circle");
    assert_eq!(fill_mask(&mut stack, layer, CANVAS, &circle, FillRule::NonZero), Ok(CANVAS));
    let cover = coverage(&circle, FillRule::NonZero, CANVAS).expect("a cover");
    for (is, cover) in stack.read_mask(layer, CANVAS).expect("a mask").iter().zip(cover) {
        assert!((is - cover).abs() <= 0.5 / 65_535.0 + 1e-7, "{is} for {cover}");
    }
    // Outside the canvas the mask is as it was, and a second path replaces the first.
    assert_eq!(stack.read_mask(layer, Rect::new(-1, 0, 0, 1)).expect("a mask"), [1.0]);
    let none = Path::rectangle(900.0, 0.0, 1.0, 1.0).expect("a rectangle");
    fill_mask(&mut stack, layer, CANVAS, &none, FillRule::NonZero).expect("a mask");
    assert!(stack.read_mask(layer, CANVAS).expect("a mask").iter().all(|&v| v == 0.0));
}

#[test]
fn what_cannot_be_drawn_is_refused_and_changes_nothing() {
    let circle = Path::ellipse(Point::new(100.0, 80.0), 50.0, 50.0).expect("a circle");
    let (mut stack, layer) = page(64);
    assert!(
        matches!(fill_mask(&mut stack, layer, CANVAS, &circle, FillRule::NonZero), Err(FillError::Layer(_))),
        "a layer with no mask"
    );
    stack.add_mask(layer, MaskDepth::U8, true).expect("a mask");
    let was = stack.clone();

    let nan = Rgba::new(0.0, f32::NAN, 0.0, 1.0);
    assert_eq!(fill(&mut stack, layer, CANVAS, &[solid(&circle, RED), solid(&circle, nan)]), Err(FillError::Colour));
    let wild = Path::build().move_to(0.0, 0.0).cubic_to((4e9, 4e9), (-4e9, 4e9), (0.0, 1.0)).finish().expect("a path");
    let wild: Path = (0..40).flat_map(|_| wild.contours().to_vec()).collect();
    let refused = fill(&mut stack, layer, CANVAS, &[solid(&wild, RED)]);
    assert!(matches!(refused, Err(FillError::Path(PathError::TooManyLines { .. }))), "{refused:?}");
    assert!(matches!(
        fill_mask(&mut stack, layer, CANVAS, &wild, FillRule::EvenOdd),
        Err(FillError::Path(PathError::TooManyLines { .. }))
    ));
    stack.set_locked(layer, true).expect("a lock");
    assert!(matches!(fill(&mut stack, layer, CANVAS, &[solid(&circle, RED)]), Err(FillError::Layer(_))));
    assert!(matches!(fill_mask(&mut stack, layer, CANVAS, &circle, FillRule::NonZero), Err(FillError::Layer(_))));
    stack.set_locked(layer, false).expect("a lock");
    assert_eq!(stack, was);

    for limits in [
        Limits { pixels: 1_000, ..Limits::DEFAULT },
        // Enough for each tile and not for the region.
        Limits { pixels: 5_000, ..Limits::DEFAULT },
        Limits { tiles: 2, ..Limits::DEFAULT },
        Limits { decompressed_bytes: 1_000, ..Limits::DEFAULT },
        Limits { decompressed_bytes: 100_000, ..Limits::DEFAULT },
    ] {
        let mut held = stack.clone().with_limits(limits);
        let before = held.clone();
        let refused = fill(&mut held, layer, CANVAS, &[solid(&circle, RED)]);
        assert!(matches!(refused, Err(FillError::PastLimit(_))), "{limits:?}: {refused:?}");
        assert_eq!(held, before, "{limits:?}");
    }

    let mut encoded = Stack::new(Format::U16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    let words = encoded.insert(0, "a file's words").expect("a layer");
    assert_eq!(fill(&mut encoded, words, CANVAS, &[solid(&circle, RED)]), Err(FillError::EncodedWords));
    for error in [FillError::EncodedWords, FillError::Colour, FillError::Path(PathError::NoStart)] {
        assert!(error.to_string().ends_with('.'), "{error}");
    }
}

/// `lines` lines across a tile and back, each from a side to the other and `deep` down, over one another.
fn zigzag(lines: u32, deep: f64) -> Path {
    let mut drawn = Path::build().move_to(0.0, 0.0);
    for i in 0..lines {
        let across = if i % 2 == 0 { 256.0 } else { 0.0 };
        drawn = drawn.line_to(across, deep * f64::from(i % 97) / 97.0 + 0.001 * f64::from(i % 7));
    }
    drawn.close().finish().expect("a zigzag")
}

#[test]
fn a_dense_path_is_filled_a_few_rows_at_a_time_within_its_bytes() {
    // 3,000 lines of 40 bytes leave 40 MB of cells in a tile. Held to 4 MiB, of which the tile itself takes half, it is
    // filled all the same, and to the bit as with room to spare.
    let dense = zigzag(3_000, 255.0);
    let canvas = Rect::new(0, 0, 256, 256);
    let filled = |bytes: u64| {
        let (stack, layer) = page(256);
        let mut stack = stack.with_limits(Limits { decompressed_bytes: bytes, ..Limits::DEFAULT });
        let fill = Fill { path: &dense, rule: FillRule::EvenOdd, colour: RED };
        fill_in(&mut stack, layer, canvas, fill).map(|_| stack.read(layer, canvas).expect("pixels"))
    };
    let roomy = filled(1 << 30).expect("a fill");
    assert_eq!(filled(4 << 20).expect("a fill"), roomy);
}

fn fill_in(stack: &mut Stack, layer: LayerId, canvas: Rect, one: Fill<'_>) -> Result<Rect, FillError> {
    fill(stack, layer, canvas, &[one])
}

#[test]
fn a_tile_too_full_to_be_made_beside_others_is_made_alone() {
    // A row of one tile takes 18 MB of cells: more than its part of 64 MiB where several threads each make a tile, and
    // well within all of it.
    let level = zigzag(500, 0.9);
    let canvas = Rect::new(0, 0, 1024, 1024);
    let ground = Path::rectangle(0.5, 0.5, 1_023.0, 1_023.0).expect("a rectangle");
    let filled = |bytes: u64| {
        let (stack, layer) = page(256);
        let mut stack = stack.with_limits(Limits { decompressed_bytes: bytes, ..Limits::DEFAULT });
        fill(&mut stack, layer, canvas, &[solid(&ground, BLUE), solid(&level, RED)]).expect("a fill");
        stack.read(layer, Rect::new(0, 0, 512, 512)).expect("pixels")
    };
    assert_eq!(filled(64 << 20), filled(1 << 30));
}

#[test]
fn a_shape_over_the_first_rows_of_a_tile_alone_covers_those() {
    let (mut stack, layer) = page(64);
    let band = Path::rectangle(0.0, 0.0, 200.0, 10.0).expect("a band");
    // And another below, so the tiles go on past the band.
    let block = Path::rectangle(150.0, 100.0, 9.0, 9.0).expect("a block");
    fill(&mut stack, layer, CANVAS, &[solid(&band, RED), solid(&block, RED)]).expect("a fill");
    let at = |x, y| stack.layer(layer).expect("the layer").pixels().get(x, y).a;
    assert_eq!((at(5, 9), at(5, 10), at(70, 9), at(70, 63)), (1.0, 0.0, 1.0, 0.0));
}

#[test]
fn a_row_that_cannot_be_held_is_refused_and_changes_nothing() {
    // The same lines all within one row: no cutting of rows makes them fewer.
    let level = zigzag(3_000, 0.9);
    let canvas = Rect::new(0, 0, 256, 256);
    let (stack, layer) = page(256);
    let mut held = stack.clone().with_limits(Limits { decompressed_bytes: 4 << 20, ..Limits::DEFAULT });
    let before = held.clone();
    let refused = fill_in(&mut held, layer, canvas, solid(&level, RED));
    assert!(matches!(refused, Err(FillError::PastLimit(_))), "{refused:?}");
    assert!(refused.is_err_and(|why| why.to_string().contains("bytes held at once")));
    assert_eq!(held, before);
    held.add_mask(layer, MaskDepth::U8, true).expect("a mask");
    let refused = fill_mask(&mut held, layer, canvas, &level, FillRule::NonZero);
    assert!(matches!(refused, Err(FillError::PastLimit(_))), "{refused:?}");
    // With room for it, it is no different from any other.
    let mut roomy = stack;
    assert_eq!(fill_in(&mut roomy, layer, canvas, solid(&level, RED)), Ok(Rect::new(0, 0, 256, 1)));
}

/// How many bytes a refused fill of `path` into tiles of `side`, held to `bytes`, says it asked for.
fn asked(path: &Path, side: u32, canvas: Rect, bytes: u64) -> u64 {
    let (stack, layer) = page(side);
    let mut stack = stack.with_limits(Limits { decompressed_bytes: bytes, ..Limits::DEFAULT });
    match fill_in(&mut stack, layer, canvas, solid(path, RED)) {
        Err(FillError::PastLimit(Refusal::PastLimit { what: "bytes held at once", asked: Some(asked), .. })) => asked,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_tall_canvas_counts_the_rows_its_lines_reach() {
    // 400 lines from top to bottom of a canvas a pixel wide and two million tall: 16 KB of lines, and a place for each in
    // every 256 rows, which is 13 MB. With a tile of 32 MiB in hand that is more than 45 MB, and the tile alone is not.
    let tall = 1 << 21;
    let bars: Path = (0..200)
        .flat_map(|i| {
            let x = f64::from(i) / 200.0;
            Path::rectangle(x, 0.0, 0.004, f64::from(tall)).expect("a bar").contours().to_vec()
        })
        .collect();
    assert!(asked(&bars, 1024, Rect::new(0, 0, 1, tall), 20 << 20) > 45_000_000);
}

#[test]
fn lines_that_reach_nothing_drawn_are_counted_too() {
    // 12,000 lines below the canvas, 480 KB, and one block on it: a tile of 128 KiB beside them is past 512 KiB.
    let far: Path = (0..3_000)
        .flat_map(|i| Path::rectangle(f64::from(i), 900.0, 0.5, 9.0).expect("a tooth").contours().to_vec())
        .chain(Path::rectangle(1.0, 1.0, 20.0, 20.0).expect("a block").contours().to_vec())
        .collect();
    assert!(asked(&far, 64, Rect::new(0, 0, 64, 64), 512 << 10) > 600_000);
}

#[test]
fn a_place_for_each_shape_is_counted_though_it_draws_nothing() {
    // Just past a power of two of them, where a list that grew by doubling would have room for twice as many.
    let empty = Path::default();
    let many = vec![solid(&empty, RED); 65_537];
    let filled = |bytes: u64| {
        let (stack, layer) = page(64);
        let mut stack = stack.with_limits(Limits { decompressed_bytes: bytes, ..Limits::DEFAULT });
        fill(&mut stack, layer, CANVAS, &many)
    };
    assert_eq!(filled(16 << 20), Ok(Rect::EMPTY));
    // 96 bytes each, and 60 where an address is 32 bits.
    assert!(matches!(filled(2 << 20), Err(FillError::PastLimit(_))));
}

#[test]
fn the_region_is_held_to_its_pixels_before_a_line_is_made() {
    // A path of too many lines on a region of too many pixels: the region is what is said, since it was asked first.
    let wild = Path::build().move_to(0.0, 0.0).cubic_to((4e9, 4e9), (-4e9, 4e9), (0.0, 1.0)).finish().expect("a path");
    let wild: Path = (0..40).flat_map(|_| wild.contours().to_vec()).collect();
    let (mut stack, layer) = page(256);
    let refused = fill(&mut stack, layer, Rect::new(0, 0, 100_000, 100_000), &[solid(&wild, RED)]);
    assert!(refused.as_ref().is_err_and(|why| why.to_string().contains("pixels")), "{refused:?}");
}

#[test]
fn it_holds_at_the_ends_of_the_canvas() {
    // The first and the last pixel there are, in each direction, each in a window that ends there.
    let everywhere = Path::rectangle(-4e9, -4e9, 8e9, 8e9).expect("a rectangle");
    let (least, most) = (i32::MIN, i32::MAX);
    for x in [(least, least + 3), (-1, 2), (most - 3, most)] {
        for y in [(least, least + 3), (-1, 2), (most - 3, most)] {
            let window = Rect::new(x.0, y.0, x.1, y.1);
            assert_eq!(coverage(&everywhere, FillRule::NonZero, window), Ok(vec![1.0; 9]), "{window:?}");
            // A slanted side through it: by any window the same area, whatever is left of it.
            let (a, b) = (f64::from(x.0), f64::from(y.0));
            let half = Path::build().move_to(a, b).line_to(a + 3.0, b).line_to(a, b + 3.0).close().finish();
            let cover = coverage(&half.expect("a triangle"), FillRule::NonZero, window).expect("a cover");
            assert_eq!(cover, [1.0, 1.0, 0.5, 1.0, 0.5, 0.0, 0.5, 0.0, 0.0], "{window:?}");
            let (mut stack, layer) = page(64);
            assert_eq!(fill(&mut stack, layer, window, &[solid(&everywhere, RED)]), Ok(window));
            assert_eq!(stack.read(layer, window), Ok(vec![RED; 9]), "{window:?}");
        }
    }
}
