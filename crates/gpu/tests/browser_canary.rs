//! The browser step's canary: a test that fails, on purpose, every time, after it has waited once on the page's loop.
//!
//! `./check` builds it for WebAssembly and runs it in the browser exactly as it runs this crate's other tests there,
//! and it must come out failed, counted as one test, with what its panic said read back. If it passes, the runner
//! reports a pass whatever a test does, so no test it has passed in the browser can be believed, and the gate fails.
//! It waits once before it panics, so the failure it shows is one in a test resumed by the page's loop, as a test
//! awaiting the device is. It is never part of `cargo test` (`test = false` in the crate's manifest): the gate asks
//! for it by name.

pub mod browser;

browser::tests! {
    /// Fails, so that the gate can see a failing test in the browser reported as failed, with its message.
    async fn the_canary_fails() {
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
        panic!("the browser step's canary fails on purpose; a runner that passes it runs nothing")
    }
}
