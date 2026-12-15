//! An 8k document of 20 full layers opened, panned and undone, its tiles spilled to a file past a budget (card
//! rocketfactory-39).
//!
//! `cargo run --release --offline --locked -p rocketfactory-raster --example spill -- [options]`
//!
//! - `--folder F`: where the spill's file is made, `target` unless given; it is removed at the end.
//! - `--budget-mib N`: the tiles' budget in memory, 1024 unless given.
//! - `--history-mib N`: what the steps may hold beside the document, 1024 unless given.
//! - `--layers N`, `--side N`: 20 layers of 8192 square unless given.
//!
//! Opened: every layer written whole with noise, a band of 256 rows at a time, as a reader of a file writes it. Panned:
//! a 1920 × 1080 view composited at 32 places along a path across the canvas and back, each place 256 pixels from the
//! last, and composited again where it stands, its tiles then in memory. Undone: 48 steps, each noise over a 2048
//! square of one layer, held to the history's bytes, and every step kept undone, each followed by the composite of
//! the view over what it changed. Each part says its time, what the spill read and wrote, and the process's resident
//! set (from `/proc/self/status` on Linux; elsewhere it says it cannot).

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    run::main();
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod run {
    use std::sync::Arc;
    use std::time::Instant;

    use rocketfactory_colour::WorkingSpace;
    use rocketfactory_core::{Rect, Rgba};
    use rocketfactory_raster::{Document, FileDisk, Format, LayerId, Spill, SpillCounts, Stack, TileSize, composite};

    const MIB: u64 = 1 << 20;

    pub(super) fn main() {
        let (mut folder, mut budget, mut history, mut layers, mut side) = ("target".to_owned(), 1024, 1024, 20, 8192);
        let args: Vec<String> = std::env::args().skip(1).collect();
        for pair in args.chunks(2) {
            let value = pair.get(1).cloned().unwrap_or_default();
            let number = || value.parse::<u64>().expect("a whole number");
            match pair[0].as_str() {
                "--folder" => folder.clone_from(&value),
                "--budget-mib" => budget = number(),
                "--history-mib" => history = number(),
                "--layers" => layers = number() as usize,
                "--side" => side = number() as i32,
                other => panic!("no such option: {other}"),
            }
        }
        std::fs::create_dir_all(&folder).expect("the spill's folder");
        let disk = FileDisk::create_in(std::path::Path::new(&folder)).expect("the spill's file");
        let spill = Spill::new(disk, budget * MIB);
        println!(
            "{layers} layers of {side} square in half floats ({} MiB of tiles), tiles of 256, held to {budget} MiB in \
             memory and the history to {history} MiB, spilled to a file in {folder}.",
            layers as u64 * (side as u64).pow(2) * 8 / MIB
        );
        println!();
        let (stack, ids) = opened(&spill, layers, side);
        let mut document = Document::new(stack).with_history_bytes(history * MIB);
        panned(&spill, document.stack(), side);
        undone(&spill, &mut document, &ids, side);
        println!();
        println!("Peak resident set: {}.", peak());
    }

    /// Every layer written whole, as a file's reader writes it.
    fn opened(spill: &Arc<Spill>, layers: usize, side: i32) -> (Stack, Vec<LayerId>) {
        let mut stack =
            Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb).with_spill(Arc::clone(spill));
        let began = Instant::now();
        let mut ids = Vec::new();
        for n in 0..layers {
            let id = stack.insert(n, &format!("layer {n}")).expect("a layer");
            for band in (0..side).step_by(256) {
                let rect = Rect::new(0, band, side, (band + 256).min(side));
                stack.write(id, rect, &noise(rect, (n as u64) << 20 | band as u64)).expect("written");
            }
            ids.push(id);
        }
        let took = began.elapsed().as_secs_f64();
        let counts = spill.counts();
        println!("**Opened** in {took:.1} s: {}.", said(&counts));
        println!("  Resident set: {}.", resident());
        (stack, ids)
    }

    /// A view moved across the canvas and back, then composited again where it stands.
    fn panned(spill: &Arc<Spill>, stack: &Stack, side: i32) {
        let (width, height) = (1920u32, 1080u32);
        let path: Vec<(i32, i32)> = (0..32)
            .map(|i| {
                let t = if i < 16 { i } else { 31 - i };
                let x = (t * 256).min(side - width as i32);
                let y = (t * 256 * (side - height as i32) / (15 * 256)).min(side - height as i32);
                (x, y)
            })
            .collect();
        let mut moved = Vec::new();
        let mut still = Vec::new();
        let before = spill.counts();
        for at in &path {
            let rect = Rect::at(*at, width, height);
            let read = spill.counts().read_bytes;
            let began = Instant::now();
            composite(stack, rect).expect("composited");
            moved.push((began.elapsed().as_secs_f64() * 1e3, (spill.counts().read_bytes - read) / MIB));
            let began = Instant::now();
            composite(stack, rect).expect("composited");
            still.push(began.elapsed().as_secs_f64() * 1e3);
        }
        let after = spill.counts();
        let times: Vec<f64> = moved.iter().map(|m| m.0).collect();
        println!(
            "**Panned** a {width} x {height} view to 32 places 256 px apart, across and back: each place composited in \
             {} ms (median, worst), {} MiB read back at each (median, most); composited again where it stood, {} ms. \
             Read back {} tiles ({} MiB) in all, spilled {} more.",
            spread(&times),
            spread_u(&moved.iter().map(|m| m.1).collect::<Vec<_>>()),
            spread(&still),
            after.read - before.read,
            (after.read_bytes - before.read_bytes) / MIB,
            after.spilled - before.spilled,
        );
        println!("  Resident set: {}.", resident());
    }

    /// Steps made and every step kept undone.
    fn undone(spill: &Arc<Spill>, document: &mut Document, ids: &[LayerId], side: i32) {
        let mut random = lcg(7);
        let began = Instant::now();
        for step in 0..48u64 {
            let (x, y) = ((random() * (side - 2048) as f32) as i32, (random() * (side - 2048) as f32) as i32);
            let rect = Rect::at((x, y), 2048, 2048);
            let id = ids[(random() * ids.len() as f32) as usize % ids.len()];
            let pixels = noise(rect, 1 << 40 | step);
            document.change("Paint", |s| s.write(id, rect, &pixels)).expect("a step");
        }
        let made = began.elapsed().as_secs_f64();
        let kept = document.undo_labels().count();
        let held = document.history_bytes() / MIB;
        let view = Rect::at((side / 2 - 960, side / 2 - 540), 1920, 1080);
        let before = spill.counts();
        let (mut swaps, mut drawn, mut reads) = (Vec::new(), Vec::new(), Vec::new());
        loop {
            let began = Instant::now();
            let Some(undone) = document.undo() else {
                break;
            };
            swaps.push(began.elapsed().as_secs_f64() * 1e3);
            let dirty = undone.dirty.intersect(view);
            if !dirty.is_empty() {
                let read = spill.counts().read_bytes;
                let began = Instant::now();
                composite(document.stack(), dirty).expect("composited");
                drawn.push(began.elapsed().as_secs_f64() * 1e3);
                reads.push((spill.counts().read_bytes - read) / MIB);
            }
        }
        let after = spill.counts();
        println!(
            "**Undone**: 48 steps of 2048 square made in {made:.1} s, {kept} kept within the history's bytes ({held} \
             MiB). Each undone in {} ms (median, worst); {} of them changed the view, whose part was composited in \
             {} ms (median, worst), {} MiB read back for it (median, most). {} tiles ({} MiB) read back in all.",
            spread(&swaps),
            drawn.len(),
            spread(&drawn),
            spread_u(&reads),
            after.read - before.read,
            (after.read_bytes - before.read_bytes) / MIB,
        );
        println!("  Resident set: {}; the spill: {}.", resident(), said(&after));
    }

    fn said(counts: &SpillCounts) -> String {
        format!(
            "{} MiB of tiles in memory, {} MiB on the disk; {} tiles written ({} MiB), {} read back ({} MiB), {} let \
             go{}",
            counts.resident_bytes / MIB,
            counts.disk_bytes / MIB,
            counts.written,
            counts.written_bytes / MIB,
            counts.read,
            counts.read_bytes / MIB,
            counts.spilled,
            if counts.failed_writes > 0 { format!(", {} writes refused", counts.failed_writes) } else { String::new() }
        )
    }

    fn spread(times: &[f64]) -> String {
        let mut sorted = times.to_vec();
        sorted.sort_by(f64::total_cmp);
        match sorted.as_slice() {
            [] => "none".to_owned(),
            all => format!("{:.2}, {:.2}", all[all.len() / 2], all[all.len() - 1]),
        }
    }

    fn spread_u(values: &[u64]) -> String {
        let mut sorted = values.to_vec();
        sorted.sort_unstable();
        match sorted.as_slice() {
            [] => "none".to_owned(),
            all => format!("{}, {}", all[all.len() / 2], all[all.len() - 1]),
        }
    }

    fn noise(rect: Rect, seed: u64) -> Vec<Rgba> {
        let mut next = lcg(seed);
        (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 0.5 + next() * 0.5 }).collect()
    }

    fn lcg(seed: u64) -> impl FnMut() -> f32 {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        move || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    /// A line of `/proc/self/status`, in MiB.
    fn status(key: &str) -> String {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| s.lines().find(|l| l.starts_with(key)).map(str::to_owned))
            .and_then(|l| l.split_whitespace().nth(1).and_then(|kb| kb.parse::<u64>().ok()))
            .map_or_else(|| "not known here".to_owned(), |kb| format!("{} MiB", kb / 1024))
    }

    fn resident() -> String {
        status("VmRSS:")
    }

    fn peak() -> String {
        status("VmHWM:")
    }
}
