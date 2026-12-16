//! What every rocketfactory engine shares at its edges.
//!
//! This is the lowest layer of the workspace. The crates the spec names stand above it, lower first, and a crate
//! depends only on crates of lower layers (./check holds the order):
//!
//! 1. `core` (this crate), `simd`, the one explicit-vector crate (decision 0003), and `unicode`;
//! 2. `colour` and `font`;
//! 3. `raster`, `text`, `audio`;
//! 4. `vector`, `paint`, `timeline`;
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
//!
//! And what every engine is handed, hands back and offers (docs/spec.md, The architecture):
//!
//! - [`Value`]: numbers, colours, text, [`Rect`]s, instants, [`Curve`]s, and content not yet computed
//!   ([`Deferred`]).
//! - [`time`]: [`RationalTime`] and the exact arithmetic of instants, rates, spans and the time map.
//! - [`ContentHash`]: what a piece of content is, by its bytes; every value and request has one.
//! - [`Request`]: how content is asked for, a region at a scale or an interval at a rate.
//! - [`handle`]: what each engine offers, registered as data in a [`HandleRegistry`] and written out as a
//!   [`Manifest`] for agents, moonglass and Mythwright.
//!
//! Much of the second list is ported from Argo's `argo-core` (MIT OR Apache-2.0, as rocketfactory is); each ported
//! file says so and keeps Argo's notice.

mod colour;
mod curve;
pub mod format;
pub mod handle;
mod hash;
pub mod limits;
pub mod parallel;
mod rect;
mod refusal;
mod request;
pub mod time;
mod value;

pub use colour::{Rgba, linear_to_srgb, srgb_to_linear};
pub use curve::{Curve, CurveError};
pub use format::{Format, identify};
pub use handle::{Handle, HandleError, HandleRegistry, Manifest};
pub use hash::{ContentHash, ContentHashParseError, ContentHasher, HashContent};
pub use limits::{Count, Limits};
pub use rect::Rect;
pub use refusal::Refusal;
pub use request::{IntervalRequest, RegionRequest, Request, RequestError};
pub use time::{FrameRate, Quality, Rate, RationalTime, Span, TimeMap};
pub use value::{Deferred, Value, ValueTypeId};

/// What the allocator may round a block up to beyond what was asked, at most, made high: its own header and the rest of
/// the step of sizes it hands out. Whatever keeps what a file says charges each block it keeps this beside its bytes,
/// so the readers, the timeline and the font charge alike.
pub const BLOCK: usize = 4 * size_of::<usize>();
