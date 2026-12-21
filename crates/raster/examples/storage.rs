//! Isolate the storage of a page from drawing it. Reuse one nonuniform tile so producing the input costs nothing
//! inside the timer. Run with cargo run --offline --locked --release -p rocketfactory-raster --example storage.
use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba, parallel};
use rocketfactory_raster::{Format, Stack, TileSize};
use std::time::Instant;

fn main() {
    let size = TileSize::DEFAULT;
    let pixels: Vec<_> = (0..size.pixels())
        .map(|i| {
            let x = i as f32 / size.pixels() as f32;
            Rgba::new(x, 0.5 * x, 1.0 - x, 0.75)
        })
        .collect();
    let rects: Vec<_> = (0..1024).map(|i| Rect::at((i % 32 * 256, i / 32 * 256), 256, 256)).collect();
    println!("8192 square, 1024 F16 tiles, up to {} workers", parallel::workers());
    for prepared in [false, true] {
        let mut times = [0.0; 7];
        for time in &mut times {
            let mut stack = Stack::new(Format::F16, size, WorkingSpace::LinearSrgb);
            let layer = stack.insert(0, "page").unwrap();
            let start = Instant::now();
            if prepared {
                let workers = parallel::workers();
                for batch in rects.chunks(4 * workers) {
                    let made =
                        parallel::map(batch, workers, |&rect| stack.prepare_write(rect, &pixels, |p| *p).unwrap());
                    for region in made {
                        stack.write_prepared(layer, region).unwrap();
                    }
                }
            } else {
                for &rect in &rects {
                    stack.write(layer, rect, &pixels).unwrap();
                }
            }
            *time = start.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(stack.layer(layer).unwrap().pixels().tile_count(), 1024);
        }
        times.sort_by(f64::total_cmp);
        println!("prepared={prepared} median {:.1} ms, runs {times:.1?}", times[3]);
    }
}
