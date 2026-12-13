//! The kernels as a WebAssembly module. The host prepares a kernel (its inputs made here, with the same code as
//! the native program), times `run` around the call, and reads the output back row-major.

use std::sync::Mutex;

use rf_kernels::{Exec, blur, composite, test_image};
use wasm_bindgen::prelude::*;

enum Input {
    Composite(composite::Document),
    Blur(Vec<u16>, blur::Blur),
}

struct Prepared {
    size: usize,
    exec: Exec,
    input: Input,
    out: Vec<u16>,
}

static PREPARED: Mutex<Option<Prepared>> = Mutex::new(None);

/// Makes `kernel`'s inputs at `size` and its output, on `threads` threads.
#[wasm_bindgen]
pub fn prepare(kernel: &str, size: usize, threads: usize) -> Result<(), String> {
    let exec = pool::exec(threads)?;
    let input = match kernel {
        "composite" => Input::Composite(composite::Document::brief(&exec, size)),
        "blur" => {
            let mut src = vec![0u16; size * size * 4];
            test_image::make(&exec, size, &mut src);
            Input::Blur(src, blur::Blur::new())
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
        Input::Blur(src, b) => b.run(&p.exec, p.size, src, &mut p.out),
    }
}

/// The last run's output, row-major RGBA16.
#[wasm_bindgen]
pub fn output() -> Vec<u16> {
    let guard = PREPARED.lock().unwrap();
    let p = guard.as_ref().expect("prepare comes before output");
    match p.input {
        Input::Blur(..) => p.out.clone(),
        Input::Composite(_) => {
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
