//! A view's CPU oracle: its level, the pixels it shows, the tiles it reaches, and mip levels made from their children.

use rocketfactory_colour::half;
use rocketfactory_core::Rect;
use rocketfactory_raster::view::{TileKey, VIEW_TILE, View, composite_tile, downsample, quantize, render};
use rocketfactory_raster::{Format, composite};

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
