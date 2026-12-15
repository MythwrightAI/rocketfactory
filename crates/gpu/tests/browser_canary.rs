//! The browser step's canaries: two tests that fail, on purpose, every time, each after it has waited once on the
//! page's loop.
//!
//! `./check` builds them for WebAssembly and runs them in the browser exactly as it runs this crate's other tests
//! there, with a short `--timeout`, and both must come out failed, counted as two tests run.
//!
//! - `the_canary_fails` panics, and its panic's words must be read back. If it passes, the runner reports a pass
//!   whatever a test does, so no test it has passed in the browser can be believed.
//! - `the_canary_spins` never yields: it keeps the page's thread, so the page's own timer never fires and the page
//!   answers nothing. It must be ended from outside, by the runner's limit held in node, its browser stopped. If it is
//!   not, the gate would hang on a test that never ends.
//!
//! Each waits once before it fails, so the failure it shows is one in a test resumed by the page's loop, as a test
//! awaiting the device is. They are never part of `cargo test` (`test = false` in the crate's manifest): the gate asks
//! for them by name.

pub mod browser;

/// Waits once on the page's loop: pending, and woken at once.
async fn wait_once() {
    let mut waited = false;
    std::future::poll_fn(|cx| {
        if waited {
            std::task::Poll::Ready(())
        } else {
            waited = true;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    })
    .await;
}

browser::tests! {
    /// Fails, so that the gate can see a failing test in the browser reported as failed, with its message.
    async fn the_canary_fails() {
        wait_once().await;
        panic!("the browser step's canary fails on purpose; a runner that passes it runs nothing")
    }

    /// Never ends and never yields, so that the gate can see the runner's own limit end it.
    async fn the_canary_spins() {
        wait_once().await;
        loop {
            std::hint::spin_loop();
        }
    }
}
