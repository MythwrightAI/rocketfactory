//! The viewer on the software device held to the raster crate's CPU oracle of a view, and its cache: tiles reused,
//! made again only where a change says, and let go when the cache is full (card rocketfactory-37).
//!
//! In WebAssembly these are left out: the tests run under node, which has no WebGPU.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::OnceLock;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_gpu::{Adapter, Gpu, Viewer, block_on};
use rocketfactory_raster::view::{View, content, render};
use rocketfactory_raster::{
    Adjustment, BlendMode, Curves, F16_TOLERANCE, Format, HueSaturation, MaskDepth, Stack, TileSize,
};

fn gpu() -> &'static Gpu {
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    match GPU.get_or_init(|| block_on(Gpu::new(Adapter::Software)).map_err(|e| e.to_string())) {
        Ok(gpu) => gpu,
        Err(e) => panic!("{e}"),
    }
}

fn noise(seed: u64) -> impl FnMut() -> f32 {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1);
    move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// A document over 1100 × 900 from (−60, −40): a photo of noise, a group with a masked layer in multiply, a clipped
/// layer, and an adjustment of each kind.
fn document() -> Stack {
    let mut stack = Stack::new(Format::F16, TileSize::new(64).expect("64"), WorkingSpace::LinearSrgb);
    let mut next = noise(37);
    let photo = stack.insert(0, "photo").expect("inserted");
    let rect = Rect::new(-60, -40, 1040, 860);
    let pixels: Vec<Rgba> = (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 1.0 }).collect();
    stack.write(photo, rect, &pixels).expect("written");
    let group = stack.insert_group(None, 1, "group").expect("inserted");
    let wash = stack.insert_layer(Some(group), 0, "wash").expect("inserted");
    stack.fill_region(wash, Rect::new(100, 100, 700, 500), Rgba { r: 0.9, g: 0.5, b: 0.2, a: 0.8 }).expect("filled");
    stack.set_blend(wash, BlendMode::Multiply).expect("set");
    stack.add_mask(wash, MaskDepth::U8, true).expect("a mask");
    let ramp: Vec<f32> = (0..600 * 400).map(|i| (i % 600) as f32 / 600.0).collect();
    stack.write_mask(wash, Rect::new(100, 100, 700, 500), &ramp).expect("masked");
    let clipped = stack.insert_layer(Some(group), 1, "clipped").expect("inserted");
    stack.fill_region(clipped, Rect::new(0, 300, 1000, 340), Rgba { r: 0.1, g: 0.2, b: 1.2, a: 1.0 }).expect("filled");
    stack.set_clipped(clipped, true).expect("clipped");
    for (place, adjustment) in [
        (2, Adjustment::Curves(Curves { master: vec![(0.0, 0.05), (0.5, 0.6), (1.0, 0.95)], ..Curves::identity() })),
        (3, Adjustment::HueSaturation(HueSaturation { hue: 25.0, saturation: 0.3, lightness: 0.0 })),
    ] {
        stack.insert_adjustment(None, place, "adjust", adjustment).expect("inserted");
    }
    stack
}

/// The views the tests draw: zoomed in, at actual size, between levels, and zoomed out to levels 1 to 3; some off the
/// document's edges and at fractional places.
fn views() -> Vec<View> {
    [
        (40.0, 30.0, 0.5, 200, 150),
        (-100.0, -70.0, 1.0, 320, 240),
        (250.5, 120.25, 1.7, 300, 200),
        (0.0, 0.0, 2.0, 300, 220),
        (-200.0, -150.0, 3.5, 400, 300),
        (-300.0, -300.0, 8.0, 250, 200),
    ]
    .map(|(x, y, scale, width, height)| View { x, y, scale, width, height })
    .to_vec()
}

#[track_caller]
fn held(gpu_frame: &[[f32; 4]], cpu: &[[f32; 4]], what: &str) -> f32 {
    assert_eq!(gpu_frame.len(), cpu.len(), "{what}");
    let mut worst = 0.0f32;
    for (i, (g, c)) in gpu_frame.iter().zip(cpu).enumerate() {
        let off = (0..4).map(|k| (g[k] - c[k]).abs()).fold(0.0, f32::max);
        assert!(off <= F16_TOLERANCE, "{what}: pixel {i} is {off:e} from the oracle: the device {g:?}, the CPU {c:?}");
        worst = worst.max(off);
    }
    worst
}

#[test]
fn every_view_drawn_on_the_device_is_the_cpu_oracles_within_f16() {
    let (gpu, stack) = (gpu(), document());
    let mut viewer = block_on(Viewer::new(gpu, 128)).expect("a viewer");
    let mut worst = 0.0f32;
    for view in views() {
        let stats = block_on(viewer.draw(gpu, &stack, &view)).expect("drawn");
        let frame = block_on(viewer.read_frame(gpu)).expect("read back");
        let cpu = render(&stack, &view).expect("the oracle");
        worst = worst.max(held(&frame, &cpu, &format!("{view:?}")));
        assert!(stats.drawn > 0);
    }
    eprintln!("the viewer: {} views within {worst:.2e} of the CPU", views().len());
}

#[test]
fn a_second_frame_reuses_every_tile_and_a_change_makes_again_only_the_tiles_it_reaches() {
    let (gpu, mut stack) = (gpu(), document());
    let mut viewer = block_on(Viewer::new(gpu, 128)).expect("a viewer");
    let view = View { x: 0.0, y: 0.0, scale: 1.0, width: 768, height: 512 };
    let first = block_on(viewer.draw(gpu, &stack, &view)).expect("drawn");
    assert_eq!((first.composited, first.drawn), (6, 6), "{first:?}");
    let again = block_on(viewer.draw(gpu, &stack, &view)).expect("drawn");
    assert_eq!((again.composited, again.reused), (0, 6), "{again:?}");
    // Paint inside one tile: only that tile is made again, and the frame is the new stack's.
    let photo = stack.layers()[0].id();
    let changed = stack
        .fill_region(photo, Rect::new(300, 20, 340, 60), Rgba { r: 0.0, g: 1.0, b: 0.0, a: 1.0 })
        .expect("painted");
    viewer.invalidate(changed);
    let after = block_on(viewer.draw(gpu, &stack, &view)).expect("drawn");
    assert_eq!((after.composited, after.reused), (1, 5), "{after:?}");
    let frame = block_on(viewer.read_frame(gpu)).expect("read back");
    held(&frame, &render(&stack, &view).expect("the oracle"), "after the change");
    // Zoomed out to level 2, the change reaches one tile there and the level-1 tile under it.
    let out = View { x: 0.0, y: 0.0, scale: 4.0, width: 300, height: 250 };
    block_on(viewer.draw(gpu, &stack, &out)).expect("drawn");
    let changed =
        stack.fill_region(photo, Rect::new(10, 10, 20, 20), Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 }).expect("painted");
    viewer.invalidate(changed);
    let stats = block_on(viewer.draw(gpu, &stack, &out)).expect("drawn");
    assert_eq!((stats.composited, stats.downsampled), (1, 2), "{stats:?}");
    let frame = block_on(viewer.read_frame(gpu)).expect("read back");
    held(&frame, &render(&stack, &out).expect("the oracle"), "zoomed out after the change");
}

#[test]
fn a_cache_of_the_slots_a_view_holds_at_once_draws_it_and_one_fewer_refuses_it_leaving_the_cache_as_it_was() {
    let (gpu, stack) = (gpu(), document());
    // Zoomed out to level 3, a 250 × 200 view reaches four tiles, each made of 64 level-0 tiles, depth first: it
    // holds 4 + 3 × 3 + 1 = 14 slots at once.
    let out = View { x: -300.0, y: -300.0, scale: 8.0, width: 250, height: 200 };
    let shown = out.tiles().iter().filter(|key| !key.rect().intersect(content(&stack)).is_empty()).count() as u64;
    let needed = View::held_at_once(shown, out.level());
    assert_eq!((shown, needed), (4, 14));
    let mut viewer = block_on(Viewer::new(gpu, needed as u32)).expect("a viewer");
    block_on(viewer.draw(gpu, &stack, &out)).expect("drawn through a cache of just enough");
    held(&block_on(viewer.read_frame(gpu)).expect("read"), &render(&stack, &out).expect("the oracle"), "small cache");
    // One slot fewer: a view at actual size is drawn and cached, then the zoomed-out view is refused before anything
    // is made, and the cache still holds every tile of the first.
    let mut fewer = block_on(Viewer::new(gpu, needed as u32 - 1)).expect("a viewer");
    let near = View { x: 0.0, y: 0.0, scale: 1.0, width: 700, height: 500 };
    let first = block_on(fewer.draw(gpu, &stack, &near)).expect("drawn");
    let cached = fewer.cached_tiles();
    assert_eq!((first.composited, cached), (6, 6), "{first:?}");
    let refused = block_on(fewer.draw(gpu, &stack, &out)).expect_err("one slot too few");
    assert_eq!(refused.code(), "too_large", "{refused}");
    assert!(refused.to_string().contains("needs 14 slots"), "{refused}");
    assert_eq!(fewer.cached_tiles(), cached);
    let again = block_on(fewer.draw(gpu, &stack, &near)).expect("drawn");
    assert_eq!((again.composited, again.reused), (0, 6), "{again:?}");
    // A view at actual size reaching more tiles than the cache has slots is refused, in a sentence; so is a view past
    // its size or with no scale, and a frame larger than the device binds.
    let wide = View { x: -60.0, y: -40.0, scale: 1.0, width: 1100, height: 900 };
    for (view, why) in [
        (wide, "more tiles than slots"),
        (View { width: 9000, ..near }, "wider than a view may be"),
        (View { scale: f32::NAN, ..near }, "no scale"),
        (View { scale: 8192.0, ..near }, "a scale of 2^13"),
        (View { scale: f32::MAX, ..near }, "the largest scale"),
    ] {
        let refused = block_on(fewer.draw(gpu, &stack, &view)).expect_err(why);
        assert_eq!(refused.code(), "too_large", "{why}: {refused}");
    }
    assert_eq!(fewer.cached_tiles(), cached);
    assert!(block_on(Viewer::new(gpu, 0)).is_err() && block_on(Viewer::new(gpu, 257)).is_err());
}

#[test]
fn a_cached_frame_is_exactly_a_fresh_viewers_through_changes_and_a_cache_that_lets_go() {
    let gpu = gpu();
    let mut stack = document();
    let layers: Vec<_> = stack.layers().iter().map(|layer| layer.id()).collect();
    let mut cached = block_on(Viewer::new(gpu, 20)).expect("a viewer");
    let mut next = noise(41);
    let scales = [0.5, 1.0, 1.5, 2.0, 3.0, 5.0, 9.0];
    let mut drawn = 0;
    for step in 0..40 {
        if step % 3 == 2 {
            // A change: a small fill on a layer, its region let go of.
            let layer = layers[(next() * layers.len() as f32) as usize % layers.len()];
            let (x, y) = ((next() * 1100.0) as i32 - 60, (next() * 900.0) as i32 - 40);
            let colour = Rgba { r: next(), g: next(), b: next(), a: 0.5 + next() / 2.0 };
            let changed = stack.fill_region(layer, Rect::at((x, y), 20, 30), colour).expect("filled");
            cached.invalidate(changed);
        }
        let view = View {
            x: next() * 1600.0 - 400.0,
            y: next() * 1300.0 - 400.0,
            scale: scales[(next() * scales.len() as f32) as usize % scales.len()],
            width: 64 + (next() * 236.0) as u32,
            height: 64 + (next() * 186.0) as u32,
        };
        if block_on(cached.draw(gpu, &stack, &view)).is_err() {
            continue;
        }
        let mut fresh = block_on(Viewer::new(gpu, 256)).expect("a viewer");
        block_on(fresh.draw(gpu, &stack, &view)).expect("drawn");
        let (a, b) = (block_on(cached.read_frame(gpu)).expect("read"), block_on(fresh.read_frame(gpu)).expect("read"));
        let bits = |frame: &[[f32; 4]]| frame.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert!(bits(&a) == bits(&b), "step {step}: {view:?} drawn from the cache differs from a fresh viewer's");
        drawn += 1;
    }
    assert!(drawn >= 30, "only {drawn} of 40 views fitted the cache");
}

#[test]
fn a_tile_cut_where_the_canvas_ends_is_drawn_with_each_pixel_at_its_place_and_empty_tiles_are_not_kept() {
    let gpu = gpu();
    let mut stack = Stack::new(Format::F16, TileSize::new(64).expect("64"), WorkingSpace::LinearSrgb);
    let layer = stack.insert(0, "edge").expect("inserted");
    let mut next = noise(43);
    let edge = Rect::new(i32::MAX - 300, 0, i32::MAX, 40);
    let pixels: Vec<Rgba> = (0..edge.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 1.0 }).collect();
    stack.write(layer, edge, &pixels).expect("written");
    let mut viewer = block_on(Viewer::new(gpu, 16)).expect("a viewer");
    let view = View { x: (i32::MAX - 512) as f32, y: 0.0, scale: 1.0, width: 600, height: 40 };
    block_on(viewer.draw(gpu, &stack, &view)).expect("drawn");
    let frame = block_on(viewer.read_frame(gpu)).expect("read");
    held(&frame, &render(&stack, &view).expect("the oracle"), "at the canvas's edge");
    let columns = view.columns();
    for (i, pixel) in frame.iter().enumerate() {
        let (x, y) = (columns[i % 600], (i / 600) as i32);
        let shown = stack.layers()[0].pixels().get(x, y);
        // Past the canvas's last pixel, nothing.
        let want =
            if x == i32::MAX { [0.0; 4] } else { [shown.r * shown.a, shown.g * shown.a, shown.b * shown.a, shown.a] };
        assert!((0..4).all(|k| (pixel[k] - want[k]).abs() <= F16_TOLERANCE), "({x}, {y}): {pixel:?}, not {want:?}");
    }
    // Panning over blank canvas keeps nothing.
    let kept = viewer.cached_tiles();
    for i in 0..50 {
        let blank = View { x: 1.0e6 + 300.0 * i as f32, y: 1.0e6, scale: 1.0, width: 600, height: 400 };
        block_on(viewer.draw(gpu, &stack, &blank)).expect("drawn");
    }
    assert_eq!(viewer.cached_tiles(), kept);
}
