//! A view's CPU oracle: its level, the pixels it shows, the tiles it reaches, and mip levels made from their children.

use rocketfactory_colour::half;
use rocketfactory_core::Limits;
use rocketfactory_core::Rect;
use rocketfactory_raster::view::{
    MOST_SCALE, MOST_VIEW_PIXELS, MOST_VIEW_SIDE, TILE_BYTES, TileKey, VIEW_TILE, View, composite_tile,
    composite_tile_in, downsample, quantize, remake_region, remake_region_in, render,
};
use rocketfactory_raster::{Format, StackError, composite};

use super::{noise, rgba, stack};

#[test]
fn a_view_draws_from_the_coarsest_level_no_larger_than_its_pixels() {
    let view = |scale| View { x: 0.0, y: 0.0, scale, width: 10, height: 10 };
    let levels: Vec<u32> =
        [0.25, 1.0, 1.99, 2.0, 3.9, 4.0, 33.0, 1.0e9, f32::NAN].iter().map(|s| view(*s).level()).collect();
    assert_eq!(levels, [0, 0, 0, 1, 1, 2, 5, 12, 0]);
    // Each column shows the level pixel under its centre.
    let zoomed = View { x: -3.0, y: 10.5, scale: 0.5, width: 4, height: 3 };
    assert_eq!(zoomed.columns(), [-3, -3, -2, -2]);
    assert_eq!(zoomed.rows(), [10, 11, 11]);
    let out = View { x: 0.0, y: 0.0, scale: 3.0, width: 4, height: 1 };
    assert_eq!((out.level(), out.columns()), (1, vec![0, 2, 3, 5]));
    // The tiles it reaches, at its level, row by row.
    let wide = View { x: -10.0, y: 250.0, scale: 1.0, width: 300, height: 20 };
    let tiles: Vec<(i32, i32)> = wide.tiles().iter().map(|k| (k.x, k.y)).collect();
    assert_eq!(tiles, [(-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)]);
    assert!(View { width: 0, ..wide }.tiles().is_empty());
}

#[test]
fn a_tile_covers_twice_the_document_a_level_up_and_its_children_are_the_four_below() {
    let key = TileKey { level: 2, x: -1, y: 3 };
    assert_eq!(key.rect(), Rect::new(-1024, 3072, 0, 4096));
    let children = key.children().expect("level 2 has children");
    assert_eq!(children.map(|c| (c.level, c.x, c.y)), [(1, -2, 6), (1, -1, 6), (1, -2, 7), (1, -1, 7)]);
    assert!(TileKey { level: 0, x: 0, y: 0 }.children().is_none());
    assert_eq!(TileKey { level: 0, x: 0, y: 0 }.rect().width(), VIEW_TILE);
}

#[test]
fn a_coarser_tile_is_the_mean_of_each_2_by_2_block_of_its_children_and_nothing_where_a_child_is_none() {
    let side = VIEW_TILE as usize;
    let mut next = noise(51);
    let child: Vec<[u16; 4]> = (0..side * side).map(|_| [next(), next(), next(), next()].map(half::encode)).collect();
    let out = downsample([Some(&child), None, None, Some(&child)]);
    for (x, y) in [(0, 0), (127, 5), (200, 200), (255, 255)] {
        let pixel = out[y * side + x].map(half::decode);
        if (x < 128) != (y < 128) {
            assert_eq!(pixel, [0.0; 4], "({x}, {y}) is under no child");
            continue;
        }
        let (cx, cy) = ((x % 128) * 2, (y % 128) * 2);
        let at = |dx: usize, dy: usize| child[(cy + dy) * side + cx + dx].map(half::decode);
        for (k, got) in pixel.iter().enumerate() {
            let mean = (at(0, 0)[k] + at(1, 0)[k] + at(0, 1)[k] + at(1, 1)[k]) / 4.0;
            assert!((got - mean).abs() <= mean.abs() * 2f32.powi(-10) + 1.0e-7, "({x}, {y})");
        }
    }
}

#[test]
fn at_actual_size_a_view_is_the_composite_and_zoomed_out_its_means_as_halves() {
    let mut stack = stack(Format::F16, 64);
    let layer = stack.insert(0, "layer").expect("inserted");
    let rect = Rect::new(-40, -40, 600, 300);
    let mut next = noise(53);
    let pixels: Vec<_> = (0..rect.area()).map(|_| rgba(next(), next(), next(), next())).collect();
    stack.write(layer, rect, &pixels).expect("written");
    // Actual size, at integer places: each pixel is the composite's, as a half.
    let view = View { x: -50.0, y: -20.0, scale: 1.0, width: 400, height: 200 };
    let drawn = render(&stack, &view).expect("drawn");
    let cpu = composite(&stack, Rect::at((-50, -20), 400, 200)).expect("composited");
    for (d, c) in drawn.iter().zip(&cpu) {
        assert_eq!(*d, quantize(*c).map(half::decode));
    }
    // At half size, each pixel is the mean of a 2 × 2 block of level 0, from the tile made of them.
    let half_size = View { x: 0.0, y: 0.0, scale: 2.0, width: 128, height: 64 };
    let drawn = render(&stack, &half_size).expect("drawn");
    let tile = composite_tile(&stack, TileKey { level: 0, x: 0, y: 0 }).expect("a tile");
    let level1 = downsample([Some(&tile), None, None, None]);
    for (i, pixel) in drawn.iter().enumerate() {
        let (x, y) = (i % 128, i / 128);
        assert_eq!(*pixel, level1[y * 256 + x].map(half::decode), "({x}, {y})");
    }
    // Far from anything, nothing.
    let away = View { x: 5000.0, y: 5000.0, scale: 1.0, width: 8, height: 8 };
    assert!(render(&stack, &away).expect("drawn").iter().all(|p| *p == [0.0; 4]));
}

#[test]
fn a_view_is_checked_before_anything_is_worked_out_for_it() {
    let view = View { x: 0.0, y: 0.0, scale: 1.0, width: 640, height: 480 };
    assert_eq!(view.check(), Ok(()));
    for (bad, past) in [
        (View { width: MOST_VIEW_SIDE + 1, ..view }, true),
        (View { width: MOST_VIEW_SIDE, height: MOST_VIEW_SIDE, ..view }, true),
        (View { x: f32::NAN, ..view }, false),
        (View { y: f32::INFINITY, ..view }, false),
        (View { scale: 0.0, ..view }, false),
        (View { scale: f32::NAN, ..view }, false),
        (View { scale: MOST_SCALE, ..view }, false),
        (View { scale: f32::MAX, ..view }, false),
    ] {
        let refused = bad.check().expect_err("refused");
        assert_eq!(matches!(refused, StackError::PastLimit(_)), past, "{bad:?}: {refused}");
        assert!(refused.to_string().ends_with('.'), "{refused}");
    }
    assert!(u64::from(MOST_VIEW_SIDE) * u64::from(MOST_VIEW_SIDE / 2) <= MOST_VIEW_PIXELS);
    // Just below the most scale a view passes, at level 12; the largest view there reaches at most 65 × 33 tiles.
    let widest =
        View { x: -1.0e9, y: -3.0e8, scale: MOST_SCALE - 1.0, width: MOST_VIEW_SIDE, height: MOST_VIEW_SIDE / 2 };
    assert_eq!((widest.check(), widest.level()), (Ok(()), 12));
    assert!(widest.tiles().len() <= 65 * 33, "{}", widest.tiles().len());
    // What a render holds at once is counted against the stack's bytes before anything is made: a level-3 view of
    // one tile holds 1 + 3 × 3 + 1 = 11 tiles of 512 KiB.
    assert_eq!(View::held_at_once(1, 3), 11);
    assert_eq!(View::held_at_once(6, 0), 6);
    let small = Limits { decompressed_bytes: 10 * TILE_BYTES, ..Limits::DEFAULT };
    let mut stack = stack(Format::F16, 256).with_limits(small);
    let layer = stack.insert(0, "layer").expect("inserted");
    stack.fill_region(layer, Rect::new(0, 0, 2048, 2048), rgba(0.5, 0.5, 0.5, 1.0)).expect("filled");
    let out = View { x: 0.0, y: 0.0, scale: 8.0, width: 200, height: 200 };
    assert!(matches!(render(&stack, &out), Err(StackError::PastLimit(_))));
    let near = View { x: 0.0, y: 0.0, scale: 1.0, width: 200, height: 200 };
    assert_eq!(render(&stack, &near).expect("one tile and its frame").len(), 200 * 200);
    for scale in [MOST_SCALE, f32::MAX] {
        assert!(matches!(render(&stack, &View { scale, ..near }), Err(StackError::NotAView(_))), "{scale}");
    }
}

#[test]
fn a_tile_cut_where_the_canvas_ends_keeps_each_pixel_at_its_place() {
    let mut stack = stack(Format::F16, 64);
    let layer = stack.insert(0, "layer").expect("inserted");
    let mut next = noise(57);
    // Along the canvas's right edge, where the last tile is cut by a pixel, and its left, where a tile begins.
    let right = Rect::new(i32::MAX - 300, 0, i32::MAX, 40);
    let left = Rect::new(i32::MIN, 0, i32::MIN + 300, 40);
    for rect in [right, left] {
        let pixels: Vec<_> = (0..rect.area()).map(|_| rgba(next(), next(), next(), 1.0)).collect();
        stack.write(layer, rect, &pixels).expect("written");
    }
    // The last tile's rect is 255 pixels wide, and the first's begins where the canvas does.
    let last = TileKey { level: 0, x: i32::MAX / 256, y: 0 };
    assert_eq!(last.rect().width(), 255);
    let first = TileKey { level: 0, x: i32::MIN / 256, y: 0 };
    assert_eq!((first.rect().x0, first.origin().0), (i32::MIN, i64::from(i32::MIN)));
    // Each view pixel is the composite's pixel at its column, and nothing past the canvas.
    for x in [(i32::MAX - 512) as f32, i32::MIN as f32] {
        let view = View { x, y: 0.0, scale: 1.0, width: 600, height: 40 };
        let drawn = render(&stack, &view).expect("drawn");
        let columns = view.columns();
        for (i, pixel) in drawn.iter().enumerate() {
            let (column, row) = (columns[i % 600], (i / 600) as i32);
            let expected = if column == i32::MAX {
                [0.0; 4]
            } else {
                let one = composite(&stack, Rect::new(column, row, column + 1, row + 1)).expect("a pixel");
                quantize(one[0]).map(half::decode)
            };
            assert_eq!(*pixel, expected, "column {column}, row {row}");
        }
    }
}

/// A block cut at the canvas is held to the limits whole, as compositing it whole would be, before anything is
/// allocated. The council's case: a 33 × 33 canvas, whose block at level 5 is 64 × 64, under 40,000 bytes. The inside
/// alone is 21,780 bytes at 20 a pixel and fits; the block at 8 a pixel, 32,768, would fit too; at the 20 a pixel
/// compositing it asks, 81,920, it does not. It is refused as `remake_region` refuses it, and the tile is left as it was.
#[test]
fn a_block_cut_at_the_canvas_is_held_to_the_limits_whole_before_anything_is_allocated() {
    let canvas = Rect::new(0, 0, 33, 33);
    let mut stack = stack(Format::F16, 32);
    let layer = stack.insert(0, "layer").expect("inserted");
    stack.fill_region(layer, Rect::new(-5, -5, 50, 50), rgba(0.25, 0.5, 0.75, 1.0)).expect("filled");
    let tight = stack.clone().with_limits(Limits { decompressed_bytes: 40_000, ..Limits::DEFAULT });
    let key = TileKey { level: 5, x: 0, y: 0 };
    let block = Rect::new(0, 0, 64, 64);
    // The charges by hand, one buffer of 16 bytes a pixel and the mask a run reads beside it, 4: the inside 21,780, the
    // block 81,920 at 20 a pixel and 32,768 at 8, against 40,000.
    assert!(composite(&tight, canvas).is_ok(), "the inside alone fits");
    let whole = composite(&tight, block).expect_err("the block whole does not");
    assert!(matches!(whole, StackError::PastLimit(_)), "{whole}");
    // Refused, as the block made with no canvas is, and the tile untouched.
    let before = vec![[7u16; 4]; (VIEW_TILE * VIEW_TILE) as usize];
    let mut tile = before.clone();
    assert_eq!(remake_region_in(&tight, key, &mut tile, canvas, canvas), Err(whole.clone()));
    assert_eq!(remake_region(&tight, key, &mut tile, canvas), Err(whole));
    assert!(tile == before, "a refused block leaves the tile as it was");
    // Within the stack's own limits it is made, to the word the tile made from level 0 cut to the canvas and halved.
    let mut made = composite_tile_in(&stack, TileKey { level: 0, x: 0, y: 0 }, canvas).expect("level 0");
    for _ in 1..=5 {
        made = downsample([Some(&made), None, None, None]);
    }
    let mut tile = vec![[0u16; 4]; (VIEW_TILE * VIEW_TILE) as usize];
    assert_eq!(remake_region_in(&stack, key, &mut tile, canvas, canvas), Ok(block));
    assert!(tile == made, "the block made again is the tile made whole");
}

/// A block that the canvas misses, its corner at the edge of `i32` in x and again in y: it is made transparent in the
/// tile, the rest of the tile left as it was, and the block given back, with no offset of it overflowing.
#[test]
fn a_block_the_canvas_misses_at_the_edge_of_i32_is_made_transparent_and_the_rest_of_its_tile_left_as_it_was() {
    let canvas = Rect::new(0, 0, 301, 203);
    let mut stack = stack(Format::F16, 64);
    let layer = stack.insert(0, "layer").expect("inserted");
    stack.fill_region(layer, Rect::new(0, 0, 301, 203), rgba(0.25, 0.5, 0.75, 1.0)).expect("filled");
    let side = VIEW_TILE as usize;
    for (key, region) in [
        (TileKey { level: 0, x: i32::MIN / 256, y: 0 }, Rect::new(i32::MIN, 3, i32::MIN + 10, 12)),
        (TileKey { level: 0, x: 0, y: i32::MIN / 256 }, Rect::new(5, i32::MIN, 17, i32::MIN + 7)),
    ] {
        let mut tile = vec![[7u16; 4]; side * side];
        assert_eq!(remake_region_in(&stack, key, &mut tile, region, canvas), Ok(region), "{region:?}");
        let (ox, oy) = key.origin();
        for (i, word) in tile.iter().enumerate() {
            let (x, y) = (ox + (i % side) as i64, oy + (i / side) as i64);
            let inside = x >= i64::from(region.x0)
                && x < i64::from(region.x1)
                && y >= i64::from(region.y0)
                && y < i64::from(region.y1);
            assert_eq!(*word, if inside { [0; 4] } else { [7; 4] }, "{region:?}: ({x}, {y})");
        }
    }
}
