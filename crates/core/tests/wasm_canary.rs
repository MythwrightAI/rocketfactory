//! The wasm-test gate's canary: a test that fails, on purpose, every time.
//!
//! `./check` builds it for wasm32-unknown-unknown and runs it exactly as it runs every other WebAssembly test, and
//! it must come out failed. If it passes, the runner reports a pass whatever a test does (it runs nothing, or a
//! failure does not reach its exit status), so no WebAssembly test it has passed can be believed, and the gate fails.
//! It is never part of `cargo test` (`test = false` in the crate's manifest): the gate asks for it by name.

/// Fails, so that the gate can see a failing test reported as failed.
#[test]
fn the_canary_fails() {
    panic!("the wasm-test gate's canary fails on purpose; a runner that passes it runs nothing");
}
