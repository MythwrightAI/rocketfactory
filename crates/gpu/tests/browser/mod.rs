//! How this crate's tests run in two places (card rocketfactory-32): natively under libtest, and in a browser, through
//! wgpu's WebGPU backend, where `./check`'s browser step calls each one in headless Chromium and counts it.
//!
//! A test binary that links this crate links the WebGPU backend, which imports from the browser, so in WebAssembly
//! every test binary of it is run in a page (`tools/browser-tests.mjs`), never under node. libtest cannot run a test
//! there: a device is awaited from the browser's own loop, which a test that blocks would never let run. So
//! [`tests!`] makes each test twice: a libtest test natively, and in WebAssembly an async function exported to the
//! page, which the browser step calls, one page each. Beside the tests a binary exports two functions, each named
//! `rf_` so that it is told from a test, which is every other function it exports:
//!
//! - `rf_panic()`: what the last panic said. A test that fails panics, and the target aborts on a panic, so the page
//!   sees only a trap; the message is kept by a panic hook, set as each test begins, and read after it.
//! - `rf_trial()`: made a trial, on the browser's fastest adapter, which measures how far each shader is from its
//!   oracle there and fails none. The gate never calls it.

/// Each test, natively a libtest test run to its end on this thread, saying what it found on stderr; in WebAssembly an
/// async function exported to the page, which the browser step calls and counts. Its body is a block that comes to
/// what it found, as a `String`, and panics when the test fails.
macro_rules! tests {
    ($($(#[$meta:meta])* async fn $name:ident() $body:block)*) => {$(
        $(#[$meta])*
        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn $name() {
            let found: String = rocketfactory_gpu::block_on(async $body);
            if !found.is_empty() {
                eprintln!("{found}");
            }
        }

        $(#[$meta])*
        #[cfg(target_arch = "wasm32")]
        #[wasm_bindgen::prelude::wasm_bindgen]
        pub async fn $name() -> String {
            $crate::browser::began();
            $body
        }
    )*};
}
pub(crate) use tests;

#[cfg(target_arch = "wasm32")]
pub use exported::*;

#[cfg(target_arch = "wasm32")]
mod exported {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use wasm_bindgen::prelude::wasm_bindgen;

    /// What the last panic said.
    static PANIC: Mutex<String> = Mutex::new(String::new());
    /// Whether this is a trial on the fastest adapter, not the gate on the software one.
    static TRIAL: AtomicBool = AtomicBool::new(false);

    /// Sets the panic hook that keeps what a panic says, as a test begins.
    pub fn began() {
        std::panic::set_hook(Box::new(|info| {
            *PANIC.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = info.to_string();
        }));
    }

    /// What the last panic said, empty when none has.
    #[wasm_bindgen]
    pub fn rf_panic() -> String {
        PANIC.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Makes the tests that follow a trial: on the browser's fastest adapter, each bound measured and none held.
    #[wasm_bindgen]
    pub fn rf_trial() {
        TRIAL.store(true, Ordering::Relaxed);
    }

    /// Whether this is a trial.
    pub fn trial() -> bool {
        TRIAL.load(Ordering::Relaxed)
    }

    /// The adapter the tests ask for: the software one, or in a trial the fastest.
    pub fn adapter() -> rocketfactory_gpu::Adapter {
        if trial() { rocketfactory_gpu::Adapter::Fastest } else { rocketfactory_gpu::Adapter::Software }
    }
}
