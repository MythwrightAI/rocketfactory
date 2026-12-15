//! What a change costs beside a long history held to a limit of bytes (card rocketfactory-52).
//!
//! `cargo run --release --offline --locked -p rocketfactory-raster --example history`
//!
//! A document of 20 layers of noise, each 1024 square in tiles of 32, so 1,024 tiles a layer, and 100 steps kept. Then
//! timed, each from asking for the change to having it: one tile painted, 400 times over the layers in turn; a layer's
//! opacity alone, 400 times; each step undone and each made again; and the limit of bytes lowered so that 49 steps go
//! at once, 20 times. What the first change costs, which begins the count, is given apart.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    run::main();
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod run {
    use std::time::Instant;

    use rocketfactory_colour::WorkingSpace;
    use rocketfactory_core::{Rect, Rgba};
    use rocketfactory_raster::{Document, Format, LayerId, Stack, TileSize};

    const LAYERS: usize = 20;
    const SIDE: i32 = 1024;
    const TILE: i32 = 32;

    fn noise(rect: Rect, state: &mut u64) -> Vec<Rgba> {
        let mut next = || {
            *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (*state >> 40) as f32 / (1u64 << 24) as f32
        };
        (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: 1.0 }).collect()
    }

    /// The middle of `times` in milliseconds, the 95th in a hundred and the worst, as cells of a table.
    fn said(mut times: Vec<f64>) -> String {
        times.sort_by(f64::total_cmp);
        let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
        format!("{:.3} | {:.3} | {:.3}", at(0.5), at(0.95), at(1.0))
    }

    fn timed(work: impl FnOnce()) -> f64 {
        let started = Instant::now();
        work();
        started.elapsed().as_secs_f64() * 1000.0
    }

    /// One tile of `layer` painted, the `turn`th.
    fn dab(document: &mut Document, layer: LayerId, turn: i32, state: &mut u64) -> f64 {
        let across = SIDE / TILE;
        let rect = Rect::at((turn * 7 % across * TILE, turn * 3 % across * TILE), TILE as u32, TILE as u32);
        let pixels = noise(rect, state);
        timed(|| {
            document.change("Brush", |stack| stack.write(layer, rect, &pixels)).expect("painted");
        })
    }

    pub(super) fn main() {
        let size = TileSize::new(TILE as u32).expect("a size");
        let mut stack = Stack::new(Format::F16, size, WorkingSpace::LinearSrgb);
        let mut state = 52;
        let whole = Rect::new(0, 0, SIDE, SIDE);
        let layers: Vec<LayerId> = (0..LAYERS)
            .map(|i| {
                let id = stack.insert(i, "layer").expect("inserted");
                stack.write(id, whole, &noise(whole, &mut state)).expect("written");
                id
            })
            .collect();
        let mut document = Document::new(stack);
        let first = dab(&mut document, layers[0], 0, &mut state);
        (1..100).for_each(|turn| {
            dab(&mut document, layers[turn as usize % LAYERS], turn, &mut state);
        });
        println!("{LAYERS} layers of {} tiles, {} steps", SIDE / TILE * (SIDE / TILE), document.undo_labels().count());
        println!("the first change of all: {first:.3} ms");
        println!();
        println!("| Change | middle, ms | 95th | worst |");
        println!("|---|---|---|---|");
        let dabs = (100..500).map(|turn| dab(&mut document, layers[turn as usize % LAYERS], turn, &mut state));
        println!("| one tile painted | {} |", said(dabs.collect()));
        let opacities = (0..400).map(|turn| {
            let (layer, opacity) = (layers[turn % LAYERS], 0.2 + (turn % 7) as f32 / 10.0);
            timed(|| {
                document.change("Opacity", |stack| stack.set_opacity(layer, opacity)).expect("set");
            })
        });
        println!("| a layer's opacity | {} |", said(opacities.collect()));
        (500..600).for_each(|turn| {
            dab(&mut document, layers[turn as usize % LAYERS], turn, &mut state);
        });
        let undone = (0..100).map(|_| timed(|| assert!(document.undo().is_some())));
        println!("| a step undone | {} |", said(undone.collect()));
        let redone = (0..100).map(|_| timed(|| assert!(document.redo().is_some())));
        println!("| a step made again | {} |", said(redone.collect()));
        // Each of the 100 steps holds a tile and a map of its own: what 51 hold is a little over 51 in a hundred.
        let most = document.history_bytes() / 100 * 51 + 1;
        let cut = (0..20).map(|_| {
            let mut cut = Some(document.clone());
            let took = timed(|| cut = cut.take().map(|document| document.with_history_bytes(most)));
            assert_eq!(cut.expect("held").undo_labels().count(), 51);
            took
        });
        println!("| 49 steps let go at once | {} |", said(cut.collect()));
    }
}
