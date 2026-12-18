//! rocketfactory in a browser's worker (host M1, card rocketfactory-44, decision 0024): a document's session
//! ([`rocketfactory_session`]) behind wasm-bindgen's exports. The worker (`web/worker.ts`) sends commands as
//! data, each a handle's id and its parameters, asks for tiles to be made between frames, and takes frames of a view
//! as pixels to hand to the page's surface. Nothing here reaches outside: no clock, no file, no network.
//!
//! It is also where a file's bytes meet the session, and the session's picture meets the writers (card
//! rocketfactory-91, the open-and-export design): the readers and the writers are below the session's layer, beside
//! it, so the join is here.
//!
//! - [`opening`]: a file's bytes read by the readers under the worker's own limits, and the stack adopted.
//! - [`exporting`]: `raster.document.export`, which this worker's manifest alone lists: its line read by the session's
//!   rules, what it will write and whether this editor would open the file again, told before a byte is written, and
//!   the file written in numbered parts.
//!
//! Both are plain Rust, built and tested on every target. The exports wasm-bindgen makes of them, the `Engine`, are
//! built for WebAssembly alone, and left out of the library's tests: they import what wasm-bindgen's JavaScript gives
//! them, and the gate runs a WebAssembly test binary with nothing to import, so the tests are the library's own, built
//! without them.

pub mod exporting;
pub mod opening;

#[cfg(all(target_arch = "wasm32", not(test)))]
mod engine;

#[cfg(all(target_arch = "wasm32", not(test)))]
pub use engine::{AudioPlayer, Engine, Sink, manifest};

#[cfg(test)]
mod tests;
