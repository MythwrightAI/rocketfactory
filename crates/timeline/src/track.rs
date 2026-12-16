//! Tracks, and the sequences they make.

use std::sync::Arc;

use crate::{Clock, Items, Marker, SequenceId, Timecode, TrackId};

/// What a track holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Pictures, cut between frames.
    Pictures,
    /// Sound, cut at any tick.
    Sound,
}

impl Kind {
    /// "pictures" or "sound".
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pictures => "pictures",
            Self::Sound => "sound",
        }
    }

    /// The ticks of `clock` a track of this kind is cut to: whole frames for pictures, and any for sound, so that sound
    /// is cut where its picture is, though that is between two samples.
    #[must_use]
    pub const fn step(self, clock: Clock) -> i64 {
        match self {
            Self::Pictures => clock.frame(),
            Self::Sound => 1,
        }
    }

    /// The ticks of one frame, or of one sample: how far apart what is shown or heard is asked for.
    pub(crate) const fn unit(self, clock: Clock) -> i64 {
        match self {
            Self::Pictures => clock.frame(),
            Self::Sound => clock.sample(),
        }
    }
}

/// A track of a sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    /// What it is known by.
    pub id: TrackId,
    /// What a person calls it.
    pub name: Arc<str>,
    /// What it holds.
    pub kind: Kind,
    /// Whether it is shown, or heard.
    pub enabled: bool,
    /// Whether it refuses every edit.
    pub locked: bool,
    /// Whether an edit that moves what follows it on another track moves what follows here too.
    pub in_step: bool,
    /// Its clips and gaps.
    pub items: Items,
}

/// A sequence: tracks on one clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sequence {
    /// What it is known by.
    pub id: SequenceId,
    /// What a person calls it.
    pub name: Arc<str>,
    /// What its places are counted on.
    pub clock: Clock,
    /// How its frames are labelled.
    pub timecode: Timecode,
    /// The frame number its first frame is labelled with: 86,400 for an hour in at 24.
    pub first: i64,
    /// Its markers, in the order of their places.
    pub markers: Arc<[Marker]>,
    /// Its tracks, the bottom one first.
    pub tracks: Vec<Arc<Track>>,
}

impl Sequence {
    /// The track known by `id`.
    #[must_use]
    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|track| track.id == id).map(Arc::as_ref)
    }

    /// Where its longest track ends, in ticks.
    #[must_use]
    pub fn length(&self) -> i64 {
        self.tracks.iter().map(|track| track.items.length()).max().unwrap_or(0)
    }

    /// How many frames it takes to show all of it.
    #[must_use]
    pub fn frames(&self) -> i64 {
        let each = self.clock.frame();
        self.length() / each + i64::from(self.length() % each != 0)
    }

    /// The label of its frame `frame`, counted from 0.
    #[must_use]
    pub fn label(&self, frame: i64) -> String {
        self.timecode.label(self.first.saturating_add(frame))
    }
}
