//! What a call did not hear, and why, and what it cost: nothing is dropped without a word.
//!
//! An entry is kept once a clip and a reason in a call, each charged to the budget as it is made: those known before
//! mixing as they are found, and those known only once samples are read (a source short of what is asked, samples
//! that are not finite numbers, samples past the limit) reserved as a voice first appears, their reservation unspent
//! where none comes.

use std::collections::BTreeMap;
use std::sync::Arc;

use rocketfactory_core::ContentHash;
use rocketfactory_timeline::{ClipId, TimelineError};

use crate::Counts;

/// What tells one reason from another of the same clip: its kind, and the handle and setting it names.
type Reason = (u8, Arc<str>, Arc<str>);

/// Why a clip is not heard at all.
#[derive(Clone, Debug, PartialEq)]
pub enum Unheard {
    /// A key of a known setting, or its fixed value, outside what the setting may be: found when the revision was
    /// handed over.
    Key {
        /// The effect's handle.
        handle: Arc<str>,
        /// The setting.
        setting: Arc<str>,
        /// The value.
        value: f64,
    },
    /// A known setting that is not a number.
    Kind {
        /// The effect's handle.
        handle: Arc<str>,
        /// The setting.
        setting: Arc<str>,
    },
    /// No source was handed over for the clip's media.
    NoSource,
    /// The media has no sound, or says another rate than its source has.
    Rate {
        /// What the media says.
        media: Option<i64>,
        /// What the source has.
        source: u32,
    },
    /// A source of more channels than the mixer mixes, one or two.
    Channels(usize),
    /// A place of the clip past what the timeline can say, as it said.
    Place(TimelineError),
}

/// One thing a call says it did not hear, or held.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// The clip is not heard, for this reason.
    Unheard(Unheard),
    /// An effect or a transition the mixer does not run: the clip is heard without it, and a transition is the cut
    /// it stands on. A second pan of one clip is not run either.
    NotRun {
        /// Its handle.
        handle: Arc<str>,
    },
    /// A setting a known effect or transition does not have, or a choice it does not offer.
    UnknownSetting {
        /// The handle.
        handle: Arc<str>,
        /// The setting.
        setting: Arc<str>,
    },
    /// A gain or a pan between keys past what it may be, held to it: a curve may overshoot on purpose. A path's gains
    /// added past their range are held too.
    Held {
        /// `gain`, `pan`, or `gain down the path`.
        setting: &'static str,
        /// The first value held.
        value: f64,
    },
    /// Silent where its read ratio may pass 16: the bound, never less than the ratio.
    TooFast {
        /// The bound.
        bound: f64,
    },
    /// Silent where the product of the read ratios below one of its levels may pass 2³²: the bound.
    TooDeep {
        /// The bound.
        bound: f64,
    },
    /// The source has no sample where some were asked of it: before its first, or past its end. Heard as silence.
    Short {
        /// Output samples that stood there.
        samples: u64,
    },
    /// Output samples whose filter read a source sample that was not a finite number, heard as silence.
    NotFinite {
        /// How many.
        samples: u64,
    },
    /// Output samples whose filter read a source sample past 256 in magnitude, heard as silence.
    OutOfRange {
        /// How many.
        samples: u64,
    },
}

impl What {
    /// Whether the entry is known only once samples are read, so is reserved before.
    #[must_use]
    pub const fn from_samples(&self) -> bool {
        matches!(self, Self::Short { .. } | Self::NotFinite { .. } | Self::OutOfRange { .. })
    }

    /// What tells this reason from another of the same clip.
    fn key(&self) -> Reason {
        let none = || Arc::<str>::from("");
        match self {
            Self::Unheard(_) => (0, none(), none()),
            Self::NotRun { handle } => (1, Arc::clone(handle), none()),
            Self::UnknownSetting { handle, setting } => (2, Arc::clone(handle), Arc::clone(setting)),
            Self::Held { setting, .. } => (3, Arc::from(*setting), none()),
            Self::TooFast { .. } => (4, none(), none()),
            Self::TooDeep { .. } => (5, none(), none()),
            Self::Short { .. } => (6, none(), none()),
            Self::NotFinite { .. } => (7, none(), none()),
            Self::OutOfRange { .. } => (8, none(), none()),
        }
    }

    /// Adds `other`'s count, where it has one, to this one's.
    fn add(&mut self, other: &Self) {
        match (self, other) {
            (Self::Short { samples: a }, Self::Short { samples: b })
            | (Self::NotFinite { samples: a }, Self::NotFinite { samples: b })
            | (Self::OutOfRange { samples: a }, Self::OutOfRange { samples: b }) => *a += b,
            _ => {}
        }
    }
}

/// An entry: a clip, the reason, and the first sample of the sequence at which the call met it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The clip, at whatever depth.
    pub clip: ClipId,
    /// The reason.
    pub what: What,
    /// The first sample of the sequence it was met at.
    pub first: i64,
}

/// The desk a call was mixed with, named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// The content hash of the desk every fader was at, or running to.
    pub hash: ContentHash,
    /// The generation it played in: nothing for a render's or a measurement's own.
    pub generation: u64,
    /// The frame of that generation the call's first frame was.
    pub mixed: u64,
    /// Whether no fader moved in the call: every frame of it is then of exactly that desk, as a render's and a
    /// measurement's are.
    pub still: bool,
}

/// What a call did not hear, and what it cost.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Each clip and reason once.
    pub entries: Vec<Entry>,
    /// Samples of the output past full scale, 1 in magnitude. The mix is not clamped: the device clamps.
    pub over: u64,
    /// The units the call was charged before it was mixed.
    pub charge: u64,
    /// The units of work done, in both passes: `work + unspent = charge`.
    pub work: u64,
    /// The units reserved for entries known only from samples that no sample made.
    pub unspent: u64,
    /// The work, by its kind.
    pub counts: Counts,
    /// The desk the call was lent, named: `None` where it was lent none, and every strip and the master were as
    /// they are mixed.
    pub desk: Option<Snapshot>,
    /// Where each clip and reason is kept, so a call with many entries finds one in a search.
    kept: BTreeMap<(ClipId, Reason), usize>,
}

impl Report {
    /// The entries of `clip`.
    pub fn of(&self, clip: ClipId) -> impl Iterator<Item = &What> {
        self.entries.iter().filter(move |entry| entry.clip == clip).map(|entry| &entry.what)
    }

    /// Keeps `what` for `clip`, met at `first`: as a new entry, saying so, or added to the one alike.
    pub(crate) fn note(&mut self, clip: ClipId, what: What, first: i64) -> bool {
        let key = (clip, what.key());
        if let Some(&at) = self.kept.get(&key) {
            self.entries[at].what.add(&what);
            return false;
        }
        self.kept.insert(key, self.entries.len());
        self.entries.push(Entry { clip, what, first });
        true
    }

    /// Whether an entry for `clip` like `what` is kept.
    pub(crate) fn has(&self, clip: ClipId, what: &What) -> bool {
        self.kept.contains_key(&(clip, what.key()))
    }
}
