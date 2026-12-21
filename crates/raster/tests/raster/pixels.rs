//! A layer's pixels as tiles over an unbounded canvas.

use rocketfactory_core::Rect;
use rocketfactory_raster::{Format, Held, LayerId, Stack, Stored};

use super::{noise, rgba, stack};

fn one_layer(format: Format, side: u32) -> (Stack, LayerId) {
    let mut stack = stack(format, side);
    let id = stack.insert(0, "paint").expect("a layer");
    (stack, id)
}

#[test]
fn what_is_written_is_read_back_across_tile_edges_and_on_both_sides_of_the_origin() {
    for format in [Format::F16, Format::U16] {
        let (mut stack, id) = one_layer(format, 32);
        let rect = Rect::new(-45, -20, 70, 37);
        let mut next = noise(7);
        let pixels: Vec<_> = (0..rect.area()).map(|_| rgba(next(), next(), next(), 0.25 + next() * 0.75)).collect();
        assert_eq!(stack.write(id, rect, &pixels), Ok(rect));
        let layer = stack.layer(id).expect("the layer");
        // Columns -64..96 and rows -32..64 of 32-pixel tiles: 5 by 3.
        assert_eq!(layer.pixels().tile_count(), 15, "{}", format.name());
        assert_eq!(layer.pixels().bounds(), Rect::new(-64, -32, 96, 64));
        let back = stack.read(id, rect).expect("read");
        for (given, kept) in pixels.iter().zip(&back) {
            assert_eq!(*kept, format.load(format.store(*given)), "each pixel is what its words store");
        }
        // Around it, nothing: read past the edges is transparent.
        let around = stack.read(id, Rect::new(-100, -100, 200, 200)).expect("read");
        let transparent = around.iter().filter(|p| p.a == 0.0).count() as u64;
        assert_eq!(transparent, 300 * 300 - rect.area());
        assert_eq!(layer.pixels().get(-45, -20), back[0]);
        assert_eq!(layer.pixels().get(-46, -20).a, 0.0);
    }
}

#[test]
fn a_fill_keeps_the_tiles_it_covers_whole_as_one_pixel_and_clearing_lets_tiles_go() {
    let (mut stack, id) = one_layer(Format::F16, 64);
    // 0..1000 covers tiles 0..15 whole on each axis, and cuts the sixteenth (960..1024).
    let rect = Rect::new(0, 0, 1000, 1000);
    stack.fill_region(id, rect, rgba(0.2, 0.4, 0.6, 1.0)).expect("a fill");
    let pixels = stack.layer(id).expect("the layer").pixels();
    assert_eq!((pixels.tile_count(), pixels.solid_tile_count()), (16 * 16, 15 * 15));
    assert_eq!(pixels.get(999, 999), pixels.get(0, 0));
    assert_eq!(pixels.get(1000, 999).a, 0.0);
    // A partial write onto a solid tile spreads it, and a write that makes a tile one colour again folds it.
    let dab = Rect::new(10, 10, 20, 20);
    stack.write(id, dab, &vec![rgba(1.0, 0.0, 0.0, 1.0); 100]).expect("a dab");
    assert_eq!(stack.layer(id).expect("the layer").pixels().solid_tile_count(), 15 * 15 - 1);
    stack.fill_region(id, dab, rgba(0.2, 0.4, 0.6, 1.0)).expect("painted back");
    assert_eq!(stack.layer(id).expect("the layer").pixels().solid_tile_count(), 15 * 15);
    // Clearing all but a corner lets every other tile go.
    stack.clear_region(id, Rect::new(64, 0, 1000, 1000)).expect("cleared");
    stack.clear_region(id, Rect::new(0, 64, 64, 1000)).expect("cleared");
    let pixels = stack.layer(id).expect("the layer").pixels();
    assert_eq!((pixels.tile_count(), pixels.bounds()), (1, Rect::new(0, 0, 64, 64)));
    stack.clear_region(id, Rect::new(-5, -5, 70, 70)).expect("cleared");
    assert_eq!(stack.layer(id).expect("the layer").pixels().tile_count(), 0);
}

#[test]
fn writing_transparency_where_nothing_is_stored_stores_nothing() {
    let (mut stack, id) = one_layer(Format::U16, 32);
    stack.write(id, Rect::new(5, 5, 50, 50), &vec![rgba(0.5, 0.5, 0.5, 0.0); 45 * 45]).expect("written");
    stack.clear_region(id, Rect::new(-1000, -1000, 1000, 1000)).expect("cleared");
    assert_eq!(stack.layer(id).expect("the layer").pixels().tile_count(), 0);
}

#[test]
fn tiles_reach_the_edges_of_the_canvas_without_overflowing() {
    let (mut stack, id) = one_layer(Format::F16, 1024);
    let corner = Rect::new(i32::MAX - 3, i32::MIN, i32::MAX, i32::MIN + 2);
    stack.write(id, corner, &[rgba(1.0, 1.0, 1.0, 1.0); 6]).expect("written at the corner");
    let pixels = stack.layer(id).expect("the layer").pixels();
    assert_eq!(pixels.get(i32::MAX - 1, i32::MIN + 1).a, 1.0);
    assert_eq!(stack.read(id, corner).expect("read").len(), 6);
    let bounds = pixels.bounds();
    assert!(bounds.x1 == i32::MAX && bounds.y0 == i32::MIN, "{bounds:?}");
}

#[test]
fn a_fill_never_sets_whole_a_tile_cut_where_the_canvas_ends() {
    // The last tile's column holds the pixel at i32::MAX, which no rect reaches: a fill covering the rest of the tile
    // must not paint it.
    let (mut stack, id) = one_layer(Format::F16, 32);
    let edge = Rect::new(i32::MAX - 31, 0, i32::MAX, 32);
    stack.fill_region(id, edge, rgba(1.0, 1.0, 1.0, 1.0)).expect("filled");
    let pixels = stack.layer(id).expect("the layer").pixels();
    assert_eq!(pixels.get(i32::MAX - 1, 5).a, 1.0);
    assert_eq!(pixels.get(i32::MAX, 5).a, 0.0, "outside every rect, never written");
    assert_eq!(pixels.solid_tile_count(), 0);
}

#[test]
fn an_integer_layer_keeps_colour_under_no_alpha_and_lets_go_only_of_all_zero_tiles() {
    let (mut stack, id) = one_layer(Format::U16, 32);
    let colour = rgba(0.25, 0.5, 0.75, 0.0);
    stack.fill_region(id, Rect::new(0, 0, 32, 32), colour).expect("filled");
    let pixels = stack.layer(id).expect("the layer").pixels();
    assert_eq!(pixels.tile_count(), 1, "colour under no alpha is kept, so the tile is");
    assert_eq!(pixels.get(3, 3), Format::U16.load(Format::U16.store(colour)));
    stack.clear_region(id, Rect::new(0, 0, 32, 32)).expect("cleared");
    assert_eq!(stack.layer(id).expect("the layer").pixels().tile_count(), 0);
}

#[test]
fn a_tile_held_keeps_its_place_until_written_and_a_write_moves_it_to_a_new_one() {
    let (mut stack, id) = one_layer(Format::F16, 64);
    let mut next = noise(61);
    let rect = Rect::new(0, 0, 128, 64);
    let pixels: Vec<_> = (0..rect.area()).map(|_| rgba(next(), next(), next(), 1.0)).collect();
    stack.write(id, rect, &pixels).expect("written");
    stack.fill_region(id, Rect::new(128, 0, 192, 64), rgba(0.5, 0.5, 0.5, 1.0)).expect("filled");
    let places = |stack: &Stack| -> Vec<((i32, i32), Option<usize>)> {
        let layer = stack.layers()[0];
        layer
            .pixels()
            .stored(Rect::new(0, 0, 192, 64))
            .map(|(at, tile)| (at, if let Stored::Words(shared) = tile { Some(shared.place()) } else { None }))
            .collect()
    };
    let before = places(&stack);
    // Two tiles of pixels and one solid, with their column and row.
    assert_eq!(
        before.iter().map(|(at, p)| (*at, p.is_some())).collect::<Vec<_>>(),
        [((0, 0), true), ((1, 0), true), ((2, 0), false)]
    );
    let held: Vec<Held> = stack.layers()[0]
        .pixels()
        .stored(rect)
        .filter_map(|(_, tile)| if let Stored::Words(shared) = tile { Some(shared.hold()) } else { None })
        .collect();
    assert!(held.iter().zip(&before).all(|(h, (_, p))| Some(h.place()) == *p && h.alive()));
    // Nothing written: the same places. A write to the first tile, the stack its only holder, moves it; the second
    // keeps its place, and the old place stays reserved while held, its pixels let go.
    assert_eq!(places(&stack), before);
    stack.write(id, Rect::new(3, 3, 4, 4), &[rgba(1.0, 0.0, 0.0, 1.0)]).expect("written");
    let after = places(&stack);
    assert_ne!(after[0].1, before[0].1);
    assert_eq!(after[1].1, before[1].1);
    assert!(!held[0].alive() && held[1].alive());
    assert_eq!(held[0].place(), before[0].1.expect("a place"));
}

#[test]
fn prepared_regions_match_writes_including_shared_edges_solid_and_absent_tiles() {
    let (mut direct, id) = one_layer(Format::F16, 32);
    let whole = Rect::new(-32, 0, 0, 32);
    let mut next = noise(31);
    let mut prepared = direct.clone();
    for (rect, solid) in [
        (whole, None),
        (Rect::new(-10, -4, 4, 5), None),
        (Rect::new(i32::MAX - 31, 0, i32::MAX, 32), None),
        (whole, Some(rgba(1.0, 0.0, 0.0, 1.0))),
        (whole, Some(rgba(0.0, 0.0, 0.0, 0.0))),
    ] {
        let pixels: Vec<_> =
            (0..rect.area()).map(|_| solid.unwrap_or_else(|| rgba(next(), -next(), 2.0 * next(), next()))).collect();
        let snapshot = prepared.clone();
        let region = snapshot.prepare_write(rect, &pixels, |p| *p).expect("prepare");
        assert_eq!(prepared.write_prepared(id, region), Ok(rect));
        assert_eq!(snapshot, direct);
        direct.write(id, rect, &pixels).expect("write");
        assert_eq!(prepared, direct);
    }
}

#[test]
fn prepared_writes_check_both_stacks_before_allocating_or_replacing_tiles() {
    use rocketfactory_core::Limits;
    use rocketfactory_raster::StackError;
    let (source, id) = one_layer(Format::F16, 32);
    let rect = Rect::new(0, 0, 32, 32);
    let pixels = vec![rgba(1.0, 0.0, 0.0, 1.0); 1024];
    let prepare = || source.prepare_write(rect, &pixels, |p| *p).expect("prepare");
    assert!(matches!(source.prepare_write(rect, &pixels[..1], |p| *p), Err(StackError::WrongLength { .. })));
    let mut short = source.clone().with_limits(Limits { decompressed_bytes: 8191, ..Limits::DEFAULT });
    assert!(matches!(short.prepare_write(rect, &pixels, |_| panic!("over budget")), Err(StackError::PastLimit(_))));
    let before = short.clone();
    assert!(matches!(short.write_prepared(id, prepare()), Err(StackError::PastLimit(_))));
    assert_eq!(short, before);
    let (mut integer, layer) = one_layer(Format::U16, 32);
    assert_eq!(integer.write_prepared(layer, prepare()), Err(StackError::EncodedWords));
}
