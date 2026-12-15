//! Frame times panning and zooming a large document through the viewer (card rocketfactory-37, decision 0010).
//!
//! `cargo run --release --offline --locked -p rocketfactory-gpu --example frames -- [options]`
//!
//! - `--adapter software|fastest`: the software adapter (llvmpipe, WARP; the default) or the most powerful there is.
//!   `WGPU_BACKEND=vulkan` or `WGPU_BACKEND=dx12` narrows the backends, as for every device of the crate.
//! - `--size WxH`: the view, 1920x1080 unless given.
//! - `--document N`: the document's side, 8192 unless given; `--layers N` (20) and three adjustment layers.
//! - `--slots N`: the tile cache's slots, 256 unless given.
//! - `--tsv FILE`: every frame, one a line, besides the summary.
//!
//! The document: a photo of noise over the whole canvas; the rest of the layers in turn a fill over the whole canvas
//! at a low opacity in a blend mode of its own, a painted square of noise, and a masked layer in a group; then levels,
//! curves, and hue and saturation over everything. The path: a frame cold, then a pan across at actual size, a zoom
//! out step by step to the whole document, a pan there, and a zoom back in. A frame's time runs from asking for it to
//! the device having finished it (no presenting: the frame is a buffer the size of the view).

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    run::main();
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod run {
    use std::fmt::Write as _;
    use std::time::Instant;

    use rocketfactory_colour::WorkingSpace;
    use rocketfactory_core::{Rect, Rgba};
    use rocketfactory_gpu::{Adapter, Gpu, Viewer, block_on};
    use rocketfactory_raster::view::View;
    use rocketfactory_raster::{
        Adjustment, BlendMode, Curves, Format, HueSaturation, Levels, LevelsChannel, MaskDepth, Stack, TileSize,
    };

    struct Options {
        adapter: Adapter,
        width: u32,
        height: u32,
        side: i32,
        layers: usize,
        slots: u32,
        tsv: Option<String>,
    }

    fn options() -> Options {
        let mut o = Options {
            adapter: Adapter::Software,
            width: 1920,
            height: 1080,
            side: 8192,
            layers: 20,
            slots: 256,
            tsv: None,
        };
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut i = 0;
        while i < args.len() {
            let value = args.get(i + 1).cloned().unwrap_or_default();
            match args[i].as_str() {
                "--adapter" => o.adapter = if value == "fastest" { Adapter::Fastest } else { Adapter::Software },
                "--size" => {
                    let (w, h) = value.split_once('x').expect("--size WxH");
                    (o.width, o.height) = (w.parse().expect("a width"), h.parse().expect("a height"));
                }
                "--document" => o.side = value.parse().expect("a side"),
                "--layers" => o.layers = value.parse().expect("a number of layers"),
                "--slots" => o.slots = value.parse().expect("a number of slots"),
                "--tsv" => o.tsv = Some(value),
                other => panic!("no such option: {other}"),
            }
            i += 2;
        }
        o
    }

    fn noise(seed: u64) -> impl FnMut() -> f32 {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1);
        move || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    fn document(side: i32, layers: usize) -> Stack {
        let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
        let mut next = noise(5);
        let photo = stack.insert(0, "photo").expect("inserted");
        for band in (0..side).step_by(256) {
            let rect = Rect::new(0, band, side, (band + 256).min(side));
            let pixels: Vec<Rgba> =
                (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 1.0 }).collect();
            stack.write(photo, rect, &pixels).expect("painted");
        }
        let canvas = Rect::new(0, 0, side, side);
        let group = stack.insert_group(None, 1, "group").expect("inserted");
        let mut modes = BlendMode::ALL.into_iter().cycle().skip(1);
        for n in 1..layers {
            let (parent, place) = if n % 3 == 2 {
                (Some(group), stack.group(group).expect("a group").children().len())
            } else {
                (None, stack.entries().len())
            };
            let id = stack.insert_layer(parent, place, "layer").expect("inserted");
            match n % 3 {
                0 => {
                    let colour = Rgba { r: next(), g: next(), b: next(), a: 1.0 };
                    stack.fill_region(id, canvas, colour).expect("filled");
                    stack.set_opacity(id, 0.15).expect("set");
                }
                1 => {
                    let (x, y) = ((next() * (side - 1024) as f32) as i32, (next() * (side - 1024) as f32) as i32);
                    let rect = Rect::at((x, y), 1024, 1024);
                    let pixels: Vec<Rgba> =
                        (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: next() }).collect();
                    stack.write(id, rect, &pixels).expect("painted");
                }
                _ => {
                    let (x, y) = ((next() * (side - 2048) as f32) as i32, (next() * (side - 2048) as f32) as i32);
                    let rect = Rect::at((x, y), 2048, 2048);
                    stack.fill_region(id, rect, Rgba { r: next(), g: next(), b: next(), a: 0.7 }).expect("filled");
                    stack.add_mask(id, MaskDepth::U8, true).expect("a mask");
                    stack.fill_mask(id, Rect::at((x + 512, y + 512), 1024, 1024), 0.3).expect("masked");
                }
            }
            stack.set_blend(id, modes.next().expect("cycles")).expect("set");
        }
        let top = stack.entries().len();
        let adjustments = [
            Adjustment::Levels(Levels {
                master: LevelsChannel { input_black: 0.05, input_white: 0.95, gamma: 1.2, ..LevelsChannel::IDENTITY },
                ..Levels::IDENTITY
            }),
            Adjustment::Curves(Curves {
                master: vec![(0.0, 0.0), (0.3, 0.25), (0.7, 0.8), (1.0, 1.0)],
                ..Curves::identity()
            }),
            Adjustment::HueSaturation(HueSaturation { hue: 10.0, saturation: 0.15, lightness: 0.0 }),
        ];
        for (k, adjustment) in adjustments.into_iter().enumerate() {
            stack.insert_adjustment(None, top + k, "adjustment", adjustment).expect("inserted");
        }
        stack
    }

    /// The path: each frame's phase and view.
    fn path(o: &Options) -> Vec<(&'static str, View)> {
        let (w, h, side) = (o.width, o.height, o.side as f32);
        let mut frames = Vec::new();
        let at = |x: f32, y: f32, scale: f32| View { x, y, scale, width: w, height: h };
        let (cx, cy) = (side / 2.0, side / 2.0);
        frames.push(("cold", at(cx - w as f32 / 2.0, cy - h as f32 / 2.0, 1.0)));
        for i in 1..=120 {
            frames.push(("pan at 100%", at(cx - w as f32 / 2.0 + 24.0 * i as f32, cy - h as f32 / 2.0, 1.0)));
        }
        // Zoom out about the centre to the whole document: each frame 6% smaller.
        let whole = (side / w as f32).max(side / h as f32);
        let mut scale = 1.0f32;
        while scale < whole {
            scale = (scale * 1.06).min(whole);
            frames.push(("zoom out", at(cx - w as f32 * scale / 2.0, cy - h as f32 * scale / 2.0, scale)));
        }
        for i in 1..=60 {
            let dx = 8.0 * scale * (i as f32).sin();
            frames.push(("pan zoomed out", at(cx - w as f32 * scale / 2.0 + dx, cy - h as f32 * scale / 2.0, scale)));
        }
        while scale > 1.0 {
            scale = (scale / 1.06).max(1.0);
            frames.push(("zoom in", at(cx - w as f32 * scale / 2.0, cy - h as f32 * scale / 2.0, scale)));
        }
        frames
    }

    pub(crate) fn main() {
        let o = options();
        let started = Instant::now();
        let stack = document(o.side, o.layers);
        eprintln!("document made in {:.1} s", started.elapsed().as_secs_f64());
        let gpu = block_on(Gpu::new(o.adapter)).unwrap_or_else(|e| panic!("{e}"));
        let mut viewer = block_on(Viewer::new(&gpu, o.slots)).unwrap_or_else(|e| panic!("{e}"));
        let mut tsv = String::from("phase\tframe\tscale\tlevel\tms\tcomposited\tdownsampled\treused\tdrawn\n");
        let mut phases: Vec<(&str, Vec<(f64, usize)>)> = Vec::new();
        for (n, (phase, view)) in path(&o).into_iter().enumerate() {
            let t = Instant::now();
            let stats = block_on(viewer.draw(&gpu, &stack, &view)).unwrap_or_else(|e| panic!("frame {n}: {e}"));
            viewer.finish(&gpu).unwrap_or_else(|e| panic!("frame {n}: {e}"));
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let made = stats.composited + stats.downsampled;
            let _ = writeln!(
                tsv,
                "{phase}\t{n}\t{:.3}\t{}\t{ms:.2}\t{}\t{}\t{}\t{}",
                view.scale,
                view.level(),
                stats.composited,
                stats.downsampled,
                stats.reused,
                stats.drawn
            );
            match phases.last_mut() {
                Some((p, frames)) if *p == phase => frames.push((ms, made)),
                _ => phases.push((phase, vec![(ms, made)])),
            }
        }
        println!("adapter: {}", gpu.adapter());
        println!(
            "document {0} x {0}, {1} layers and 3 adjustments; view {2} x {3}; {4} tile slots",
            o.side, o.layers, o.width, o.height, o.slots
        );
        println!();
        println!(
            "| phase | frames | warm frames (no tile made) | warm p50 | warm p95 | warm worst | frames making tiles | their worst | tiles made |"
        );
        println!("|---|---|---|---|---|---|---|---|---|");
        for (phase, frames) in &phases {
            let mut warm: Vec<f64> = frames.iter().filter(|f| f.1 == 0).map(|f| f.0).collect();
            let cold: Vec<f64> = frames.iter().filter(|f| f.1 > 0).map(|f| f.0).collect();
            warm.sort_by(f64::total_cmp);
            let pick = |q: f64| warm.get(((warm.len() as f64 - 1.0) * q).round() as usize).copied();
            let ms = |v: Option<f64>| v.map_or_else(|| "–".to_owned(), |v| format!("{v:.1} ms"));
            let made: usize = frames.iter().map(|f| f.1).sum();
            println!(
                "| {phase} | {} | {} | {} | {} | {} | {} | {} | {made} |",
                frames.len(),
                warm.len(),
                ms(pick(0.5)),
                ms(pick(0.95)),
                ms(warm.last().copied()),
                cold.len(),
                ms(cold.iter().copied().reduce(f64::max)),
            );
        }
        if let Some(file) = o.tsv {
            std::fs::write(&file, tsv).unwrap_or_else(|e| panic!("{file}: {e}"));
        }
    }
}
