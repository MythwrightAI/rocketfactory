//! Audio, the part that knows no timeline: blocks of samples, arithmetic that gives the same bits natively and in
//! WebAssembly, loudness and meters, sources, and the resampler.
//!
//! Audio M1 (docs/spec.md, Pieces and sizes), in two crates. This one stands in the third layer and knows nothing of a
//! timeline; the mixer of a timeline's sequence stands above the timeline, in its own crate. Its whole design is in
//! the decision this lane drafts, `docs/decisions/0031-audio-mixed-flat-from-a-stateless-mixer-measured-in-bins.md`.
//!
//! - [`Block`]: samples of a few channels at one rate, the shape of Argo's `Samples`, held planar.
//! - [`math`]: `sin(πx)`, `2^x`, `log2` and the rest from the four operations alone, so that every figure here is the
//!   same to the bit natively and in WebAssembly.
//! - [`Loudness`]: ITU-R BS.1770-4's K-weighting at any rate, momentary loudness on 10 ms sub-blocks, short-term,
//!   integrated loudness and EBU Tech 3342's loudness range by bins of 0.01 LU, and each channel's sample and true
//!   peak.
//! - [`Sound`]: a source, read a window at a time: [`Pcm`] handed in and charged to a [`Held`] before it is kept,
//!   and [`Tone`], [`Silence`] and [`Noise`] made from the position alone.
//! - [`Resampler`]: a source read at positions between its samples and at other rates ([`Reach`]), through a
//!   Kaiser-windowed sinc ([`Kernel`]) at `Final` and `Interactive` and Argo's linear rule at `Draft`, every output
//!   sample a function of its position alone; and [`copy`], bit for bit. What it heard and its work: [`Heard`].
//! - [`laws`]: the gain and pan laws, and the desk's [`Ramp`](laws::Ramp).
//!
//! Every number is held to [`limits`] as it comes in, and what passes one is refused in a sentence ([`AudioError`]).
//! A source's samples are held to 256 and a meter's to any finite number: a mix of many voices passes 256.
//! It reads no file and opens nothing.

mod block;
mod error;
pub mod laws;
pub mod limits;
mod loudness;
pub mod math;
mod resample;
mod sound;

pub use block::Block;
pub use error::AudioError;
pub use loudness::{Bins, Biquad, Channel, Edge, Integrated, KWeighting, Loudness, PUBLISHED_48K, Range, oversampling};
pub use resample::{Heard, Kernel, Reach, Resampler, Weights, copy, taps, units};
pub use sound::{Charge, Held, Noise, Pcm, Silence, Sound, Tone};
