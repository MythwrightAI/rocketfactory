//! The viewer on the software device held to the raster crate's CPU oracle of a view, and its cache: tiles reused,
//! made again only where a change says, and let go when the cache is full (card rocketfactory-37).
//!
//! In WebAssembly these are left out: the tests run under node, which has no WebGPU.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::OnceLock;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_gpu::{Adapter, Gpu, Viewer, block_on};
use rocketfactory_raster::view::{View, render};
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
fn a_small_cache_lets_go_of_tiles_no_frame_holds_and_refuses_a_view_larger_than_it() {
    let (gpu, stack) = (gpu(), document());
    // Zoomed out to level 3, a 250 × 200 view reaches one tile made of 64 level-0 tiles: depth first, sixteen slots do.
    let mut viewer = block_on(Viewer::new(gpu, 16)).expect("a viewer");
    let out = View { x: -300.0, y: -300.0, scale: 8.0, width: 250, height: 200 };
    block_on(viewer.draw(gpu, &stack, &out)).expect("drawn through a small cache");
    held(&block_on(viewer.read_frame(gpu)).expect("read"), &render(&stack, &out).expect("the oracle"), "small cache");
    // A view at actual size reaching more tiles than the cache has slots is refused, in a sentence.
    let wide = View { x: -60.0, y: -40.0, scale: 1.0, width: 1100, height: 900 };
    let refused = block_on(viewer.draw(gpu, &stack, &wide)).expect_err("more tiles than slots");
    assert_eq!(refused.code(), "too_large", "{refused}");
    assert!(block_on(Viewer::new(gpu, 0)).is_err() && block_on(Viewer::new(gpu, 257)).is_err());
}
