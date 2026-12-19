//! The GPU rung (docs/spec.md, The architecture): wgpu passes, one WGSL source for native and the browser, each held
//! to its CPU oracle within a named tolerance.
//!
//! Raster M1 begins here (card rocketfactory-31). What there is so far:
//!
//! - [`Gpu`]: a device from an [`Adapter`]: a software one, run on the processor (Mesa's llvmpipe, WARP), which
//!   `./check` runs every shader on, or the fastest there is. A machine with no software adapter is told so in a
//!   sentence, never passed over: the GPU tests fail there.
//! - [`SHADERS`]: every shader the crates ship, each named by its first line, held to the sources by `./check`, and
//!   each loaded on the software device and run against its oracle by this crate's tests.
//! - [`DisplayLutPass`]: the display table's lookup, `DisplayLut::WGSL`, as a compute pass over a list of colours.
//! - [`BlendPass`]: the 17 blend modes, `BlendMode::WGSL`, as a compute pass over a list of cases (card
//!   rocketfactory-34).
//! - [`CompositePass`]: a stack's composite, the raster crate's `Plan` (groups, masks, clipping and every mode) run
//!   on the device (card rocketfactory-35): since raster 6, every operation in one dispatch, the stack's tiles kept on
//!   the device and sent only when changed (card rocketfactory-40).
//! - [`FeatherPass`]: a selection's feather, the raster crate's laid-out `Feather`, made on the device a batch of tiles
//!   at a time from the selection's tiles kept there between calls, and held to its CPU oracle within a word (card
//!   rocketfactory-42).
//! - [`Viewer`]: the stack drawn for a view through a cache of composited tiles at mip levels, invalidated by what
//!   changed, only the tiles in view made and drawn (card rocketfactory-37).
//! - [`DabPass`] and [`PaintCanvas`]: a stroke's dabs, the paint crate's arithmetic, on a canvas kept on the device,
//!   a frame's paint or erase dabs in one dispatch binned by place, a smudge's two dispatches a dab in one pass (card
//!   rocketfactory-43).
//!   changed, only the tiles in view made and drawn (card rocketfactory-37); and within a budget a frame, coarser
//!   tiles standing in for those not yet made, as many slots as the device binds (card rocketfactory-40); children
//!   made into their parent let go first (card rocketfactory-46).
//!
//! The backends are one a platform: Vulkan on Linux, Vulkan and Direct3D 12 on Windows, Metal on macOS, and the
//! browser's WebGPU in WebAssembly, where a device is awaited from the worker. The crate's tests run on each:
//! natively, and in headless Chromium's software WebGPU in `./check`'s browser step (card rocketfactory-32). wgpu came in by the owner's word
//! (decision 0004); `docs/dependencies.md` says what it brings.

// The unit tests exercise native timing only. Keep WebGPU imports in the browser binaries.
#![cfg(not(all(test, target_arch = "wasm32")))]

mod blend;
mod composite;
mod device;
mod display;
mod feather;
mod paint;
mod shaders;
mod viewer;

pub use blend::{BLEND_SAMPLE_WGSL, BlendCase, BlendPass, MOST_CASES};
pub use composite::{COMPOSITE_WGSL, CompositePass, Counts, KEPT_BYTES, MOST_BYTES, MOST_PIXELS, bytes_held};
#[cfg(not(target_arch = "wasm32"))]
pub use device::block_on;
pub use device::{Adapter, Gpu, GpuError};
pub use display::{DisplayLutPass, MOST_COLOURS, SAMPLE_WGSL, Texels};
pub use feather::{FEATHER_WGSL, FeatherPass, FeatherTimes, feather_bytes_a_tile};
pub use paint::{DabPass, MOST_DABS, PAINT_WGSL, PaintCanvas};
pub use shaders::{SHADERS, Shader, marker, shader};
// The test clock also appears in the public draw_timed callback bound with card 118.
#[cfg(test)]
pub use viewer::timing::Instant;
pub use viewer::{FrameStats, MOST_SLOTS, SLOT_BYTES, StripCost, VIEW_WGSL, Viewer};
