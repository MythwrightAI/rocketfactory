//! Audio, the part that knows no timeline: blocks of samples, arithmetic that gives the same bits natively and in
//! WebAssembly, and loudness and meters.
//!
//! Audio M1 (docs/spec.md, Pieces and sizes), in two crates. This one stands in the third layer and knows nothing of a
//! timeline; the mixer of a timeline's sequence stands above the timeline, in its own crate. Its whole design is in
//! the decision this lane drafts, `docs/decisions/next-audio-mixed-flat-from-a-stateless-mixer-measured-in-bins.md`.
//!
//! - [`Block`]: samples of a few channels at one rate, the shape of Argo's `Samples`, held planar.
//! - [`math`]: `sin(πx)`, `2^x`, `log2` and the rest from the four operations alone, so that every figure here is the
//!   same to the bit natively and in WebAssembly.
//! - [`Loudness`]: ITU-R BS.1770-4's K-weighting at any rate, momentary loudness on 10 ms sub-blocks, short-term,
//!   integrated loudness and EBU Tech 3342's loudness range by bins of 0.01 LU, and each channel's sample and true
//!   peak.
//!
//! Every number is held to [`limits`] as it comes in, and what passes one is refused in a sentence ([`AudioError`]).
//! It reads no file and opens nothing.

mod block;
mod error;
pub mod limits;
mod loudness;
pub mod math;

pub use block::Block;
pub use error::AudioError;
pub use loudness::{Bins, Biquad, Channel, Edge, Integrated, KWeighting, Loudness, PUBLISHED_48K, Range, oversampling};
