//! The kernels as a WebAssembly module. The host prepares a kernel (its inputs made here, with the same code as
//! the native program), times `run` around the call, and reads the output back row-major.

use std::sync::Mutex;

use rf_kernels::{Exec, blur, colour, composite, composite_rows, path, production, test_image};
use wasm_bindgen::prelude::*;

enum Input {
    Composite(composite::Document),
    CompositeRows(composite::Document),
    Blur(Vec<u16>, blur::Blur),
    Colour(Vec<u16>, colour::Colour),
    ColourLut(Vec<u16>, colour::ColourLut),
    Path(path::Scene),
    CrateColour(Vec<u16>, production::CrateColour),
    CrateIcc(Vec<u16>, production::CrateIcc),
    CrateColour16(Vec<u16>, production::CrateColour16),
    CrateIcc16(Vec<u16>, production::CrateIcc16),
    Hdr(Vec<u16>),
    DeltaE,
}

struct Prepared {
    size: usize,
    exec: Exec,
    input: Input,
    out: Vec<u16>,
}

static PREPARED: Mutex<Option<Prepared>> = Mutex::new(None);

/// Makes `kernel`'s inputs at `size` and its output, on `threads` threads. `scene` is the path kernel's file.
#[wasm_bindgen]
pub fn prepare(kernel: &str, size: usize, threads: usize, scene: &[u8]) -> Result<(), String> {
    let exec = pool::exec(threads)?;
    let image = || {
        let mut src = vec![0u16; size * size * 4];
        test_image::make(&exec, size, &mut src);
        src
    };
    let input = match kernel {
        "composite" => Input::Composite(composite::Document::brief(&exec, size)),
        "composite-rows" => Input::CompositeRows(composite::Document::brief(&exec, size)),
        "blur" => Input::Blur(image(), blur::Blur::new()),
        "colour" => Input::Colour(image(), colour::Colour::new()),
        "colour-lut" => Input::ColourLut(image(), colour::ColourLut::new()),
        "crate-colour" => Input::CrateColour(image(), production::CrateColour::new()),
        "crate-icc" => Input::CrateIcc(image(), production::CrateIcc::new()),
        "crate-colour16" => Input::CrateColour16(image(), production::CrateColour16::new()),
        "crate-icc16" => Input::CrateIcc16(image(), production::CrateIcc16::new()),
        "hdr" => Input::Hdr(image()),
        "delta-e" => Input::DeltaE,
        "path" => {
            let scene = path::Scene::parse(scene)?;
            if scene.size != size {
                return Err(format!("the scene was made for {}, not {size}", scene.size));
            }
            Input::Path(scene)
        }
        other => return Err(format!("{other} is not in this module")),
    };
    // The output is touched before the clock, as the brief allows.
    let out = vec![1u16; size * size * 4];
    *PREPARED.lock().unwrap() = Some(Prepared { size, exec, input, out });
    Ok(())
}

/// Runs the prepared kernel once.
#[wasm_bindgen]
pub fn run() {
    let mut guard = PREPARED.lock().unwrap();
    let p = guard.as_mut().expect("prepare comes before run");
    match &p.input {
        Input::Composite(doc) => composite::composite(&p.exec, doc, &mut p.out),
        Input::CompositeRows(doc) => composite_rows::composite_rows(&p.exec, doc, &mut p.out),
        Input::Blur(src, b) => b.run(&p.exec, p.size, src, &mut p.out),
        Input::Colour(src, c) => c.run(&p.exec, p.size, src, &mut p.out),
        Input::ColourLut(src, c) => c.run(&p.exec, p.size, src, &mut p.out),
        Input::Path(scene) => path::fill(&p.exec, scene, &mut p.out),
        Input::CrateColour(src, c) => c.run(&p.exec, p.size, src, &mut p.out),
        Input::CrateIcc(src, c) => c.run(&p.exec, p.size, src, &mut p.out),
        Input::CrateColour16(src, c) => c.run(&p.exec, p.size, src, &mut p.out),
        Input::CrateIcc16(src, c) => c.run(&p.exec, p.size, src, &mut p.out),
        Input::Hdr(src) => production::hdr(&p.exec, p.size, src, &mut p.out),
        Input::DeltaE => production::delta_e(&p.exec, p.size, &mut p.out),
    }
}

/// The last run's output, row-major RGBA16.
#[wasm_bindgen]
pub fn output() -> Vec<u16> {
    let guard = PREPARED.lock().unwrap();
    let p = guard.as_ref().expect("prepare comes before output");
    match p.input {
        Input::Blur(..)
        | Input::Colour(..)
        | Input::ColourLut(..)
        | Input::CrateColour(..)
        | Input::CrateIcc(..)
        | Input::CrateColour16(..)
        | Input::CrateIcc16(..)
        | Input::Hdr(..)
        | Input::DeltaE => p.out.clone(),
        // Tiled, as the kernels write them.
        Input::Composite(_) | Input::CompositeRows(_) | Input::Path(_) => {
            let mut rows = vec![0u16; p.out.len()];
            for (y, row) in rows.chunks_exact_mut(p.size * 4).enumerate() {
                composite::untile_row(p.size, &p.out, y, row);
            }
            rows
        }
    }
}

#[cfg(not(feature = "threads"))]
mod pool {
    use super::Exec;

    pub fn exec(threads: usize) -> Result<Exec, String> {
        if threads != 1 {
            return Err(format!("this module has no threads; ask for 1, not {threads}"));
        }
        Exec::new(1)
    }
}

#[cfg(feature = "threads")]
mod pool {
    //! rayon's threads, started by the host: each `ThreadBuilder` waits in a queue until a worker the host
    //! started on the same memory takes it up with `worker`.
    use std::collections::VecDeque;
    use std::sync::{Condvar, Mutex};

    use rayon::ThreadBuilder;
    use wasm_bindgen::prelude::*;

    use super::Exec;

    static WAITING: Mutex<VecDeque<ThreadBuilder>> = Mutex::new(VecDeque::new());
    static ARRIVED: Condvar = Condvar::new();

    pub fn exec(threads: usize) -> Result<Exec, String> {
        if threads == 1 {
            return Exec::new(1);
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .spawn_handler(|thread| {
                WAITING.lock().unwrap().push_back(thread);
                ARRIVED.notify_one();
                Ok(())
            })
            .build()
            .map_err(|e| format!("could not make {threads} threads: {e}"))?;
        Ok(Exec::from_pool(pool))
    }

    /// A worker's whole life: it waits for a thread of the pool and runs it until the pool ends.
    #[wasm_bindgen]
    pub fn worker() {
        let thread = {
            let mut waiting = WAITING.lock().unwrap();
            loop {
                if let Some(t) = waiting.pop_front() {
                    break t;
                }
                waiting = ARRIVED.wait(waiting).unwrap();
            }
        };
        thread.run();
    }
}

/// The math library's cost in WebAssembly (card rocketfactory-2): `name`'s function `n` times over a spread of
/// arguments, summed. The same loops as `trials/libm/probe.c`, argument for argument; `trials/libm/run.mjs` times both.
#[wasm_bindgen]
pub fn libm_probe(name: &str, n: u32) -> f64 {
    fn run(n: u32, f: impl Fn(f64) -> f64) -> f64 {
        // 0.001 to 1.0, never zero, the same in both languages.
        (0..n).map(|i| f(f64::from(i % 1000 + 1) / 1000.0)).sum()
    }
    match name {
        "pow" => run(n, |x| x.powf(2.4)),
        "powf32" => run(n, |x| f64::from((x as f32).powf(1.0 / 2.4))),
        "exp" => run(n, |x| (x * 4.0).exp()),
        "ln" => run(n, f64::ln),
        "sqrt" => run(n, f64::sqrt),
        "cbrt" => run(n, f64::cbrt),
        "atan2" => run(n, |x| x.atan2(1.0 - x)),
        "cos" => run(n, |x| (x * 6.0).cos()),
        "sin" => run(n, |x| (x * 6.0).sin()),
        "hypot" => run(n, |x| x.hypot(1.0 - x)),
        _ => f64::NAN,
    }
}
