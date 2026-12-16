//! Shapes filled into a layer and a mask: laid in order, within the canvas, whole or not at all.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Limits, Rect, Rgba};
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
