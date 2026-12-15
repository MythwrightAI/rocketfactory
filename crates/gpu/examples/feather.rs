//! A selection's feather on a device against the CPU, on an 8192-square selection (card rocketfactory-42).
//!
//! `cargo run --release --offline --locked -p rocketfactory-gpu --example feather -- [options]`
//!
//! - `--adapter software|fastest`: the software adapter (llvmpipe, WARP; the default) or the most powerful there is.
//!   `WGPU_BACKEND=vulkan` or `WGPU_BACKEND=dx12` narrows the backends, as for every device of the crate.
//! - `--side N`: the selection's canvas, 8192 unless given.
//!
//! Two selections: an ellipse inscribed in the canvas less 512 a side, and a lasso of 10,000 points whose edge winds
//! in and out. Each is feathered by 4, 32 and 250 pixels: on the CPU on one thread and on the machine's, and on the
//! device, the pass made once beforehand: first with nothing kept there, then again with the selection's tiles kept
//! from the first. The device's time runs from laying the feather out to its tiles being in place: the tiles it reads
//! sent, where they are not kept, the windows gathered and both passes run there, and the made tiles read back and put
//! in place. Each call is then made again timed by parts, the device waited for between them, and the parts printed.
//! Every tile the device made is checked against the CPU's oracle (`Feather::blur`), and the most any word differs is
//! printed.
//!
//! On the RTX, cross-built for Windows and run from WSL: the command is in decision
//! next-a-feather-on-the-device-from-the-laid-out-tiles.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    run::main();
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod run {
    use std::time::Instant;

    use rocketfactory_core::{Limits, Rect, parallel};
    use rocketfactory_gpu::{Adapter, FeatherPass, FeatherTimes, Gpu, block_on};
    use rocketfactory_raster::{Combine, MaskDepth, Selection, Shape, TileSize};

    pub(super) fn main() {
        let (mut adapter, mut side) = (Adapter::Software, 8192);
        let args: Vec<String> = std::env::args().skip(1).collect();
        for pair in args.chunks(2) {
            let value = pair.get(1).cloned().unwrap_or_default();
            match pair[0].as_str() {
                "--adapter" => adapter = if value == "fastest" { Adapter::Fastest } else { Adapter::Software },
                "--side" => side = value.parse().expect("a side"),
                other => panic!("no such option: {other}"),
            }
        }
        let gpu = block_on(Gpu::new(adapter)).unwrap_or_else(|e| panic!("{e}"));
        let mut pass = block_on(FeatherPass::new(&gpu)).unwrap_or_else(|e| panic!("{e}"));
        let workers = parallel::workers();
        println!("The device: {}. The CPU: 1 thread, and {workers}.", gpu.adapter());
        println!();
        println!(
            "| selection | radius | tiles | CPU, 1 thread | CPU, {workers} threads | device, first | device, again | words apart at most |"
        );
        println!("|---|---|---|---|---|---|---|---|");
        let mut parts: Vec<(&str, f32, &str, f64, FeatherTimes, f64)> = Vec::new();
        for (name, selection) in selections(side) {
            for radius in [4.0f32, 32.0, 250.0] {
                let timed = |workers: usize| {
                    let mut s = selection.clone().with_workers(workers);
                    let began = Instant::now();
                    s.feather(radius).expect("feathered");
                    (began.elapsed().as_secs_f64(), s)
                };
                let (one, _) = timed(1);
                let (many, on_cpu) = timed(workers);
                // First with nothing kept on the device, then again with the selection's tiles kept from the first:
                // whole, then timed by parts, the device waited for between them.
                let mut device = [0.0; 2];
                let (mut most, mut on_device) = (0, selection.clone());
                for timed in [false, true] {
                    pass.forget();
                    for (call, took) in ["first", "again"].into_iter().zip(&mut device) {
                        let began = Instant::now();
                        let feather =
                            selection.plan_feather(radius).expect("laid out").expect("a radius past half a pixel");
                        let plan = began.elapsed().as_secs_f64();
                        let (made, times) = if timed {
                            block_on(pass.run_timed(&gpu, &feather))
                        } else {
                            block_on(pass.run(&gpu, &feather)).map(|made| (made, FeatherTimes::default()))
                        }
                        .unwrap_or_else(|e| panic!("{e}"));
                        let ran = began.elapsed().as_secs_f64();
                        // Checked against the oracle off the clock.
                        let indices: Vec<usize> = (0..feather.tiles()).collect();
                        let apart = parallel::map(&indices, workers, |i| {
                            let oracle = feather.blur(*i);
                            let words = made[*i].iter().zip(&oracle);
                            words.map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).max().unwrap_or(0)
                        });
                        most = most.max(apart.into_iter().max().unwrap_or(0));
                        let applying = Instant::now();
                        on_device = selection.clone();
                        on_device.apply_feather(&feather, made).expect("put in place");
                        let apply = applying.elapsed().as_secs_f64();
                        if timed {
                            parts.push((name, radius, call, plan, times, apply));
                        } else {
                            *took = ran + apply;
                        }
                    }
                }
                let equal = if on_device == on_cpu { ", equal" } else { "" };
                println!(
                    "| {name} | {radius} | {} | {one:.3} s | {many:.3} s | {:.3} s | {:.3} s | {most}{equal} |",
                    selection.plan_feather(radius).expect("laid out").expect("a radius").tiles(),
                    device[0],
                    device[1]
                );
            }
        }
        println!();
        println!(
            "Each part of the device's call, in milliseconds: the plan, the gather and the apply on the host; the"
        );
        println!(
            "upload, the passes (and between the passes' timestamps, where the adapter has them) and the readback."
        );
        println!();
        println!(
            "| selection | radius | call | batches | tiles sent | tiles kept | plan | gather | upload | passes | on the device \
             | readback | apply |"
        );
        println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
        let ms = |s: f64| format!("{:.1}", s * 1e3);
        for (name, radius, call, plan, t, apply) in parts {
            let stamped = t.passes_on_device.map_or_else(|| "none".to_owned(), ms);
            println!(
                "| {name} | {radius} | {call} | {} | {} | {} | {} | {} | {} | {} | {stamped} | {} | {} |",
                t.batches,
                t.tiles_sent,
                t.tiles_kept,
                ms(plan),
                ms(t.gather),
                ms(t.upload),
                ms(t.passes),
                ms(t.readback),
                ms(apply)
            );
        }
    }

    /// The ellipse and the lasso, on 256-pixel tiles.
    fn selections(side: i32) -> Vec<(&'static str, Selection)> {
        let blank = || Selection::new(MaskDepth::U16, TileSize::DEFAULT, Limits::DEFAULT);
        let mut ellipse = blank();
        let bounds = Rect::new(side / 16, side / 16, side - side / 16, side - side / 16);
        ellipse.select(&Shape::Ellipse { bounds, anti_alias: true }, Combine::Replace).expect("selected");
        let centre = f64::from(side) / 2.0;
        let points: Vec<(f64, f64)> = (0..10_000)
            .map(|i| {
                let angle = std::f64::consts::TAU * f64::from(i) / 10_000.0;
                let r = centre * (0.73 + 0.1 * (angle * 7.0).sin() + 0.01 * (angle * 131.0).cos());
                (centre + r * angle.cos(), centre + r * angle.sin())
            })
            .collect();
        let mut lasso = blank();
        lasso.select(&Shape::Polygon { points, anti_alias: true }, Combine::Replace).expect("selected");
        vec![("ellipse", ellipse), ("lasso", lasso)]
    }
}
