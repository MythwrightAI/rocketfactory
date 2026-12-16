//! Edits, as plain values.
//!
//! Each names what it changes by id and says by how much, in ticks of the sequence's clock, so it can be kept, sent
//! and shown before it is made. An edit that names a clip changes it wherever it stands by then.
//!
//! **Transitions.** One stays with its cut as long as the same two things meet there. An edit that parts them takes it
//! away and says so ([`Said::transitions`]). An edit that keeps the cut and leaves the transition too little room is
//! refused, but for those that lay over a range or take one out, which take it away.
//!
//! **In step.** An edit that takes time out of a sequence, or puts some in, moves every clip that starts at or after
//! that place, by the same ticks, on every track kept in step ([`Track::in_step`](crate::Track::in_step)). A clip that
//! started before the place stays, unless it is linked with one that moves: then it moves too, with all that follows it
//! on its track, and with what is linked with those in turn. Where one of them cannot go the whole way, the edit is
//! refused by its name. On a track not kept in step nothing is moved but by an edit of a clip on it.
//!
//! **Linked.** An edit that names a clip is made to each clip linked with it too, on its own track, unless `alone`. It is
//! the same edit whichever of them is named, but that a split is refused where the clip named is not at its place. Where one place or length is needed for all, it is that of the pictures'
//! clip: the lowest track's of several, and the lowest track's of all where there are no pictures.
//!
//! **Cut.** A clip cut in two divides what it was linked with: what starts before the place stays linked together, and
//! what starts at or after it, the later half among them, is linked together anew. One left by itself is not linked.
//! A clip on a locked track may be linked anew so, though nothing else of it is changed: a link is between tracks, and a
//! locked sound would otherwise keep its picture from being cut.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use rocketfactory_core::RationalTime;

use crate::{
    Clip, ClipId, Clock, Effect, EffectId, Key, Kind, Marker, MarkerId, Media, MediaId, Reclocked, SequenceId, Speed,
    Timeline, TimelineError, TrackId, Transition,
};

/// One end of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    /// Where it starts.
    Start,
    /// Where it ends.
    End,
}

/// One change to a timeline.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Adds a media.
    AddMedia(Media),
    /// Adds a sequence with no tracks.
    AddSequence {
        /// What a person calls it.
        name: Arc<str>,
        /// Its clock.
        clock: Clock,
    },
    /// Adds an empty track above the others.
    AddTrack {
        /// The sequence.
        sequence: SequenceId,
        /// What it holds.
        kind: Kind,
        /// What a person calls it.
        name: Arc<str>,
    },
    /// Takes a track away, and all on it.
    RemoveTrack {
        /// The sequence.
        sequence: SequenceId,
        /// The track.
        track: TrackId,
    },
    /// Changes what a track is called or how it is treated; a locked one too.
    SetTrack {
        /// The sequence.
        sequence: SequenceId,
        /// The track.
        track: TrackId,
        /// The change.
        to: TrackChange,
    },
    /// Gives a sequence another clock ([`Timeline::with_clock`]). Clips that would be on screen at no frame of it are
    /// let go. What it did to each clip is said ([`Said::reclocked`]). Tracks that are locked are cut again with the
    /// others: a sequence has one clock, and one left on the old would no longer be at the moments it was.
    SetClock {
        /// The sequence.
        sequence: SequenceId,
        /// The clock.
        clock: Clock,
    },
    /// Lays each clip on its track at one place, over what is there.
    Overwrite {
        /// The sequence.
        sequence: SequenceId,
        /// The place.
        at: i64,
        /// The clips, each with its track, one a track.
        clips: Vec<(TrackId, Clip)>,
    },
    /// Opens the sequence at a place by the longest of the clips and lays them there. A clip the place falls inside is
    /// split, on these tracks and on every track kept in step.
    Insert {
        /// The sequence.
        sequence: SequenceId,
        /// The place.
        at: i64,
        /// The clips, each with its track, one a track.
        clips: Vec<(TrackId, Clip)>,
    },
    /// Takes away what is in a range of some tracks, and leaves it empty.
    Lift {
        /// The sequence.
        sequence: SequenceId,
        /// Where the range starts.
        from: i64,
        /// Where it ends.
        to: i64,
        /// The tracks.
        tracks: Vec<TrackId>,
    },
    /// Takes a range out of the sequence: what is in it on every track kept in step, and the time itself.
    Extract {
        /// The sequence.
        sequence: SequenceId,
        /// Where the range starts.
        from: i64,
        /// Where it ends.
        to: i64,
    },
    /// Takes a clip away: leaving it empty, or closing up, which moves what follows back by the clip's length.
    Remove {
        /// The clip.
        clip: ClipId,
        /// Whether to close up.
        close: bool,
        /// Whether to leave what is linked with it.
        alone: bool,
    },
    /// Takes a clip from where it is, leaving that empty, and lays it somewhere else, over what is there. It is the same
    /// clip, with its id. What is linked with it goes as far on its own track. A fade in from nothing or out to it goes
    /// with it where there is nothing beside it there too; a transition with another clip does not.
    Move {
        /// The clip.
        clip: ClipId,
        /// The track to lay it on, or none for its own.
        to: Option<TrackId>,
        /// How much later, in ticks.
        by: i64,
        /// Whether to leave what is linked with it.
        alone: bool,
    },
    /// Moves one edge of a clip and nothing else: over a gap, or leaving one.
    Trim {
        /// The clip.
        clip: ClipId,
        /// Which edge.
        edge: Edge,
        /// How much later, in ticks.
        by: i64,
        /// Whether to leave what is linked with it.
        alone: bool,
    },
    /// Moves one edge of a clip through its source, and what follows with it, so that no gap is left or needed. The
    /// clip's start stays where it is, whichever edge it is.
    Ripple {
        /// The clip.
        clip: ClipId,
        /// Which edge.
        edge: Edge,
        /// How much later in the source, in ticks.
        by: i64,
        /// Whether to leave what is linked with it.
        alone: bool,
    },
    /// Moves the cut at one edge of a clip: what is beside it is as much longer as the clip is shorter, or the other
    /// way.
    Roll {
        /// The clip.
        clip: ClipId,
        /// Which edge.
        edge: Edge,
        /// How much later, in ticks.
        by: i64,
        /// Whether to leave what is linked with it.
        alone: bool,
    },
    /// Shows another stretch of the source in the same place.
    Slip {
        /// The clip.
        clip: ClipId,
        /// How much later in the source, in seconds of it.
        by: RationalTime,
        /// Whether to leave what is linked with it.
        alone: bool,
    },
    /// Moves a clip, showing what it shows, between what is on either side of it: the one is longer and the other
    /// shorter.
    Slide {
        /// The clip.
        clip: ClipId,
        /// How much later, in ticks.
        by: i64,
        /// Whether to leave what is linked with it.
        alone: bool,
    },
    /// Cuts a clip in two at a place in the sequence. Nothing on screen changes. The first keeps its id.
    Split {
        /// The clip.
        clip: ClipId,
        /// The place.
        at: i64,
        /// Whether to leave what is linked with it. What is linked and not at the place is left too.
        alone: bool,
    },
    /// Links clips with each other, and with nothing else they were linked with. One, or none, is linked with nothing.
    Link {
        /// The clips, each on a track of its own of one sequence.
        clips: Vec<ClipId>,
    },
    /// Gives a clip another speed ([`Clip::sped`]): showing at its head what it showed, or the same stretch the other
    /// way where it turns about.
    SetSpeed {
        /// The clip.
        clip: ClipId,
        /// The speed.
        speed: Speed,
        /// Whether its length becomes what the same stretch of its source takes at the new speed, what follows moving
        /// as in a ripple. Where not, its length stays, and it shows more of its source or less.
        stretch: bool,
        /// Whether to leave what is linked with it.
        alone: bool,
    },
    /// Puts a transition at a cut, over the one there, or takes it away. The cut is at an edge of a clip; between two
    /// clips it is the same one from either side.
    SetTransition {
        /// The clip.
        clip: ClipId,
        /// Which edge of it the cut is at.
        edge: Edge,
        /// The transition, or none.
        to: Option<Transition>,
    },
    /// Puts an effect on a clip: at a place among the others, or last; or over the one with its id, where it has one.
    SetEffect {
        /// The clip.
        clip: ClipId,
        /// The effect.
        effect: Effect,
        /// Its place, the first being 0; none to leave one that is there where it is, and put a new one last.
        place: Option<usize>,
    },
    /// Takes an effect off a clip.
    RemoveEffect {
        /// The clip.
        clip: ClipId,
        /// Which.
        effect: EffectId,
    },
    /// Puts a key on a setting of an effect, over one at the same place. A setting that had none has this one. A key of
    /// another kind than the setting is refused: an effect given whole ([`Edit::SetEffect`]) may change its kind.
    SetKey {
        /// The clip.
        clip: ClipId,
        /// The effect.
        effect: EffectId,
        /// The setting.
        name: Arc<str>,
        /// The key, its place in the clip's own time: the clip's head and how far into the clip it is.
        key: Key,
    },
    /// Takes a key off a setting. The last one leaves the setting fixed at what it was.
    RemoveKey {
        /// The clip.
        clip: ClipId,
        /// The effect.
        effect: EffectId,
        /// The setting.
        name: Arc<str>,
        /// The key's place.
        at: i64,
    },
    /// Puts a marker on a sequence or a clip; over the one with its id, where it has one.
    SetMarker {
        /// What it is on.
        on: On,
        /// The marker.
        marker: Marker,
    },
    /// Takes a marker away.
    RemoveMarker {
        /// What it is on.
        on: On,
        /// Which.
        marker: MarkerId,
    },
    /// Calls a clip something else.
    Name {
        /// The clip.
        clip: ClipId,
        /// What to call it.
        name: Arc<str>,
    },
    /// Shows a clip or leaves it out, in its place.
    Enable {
        /// The clip.
        clip: ClipId,
        /// Whether to show it.
        on: bool,
        /// Whether to leave what is linked with it.
        alone: bool,
    },
}

/// What a marker is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum On {
    /// A sequence. Its markers move with what an edit in step moves, and one in a range taken out goes to its start.
    Sequence(SequenceId),
    /// A clip.
    Clip(ClipId),
}

/// A change to a track beside its clips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrackChange {
    /// What a person calls it.
    Name(Arc<str>),
    /// Whether it is shown, or heard.
    Enabled(bool),
    /// Whether it refuses edits.
    Locked(bool),
    /// Whether it is kept in step with the others.
    InStep(bool),
}

/// What a list of edits made and let go, for whoever asked to find what is new and to say what is gone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    /// The media added, in order.
    pub media: Vec<MediaId>,
    /// The sequences added, in order.
    pub sequences: Vec<SequenceId>,
    /// The tracks added, in order.
    pub tracks: Vec<TrackId>,
    /// The clips laid, and the later halves of those split, in order.
    pub clips: Vec<ClipId>,
    /// The clips that are in the timeline no longer.
    pub gone: Vec<ClipId>,
    /// What another clock did to a sequence, for each edit that gave one, in order.
    pub reclocked: Vec<(SequenceId, Reclocked)>,
    /// The transitions taken away with the cut they were at, or because a range laid over or taken out left them too
    /// little: the clip that kept each, and at which edge.
    pub transitions: Vec<(ClipId, Edge)>,
    /// The markers put that had no id, in order.
    pub markers: Vec<MarkerId>,
    /// The effects put that had no id, in order.
    pub effects: Vec<EffectId>,
    /// The clips whose place in their source was put to the edge of a frame by a change of speed ([`Clip::sped`]).
    pub rounded: Vec<ClipId>,
}

/// Which of a list of edits was refused, and why. None of the list was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// Its place in the list, from 0.
    pub edit: usize,
    /// Why.
    pub why: TimelineError,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.why.fmt(f)
    }
}

impl std::error::Error for Refused {}

impl Timeline {
    /// This timeline with `edits` made to it, one after the other, and what they made and let go. It is itself not
    /// changed, and shares with the new one all that no edit touched, so a drag can be shown at each move of the
    /// pointer by making the edit again from where it began.
    ///
    /// # Errors
    ///
    /// The first edit that is refused, and why; then none is made.
    pub fn edited(&self, edits: &[Edit]) -> Result<(Self, Said), Refused> {
        let (mut timeline, mut said) = (self.clone(), Said::default());
        for (edit, it) in edits.iter().enumerate() {
            timeline.apply(it, &mut said).map_err(|why| Refused { edit, why })?;
        }
        // An id in one of the two lists alone is what it says. One in both was laid and taken away in some order, and what
        // it comes to is asked of the timeline before and after; so a list that did neither pays for no search.
        let both: BTreeSet<ClipId> = said.clips.iter().copied().filter(|id| said.gone.contains(id)).collect();
        for id in both {
            let (was, is) = (self.find(id).is_some(), timeline.find(id).is_some());
            said.clips.retain(|it| *it != id);
            said.gone.retain(|it| *it != id);
            match (was, is) {
                (true, false) => said.gone.push(id),
                (false, true) => said.clips.push(id),
                _ => {}
            }
        }
        // Of a clip that is gone there is nothing more to say.
        said.transitions.retain(|(id, _)| !said.gone.contains(id));
        Ok((timeline, said))
    }
}
