//! The viewer on the software device held to the raster crate's CPU oracle of a view, and its cache: tiles reused,
//! made again only where a change says, and let go when the cache is full (card rocketfactory-37).
//!
//! In WebAssembly they run in a browser, as every test binary of this crate does (`browser/mod.rs`), but for those
//! that draw within a budget (`draw_within`): a budget needs a clock and a wait on the device, and a browser's
//! WebAssembly here has no clock and its WebGPU cannot be waited on, so those 15 run natively alone (`test-counts`
//! says how many, and why). Budgeted drawing is untested in a browser until it has both.

pub mod browser;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use rocketfactory_colour::half;
#[cfg(not(target_arch = "wasm32"))]
use rocketfactory_gpu::block_on;
use rocketfactory_gpu::{Gpu, MOST_SLOTS, SLOT_BYTES, StripCost, Viewer};
#[cfg(not(target_arch = "wasm32"))]
use rocketfactory_raster::view::{TileKey, TileWords, composite_tile, downsample};
use rocketfactory_raster::view::{View, content, render};
use rocketfactory_raster::{
    Adjustment, BlendMode, Curves, F16_TOLERANCE, Format, HueSaturation, MaskDepth, Stack, TileSize,
};

/// The software device, made once for every test.
#[cfg(not(target_arch = "wasm32"))]
fn gpu_now() -> &'static Gpu {
    use std::sync::OnceLock;
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    match GPU.get_or_init(|| block_on(Gpu::new(rocketfactory_gpu::Adapter::Software)).map_err(|e| e.to_string())) {
        Ok(gpu) => gpu,
        Err(e) => panic!("{e}"),
    }
}

/// The software device, for a test written once for both places.
#[cfg(not(target_arch = "wasm32"))]
async fn gpu() -> &'static Gpu {
    gpu_now()
}

/// The browser's device; each test runs in a page of its own, so each makes it once.
#[cfg(target_arch = "wasm32")]
async fn gpu() -> &'static Gpu {
    match Gpu::new(browser::adapter()).await {
        Ok(gpu) => Box::leak(Box::new(gpu)),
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

browser::tests! {
    /// Every view drawn on the device is the cpu oracles within f16.
    async fn every_view_drawn_on_the_device_is_the_cpu_oracles_within_f16() {
        let (gpu, stack) = (gpu().await, document());
        let mut viewer = Viewer::new(gpu, 128).await.expect("a viewer");
        let mut worst = 0.0f32;
        for view in views() {
            let stats = viewer.draw(gpu, &stack, &view).await.expect("drawn");
            let frame = viewer.read_frame(gpu).await.expect("read back");
            let cpu = render(&stack, &view).expect("the oracle");
            worst = worst.max(held(&frame, &cpu, &format!("{view:?}")));
            assert!(stats.drawn > 0);
        }
        return format!("the viewer: {} views within {worst:.2e} of the CPU", views().len());
    }

    /// A second frame reuses every tile and a change makes again only the tiles it reaches.
    async fn a_second_frame_reuses_every_tile_and_a_change_makes_again_only_the_tiles_it_reaches() {
        let (gpu, mut stack) = (gpu().await, document());
        let mut viewer = Viewer::new(gpu, 128).await.expect("a viewer");
        let view = View { x: 0.0, y: 0.0, scale: 1.0, width: 768, height: 512 };
        let first = viewer.draw(gpu, &stack, &view).await.expect("drawn");
        assert_eq!((first.composited, first.drawn), (6, 6), "{first:?}");
        let again = viewer.draw(gpu, &stack, &view).await.expect("drawn");
        assert_eq!((again.composited, again.reused), (0, 6), "{again:?}");
        // Paint inside one tile: only that tile is made again, and the frame is the new stack's.
        let photo = stack.layers()[0].id();
        let changed = stack
            .fill_region(photo, Rect::new(300, 20, 340, 60), Rgba { r: 0.0, g: 1.0, b: 0.0, a: 1.0 })
            .expect("painted");
        viewer.invalidate(changed);
        let after = viewer.draw(gpu, &stack, &view).await.expect("drawn");
        assert_eq!((after.composited, after.reused), (1, 5), "{after:?}");
        let frame = viewer.read_frame(gpu).await.expect("read back");
        held(&frame, &render(&stack, &view).expect("the oracle"), "after the change");
        // Zoomed out to level 2, the change reaches one tile there and the level-1 tile under it.
        let out = View { x: 0.0, y: 0.0, scale: 4.0, width: 300, height: 250 };
        viewer.draw(gpu, &stack, &out).await.expect("drawn");
        let changed =
            stack.fill_region(photo, Rect::new(10, 10, 20, 20), Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 }).expect("painted");
        viewer.invalidate(changed);
        let stats = viewer.draw(gpu, &stack, &out).await.expect("drawn");
        assert_eq!((stats.composited, stats.downsampled), (1, 2), "{stats:?}");
        let frame = viewer.read_frame(gpu).await.expect("read back");
        held(&frame, &render(&stack, &out).expect("the oracle"), "zoomed out after the change");
        String::new()
    }

    /// A cache of the slots a view holds at once draws it and one fewer refuses it leaving the cache as it was.
    async fn a_cache_of_the_slots_a_view_holds_at_once_draws_it_and_one_fewer_refuses_it_leaving_the_cache_as_it_was() {
        let (gpu, stack) = (gpu().await, document());
        // Zoomed out to level 3, a 250 × 200 view reaches four tiles, each made of 64 level-0 tiles, depth first: it
        // holds 4 + 3 × 3 + 1 = 14 slots at once.
        let out = View { x: -300.0, y: -300.0, scale: 8.0, width: 250, height: 200 };
        let shown = out.tiles().iter().filter(|key| !key.rect().intersect(content(&stack)).is_empty()).count() as u64;
        let needed = View::held_at_once(shown, out.level());
        assert_eq!((shown, needed), (4, 14));
        let mut viewer = Viewer::new(gpu, needed as u32).await.expect("a viewer");
        viewer.draw(gpu, &stack, &out).await.expect("drawn through a cache of just enough");
        held(&viewer.read_frame(gpu).await.expect("read"), &render(&stack, &out).expect("the oracle"), "small cache");
        // One slot fewer: a view at actual size is drawn and cached, then the zoomed-out view is refused before anything
        // is made, and the cache still holds every tile of the first.
        let mut fewer = Viewer::new(gpu, needed as u32 - 1).await.expect("a viewer");
        let near = View { x: 0.0, y: 0.0, scale: 1.0, width: 700, height: 500 };
        let first = fewer.draw(gpu, &stack, &near).await.expect("drawn");
        let cached = fewer.cached_tiles();
        assert_eq!((first.composited, cached), (6, 6), "{first:?}");
        let refused = fewer.draw(gpu, &stack, &out).await.expect_err("one slot too few");
        assert_eq!(refused.code(), "too_large", "{refused}");
        assert!(refused.to_string().contains("needs 14 slots"), "{refused}");
        assert_eq!(fewer.cached_tiles(), cached);
        let again = fewer.draw(gpu, &stack, &near).await.expect("drawn");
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
            let refused = fewer.draw(gpu, &stack, &view).await.expect_err(why);
            assert_eq!(refused.code(), "too_large", "{why}: {refused}");
        }
        assert_eq!(fewer.cached_tiles(), cached);
        assert!(Viewer::new(gpu, 0).await.is_err() && Viewer::new(gpu, MOST_SLOTS + 1).await.is_err());
        String::new()
    }

    /// A cached frame is exactly a fresh viewers through changes and a cache that lets go.
    async fn a_cached_frame_is_exactly_a_fresh_viewers_through_changes_and_a_cache_that_lets_go() {
        let gpu = gpu().await;
        let mut stack = document();
        let layers: Vec<_> = stack.layers().iter().map(|layer| layer.id()).collect();
        let mut cached = Viewer::new(gpu, 20).await.expect("a viewer");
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
            if cached.draw(gpu, &stack, &view).await.is_err() {
                continue;
            }
            let mut fresh = Viewer::new(gpu, 256).await.expect("a viewer");
            fresh.draw(gpu, &stack, &view).await.expect("drawn");
            let (a, b) = (cached.read_frame(gpu).await.expect("read"), fresh.read_frame(gpu).await.expect("read"));
            let bits = |frame: &[[f32; 4]]| frame.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>();
            assert!(bits(&a) == bits(&b), "step {step}: {view:?} drawn from the cache differs from a fresh viewer's");
            drawn += 1;
        }
        assert!(drawn >= 30, "only {drawn} of 40 views fitted the cache");
        String::new()
    }

    /// A tile cut where the canvas ends is drawn with each pixel at its place and empty tiles are not kept.
    async fn a_tile_cut_where_the_canvas_ends_is_drawn_with_each_pixel_at_its_place_and_empty_tiles_are_not_kept() {
        let gpu = gpu().await;
        let mut stack = Stack::new(Format::F16, TileSize::new(64).expect("64"), WorkingSpace::LinearSrgb);
        let layer = stack.insert(0, "edge").expect("inserted");
        let mut next = noise(43);
        let edge = Rect::new(i32::MAX - 300, 0, i32::MAX, 40);
        let pixels: Vec<Rgba> = (0..edge.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 1.0 }).collect();
        stack.write(layer, edge, &pixels).expect("written");
        let mut viewer = Viewer::new(gpu, 16).await.expect("a viewer");
        let view = View { x: (i32::MAX - 512) as f32, y: 0.0, scale: 1.0, width: 600, height: 40 };
        viewer.draw(gpu, &stack, &view).await.expect("drawn");
        let frame = viewer.read_frame(gpu).await.expect("read");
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
            viewer.draw(gpu, &stack, &blank).await.expect("drawn");
        }
        assert_eq!(viewer.cached_tiles(), kept);
        String::new()
    }

    /// The cache takes as many slots as the devices binding allows.
    async fn the_cache_takes_as_many_slots_as_the_devices_binding_allows() {
        let gpu = gpu().await;
        let limits = gpu.limits();
        let device = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size);
        assert_eq!(
            u64::from(Viewer::slots_for(gpu, 1 << 30)),
            (device.min(1 << 30) / SLOT_BYTES).min(u64::from(MOST_SLOTS))
        );
        assert!(Viewer::slots_for(gpu, 1 << 30) >= 256, "llvmpipe allows at least WebGPU's default");
        eprintln!(
            "{}: largest storage binding {device} bytes, {} slots within 1 GiB",
            gpu.adapter(),
            Viewer::slots_for(gpu, 1 << 30)
        );
        String::new()
    }

    /// A frame makes each tile it needs once through a small cache zooming out and in.
    async fn a_frame_makes_each_tile_it_needs_once_through_a_small_cache_zooming_out_and_in() {
        let gpu = gpu().await;
        let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
        let photo = stack.insert(0, "photo").expect("inserted");
        let mut next = noise(47);
        let rect = Rect::new(0, 0, 3072, 2048);
        let pixels: Vec<Rgba> = (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 1.0 }).collect();
        stack.write(photo, rect, &pixels).expect("written");
        // A photo of noise over 3072 × 2048, zoomed out from actual size to level 3 and back, 6% a frame, through 24
        // slots: each frame makes exactly the tiles it needs that are not cached, none of them twice, and is the oracle's.
        // Holding only the view's own level, frame 24 made 111 tiles where it needed fewer.
        let mut viewer = Viewer::new(gpu, 24).await.expect("a viewer");
        let mut scales = vec![1.0f32];
        while scales[scales.len() - 1] < 9.0 {
            scales.push(scales[scales.len() - 1] * 1.06);
        }
        let back: Vec<f32> = scales.iter().rev().copied().collect();
        scales.extend(back);
        let (mut made, mut needed) = (0, 0);
        for (n, scale) in scales.into_iter().enumerate() {
            let view = View { x: 1536.0 - 160.0 * scale, y: 1024.0 - 120.0 * scale, scale, width: 320, height: 240 };
            let wanted = to_make(&viewer, &stack, &view, 1);
            let stats = viewer.draw(gpu, &stack, &view).await.expect("drawn");
            assert_eq!(stats.composited + stats.downsampled, wanted, "frame {n} at {scale}: {stats:?}");
            made += wanted;
            needed += 1;
            if n % 8 == 0 {
                let frame = viewer.read_frame(gpu).await.expect("read");
                held(&frame, &render(&stack, &view).expect("the oracle"), &format!("frame {n}"));
            }
        }
        return format!("{needed} frames made {made} tiles, none twice in a frame");
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// A tile made on the CPU, as the oracle makes it: a level-0 tile composited, a coarser one from its children.
fn cpu_tile(stack: &Stack, key: TileKey) -> Option<TileWords> {
    if key.rect().intersect(content(stack)).is_empty() {
        return None;
    }
    match key.children() {
        None => Some(composite_tile(stack, key).expect("composited")),
        Some(children) => {
            let made = children.map(|child| cpu_tile(stack, child));
            Some(downsample([0, 1, 2, 3].map(|k| made[k].as_ref())))
        }
    }
}

/// The fewest rows a strip of a tile has, and so the most pieces a tile of 256 is made in.
#[cfg(not(target_arch = "wasm32"))]
const MOST_PIECES: usize = 256 / 4;

/// One millisecond per submitted strip (including a batch) or downsample, independent
/// of device contention. Keep the real GPU work, waits, cost estimator and cache.
#[cfg(not(target_arch = "wasm32"))]
fn frame_within(
    viewer: &mut Viewer,
    gpu: &Gpu,
    stack: &Stack,
    view: &View,
    budget: Duration,
) -> rocketfactory_gpu::FrameStats {
    let stats = block_on(viewer.draw_timed(gpu, stack, view, budget, |_| Duration::from_millis(1))).expect("drawn");
    assert_eq!(stats.work_ms, (stats.strips + stats.downsampled) as f64);
    stats
}

/// Draws `view` within `budget` a frame until a frame is sharp; the frames it took.
///
/// What it waits for is the pieces the view's tiles still lack, and nothing else: each frame with any budget makes one
/// at least, however slow the machine, and a tile is made in [`MOST_PIECES`] at most. So it ends by the work there is,
/// counted before it begins, and a frame that makes no piece while the view is not sharp fails at once, saying so.
#[cfg(not(target_arch = "wasm32"))]
fn until_sharp(viewer: &mut Viewer, stack: &Stack, view: &View, budget: Duration) -> usize {
    let most = to_make(viewer, stack, view, MOST_PIECES);
    let mut pieces = 0;
    for frame in 1.. {
        let stats = frame_within(viewer, gpu_now(), stack, view, budget);
        if stats.sharp {
            return frame;
        }
        let made = stats.strips + stats.downsampled;
        assert!(made > 0, "frame {frame} of {budget:?} made nothing of a view not sharp: {stats:?}");
        pieces += made;
        assert!(pieces <= most, "not sharp after {pieces} pieces, and its tiles are {most} at most: {stats:?}");
    }
    unreachable!("the loop returns or fails")
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_budgeted_frame_draws_what_is_made_and_becomes_the_oracles_a_strip_at_a_time() {
    let (gpu, stack) = (gpu_now(), document());
    let mut viewer = block_on(Viewer::new(gpu, 128)).expect("a viewer");
    let view = View { x: -100.0, y: -70.0, scale: 1.0, width: 320, height: 240 };
    // No time at all: nothing is made, and every tile with anything in it is blank.
    let none = frame_within(&mut viewer, gpu, &stack, &view, Duration::ZERO);
    assert_eq!((none.strips, none.composited, none.sharp), (0, 0, false), "{none:?}");
    assert_eq!(none.blank, none.drawn, "{none:?}");
    // A little time each frame: tiles are composited a strip at a time, until the frame is the oracle's.
    let mut frames = 0;
    let (mut strips, mut composited) = (0, 0);
    loop {
        let stats = frame_within(&mut viewer, gpu, &stack, &view, Duration::from_millis(4));
        (strips, composited) = (strips + stats.strips, composited + stats.composited);
        frames += 1;
        if stats.sharp {
            break;
        }
        assert!(frames < 2000, "never sharp: {stats:?}");
    }
    assert!(strips > composited && composited == 4, "{strips} strips for {composited} tiles over {frames} frames");
    let frame = block_on(viewer.read_frame(gpu)).expect("read back");
    held(&frame, &render(&stack, &view).expect("the oracle"), "once sharp");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_coarser_level_made_stands_in_for_tiles_not_yet_made() {
    let (gpu, stack) = (gpu_now(), document());
    let mut viewer = block_on(Viewer::new(gpu, 128)).expect("a viewer");
    // Level 2 made whole for a view zoomed out, then every tile below it let go, so that only level 2 is made.
    let out = View { x: 0.0, y: 0.0, scale: 4.0, width: 260, height: 220 };
    block_on(viewer.draw(gpu, &stack, &out)).expect("level 2 made");
    let view = View { x: 30.0, y: 20.0, scale: 1.0, width: 300, height: 200 };
    for key in view.tiles() {
        viewer.forget(key);
        viewer.forget(TileKey { level: 1, x: key.x >> 1, y: key.y >> 1 });
    }
    let stats = frame_within(&mut viewer, gpu, &stack, &view, Duration::ZERO);
    assert_eq!((stats.stood_in, stats.blank, stats.sharp), (stats.drawn, 0, false), "{stats:?}");
    let frame = block_on(viewer.read_frame(gpu)).expect("read back");
    // Each pixel is level 2's, at the level-0 pixel shifted down two levels.
    let mut tiles = std::collections::HashMap::new();
    let (columns, rows) = (view.columns(), view.rows());
    let mut want = Vec::new();
    for &row in &rows {
        for &column in &columns {
            let (ax, ay) = (column >> 2, row >> 2);
            let key = TileKey { level: 2, x: ax.div_euclid(256), y: ay.div_euclid(256) };
            let tile = tiles.entry(key).or_insert_with(|| cpu_tile(&stack, key));
            let pixel = tile
                .as_ref()
                .map_or([0.0; 4], |t| t[(ay.rem_euclid(256) * 256 + ax.rem_euclid(256)) as usize].map(half::decode));
            want.push(pixel);
        }
    }
    held(&frame, &want, "level 2 standing in");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_pan_makes_the_tiles_ahead_of_it_so_they_are_sharp_when_they_come_into_view() {
    let (gpu, stack) = (gpu_now(), document());
    let mut viewer = block_on(Viewer::new(gpu, 128)).expect("a viewer");
    let mut view = View { x: 0.0, y: 0.0, scale: 1.0, width: 300, height: 200 };
    // Settle, then pan right 40 pixels a frame with time enough for a tile or two a frame.
    until_sharp(&mut viewer, &stack, &view, Duration::from_millis(500));
    let mut blurred = 0;
    for _ in 0..12 {
        view.x += 40.0;
        let stats = frame_within(&mut viewer, gpu, &stack, &view, Duration::from_millis(500));
        blurred += usize::from(!stats.sharp);
    }
    assert_eq!(blurred, 0, "a tile came into view before it was made");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_change_while_a_tile_is_made_a_strip_at_a_time_starts_it_again_and_the_result_is_the_new_stacks() {
    let (gpu, mut stack) = (gpu_now(), document());
    let mut viewer = block_on(Viewer::new(gpu, 128)).expect("a viewer");
    let view = View { x: 0.0, y: 0.0, scale: 1.0, width: 256, height: 256 };
    // Part of the one tile made, then a change across it.
    for _ in 0..3 {
        let stats = frame_within(&mut viewer, gpu, &stack, &view, Duration::from_millis(1));
        assert_eq!((stats.strips, stats.composited), (1, 0), "{stats:?}");
    }
    let photo = stack.layers()[0].id();
    let changed =
        stack.fill_region(photo, Rect::new(0, 0, 256, 256), Rgba { r: 0.0, g: 0.0, b: 1.0, a: 1.0 }).expect("painted");
    viewer.invalidate(changed);
    until_sharp(&mut viewer, &stack, &view, Duration::from_millis(4));
    held(
        &block_on(viewer.read_frame(gpu)).expect("read"),
        &render(&stack, &view).expect("the oracle"),
        "after the change",
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn tiles_begun_and_left_by_a_pan_give_their_slots_back_and_the_view_still_becomes_sharp() {
    let (gpu, stack) = (gpu_now(), document());
    // A budget so small that each frame makes only its first piece, the fewest rows of a tile, while the view pans on:
    // each frame begins a tile and leaves it. Through 8 slots, raster 6 at first held every one of them for good.
    let mut viewer = block_on(Viewer::new(gpu, 8)).expect("a viewer");
    let tiny = Duration::from_micros(1);
    for frame in 0..120 {
        let x = -60.0 + 90.0 * f32::from(u8::try_from(frame % 10).expect("small"));
        let y = -40.0 + 80.0 * f32::from(u8::try_from(frame / 10 % 8).expect("small"));
        frame_within(&mut viewer, gpu, &stack, &View { x, y, scale: 1.0, width: 256, height: 256 }, tiny);
    }
    let view = View { x: 300.0, y: 200.0, scale: 1.0, width: 256, height: 256 };
    until_sharp(&mut viewer, &stack, &view, Duration::from_secs(1));
    block_on(viewer.draw(gpu, &stack, &view_at_origin())).expect("drawn whole through the same 8 slots");
    held(
        &block_on(viewer.read_frame(gpu)).expect("read"),
        &render(&stack, &view_at_origin()).expect("oracle"),
        "after",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn view_at_origin() -> View {
    View { x: 0.0, y: 0.0, scale: 1.0, width: 512, height: 512 }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_view_that_fills_the_cache_exactly_becomes_sharp_a_strip_at_a_time() {
    let (gpu, stack) = (gpu_now(), document());
    // Four tiles in four slots: the last tile, begun in a slot of its own, goes on in it though none is to spare.
    let mut viewer = block_on(Viewer::new(gpu, 4)).expect("a viewer");
    let frames = until_sharp(&mut viewer, &stack, &view_at_origin(), Duration::from_millis(3));
    held(&block_on(viewer.read_frame(gpu)).expect("read"), &render(&stack, &view_at_origin()).expect("oracle"), "full");
    eprintln!("four tiles in four slots: sharp after {frames} frames");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_run_of_tiles_too_wide_for_the_devices_binding_is_cut_to_fit_on_both_paths() {
    let gpu = gpu_now();
    // Sixteen isolated groups, one in another, each with a layer: 17 buffers. Eight tiles side by side would need
    // 17 × 8 × 65,536 × 16 bytes, 142,606,336, past a binding of 128 MiB (WebGPU's default, and llvmpipe's).
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    let mut parent = None;
    let mut next = noise(53);
    for _ in 0..16 {
        let group = stack.insert_group(parent, 0, "group").expect("inserted");
        stack.set_pass_through(group, false).expect("set");
        stack.set_opacity(group, 0.9).expect("set");
        let id = stack.insert_layer(Some(group), 0, "layer").expect("inserted");
        let colour = Rgba { r: next(), g: next(), b: next(), a: 0.3 };
        stack.fill_region(id, Rect::new(0, 0, 2048, 256), colour).expect("filled");
        parent = Some(group);
    }
    let view = View { x: 0.0, y: 0.0, scale: 1.0, width: 2048, height: 256 };
    let mut whole = block_on(Viewer::new(gpu, 16)).expect("a viewer");
    let stats = block_on(whole.draw(gpu, &stack, &view)).expect("drawn, the run cut to fit");
    assert_eq!(stats.composited, 8);
    held(&block_on(whole.read_frame(gpu)).expect("read"), &render(&stack, &view).expect("oracle"), "whole");
    let mut budgeted = block_on(Viewer::new(gpu, 16)).expect("a viewer");
    until_sharp(&mut budgeted, &stack, &view, Duration::from_secs(5));
    held(&block_on(budgeted.read_frame(gpu)).expect("read"), &render(&stack, &view).expect("oracle"), "budgeted");
}

#[cfg(not(target_arch = "wasm32"))]
/// A photo of noise over `width` by `height` from the origin, in tiles of 256.
fn photo(width: i32, height: i32) -> Stack {
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    let id = stack.insert(0, "photo").expect("inserted");
    let mut next = noise(61);
    let rect = Rect::new(0, 0, width, height);
    let pixels: Vec<Rgba> = (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 1.0 }).collect();
    stack.write(id, rect, &pixels).expect("written");
    stack
}

#[cfg(not(target_arch = "wasm32"))]
/// The view of level-0 tile `(x, y)` alone, at actual size.
fn tile_view(x: i32, y: i32) -> View {
    View { x: (x * 256) as f32, y: (y * 256) as f32, scale: 1.0, width: 256, height: 256 }
}

/// Begins tile `(x, y)` a strip at a time: one frame of a budget so small that it makes only its first piece.
#[cfg(not(target_arch = "wasm32"))]
fn begin(viewer: &mut Viewer, stack: &Stack, x: i32, y: i32) {
    let stats = frame_within(viewer, gpu_now(), stack, &tile_view(x, y), Duration::from_nanos(1));
    assert_eq!((stats.strips, stats.composited), (1, 0), "a strip begun at ({x}, {y}), not finished: {stats:?}");
}

#[cfg(not(target_arch = "wasm32"))]
/// The frame drawn last, held to the oracle's.
fn oracle(viewer: &Viewer, stack: &Stack, view: &View, what: &str) {
    held(&block_on(viewer.read_frame(gpu_now())).expect("read"), &render(stack, view).expect("the oracle"), what);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_strip_left_inside_a_full_cache_gives_its_slot_up_in_its_turn_and_the_view_becomes_sharp() {
    let (gpu, stack) = (gpu_now(), photo(1024, 768));
    // Four tiles in four slots: one begun, then the view panned a tile to the right and held there.
    let mut viewer = block_on(Viewer::new(gpu, 4)).expect("a viewer");
    let first = View { x: 0.0, y: 0.0, scale: 1.0, width: 512, height: 512 };
    frame_within(&mut viewer, gpu, &stack, &first, Duration::from_nanos(1));
    let panned = View { x: 256.0, ..first };
    until_sharp(&mut viewer, &stack, &panned, Duration::from_secs(1));
    oracle(&viewer, &stack, &panned, "after a one-tile pan in four slots");
    // At about one piece a frame, the fewest rows each, the same view in four slots still becomes sharp.
    let mut slow = block_on(Viewer::new(gpu, 4)).expect("a viewer");
    frame_within(&mut slow, gpu, &stack, &first, Duration::from_nanos(1));
    until_sharp(&mut slow, &stack, &panned, Duration::from_nanos(1));
    oracle(&slow, &stack, &panned, "a piece a frame in four slots");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_pan_over_a_view_that_fills_its_cache_leaves_no_strip_holding_a_slot_it_needs() {
    let (gpu, stack) = (gpu_now(), photo(2048, 1024));
    // 6 × 4 tiles in 24 slots, panned a tile at a time back and forth with time for one piece a frame, each frame
    // beginning a strip and leaving it, then held still.
    let mut viewer = block_on(Viewer::new(gpu, 24)).expect("a viewer");
    for step in [0, 1, 2, 1, 0, 1, 2, 2, 1, 0, 0, 1, 2, 1, 2, 0] {
        let view = View { x: (256 * step) as f32, y: 0.0, scale: 1.0, width: 1536, height: 1024 };
        frame_within(&mut viewer, gpu, &stack, &view, Duration::from_nanos(1));
    }
    // Two strips begun just outside the view held still, inside the level-1 tiles above it that a frame makes next:
    // raster 6 at first let them hold their slots, and one tile of the view stayed blank for good.
    begin(&mut viewer, &stack, 0, 0);
    begin(&mut viewer, &stack, 7, 3);
    let still = View { x: 256.0, y: 0.0, scale: 1.0, width: 1536, height: 1024 };
    until_sharp(&mut viewer, &stack, &still, Duration::from_secs(2));
    oracle(&viewer, &stack, &still, "after the pan in 24 slots");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn strips_begun_under_a_coarser_tile_never_keep_a_view_from_the_slots_it_holds() {
    let gpu = gpu_now();
    let stack = photo(2048, 1024);
    // A level-1 view of two tiles holds 2 + 3 + 1 = 6 slots; four strips are begun under its second tile first.
    let view = View { x: 0.0, y: 0.0, scale: 2.0, width: 512, height: 256 };
    for budgeted in [false, true] {
        let mut viewer = block_on(Viewer::new(gpu, 6)).expect("a viewer");
        for (x, y) in [(2, 0), (3, 0), (2, 1), (3, 1)] {
            begin(&mut viewer, &stack, x, y);
        }
        if budgeted {
            until_sharp(&mut viewer, &stack, &view, Duration::from_secs(5));
        } else {
            block_on(viewer.draw(gpu, &stack, &view)).expect("drawn in the slots it holds");
        }
        oracle(&viewer, &stack, &view, if budgeted { "within a budget" } else { "whole" });
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_tile_finished_from_a_strip_is_never_made_over_by_its_parent_and_every_frame_called_sharp_is_the_oracles() {
    let gpu = gpu_now();
    let stack = photo(2048, 1024);
    // One level-1 tile cached, three level-0 strips begun under the next two; then a view of all three level-1 tiles
    // in the 3 + 3 + 1 = 7 slots it holds. Raster 6 at first made a parent in a slot its child was still read from.
    let three = View { x: 0.0, y: 0.0, scale: 2.0, width: 768, height: 256 };
    let first = View { x: 0.0, y: 0.0, scale: 2.0, width: 256, height: 256 };
    for budgeted in [false, true] {
        let mut viewer = block_on(Viewer::new(gpu, 7)).expect("a viewer");
        block_on(viewer.draw(gpu, &stack, &first)).expect("the first level-1 tile");
        for (x, y) in [(2, 0), (4, 0), (5, 1)] {
            begin(&mut viewer, &stack, x, y);
        }
        for frame in 0..20 {
            let stats = if budgeted {
                frame_within(&mut viewer, gpu, &stack, &three, Duration::from_millis(200))
            } else {
                block_on(viewer.draw(gpu, &stack, &three)).expect("drawn")
            };
            if stats.sharp {
                oracle(
                    &viewer,
                    &stack,
                    &three,
                    &format!("frame {frame}, {}", if budgeted { "budgeted" } else { "whole" }),
                );
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_child_made_in_an_earlier_frame_is_held_until_its_parent_is_made_so_the_parent_is_never_made_over_it() {
    let gpu = gpu_now();
    let stack = photo(1024, 768);
    // A 2 × 2 view of columns 1 and 2 at actual size, held still in the 6 slots it holds at once, a frame having time
    // for everything left. The level above it, tiles (0, 0) and (1, 0), is wanted in the time left, each made from two
    // children the view holds and two outside it made in an earlier frame. Raster 6 touched those two without holding
    // them, and made a parent over one as it read it: wrong pixels, called sharp. Then each tile above is drawn alone,
    // on both paths, and held to the oracle.
    let still = View { x: 256.0, y: 0.0, scale: 1.0, width: 512, height: 512 };
    for budgeted in [false, true] {
        let mut viewer = block_on(Viewer::new(gpu, 6)).expect("a viewer");
        for frame in 0..8 {
            let stats = frame_within(&mut viewer, gpu, &stack, &still, Duration::from_millis(200));
            if stats.sharp {
                oracle(&viewer, &stack, &still, &format!("still frame {frame}"));
            }
        }
        for x in [0, 1] {
            let out = View { x: (x * 512) as f32, y: 0.0, scale: 2.0, width: 256, height: 256 };
            if budgeted {
                until_sharp(&mut viewer, &stack, &out, Duration::from_millis(200));
            } else {
                assert!(block_on(viewer.draw(gpu, &stack, &out)).expect("drawn").sharp);
            }
            let path = if budgeted { "draw_within" } else { "Viewer::draw" };
            oracle(&viewer, &stack, &out, &format!("the level-1 tile ({x}, 0) through {path}"));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_still_view_whose_cache_cannot_make_the_level_above_stops_making_tiles_once_it_is_sharp() {
    let gpu = gpu_now();
    let stack = photo(1024, 768);
    // The same view in 5 slots: the level above needs a child outside the view that no slot is spare for, so once the
    // view is sharp, a frame makes nothing. Raster 6 made one tile a frame for good, letting go of another.
    let still = View { x: 256.0, y: 0.0, scale: 1.0, width: 512, height: 512 };
    let mut viewer = block_on(Viewer::new(gpu, 5)).expect("a viewer");
    let budget = Duration::from_millis(200);
    eprintln!("held still in 5 slots: sharp after {} frames", until_sharp(&mut viewer, &stack, &still, budget));
    // Sharp, it makes what it can of the level above: the one child it has a slot for, a strip at a time, so in as many
    // pieces as a tile at most. Then it makes nothing, however long it is held.
    let (mut pieces, mut quiet) = (0, 0);
    while quiet < 8 {
        let stats = frame_within(&mut viewer, gpu, &stack, &still, budget);
        assert!(stats.sharp, "{stats:?}");
        let made = stats.strips + stats.downsampled;
        assert!(made == 0 || quiet == 0, "a frame made a piece after one that had nothing to make: {stats:?}");
        pieces += made;
        assert!(pieces <= MOST_PIECES, "{pieces} pieces made once sharp, where one tile is all there is a slot for");
        quiet += usize::from(made == 0);
    }
    oracle(&viewer, &stack, &still, "held still in 5 slots");
}

/// What tiles made on a machine of made-up costs came to.
struct Made {
    frames: usize,
    /// Strips that went on with a tile and passed what was left for them.
    over: usize,
    /// The most a strip of several tiles took, of what was left for it.
    dearest: f64,
    /// The longest frame but the first, in milliseconds.
    worst: f64,
    /// The most tiles one strip began.
    together: u32,
}

/// The rows of `tiles` tiles side by side made as `draw_within` makes them, on a machine where in each frame a strip
/// costs a fixed part, a part for each tile it begins and a part for each row, times what `busy` says for each strip in
/// turn.
fn make(costs: impl Fn(usize) -> [f64; 3], budget: f64, busy: &[f64], mut tiles: u32) -> Made {
    let mut cost = StripCost::default();
    let mut made = Made { frames: 0, over: 0, dearest: 0.0, worst: 0.0, together: 1 };
    let (mut strips, mut done) = (0, 0);
    while tiles > 0 {
        let [fixed, begin, row] = costs(made.frames);
        made.frames += 1;
        cost.frame();
        let (mut left, mut first) = (budget, true);
        while tiles > 0 {
            let begins = done == 0;
            let beside = if begins { cost.begin_ms(1) } else { 0.0 };
            let fit = cost.rows_within(left - beside, 4, 256 - done).or(first.then_some(4));
            let Some(mut rows) = fit else { break };
            if first && !begins {
                rows = cost.first(rows, 256 - done);
            }
            let whole = begins && rows == 256;
            let together = if whole { cost.tiles_within(left, 256, tiles.min(8)) } else { 1 };
            let begun = if begins { begin * f64::from(together) } else { 0.0 };
            let ms = (fixed + begun + row * f64::from(rows * together)) * busy[strips % busy.len()];
            if begins {
                cost.began(together, rows * together, ms, whole);
            } else {
                cost.measured(rows, ms, left);
                made.over += usize::from(ms > left);
            }
            if together > 1 {
                made.dearest = made.dearest.max(ms / left);
                made.together = made.together.max(together);
            }
            (left, first, strips) = (left - ms, false, strips + 1);
            done = (done + rows) % 256;
            tiles -= if done == 0 { together } else { 0 };
        }
        if made.frames > 1 {
            made.worst = made.worst.max(budget - left);
        }
    }
    made
}

browser::tests! {
    /// What a strip costs whatever it holds is told from what its rows do, so a crowded machine makes tall strips.
    async fn a_strips_fixed_cost_is_told_from_its_rows_so_a_busy_machine_does_not_keep_strips_small() {
        // The crowd the still view's test was lost in: 110 ms a strip, 300 more to begin a tile, 0.06 a row, and 200 ms
        // a frame. Charged to the rows, each frame made 4 of the 1,024, so 256 frames.
        let Made { frames, over, .. } = make(|_| [110.0, 300.0, 0.06], 200.0, &[1.0], 4);
        assert!(frames <= 16 && over == 0, "{frames} frames, {over} past the budget");
        // The same, each strip at a moment more or less busy, the first of all the dearest.
        let busy = [4.3, 1.8, 0.6, 1.2, 0.8, 0.9, 1.1, 0.9, 1.0, 0.9, 1.2];
        let uneven = make(|_| [110.0, 300.0, 0.06], 200.0, &busy, 4).frames;
        assert!(uneven <= 40, "{uneven} frames");
        // A machine whose rows are what is dear, 8 of them past a frame's budget: it tries 8 now and then, seldom.
        let Made { frames: slow, over, .. } = make(|_| [0.5, 10.0, 30.0], 200.0, &[1.0], 4);
        assert!((200..=256).contains(&slow) && over <= 12, "{slow} frames, {over} past the budget");
        // And a quiet one is in no way held back.
        let Made { frames: quick, over, .. } = make(|_| [0.7, 2.0, 0.06], 8.0, &[1.0], 4);
        assert!(quick <= 12 && over == 0, "{quick} frames, {over} past the budget");
        format!("frames for four tiles: {frames} crowded, {uneven} unevenly, {slow} where rows are dear, {quick} quiet")
    }

    /// Tiles begun together take no longer than what was left, times how uneven the machine is.
    async fn tiles_begun_together_take_no_longer_than_was_left_times_how_uneven_the_machine_is() {
        // Timings as uneven as these, 0.7 to 1.4 of what a strip costs, from each place in the list in turn; so no
        // strip of several tiles may take more than twice what was left for it. The machines are the council's: a card
        // that makes a tile in 3 ms against a frame of 12, and one that makes it in 0.4 against 4. Told by what strips
        // lately cost alone, the first made a frame of 31 ms here, a strip of several tiles 2.96 times what was left.
        let uneven = [
            0.8, 1.4, 1.4, 0.8, 1.3, 1.2, 0.7, 1.3, 0.7, 0.9, 1.4, 0.9, 1.1, 1.4, 1.1, 0.7, 1.3, 0.7, 0.8, 1.2, 0.7, 1.3,
            0.7,
        ];
        let mut said = Vec::new();
        for (name, costs, budget, most) in
            [("3 ms a tile", [0.5, 0.5, 0.008], 12.0, 45), ("0.4 ms a tile", [0.1, 0.1, 0.0008], 4.0, 20)]
        {
            let (mut dearest, mut worst, mut frames, mut together) = (0.0f64, 0.0f64, 0, 0);
            for start in 0..uneven.len() {
                let busy = [&uneven[start..], &uneven[..start]].concat();
                let made = make(|_| costs, budget, &busy, 160);
                dearest = dearest.max(made.dearest);
                worst = worst.max(made.worst);
                frames = frames.max(made.frames);
                together = together.max(made.together);
            }
            assert!(dearest <= 2.0, "{name}: tiles together took {dearest:.2} of what was left for them");
            // What is left is never more than the frame's budget, and a frame ends with the strip that passes it. So
            // no frame, but the first that knows no cost, takes more than twice its budget.
            assert!(worst <= 2.0 * budget, "{name}: a frame of {worst:.1} ms within {budget}");
            assert!(together > 1 && frames <= most, "{name}: {frames} frames, {together} tiles together at most");
            said.push(format!("{name}: {dearest:.2} of what was left, {worst:.1} ms of {budget}, {frames} frames"));
        }
        // A view ten times as dear from one frame to the next: the first frame finds it out with one tile.
        let dearer = |frame| if frame < 9 { [0.5, 0.5, 0.008] } else { [0.5, 0.5, 0.08] };
        let worst = make(dearer, 12.0, &[1.0], 160).worst;
        assert!(worst <= 12.0 + 21.5, "{worst:.1} ms, where one such tile takes 21.5");
        // And after a busy spell what strips cost comes down, though every tile is then made whole.
        let calmer = |frame| if frame < 30 { [8.0, 0.1, 0.0008] } else { [0.1, 0.1, 0.0008] };
        let calm = make(calmer, 12.0, &[1.0], 400).frames;
        assert!(calm <= 45, "{calm} frames, the last 15 enough for what is left once calm");
        format!("{}; ten times dearer at once: {worst:.1} ms of 12; calm after busy: {calm} frames", said.join("; "))
    }
}

/// Count uncached work in the view. A parent costs one downsample. A level-zero tile
/// costs one whole composite or up to `strips` pieces when drawn within a budget.
fn to_make(viewer: &Viewer, stack: &Stack, view: &View, strips: usize) -> usize {
    let bounds = content(stack);
    let mut walk = view.tiles();
    let mut count = 0;
    while let Some(at) = walk.pop() {
        if viewer.holds(at) || at.rect().intersect(bounds).is_empty() {
            continue;
        }
        count += if at.level == 0 { strips } else { 1 };
        walk.extend(at.children().into_iter().flatten());
    }
    count
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_budgeted_frame_lets_go_of_children_made_into_their_parent_and_makes_a_zoomed_out_view_in_the_slots_it_holds() {
    let (gpu, stack) = (gpu_now(), document());
    // A level-2 view of two tiles, made of 20 level-0 tiles and their parents, through exactly the 2 + 3 × 2 + 1 = 9
    // slots a frame holds at once making it depth first. Within a budget it does not run out: each child made into
    // its parent is let go and its slot used again, so one frame with time enough makes the whole view.
    let view = View { x: 0.0, y: 0.0, scale: 4.0, width: 300, height: 250 };
    let shown = view.tiles().iter().filter(|key| !key.rect().intersect(content(&stack)).is_empty()).count() as u64;
    let slots = View::held_at_once(shown, view.level());
    assert_eq!((shown, slots), (2, 9));
    let mut viewer = block_on(Viewer::new(gpu, slots as u32)).expect("a viewer");
    // Allow one strip per four rows at worst and one downsample per parent.
    let pieces = to_make(&viewer, &stack, &view, MOST_PIECES);
    let stats = frame_within(&mut viewer, gpu, &stack, &view, Duration::from_millis(pieces as u64));
    assert!(stats.sharp && stats.strips + stats.downsampled <= pieces, "{stats:?}");
    held(&block_on(viewer.read_frame(gpu)).expect("read"), &render(&stack, &view).expect("oracle"), "level 2");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_frame_within_a_budget_over_a_wide_sparse_document_takes_its_budget_not_the_documents_breadth() {
    let gpu = gpu_now();
    // Two specks a million pixels apart on the diagonal, both in view at level 12: the stack's bounds hold 4,096 by
    // 4,096 level-0 tiles, nearly all empty. A frame works on the tiles with something in them, and walks nothing
    // between them. Raster 7 at first walked every tile under the view in the bounds before any work: 461 to 471 ms a
    // frame on such a document against an 8 ms budget, in the council's run.
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    let id = stack.insert(0, "specks").expect("inserted");
    let speck = Rgba { r: 0.9, g: 0.2, b: 0.1, a: 1.0 };
    for at in [0, 1 << 20] {
        stack.fill_region(id, Rect::new(at, at, at + 64, at + 64), speck).expect("filled");
    }
    let view = View { x: -1000.0, y: -1000.0, scale: 4096.0, width: 512, height: 512 };
    let mut viewer = block_on(Viewer::new(gpu, 64)).expect("a viewer");
    // Count calls to TileKey::children. Wall time less work_ms also counts descheduling and contention on
    // the shared device (train 27). This still view at the highest level has no pan or coarser prefetch.
    use rocketfactory_raster::view::take_tile_visits;
    assert_eq!(view.level(), rocketfactory_raster::view::MOST_LEVEL);
    let depth = view.level() as usize + 1;
    take_tile_visits();
    for _ in 0..20 {
        let stats = block_on(viewer.draw_within(gpu, &stack, &view, Duration::from_millis(8))).expect("drawn");
        let visits = take_tile_visits();
        viewer.finish(gpu).expect("finished");
        // Each search follows one path (empty and cached children stop before asking for children).
        // One search per piece made, plus at most one final search per root. Downsampling asks once more.
        let pieces = stats.strips + stats.downsampled;
        let limit = (pieces + stats.drawn) * depth + stats.downsampled;
        assert!(pieces > 0 && visits > 0 && visits <= limit, "{visits} visits for {pieces} pieces, limit {limit}");
    }
}
