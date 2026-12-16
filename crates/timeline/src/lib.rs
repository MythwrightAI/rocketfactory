//! The timeline engine: an edit list as plain values, and what is on screen at a frame of it.
//!
//! - A [`Timeline`] holds [`Media`] (what a file has, never the file) and [`Sequence`]s. A sequence has a [`Clock`]
//!   and [`Track`]s of pictures or of sound, bottom first. A track is a list of [`Item`]s: [`Clip`]s, and gaps. An
//!   item has a length and no place, so two can never overlap, and where one starts is the sum of what is before it.
//! - Every place and length is a whole number of ticks of the sequence's clock, on which its frames and its samples
//!   are both whole. No float and no fraction decides where anything is.
//! - A [`Clip`] shows its source at a [`Speed`]: a constant ratio, a freeze, backwards, or a [`Ramp`]. Which frame that
//!   is, at any rate, is worked out in integers with nothing rounded on the way ([`Clip::place`]).
//! - [`Timeline::shown`] is the one answer to what frame of what source is on screen, through nested sequences too,
//!   and [`Timeline::heard`] the same for sound.
//! - For sound, which is read between samples, [`Clip::reach`] is the place exactly, a whole sample and the fraction
//!   past it, and [`Clip::motion`] how fast it moves at a tick. [`Timeline::heard_until`] says what is heard and the
//!   first later sample at which that may change, through every nested sequence ([`Until`]). A mixer asks it under a
//!   budget, each step paid for before it is taken ([`Meter`]), and asks how fast a clip may run over a range
//!   ([`Clip::fastest`]) and where it turns ([`Clip::turns`]).
//! - An [`Edit`] is a plain value, and [`Timeline::edited`] gives the timeline a list of them makes, or refuses the
//!   whole list in a sentence. A [`History`] undoes it by keeping the timeline as it was, which shares what no edit
//!   touched.
//! - A clip's [`Effect`]s are handles' ids with settings, each fixed or [`Keys`] in the clip's own time. What they are at
//!   a frame comes with the lookup ([`Layer::effects`]); none is run here.
//! - [`Timecode`] is the label a person reads, drop-frame among them.
//!
//! - [`Timeline::to_json`] is the whole as a document, exact and spelled one way, and [`Timeline::from_parts`] makes one
//!   again, held to every check.
//! - [`Timeline::to_otio`] is a sequence in the shape of OpenTimelineIO's schema, for other tools, with a list of what
//!   that shape cannot carry ([`Uncarried`]).
//!
//! It reads no file, decodes nothing and runs no effect. Its arithmetic cannot overflow because every number is held
//! to [`limits`] as it comes in, and what passes one is refused in a sentence ([`TimelineError`]).
//!
//! The mapping of one clip onto its source, and that an instant and never a frame number crosses it, are contracts of
//! Argo's `argo-media` (`timeline.rs`), written anew here.

mod apply;
mod clip;
mod clock;
mod edit;
mod effect;
mod error;
mod exact;
mod history;
mod ids;
mod interchange;
mod items;
mod keys;
pub mod limits;
mod marker;
mod media;
mod meter;
mod reach;
mod reclock;
mod shown;
mod speed;
mod timecode;
mod timeline;
mod track;
mod transition;
mod until;
mod written;

pub use clip::{Clip, Source};
pub use clock::Clock;
pub use edit::{Edge, Edit, On, Refused, Said, TrackChange};
pub use effect::{Effect, Param};
pub use error::{Tight, TimelineError};
pub use history::{History, Step};
pub use ids::{ClipId, EffectId, LinkId, MarkerId, MediaId, SequenceId, TrackId};
pub use interchange::{DISSOLVE, Uncarried};
pub use items::{BLOCK, Item, Items};
pub use keys::{Key, Keys, Leaves, Setting};
pub use marker::Marker;
pub use media::{Media, Pictures, Sound};
pub use meter::{Meter, Prices, Steps};
pub use reach::{Motion, Reach};
pub use reclock::{Moved, Reclocked};
pub use shown::{Layer, Set, Shows};
pub use speed::{Ramp, Speed, SpeedKey};
pub use timecode::{Timecode, TimecodeError};
pub use timeline::Timeline;
pub use track::{Kind, Sequence, Track};
pub use transition::{Transition, Within};
pub use until::Until;
pub use written::Parts;
