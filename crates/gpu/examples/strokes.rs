//! How many dabs a frame the device lays on a 4k canvas, and how long a stroke's samples take to be on it (card
//! rocketfactory-43, the paint decision).
//!
//! `cargo run --release --offline --locked -p rocketfactory-gpu --example strokes -- [options]`
//!
//! - `--adapter software|fastest`: the software adapter (llvmpipe, WARP; the default) or the most powerful there is.
//!   `WGPU_BACKEND=vulkan` or `WGPU_BACKEND=dx12` narrows the backends, as for every device of the crate.
//! - `--size WxH`: the canvas, 3840x2160 unless given: one layer of opaque noise, kept on the device whole.
//! - `--seconds S`: how long each stroke of the latency run lasts, 3 unless given.
//!
//! Two runs, each for paint and for smudge:
//!
//! - **Dabs a frame.** For radii of 4, 16, 64 and 256 pixels, `N` consecutive dabs of a stroke across the canvas,
//!   for `N` from 16 doubling, laid in one [`PaintCanvas::apply`] and waited for. The time is the median of three, from
//!   handing the dabs over to the device having done them, and the row says the most dabs done within 16.7 ms. The
//!   CPU oracle ([`Painting::apply`]) is timed beside paint, the rung beneath.
//! - **Latency.** A pen sampled at 240 Hz drawing a circle at 2,000 pixels a second, in real time, with a frame every
//!   16.7 ms. Each frame takes the samples that have come, lays their dabs and waits for the device. A sample's
//!   latency runs from when it came to the device having done its frame; a frame's work from the frame's start to
//!   the same. The summary gives their medians, 95th centiles and worst, and the dabs a frame. At the end, the stroke
//!   is written back into the document as one undo step, and that is timed too.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    run::main();
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod run {
    use std::time::{Duration, Instant};

    use rocketfactory_colour::WorkingSpace;
    use rocketfactory_core::{Rect, Rgba};
    use rocketfactory_gpu::{Adapter, DabPass, Gpu, PaintCanvas, block_on};
    use rocketfactory_paint::{Brush, Dab, Painting, Response, Sample, Stroke, Tool};
    use rocketfactory_raster::{Document, Format, LayerId, Stack, TileSize};

    /// A frame at 60 frames a second, in milliseconds.
    const FRAME: f64 = 1000.0 / 60.0;

    struct Options {
        adapter: Adapter,
        width: u32,
        height: u32,
        seconds: f64,
    }

    fn options() -> Options {
        let mut o = Options { adapter: Adapter::Software, width: 3840, height: 2160, seconds: 3.0 };
        let args: Vec<String> = std::env::args().skip(1).collect();
        for pair in args.chunks(2) {
            let value = pair.get(1).cloned().unwrap_or_default();
            match pair[0].as_str() {
                "--adapter" => o.adapter = if value == "fastest" { Adapter::Fastest } else { Adapter::Software },
                "--size" => {
                    let (w, h) = value.split_once('x').expect("--size WxH");
                    (o.width, o.height) = (w.parse().expect("a width"), h.parse().expect("a height"));
                }
                "--seconds" => o.seconds = value.parse().expect("a number of seconds"),
                other => panic!("no such option: {other}"),
            }
        }
        o
    }

    fn document(width: u32, height: u32) -> (Stack, LayerId) {
        let mut state = 0x9e37_79b9_u64;
        let mut next = move || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
        let id = stack.insert(0, "photo").expect("inserted");
        for band in (0..height as i32).step_by(256) {
            let rect = Rect::new(0, band, width as i32, (band + 256).min(height as i32));
            let pixels: Vec<Rgba> =
                (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 1.0 }).collect();
            stack.write(id, rect, &pixels).expect("painted");
        }
        (stack, id)
    }

    fn brush(tool: Tool, radius: f32) -> Brush {
        Brush {
            hardness: 0.5,
            flow: 0.6,
            size_by_pressure: Response::linear(),
            ..Brush::paint([0.8, 0.3, 0.1], radius)
        }
        .doing(tool)
    }

    /// The dabs of a stroke zigzagging across the canvas, at pressures from 0.6 to 1.
    fn zigzag(brush: &Brush, width: u32, height: u32, most: usize) -> Vec<Dab> {
        let mut stroke = Stroke::new(brush.clone()).expect("a brush");
        let (w, h) = (width as f32, height as f32);
        let mut dabs = Vec::new();
        let mut i = 0;
        while dabs.len() < most {
            let row = (i / 2) as f32 * 0.1 % 0.8 + 0.1;
            let x = if i % 2 == 0 { 0.05 * w } else { 0.95 * w };
            let sample = Sample::at(x, row * h, f64::from(i) * 50.0).pressing(0.6 + 0.4 * ((i % 5) as f32 / 4.0));
            dabs.extend(stroke.push(sample).expect("a sample"));
            i += 1;
        }
        dabs.truncate(most);
        dabs
    }

    fn median(mut values: Vec<f64>) -> f64 {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    }

    fn centile(values: &[f64], p: f64) -> f64 {
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        sorted[((sorted.len() - 1) as f64 * p).round() as usize]
    }

    fn ms(since: Instant) -> f64 {
        since.elapsed().as_secs_f64() * 1000.0
    }

    pub(crate) fn main() {
        let o = options();
        let gpu = block_on(Gpu::new(o.adapter)).unwrap_or_else(|e| panic!("{e}"));
        let pass = block_on(DabPass::new(&gpu)).unwrap_or_else(|e| panic!("{e}"));
        let region = Rect::new(0, 0, o.width as i32, o.height as i32);
        eprintln!("adapter: {}", gpu.adapter());
        let made = Instant::now();
        let (stack, id) = document(o.width, o.height);
        eprintln!("canvas {}x{}: the document made in {:.0} ms", o.width, o.height, ms(made));
        println!("## Dabs a frame, {}x{}", o.width, o.height);
        println!("| Tool | Radius | Dabs | Device, median of 3 | Per dab | CPU oracle |");
        println!("|---|---|---|---|---|---|");
        for tool in [Tool::Paint, Tool::Smudge { strength: 0.7 }] {
            for radius in [4.0, 16.0, 64.0, 256.0] {
                let brush = brush(tool, radius);
                let made = Instant::now();
                let mut canvas = block_on(PaintCanvas::new(&gpu, &pass, &stack, id, &brush, None, region))
                    .unwrap_or_else(|e| panic!("{e}"));
                block_on(canvas.finish(&gpu)).expect("finished");
                let upload = ms(made);
                let stroke = zigzag(&brush, o.width, o.height, 1 << 15);
                let mut best = None;
                let mut n = 16;
                while n <= stroke.len() {
                    let times: Vec<f64> = (0..3)
                        .map(|k| {
                            let from = (k * 7919 * n) % (stroke.len() - n + 1);
                            let start = Instant::now();
                            canvas.apply(&gpu, &pass, &stroke[from..from + n]).expect("applied");
                            block_on(canvas.finish(&gpu)).expect("finished");
                            ms(start)
                        })
                        .collect();
                    let t = median(times);
                    let cpu = if tool == Tool::Paint && n <= 1024 && radius <= 64.0 {
                        let mut painting = Painting::begin(&stack, id, &brush, None, region).expect("begun");
                        let start = Instant::now();
                        painting.apply(&stroke[..n]).expect("applied");
                        format!("{:.1} ms", ms(start))
                    } else {
                        String::new()
                    };
                    if t <= FRAME {
                        best = Some((n, t));
                    }
                    println!("| {tool:?} | {radius} | {n} | {t:.2} ms | {:.3} ms | {cpu} |", t / n as f64);
                    if t > FRAME * 2.0 {
                        break;
                    }
                    n *= 2;
                }
                let within = best.map_or("none".to_string(), |(n, t)| format!("{n} ({t:.2} ms)"));
                eprintln!("{tool:?} radius {radius}: the canvas made in {upload:.0} ms; within a frame: {within}");
            }
        }
        println!();
        println!("## Latency, a pen at 240 Hz drawing 2,000 pixels a second for {} s", o.seconds);
        println!(
            "| Tool | Radius | Frames | Dabs a frame, median / most | Work p50 | p95 | worst | Latency p50 | p95 | worst | Write back |"
        );
        println!("|---|---|---|---|---|---|---|---|---|---|---|");
        let on = On { gpu: &gpu, pass: &pass, stack: &stack, id, region, options: &o };
        for tool in [Tool::Paint, Tool::Smudge { strength: 0.7 }] {
            for radius in [16.0, 64.0] {
                latency(&on, tool, radius);
            }
        }
    }

    /// What a stroke is drawn on.
    struct On<'a> {
        gpu: &'a Gpu,
        pass: &'a DabPass,
        stack: &'a Stack,
        id: LayerId,
        region: Rect,
        options: &'a Options,
    }

    /// One stroke drawn in real time: the pen's samples as they come, a frame every 16.7 ms.
    fn latency(on: &On<'_>, tool: Tool, radius: f32) {
        let On { gpu, pass, stack, id, region, options: o } = *on;
        let brush = brush(tool, radius);
        let mut canvas = block_on(PaintCanvas::new(gpu, pass, stack, id, &brush, None, region)).expect("made");
        block_on(canvas.finish(gpu)).expect("finished");
        let mut stroke = Stroke::new(brush).expect("a brush");
        let (w, h) = (o.width as f32, o.height as f32);
        // A sample each 1/240 s around a circle at 2,000 pixels a second.
        let count = (o.seconds * 240.0) as usize;
        let around = 0.35 * h;
        let samples: Vec<Sample> = (0..count)
            .map(|i| {
                let t = i as f32 / 240.0;
                let angle = t * 2000.0 / around;
                let (x, y) = (0.5 * w + around * angle.cos(), 0.5 * h + around * angle.sin());
                Sample::at(x, y, f64::from(t) * 1000.0).pressing(0.7 + 0.3 * (t * 7.0).sin())
            })
            .collect();
        let start = Instant::now();
        let (mut next, mut frame) = (0, 1);
        let (mut work, mut lags, mut per_frame) = (Vec::new(), Vec::new(), Vec::new());
        while next < samples.len() {
            let due = start + Duration::from_secs_f64(frame as f64 * FRAME / 1000.0);
            let now = Instant::now();
            if now < due {
                std::thread::sleep(due - now);
            }
            let began = Instant::now();
            let came = (began - start).as_secs_f64() * 1000.0;
            let mut dabs = Vec::new();
            let mut times = Vec::new();
            while next < samples.len() && samples[next].time <= came {
                dabs.extend(stroke.push(samples[next]).expect("a sample"));
                times.push(samples[next].time);
                next += 1;
            }
            canvas.apply(gpu, pass, &dabs).expect("applied");
            block_on(canvas.finish(gpu)).expect("finished");
            let done = (Instant::now() - start).as_secs_f64() * 1000.0;
            work.push(ms(began));
            lags.extend(times.iter().map(|t| done - t));
            per_frame.push(dabs.len() as f64);
            frame += 1;
        }
        let mut document = Document::new(stack.clone());
        let writing = Instant::now();
        block_on(canvas.commit(gpu, &mut document, "Brush")).expect("committed");
        let back = ms(writing);
        let most = per_frame.iter().copied().fold(0.0, f64::max);
        println!(
            "| {tool:?} | {radius} | {} | {:.0} / {most:.0} | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms | {back:.0} ms |",
            work.len(),
            median(per_frame.clone()),
            centile(&work, 0.5),
            centile(&work, 0.95),
            work.iter().copied().fold(0.0, f64::max),
            centile(&lags, 0.5),
            centile(&lags, 0.95),
            lags.iter().copied().fold(0.0, f64::max),
        );
    }
}
