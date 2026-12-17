//! Why something was refused, in a sentence. What is refused changes nothing.

use std::fmt;
use std::sync::Arc;

use crate::limits;
use crate::{ClipId, Edge, EffectId, MarkerId, MediaId, SequenceId, TrackId};

/// Why a timeline refused something. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineError {
    /// No media of the timeline has this id.
    NoSuchMedia(MediaId),
    /// No sequence of the timeline has this id.
    NoSuchSequence(SequenceId),
    /// No track of the sequence has this id.
    NoSuchTrack(TrackId),
    /// A clip with this id is in the timeline already.
    ClipTwice(ClipId),
    /// A frame rate or a sample rate that is not positive, or past [`limits::RATE`].
    Rate,
    /// Rates whose clock would pass [`limits::CLOCK`] ticks a second.
    ClockTooFine,
    /// A length that is not at least one tick, or a place or a length past [`limits::TICKS`].
    Length,
    /// A place or a length on a track of pictures that falls between two frames.
    NotWhole {
        /// The ticks given.
        ticks: i64,
        /// The ticks of one.
        each: i64,
    },
    /// A source instant written at more than [`limits::SOURCE_RATE`] a second, or past [`limits::SOURCE_SECONDS`].
    SourceInstant,
    /// Where a clip starts in its source, written as a frame for another tool, is at its nearest frame past
    /// [`limits::SOURCE_SECONDS`] from the source's start, or past what 64 bits count.
    Unwritable(ClipId),
    /// A speed past [`limits::SPEED`] times, or with a denominator past [`limits::SPEED_DENOMINATOR`].
    Speed,
    /// Speeds that are not a ramp, and why.
    Ramp(&'static str),
    /// A media laid on a track of a kind it has nothing of.
    NothingOfKind {
        /// The media.
        media: MediaId,
        /// "pictures" or "sound".
        what: &'static str,
    },
    /// A clip that would show what its source does not have.
    PastSource {
        /// "frames" or "samples".
        what: &'static str,
        /// The first the clip would show, counted from the source's first.
        first: i64,
        /// The last.
        last: i64,
        /// How many the source has.
        has: i64,
    },
    /// A sequence that would be inside itself.
    InsideItself(SequenceId),
    /// Sequences nested deeper than [`limits::DEPTH`].
    TooDeep,
    /// A sequence one of whose frames could come to more than [`limits::LAYERS`] layers.
    TooManyLayers(SequenceId),
    /// No clip of the timeline has this id.
    NoSuchClip(ClipId),
    /// A track that is locked, so is not edited.
    Locked(TrackId),
    /// A clip that would have nothing left of it.
    TooShort {
        /// The clip.
        clip: ClipId,
        /// How long it is, in ticks.
        length: i64,
        /// How much shorter it would be, in ticks.
        by: i64,
    },
    /// An edit with no room for it: each track that has too little, and what would free it.
    NoRoom(Vec<Tight>),
    /// An edit that would move a clip and not the one it is linked with, which stands where the edit moves nothing: at or
    /// before the clip edited, or before what is put in on the same track.
    HeldByLink {
        /// The clip that would stay.
        clip: ClipId,
        /// Its track.
        track: TrackId,
        /// The clip it is linked with, which would move.
        with: ClipId,
    },
    /// A clip that would be moved to before the sequence's start.
    MovedBeforeStart {
        /// The clip, the one moved or one linked with it.
        clip: ClipId,
        /// The ticks earlier it was to go.
        asked: i64,
        /// The most it could.
        room: i64,
    },
    /// A clip moved to a track that has no place for it, and why.
    NoMove {
        /// The clip.
        clip: ClipId,
        /// The track.
        track: TrackId,
        /// Why.
        why: Box<Self>,
    },
    /// A place before the start of the sequence, or a range that ends before it starts.
    NoSuchPlace,
    /// A roll or a slide at an edge where nothing is.
    NothingBeside(ClipId),
    /// A split at an end of a clip, or outside it.
    NotWithin(ClipId),
    /// Two clips of one track that would be linked with each other.
    LinkedOnOneTrack(TrackId),
    /// No marker of the sequence, or of the clip, has this id.
    NoSuchMarker(MarkerId),
    /// A transition with too little room at its cut, or at a cut that is not there.
    TransitionRoom {
        /// The clip that keeps it.
        clip: ClipId,
        /// At which edge.
        edge: Edge,
        /// The ticks before the cut and after it that it takes.
        asked: (i64, i64),
        /// The most there could be of each: what the clips are long enough for beside what is at their other ends, and
        /// what their sources have. None is said past what was asked.
        room: (i64, i64),
    },
    /// Clips linked with each other that start or end at different places, which no one change of length keeps in step.
    Unalike(ClipId),
    /// A clip stretched to or from a freeze or a ramp, which has no one length for a stretch of its source.
    NoOneLength(ClipId),
    /// Two media, two sequences or two tracks with one id.
    IdTwice,
    /// Two markers of one thing with one id.
    MarkerTwice,
    /// Markers that are not in the order of their places, which every way to put one keeps.
    Disorder,
    /// No effect of the clip has this id.
    NoSuchEffect(EffectId),
    /// No key of the setting is at this place.
    NoSuchKey {
        /// The setting.
        name: Arc<str>,
        /// The place asked for, in the clip's own time.
        at: i64,
    },
    /// Two effects of one clip with one id.
    EffectTwice,
    /// A setting with a number that is none, or has no end.
    NotANumber,
    /// Keys that cannot be, and why.
    Keys(&'static str),
    /// More of something than a timeline holds.
    TooMany {
        /// What, as a person says it.
        what: &'static str,
        /// The most there may be.
        limit: u64,
    },
    /// A question that would pass the units its [`Meter`](crate::Meter) may spend: it stops before the step that would.
    PastBudget {
        /// The units it may spend.
        most: u64,
        /// The units spent when it stopped.
        spent: u64,
    },
}

/// A track with too little room for an edit, and the ways out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tight {
    /// The track.
    pub track: TrackId,
    /// What a person calls it.
    pub name: Arc<str>,
    /// The ticks that could be closed there, or opened: the most of this edit that fits.
    pub room: i64,
    /// The ticks the edit asks.
    pub asked: i64,
    /// The clip in the way; none where it is the start of the sequence that is.
    pub in_the_way: Option<ClipId>,
    /// The clips that would no longer be in step with the others, by the ticks asked, if this track were not kept in
    /// step and the edit made again. None where the track is the edit's own.
    pub out_of_step: Vec<ClipId>,
}

impl fmt::Display for TimelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchMedia(id) => write!(f, "The timeline has no {id}."),
            Self::NoSuchSequence(id) => write!(f, "The timeline has no {id}."),
            Self::NoSuchTrack(id) => write!(f, "The sequence has no {id}."),
            Self::ClipTwice(id) => write!(f, "There is already a {id} in the timeline."),
            Self::Rate => write!(
                f,
                "A rate must be above zero and at most {} a second, over at most {} seconds.",
                limits::RATE,
                limits::RATE_DENOMINATOR
            ),
            Self::ClockTooFine => write!(
                f,
                "No clock of at most {} ticks a second holds both that frame rate and that sample rate whole.",
                limits::CLOCK
            ),
            Self::Length => write!(
                f,
                "A clip, a gap or a track must be at least one tick long and at most {} ticks.",
                limits::TICKS
            ),
            Self::NotWhole { ticks, each } => write!(
                f,
                "{ticks} ticks is not a whole number of frames: a frame is {each} ticks, and pictures are cut between frames only."
            ),
            Self::SourceInstant => write!(
                f,
                "A source's instant must be within {} seconds of its start and written at most at {} a second.",
                limits::SOURCE_SECONDS,
                limits::SOURCE_RATE
            ),
            Self::Speed => write!(
                f,
                "A speed must be at most {} times, either way, with a denominator of at most {}.",
                limits::SPEED,
                limits::SPEED_DENOMINATOR
            ),
            Self::Ramp(why) => f.write_str(why),
            Self::NothingOfKind { media, what } => write!(f, "The {media} has no {what}, so it has no place there."),
            Self::PastSource { what, first, last, has } => write!(
                f,
                "The clip would show {what} {first} to {last} of its source, which has {has}, counted from 0."
            ),
            Self::InsideItself(id) => write!(f, "The {id} would be inside itself."),
            Self::TooDeep => write!(f, "Sequences may be nested {} deep at most.", limits::DEPTH),
            Self::TooManyLayers(id) => write!(
                f,
                "A frame of the {id} could come to more than {} layers, counted through every sequence in it.",
                limits::LAYERS
            ),
            Self::NoSuchClip(id) => write!(f, "The timeline has no {id}."),
            Self::Locked(id) => write!(f, "The {id} is locked, and this would change it."),
            Self::TooShort { clip, length, by } => {
                write!(f, "The {clip} is {length} ticks long, so it cannot be {by} ticks shorter.")
            }
            Self::NoRoom(tight) => {
                f.write_str("There is no room for this:")?;
                for (i, it) in tight.iter().enumerate() {
                    let and = if i == 0 { "" } else { ";" };
                    write!(f, "{and} track {:?} has {} of the {} ticks it takes", it.name, it.room, it.asked)?;
                    match it.in_the_way {
                        Some(clip) => write!(f, ", {clip} being in the way")?,
                        None => f.write_str(", the sequence starting there")?,
                    }
                }
                f.write_str(".")
            }
            Self::HeldByLink { clip, track, with } => write!(
                f,
                "This would move the {with} and not the {clip} on the {track}, which is linked with it and cannot go along."
            ),
            Self::MovedBeforeStart { clip, asked, room } => {
                write!(f, "The {clip} starts {room} ticks into the sequence, so it cannot be moved {asked} earlier.")
            }
            Self::NoMove { clip, track, why } => write!(f, "The {clip} cannot be moved to the {track}: {why}"),
            Self::NoSuchPlace => {
                f.write_str("A place is at or after the sequence's start, and a range ends after it starts.")
            }
            Self::NothingBeside(id) => write!(f, "Nothing is beside the {id} there, so there is no cut to move."),
            Self::NotWithin(id) => write!(f, "The {id} is split only between its start and its end."),
            Self::LinkedOnOneTrack(id) => {
                write!(f, "Clips on one track are not linked with each other, and two on the {id} would be.")
            }
            Self::NoSuchMarker(id) => write!(f, "There is no {id} there."),
            Self::TransitionRoom { clip, edge, asked, room } => write!(
                f,
                "The transition at the {} of the {clip} takes {} ticks before the cut and {} after it, and there is room for {} and {}.",
                if *edge == Edge::Start { "start" } else { "end" },
                asked.0,
                asked.1,
                room.0.max(0).min(asked.0),
                room.1.max(0).min(asked.1)
            ),
            Self::Unalike(id) => {
                write!(
                    f,
                    "The {id} starts or ends elsewhere than the clip it is linked with, so one change of length cannot fit both."
                )
            }
            Self::NoOneLength(id) => {
                write!(
                    f,
                    "The {id} can be made to fit a speed only from one constant speed to another, and not a freeze."
                )
            }
            Self::IdTwice => f.write_str("Two media, two sequences or two tracks have the same id."),
            Self::MarkerTwice => f.write_str("Two markers of one thing have the same id."),
            Self::Disorder => f.write_str("The markers of something are not in the order of their places."),
            Self::NoSuchEffect(id) => write!(f, "The clip has no {id}."),
            Self::NoSuchKey { name, at } => {
                write!(f, "The setting {name:?} has no key {at} ticks into the clip's time.")
            }
            Self::EffectTwice => f.write_str("Two effects of one clip have the same id."),
            Self::NotANumber => f.write_str("A setting's numbers must be finite."),
            Self::Keys(why) => f.write_str(why),
            Self::TooMany { what, limit } => write!(f, "There may be at most {limit} {what}."),
            Self::PastBudget { most, spent } => write!(
                f,
                "The question would pass the {most} units it may spend; it stopped at {spent}, before the step past them."
            ),
            Self::Unwritable(clip) => write!(
                f,
                "Where the {clip} starts in its source is, at its nearest frame, more than {} seconds into it, so it \
                 cannot be written.",
                limits::SOURCE_SECONDS
            ),
        }
    }
}

impl std::error::Error for TimelineError {}
