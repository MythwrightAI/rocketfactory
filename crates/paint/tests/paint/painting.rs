//! A stroke on a layer: paint, erase and smudge, the mask and the region, one undo step a stroke, and every refusal.

use rocketfactory_core::{Limits, Rect, Rgba};
use rocketfactory_paint::{Brush, Dab, PaintError, Painting, Sample, Stroke, Tool};
use rocketfactory_raster::{Document, Format, MaskDepth, Memory, Stack, StackError, TileSize};

use crate::{filled, noisy, rgba, words};

const PAGE: Rect = Rect { x0: 0, y0: 0, x1: 300, y1: 200 };

/// The dabs of a stroke of `brush` through `points`, a sample each 4 ms at full pressure.
fn dabs(brush: &Brush, points: &[(f32, f32)]) -> Vec<Dab> {
    let mut stroke = Stroke::new(brush.clone()).expect("a brush");
    let mut out = Vec::new();
    for (i, &(x, y)) in points.iter().enumerate() {
        out.extend(stroke.push(Sample::at(x, y, 4.0 * i as f64)).expect("a sample"));
    }
    out
}

/// The painting of those dabs on layer `id` of `stack`, over the page.
fn paint(stack: &Stack, id: rocketfactory_raster::LayerId, brush: &Brush, points: &[(f32, f32)]) -> Painting {
    let mut painting = Painting::begin(stack, id, brush, None, PAGE).expect("begun");
    painting.apply(&dabs(brush, points)).expect("applied");
    painting
}

#[test]
fn a_paint_stroke_lays_its_colour_and_leaves_every_pixel_it_did_not_reach_to_the_word() {
    let (stack, id) = noisy(PAGE, 3);
    let brush = Brush { hardness: 0.5, ..Brush::paint([1.0, 0.5, 0.0], 6.0) };
    let painting = paint(&stack, id, &brush, &[(20.0, 50.0), (120.0, 60.0), (200.0, 150.0)]);
    let mut document = Document::new(stack.clone());
    let dirty = painting.commit(&mut document, "Brush").expect("committed");
    assert_eq!(dirty, painting.touched());
    let (before, after) = (stack.read(id, PAGE).expect("read"), document.stack().read(id, PAGE).expect("read"));
    let (mut changed, mut solid) = (0, 0);
    for y in PAGE.y0..PAGE.y1 {
        for x in PAGE.x0..PAGE.x1 {
            let i = (y * PAGE.x1 + x) as usize;
            let reached = painting.touched().contains(x, y);
            if words(after[i]) != words(before[i]) {
                changed += 1;
                assert!(reached, "({x}, {y}) changed outside the stroke");
            }
            if after[i].to_array() == [1.0, 0.5, 0.0, 1.0] {
                solid += 1;
            }
        }
    }
    // The stroke's core is the colour, exactly, and its soft edge something between.
    assert!(changed > solid && solid > 1000, "{changed} changed, {solid} solid");
    // What the painting shows is what the document holds.
    let shown = painting.pixels(PAGE).expect("shown");
    assert!(shown.iter().zip(&after).all(|(a, b)| words(*a) == words(*b)));
}

#[test]
fn a_stroke_is_one_undo_step_that_takes_the_layer_back_to_the_word() {
    let (stack, id) = noisy(PAGE, 5);
    let mut document = Document::new(stack.clone());
    let brush = Brush::paint([0.0, 0.0, 1.0], 10.0);
    let painting = paint(&stack, id, &brush, &[(10.0, 10.0), (290.0, 190.0)]);
    painting.commit(&mut document, "Brush").expect("committed");
    assert_eq!(document.undo_labels().collect::<Vec<_>>(), ["Brush"]);
    let painted = document.stack().clone();
    let undone = document.undo().expect("undone");
    assert_eq!((undone.label.as_str(), document.stack() == &stack), ("Brush", true));
    document.redo().expect("redone");
    assert!(document.stack() == &painted);
    // The step holds only the tiles the stroke wrote: the photo's 2 of 2, nothing else.
    let memory = Memory::of([&stack, &painted]);
    assert_eq!(memory.pixel_tiles, 4, "{memory:?}");
}

#[test]
fn overlapping_dabs_build_up_to_the_strokes_opacity_and_never_past_it() {
    let (stack, id) = filled(PAGE, rgba(0.0, 0.0, 0.0, 1.0));
    let brush = Brush { opacity: 0.5, flow: 0.2, hardness: 1.0, ..Brush::paint([1.0; 3], 12.0) };
    // Back and forth over the same line ten times.
    let points: Vec<(f32, f32)> = (0..10).map(|i| (if i % 2 == 0 { 30.0 } else { 270.0 }, 100.0)).collect();
    let painting = paint(&stack, id, &brush, &points);
    let shown = painting.pixels(PAGE).expect("shown");
    let most = shown.iter().map(|p| p.r).fold(0.0, f32::max);
    assert!((most - 0.5).abs() < 1e-3, "the stroke reached {most}");
    // One pass of the same line at that flow builds less.
    let once = paint(&stack, id, &brush, &points[..2]);
    let centre = once.pixel(150, 100).r;
    assert!(centre > 0.2 && centre < most - 0.01, "one pass {centre}");
}

#[test]
fn the_eraser_takes_away_alpha_by_the_strokes_cover_and_keeps_the_colour() {
    let fill = rgba(0.25, 0.5, 0.75, 1.0);
    let (stack, id) = filled(PAGE, fill);
    let brush = Brush { hardness: 1.0, opacity: 0.75, ..Brush::paint([0.0; 3], 8.0) }.doing(Tool::Erase);
    let painting = paint(&stack, id, &brush, &[(50.0, 50.0), (150.0, 50.0)]);
    let core = painting.pixel(100, 50);
    assert_eq!(core.to_array(), [0.25, 0.5, 0.75, 0.25]);
    let out = painting.pixel(100, 80);
    assert_eq!(out.to_array(), fill.to_array());
    // Erasing all the way lets the tiles go where it clears them whole.
    let mut document = Document::new(stack.clone());
    let all = Brush { hardness: 1.0, ..Brush::paint([0.0; 3], 200.0) }.doing(Tool::Erase);
    paint(&stack, id, &all, &[(150.0, 100.0)]).commit(&mut document, "Erase").expect("committed");
    let erased = document.stack().read(id, PAGE).expect("read");
    assert!(erased.iter().all(|p| p.a == 0.0));
}

#[test]
fn a_smudge_drags_what_is_under_it_along_the_stroke() {
    // Red on the left half, blue on the right.
    let (mut stack, id) = filled(Rect::new(0, 0, 150, 200), rgba(1.0, 0.0, 0.0, 1.0));
    stack.fill_region(id, Rect::new(150, 0, 300, 200), rgba(0.0, 0.0, 1.0, 1.0)).expect("blue");
    let brush = Brush::paint([0.0; 3], 10.0).doing(Tool::Smudge { strength: 0.8 });
    let painting = paint(&stack, id, &brush, &[(120.0, 100.0), (200.0, 100.0)]);
    // Red is carried into the blue along the stroke, and less of it the farther it goes.
    let reds: Vec<f32> = [160, 180, 200].iter().map(|&x| painting.pixel(x, 100).r).collect();
    assert!(reds[0] > 0.3 && reds.windows(2).all(|w| w[1] < w[0]), "{reds:?}");
    // Nothing is smudged off the stroke, and alpha stays whole where everything was opaque.
    assert_eq!(painting.pixel(180, 130).to_array(), [0.0, 0.0, 1.0, 1.0]);
    assert!((painting.pixel(160, 100).a - 1.0).abs() < 1e-6);
    // A tap has nothing to drag: its one dab changes nothing.
    let tap = paint(&stack, id, &brush, &[(150.0, 100.0)]);
    assert_eq!(tap.pixels(PAGE).expect("shown"), stack.read(id, PAGE).expect("read"));
    // At strength 0, nothing moves.
    let none = Brush::paint([0.0; 3], 10.0).doing(Tool::Smudge { strength: 0.0 });
    let still = paint(&stack, id, &none, &[(120.0, 100.0), (200.0, 100.0)]);
    let (a, b) = (still.pixels(PAGE).expect("shown"), stack.read(id, PAGE).expect("read"));
    assert!(a.iter().zip(&b).all(|(p, q)| words(*p) == words(*q)));
}

#[test]
fn a_mask_holds_back_the_stroke_where_it_hides() {
    let (mut stack, id) = filled(PAGE, rgba(0.0, 0.0, 0.0, 1.0));
    let selection = stack.insert(1, "selection").expect("a layer");
    stack.add_mask(selection, MaskDepth::U8, false).expect("a mask");
    // Shown on the left half, half shown in a band, hidden on the right.
    stack.fill_mask(selection, Rect::new(0, 0, 150, 200), 1.0).expect("shown");
    stack.fill_mask(selection, Rect::new(150, 0, 170, 200), 0.5).expect("half");
    let mask = stack.layer(selection).and_then(|l| l.mask()).expect("the mask").clone();
    for tool in [Tool::Paint, Tool::Erase, Tool::Smudge { strength: 1.0 }] {
        let brush = Brush { hardness: 1.0, ..Brush::paint([1.0; 3], 10.0) }.doing(tool);
        let mut painting = Painting::begin(&stack, id, &brush, Some(&mask), PAGE).expect("begun");
        painting.apply(&dabs(&brush, &[(100.0, 100.0), (250.0, 100.0)])).expect("applied");
        assert_eq!(painting.pixel(200, 100).to_array(), [0.0, 0.0, 0.0, 1.0], "{tool:?} under the hidden half");
        if tool == Tool::Paint {
            assert_eq!(painting.pixel(120, 100).to_array(), [1.0, 1.0, 1.0, 1.0]);
            let half = painting.pixel(160, 100).r;
            assert!((half - 128.0 / 255.0).abs() < 1e-6, "{half}");
        }
    }
}

#[test]
fn no_dab_reaches_past_the_region() {
    let (stack, id) = filled(Rect::new(-50, -50, 350, 250), rgba(0.0, 0.0, 0.0, 1.0));
    let brush = Brush::paint([1.0; 3], 30.0);
    let painting = paint(&stack, id, &brush, &[(0.0, 0.0), (300.0, 200.0)]);
    let around = painting.pixels(Rect::new(-50, -50, 350, 250)).expect("shown");
    for (i, pixel) in around.iter().enumerate() {
        let (x, y) = (i as i32 % 400 - 50, i as i32 / 400 - 50);
        if !PAGE.contains(x, y) {
            assert_eq!(pixel.r, 0.0, "({x}, {y}) is outside the region");
        }
    }
    assert!(painting.touched().x0 >= 0 && painting.touched().x1 <= 300);
}

#[test]
fn what_is_shown_while_the_stroke_goes_on_is_what_it_commits() {
    let (stack, id) = noisy(PAGE, 11);
    let brush = Brush { flow: 0.4, ..Brush::paint([0.9, 0.1, 0.4], 9.0) };
    let mut painting = Painting::begin(&stack, id, &brush, None, PAGE).expect("begun");
    let mut stroke = Stroke::new(brush).expect("a brush");
    let mut live = stack.clone();
    for i in 0..30 {
        let sample = Sample::at(10.0 + 9.0 * i as f32, 100.0 + 40.0 * (i as f32 / 4.0).sin(), f64::from(i) * 4.0);
        let dirty = painting.apply(&stroke.push(sample).expect("a sample")).expect("applied");
        painting.show(&mut live, dirty).expect("shown");
    }
    let mut document = Document::new(stack);
    painting.commit(&mut document, "Brush").expect("committed");
    assert_eq!(live.read(id, PAGE), document.stack().read(id, PAGE));
}

#[test]
fn a_layer_that_cannot_be_painted_is_refused_before_anything_is_done() {
    let (mut stack, id) = filled(PAGE, rgba(0.0, 0.0, 0.0, 1.0));
    let brush = Brush::paint([1.0; 3], 5.0);
    let group = stack.insert_group(None, 1, "group").expect("a group");
    let begin = |stack: &Stack, id, region| Painting::begin(stack, id, &brush, None, region).map(|_| ());
    assert!(matches!(begin(&stack, group, PAGE), Err(PaintError::Layer(StackError::NotALayer(_)))));
    let gone = rocketfactory_raster::LayerId(99);
    assert_eq!(begin(&stack, gone, PAGE), Err(PaintError::Layer(StackError::NoSuchLayer(gone))));
    assert_eq!(begin(&stack, id, Rect::EMPTY), Err(PaintError::NoRegion));
    let mut locked = stack.clone();
    locked.set_locked(id, true).expect("locked");
    assert_eq!(begin(&locked, id, PAGE), Err(PaintError::Layer(StackError::Locked(id))));
    let words = Stack::new(Format::U16, TileSize::DEFAULT, stack.working_space());
    assert_eq!(begin(&words, id, PAGE), Err(PaintError::EncodedWords));
    let bad = Brush { radius: 0.0, ..brush.clone() };
    assert!(matches!(Painting::begin(&stack, id, &bad, None, PAGE), Err(PaintError::Setting { .. })));
    // A region past the stack's pixels in one change.
    assert!(matches!(begin(&stack, id, Rect::new(0, 0, 1 << 15, 1 << 15)), Err(PaintError::PastLimit(_))));
    stack.set_locked(id, false).expect("unlocked");
}

#[test]
fn a_stroke_past_the_stacks_bytes_is_refused_before_a_dab_is_laid() {
    // Room for 12 patches of the stroke's state; the page is 20.
    let limits = Limits { decompressed_bytes: 12 * Painting::PATCH_BYTES, ..Limits::DEFAULT };
    let (stack, id) = filled(PAGE, rgba(0.0, 0.0, 0.0, 1.0));
    let stack = stack.with_limits(limits);
    let brush = Brush::paint([1.0; 3], 20.0);
    let mut painting = Painting::begin(&stack, id, &brush, None, PAGE).expect("begun");
    painting.apply(&dabs(&brush, &[(40.0, 40.0)])).expect("one dab fits");
    let before = painting.patch_count();
    let refused = painting.apply(&dabs(&brush, &[(10.0, 10.0), (290.0, 10.0), (290.0, 190.0), (10.0, 190.0)]));
    assert!(matches!(refused, Err(PaintError::PastLimit(_))), "{refused:?}");
    assert_eq!(painting.patch_count(), before);
    assert_eq!(painting.pixel(150, 100).to_array(), Rgba::BLACK.to_array());
}

#[test]
fn the_same_samples_paint_the_same_words() {
    let (stack, id) = noisy(PAGE, 17);
    for tool in [Tool::Paint, Tool::Erase, Tool::Smudge { strength: 0.6 }] {
        let brush = Brush { flow: 0.5, tilt: 0.7, ..Brush::paint([0.3, 0.6, 0.9], 7.0) }.doing(tool);
        let run = || {
            let mut stroke = Stroke::new(brush.clone()).expect("a brush");
            let mut painting = Painting::begin(&stack, id, &brush, None, PAGE).expect("begun");
            for i in 0..20 {
                let sample = Sample::at(20.0 + 12.0 * i as f32, 30.0 + 7.0 * i as f32, f64::from(i) * 4.0)
                    .pressing(0.3 + 0.03 * i as f32)
                    .leaning(30.0, -20.0 + 2.0 * i as f32);
                painting.apply(&stroke.push(sample).expect("a sample")).expect("applied");
            }
            painting.pixels(PAGE).expect("shown").into_iter().map(words).collect::<Vec<_>>()
        };
        assert_eq!(run(), run(), "{tool:?}");
    }
}
