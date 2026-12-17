//! The mixer of a timeline's sequence: audio M1's second crate.
//!
//! Its whole design is decision 0031. It stands in the fifth layer, above the timeline, and keeps no state between
//! calls: each output sample is a function of a timeline revision, the sources, the desk it is lent and its own index,
//! so any split of a range into calls gives the same bits.
//!
//! - [`Revision`]: a timeline handed over, every key of a known setting checked once, as it is.
//! - [`Mixer`]: a call's frames ([`Ask`]) mixed from a revision and its [`Sources`]. Every clip heard through any depth
//!   of nesting is one voice, placed through the levels a whole tick at a time and resampled once at its end-to-end
//!   read ratio; the gains, pans and crossfades of the clips above it are multipliers. Each top track's voices are
//!   summed alone, then added to the mix in the order of the tracks.
//! - [`units`]: the call is charged before it is mixed, under a budget, each step of its questions paid before it is
//!   taken; past it, refused, saying how many frames fit.
//! - [`Report`]: everything not heard, and why, and the work, by its kind: `work + unspent = charge`.
//! - [`Desk`]: a strip a track of the outermost sequence (gain, pan, mute, solo) and the master's gain, the player's,
//!   a value named by its content hash; and [`Playing`], the desk through a generation, each change run over a
//!   hundredth of a second from the first frame mixed after it.
//! - [`Lent`]: what a call is lent ([`Mixer::mix_with`]): the desk as it plays, and meters, the caller's, a strip's
//!   reading it after its fader. They only read: the mix's bits are the same whichever strips are metered.
//! - [`HANDLES`]: what the mixer offers, as core's registry lists it ([`register`]).
//!
//! It reads no file and opens nothing.

mod account;
mod control;
mod desk;
mod error;
mod handles;
mod lent;
mod mixer;
mod pass;
mod report;
mod revision;
pub mod units;
mod voice;

pub use desk::{Desk, Playing, STRIPS, Strip};
pub use error::MixError;
pub use handles::{HANDLES, register};
pub use lent::{Lent, METERED};
pub use mixer::{Ask, Mixer, Sources};
pub use report::{Entry, Report, Snapshot, Unheard, What};
pub use revision::{CROSSFADE, GAIN, PAN, Revision};
pub use units::Counts;
