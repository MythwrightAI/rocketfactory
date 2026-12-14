//! What every rocketfactory engine shares at its edges.
//!
//! This is the lowest layer of the workspace. The crates the spec names stand above it, lower first, and a crate
//! depends only on crates of lower layers (./check holds the order):
//!
//! 1. `core` (this crate) and `simd`, the one explicit-vector crate (decision 0003);
//! 2. `colour`;
//! 3. `raster`, `vector`, `text`, `audio`;
//! 4. `paint`, `timeline`;
//! 5. `media`, `formats`;
//! 6. `gpu`;
//! 7. `wasm`, `host`, `cli`.
//!
//! Two boundaries are here, because every file is hostile:
//!
//! - [`format`]: the allowlist. A file is read only if its first bytes are the signature of a format on the list;
//!   its name, extension and media type are never asked, and nothing is guessed at by probing.
//! - [`limits`]: what a file may decode to, checked before anything is allocated. A file past a limit is refused in
//!   a sentence ([`Refusal`]), never half read.

pub mod format;
pub mod limits;
mod refusal;

pub use format::{Format, identify};
pub use limits::{Count, Limits};
pub use refusal::Refusal;
