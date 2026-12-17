//! A timeline revision handed to the mixer, and what was found of it as it was handed over.
//!
//! The keys of a known setting are checked once, here, never by a call: a call that checked them would scan up to
//! 10,000 keys a setting uncharged, and one that checked only those near what it mixes would hear a clip or not by how
//! a range was split. Every clip of every sequence is checked once, however often its sequence is nested, so the work
//! is bounded by the document's size ([`Revision::checked`]); and what is found depends on the revision alone, so a mix
//! still keeps no state between calls. The settings a known effect does not have are found here too, once, so a call
//! says them without looking at an effect's settings at all ([`Revision::unknown`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rocketfactory_timeline::{Clip, ClipId, Effect, Item, Kind, Param, Setting, Timeline};

use crate::report::Unheard;

/// The handle of a clip's gain, in decibels: its setting `gain`.
pub const GAIN: &str = "audio.clip.gain";
/// The handle of a clip's pan, -1 left to 1 right: its setting `pan`.
pub const PAN: &str = "audio.clip.pan";
/// The handle of a crossfade: its setting `curve`, `equal-power` (the default) or `linear`.
pub const CROSSFADE: &str = "audio.transition.crossfade";

/// A known setting: its handle, its name, and the values it may take.
const KNOWN: [(&str, &str, f64, f64); 2] = [
    (GAIN, "gain", rocketfactory_audio::limits::GAIN_MIN, rocketfactory_audio::limits::GAIN_MAX),
    (PAN, "pan", -1.0, 1.0),
];

/// What a known setting may be, by its handle and name.
pub(crate) fn range(handle: &str, setting: &str) -> Option<(f64, f64)> {
    KNOWN.iter().find(|(h, s, _, _)| *h == handle && *s == setting).map(|&(_, _, low, high)| (low, high))
}

/// A setting by its effect's handle and its own name.
type Named = (Arc<str>, Arc<str>);

/// A timeline revision, its clips checked.
#[derive(Clone, Debug)]
pub struct Revision {
    timeline: Arc<Timeline>,
    unheard: BTreeMap<ClipId, Unheard>,
    /// Each clip's settings its known effects do not have, by handle and name, each once.
    unknown: BTreeMap<ClipId, BTreeSet<Named>>,
    clips: u64,
    values: u64,
}

impl Revision {
    /// `timeline`, every clip on a track of sound checked once.
    #[must_use]
    pub fn new(timeline: Arc<Timeline>) -> Self {
        let mut revision = Self { timeline, unheard: BTreeMap::new(), unknown: BTreeMap::new(), clips: 0, values: 0 };
        let timeline = Arc::clone(&revision.timeline);
        for sequence in timeline.sequences() {
            for track in sequence.tracks.iter().filter(|track| track.kind == Kind::Sound) {
                for (_, item) in track.items.iter() {
                    if let Item::Clip(clip) = item {
                        revision.check(clip);
                    }
                }
            }
        }
        revision
    }

    fn check(&mut self, clip: &Clip) {
        self.clips += 1;
        let mut panned = false;
        for effect in clip.effects.iter().filter(|effect| effect.enabled) {
            if let Some(why) = self.check_effect(effect) {
                self.unheard.entry(clip.id).or_insert(why);
            }
            // As a call runs them: every gain, and the first pan alone.
            let runs = &*effect.handle == GAIN || (&*effect.handle == PAN && !std::mem::replace(&mut panned, true));
            if runs {
                for name in effect.params.keys().filter(|name| range(&effect.handle, name).is_none()) {
                    self.unknown.entry(clip.id).or_default().insert((Arc::clone(&effect.handle), Arc::clone(name)));
                }
            }
        }
    }

    /// The first value of a known setting of `effect` that is not what it may be.
    fn check_effect(&mut self, effect: &Effect) -> Option<Unheard> {
        let mut found = None;
        for (name, param) in &effect.params {
            let Some((low, high)) = range(&effect.handle, name) else { continue };
            let values: Vec<&Setting> = match param {
                Param::Fixed(setting) => vec![setting],
                Param::Keyed(keys) => keys.all().iter().map(|key| &key.value).collect(),
            };
            for value in values {
                self.values += 1;
                let why = match value {
                    Setting::Number(x) if (low..=high).contains(x) => continue,
                    Setting::Number(x) => {
                        Unheard::Key { handle: Arc::clone(&effect.handle), setting: Arc::clone(name), value: *x }
                    }
                    _ => Unheard::Kind { handle: Arc::clone(&effect.handle), setting: Arc::clone(name) },
                };
                found.get_or_insert(why);
            }
        }
        found
    }

    /// The timeline.
    #[must_use]
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Why `clip` is not heard, where a key of it is not what it may be.
    #[must_use]
    pub fn unheard(&self, clip: ClipId) -> Option<&Unheard> {
        self.unheard.get(&clip)
    }

    /// The settings `clip`'s known effects do not have, by handle and name, each once.
    pub fn unknown(&self, clip: ClipId) -> impl Iterator<Item = &Named> {
        self.unknown.get(&clip).into_iter().flatten()
    }

    /// How many clips, and how many values of known settings, were checked as it was handed over.
    #[must_use]
    pub const fn checked(&self) -> (u64, u64) {
        (self.clips, self.values)
    }
}
