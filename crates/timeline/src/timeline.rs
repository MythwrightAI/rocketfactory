//! The whole: media, and sequences that show them and each other.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rocketfactory_core::time::FrameRate;

use crate::media::check_text;
use crate::{
    Clip, ClipId, Clock, Edge, Effect, EffectId, Item, Items, Kind, LinkId, MarkerId, Media, MediaId, Sequence,
    SequenceId, Source, Timecode, TimelineError, Track, TrackId, Transition, effect, limits, marker,
};

/// A timeline, as a plain value.
///
/// Cloning one copies pointers: its media, its sequences, their tracks and the runs of their items are shared until
/// changed. So keeping it as it was before a change, which is what undo does, costs what the change wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    media: Arc<BTreeMap<MediaId, Media>>,
    sequences: BTreeMap<SequenceId, Arc<Sequence>>,
    next: u64,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { media: Arc::default(), sequences: BTreeMap::new(), next: 1 }
    }
}

impl Timeline {
    /// A timeline of nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn of(
        media: BTreeMap<MediaId, Media>,
        sequences: BTreeMap<SequenceId, Arc<Sequence>>,
        next: u64,
    ) -> Self {
        Self { media: Arc::new(media), sequences, next }
    }

    /// The next id that would be given.
    pub(crate) const fn next(&self) -> u64 {
        self.next
    }

    /// The media known by `id`.
    #[must_use]
    pub fn media(&self, id: MediaId) -> Option<&Media> {
        self.media.get(&id)
    }

    /// Every media, in the order of their ids.
    pub fn every_media(&self) -> impl Iterator<Item = (MediaId, &Media)> {
        self.media.iter().map(|(&id, media)| (id, media))
    }

    /// The sequence known by `id`.
    #[must_use]
    pub fn sequence(&self, id: SequenceId) -> Option<&Sequence> {
        self.sequences.get(&id).map(Arc::as_ref)
    }

    /// Every sequence, in the order of their ids.
    pub fn sequences(&self) -> impl Iterator<Item = &Sequence> {
        self.sequences.values().map(Arc::as_ref)
    }

    pub(crate) fn id(&mut self) -> Result<u64, TimelineError> {
        if self.next >= limits::ID {
            return Err(TimelineError::TooMany { what: "ids given", limit: limits::ID });
        }
        self.next += 1;
        Ok(self.next - 1)
    }

    /// Adds `media`.
    ///
    /// # Errors
    ///
    /// What is wrong with it, or [`TimelineError::TooMany`].
    pub fn add_media(&mut self, media: Media) -> Result<MediaId, TimelineError> {
        media.check()?;
        room(self.media.len(), limits::MEDIA, "media in a timeline")?;
        let id = MediaId(self.id()?);
        Arc::make_mut(&mut self.media).insert(id, media);
        Ok(id)
    }

    /// Adds a sequence of no tracks, its frames labelled in order from 0.
    ///
    /// # Errors
    ///
    /// [`TimelineError::TooMany`], for sequences or bytes of the name.
    pub fn add_sequence(&mut self, name: &str, clock: Clock) -> Result<SequenceId, TimelineError> {
        check_text(name)?;
        room(self.sequences.len(), limits::SEQUENCES, "sequences in a timeline")?;
        let id = SequenceId(self.id()?);
        let timecode = Timecode::of(clock.rate());
        let sequence =
            Sequence { id, name: name.into(), clock, timecode, first: 0, markers: Arc::default(), tracks: Vec::new() };
        self.sequences.insert(id, Arc::new(sequence));
        Ok(id)
    }

    /// Labels a sequence's frames with `timecode`, its first frame labelled as frame `first`.
    ///
    /// # Errors
    ///
    /// [`TimelineError::NoSuchSequence`], [`TimelineError::Length`] for a first frame past [`limits::TICKS`], or
    /// [`TimelineError::Rate`] for more labels a second than [`limits::RATE`].
    pub fn set_timecode(&mut self, id: SequenceId, timecode: Timecode, first: i64) -> Result<(), TimelineError> {
        if first.saturating_abs() > limits::TICKS {
            return Err(TimelineError::Length);
        }
        if timecode.second() > limits::RATE {
            return Err(TimelineError::Rate);
        }
        let sequence = self.sequence_mut(id)?;
        (sequence.timecode, sequence.first) = (timecode, first);
        Ok(())
    }

    /// Adds an empty track above the others of a sequence.
    ///
    /// # Errors
    ///
    /// [`TimelineError::NoSuchSequence`], [`TimelineError::TooMany`], or [`TimelineError::TooManyLayers`] where a
    /// sequence that shows this one could then come to too many.
    pub fn add_track(&mut self, id: SequenceId, kind: Kind, name: &str) -> Result<TrackId, TimelineError> {
        check_text(name)?;
        let mut changed = self.clone();
        let track = TrackId(changed.id()?);
        let sequence = changed.sequence_mut(id)?;
        room(sequence.tracks.len(), limits::TRACKS, "tracks in a sequence")?;
        sequence.tracks.push(Arc::new(Track {
            id: track,
            name: name.into(),
            kind,
            enabled: true,
            locked: false,
            in_step: true,
            items: Items::default(),
        }));
        changed.check_nesting()?;
        *self = changed;
        Ok(track)
    }

    /// Lays `items` as all that a track holds, each clip with no id given one. What the track held is let go.
    ///
    /// # Errors
    ///
    /// What is wrong with the first item that is, or with the track they would make. Nothing is then changed.
    pub fn lay(
        &mut self,
        id: SequenceId,
        track: TrackId,
        items: impl IntoIterator<Item = Item>,
    ) -> Result<(), TimelineError> {
        let mut changed = self.clone();
        let sequence = changed.sequences.get(&id).cloned().ok_or(TimelineError::NoSuchSequence(id))?;
        let place = sequence.tracks.iter().position(|it| it.id == track).ok_or(TimelineError::NoSuchTrack(track))?;
        let kind = sequence.tracks[place].kind;
        let mut taken: BTreeSet<ClipId> = changed.clips().filter(|(it, _)| *it != track).map(|(_, id)| id).collect();
        let (mut laid, mut links) = (Vec::new(), BTreeSet::new());
        for item in items {
            room(laid.len(), limits::ITEMS, "clips and gaps on a track")?;
            let Item::Clip(mut clip) = item else {
                whole(kind, sequence.clock, item.length())?;
                laid.push(item);
                continue;
            };
            changed.settle(Arc::make_mut(&mut clip))?;
            if !taken.insert(clip.id) {
                return Err(TimelineError::ClipTwice(clip.id));
            }
            if clip.link.is_some_and(|link| !links.insert(link)) {
                return Err(TimelineError::LinkedOnOneTrack(track));
            }
            changed.check_clip(sequence.clock, kind, &clip)?;
            laid.push(Item::Clip(clip));
        }
        let items = Items::new(laid)?;
        if items.turns() {
            let each = |index| [Edge::Start, Edge::End].map(|edge| (index, edge));
            let place = (sequence.clock, kind);
            (0..items.len())
                .flat_map(each)
                .try_for_each(|(index, edge)| changed.check_transition(place, &items, index, edge))?;
        }
        let wider = items.wider_than(Some(&sequence.tracks[place].items));
        Arc::make_mut(&mut changed.sequence_mut(id)?.tracks[place]).items = items;
        if wider {
            changed.check_nesting()?;
        }
        *self = changed;
        Ok(())
    }

    /// Holds the whole to everything a timeline must be, each part as it would be held if it were laid now. Every way to
    /// make one and to change one leaves it so; this asks it of all of it at once, as a reader of one from outside does.
    ///
    /// # Errors
    ///
    /// What is wrong with the first thing that is.
    pub fn check(&self) -> Result<(), TimelineError> {
        room(self.media.len(), limits::MEDIA + 1, "media in a timeline")?;
        room(self.sequences.len(), limits::SEQUENCES + 1, "sequences in a timeline")?;
        let given = |id: u64| {
            let there = (1..self.next.min(limits::ID + 1)).contains(&id);
            if there { Ok(()) } else { Err(TimelineError::TooMany { what: "ids given", limit: limits::ID }) }
        };
        for (id, media) in self.media.iter() {
            given(id.0)?;
            media.check()?;
        }
        if !(1..=limits::ID).contains(&self.next) {
            return Err(TimelineError::TooMany { what: "ids given", limit: limits::ID });
        }
        let (mut clips, mut tracks) = (BTreeSet::new(), BTreeSet::new());
        for sequence in self.sequences() {
            given(sequence.id.0)?;
            check_text(&sequence.name)?;
            if sequence.first.saturating_abs() > limits::TICKS {
                return Err(TimelineError::Length);
            }
            if sequence.timecode.second() > limits::RATE {
                return Err(TimelineError::Rate);
            }
            marker::check(&sequence.markers, true)?;
            sequence.markers.iter().try_for_each(|it| given(it.id.0))?;
            room(sequence.tracks.len(), limits::TRACKS + 1, "tracks in a sequence")?;
            for track in &sequence.tracks {
                given(track.id.0)?;
                if !tracks.insert(track.id) {
                    return Err(TimelineError::IdTwice);
                }
                check_text(&track.name)?;
                self.check_track(sequence, track, &mut clips, &given)?;
            }
        }
        self.check_nesting()
    }

    fn check_track(
        &self,
        sequence: &Sequence,
        track: &Track,
        clips: &mut BTreeSet<ClipId>,
        given: &impl Fn(u64) -> Result<(), TimelineError>,
    ) -> Result<(), TimelineError> {
        let place = (sequence.clock, track.kind);
        let mut links = BTreeSet::new();
        // The list itself is tidy and within its most, or there would be no such list.
        for (index, (_, item)) in track.items.iter().enumerate() {
            let Item::Clip(clip) = item else {
                whole(track.kind, sequence.clock, item.length())?;
                continue;
            };
            given(clip.id.0)?;
            clip.link.map_or(Ok(()), |it| given(it.0))?;
            clip.markers.iter().try_for_each(|it| given(it.id.0))?;
            clip.effects.iter().try_for_each(|it| given(it.id.0))?;
            if !clips.insert(clip.id) {
                return Err(TimelineError::ClipTwice(clip.id));
            }
            if clip.link.is_some_and(|link| !links.insert(link)) {
                return Err(TimelineError::LinkedOnOneTrack(track.id));
            }
            self.check_clip(sequence.clock, track.kind, clip)?;
            for edge in [Edge::Start, Edge::End] {
                self.check_transition(place, &track.items, index, edge)?;
            }
        }
        Ok(())
    }

    /// Gives a clip to be laid the ids it has not, it and its markers and its effects, puts its settings in their one
    /// spelling and its markers in order, and takes note of the ids it came with, so that none is given again.
    pub(crate) fn settle(&mut self, clip: &mut Clip) -> Result<(), TimelineError> {
        effect::check(&clip.effects)?;
        // 0 is no thing's id, so a clip linked by it is linked with nothing.
        clip.link = clip.link.filter(|link| *link != LinkId(0));
        let came = [clip.id.0, clip.link.map_or(0, |link| link.0)].into_iter();
        let came = came.chain(clip.markers.iter().map(|it| it.id.0)).chain(clip.effects.iter().map(|it| it.id.0));
        self.known(came.max().unwrap_or(0))?;
        if clip.id == ClipId(0) {
            clip.id = ClipId(self.id()?);
        }
        if !clip.markers.is_empty() {
            // Held to their most before any is given an id.
            let mut markers = marker::sorted(clip.markers.to_vec(), false)?.to_vec();
            for marker in markers.iter_mut().filter(|it| it.id == MarkerId(0)) {
                marker.id = MarkerId(self.id()?);
            }
            clip.markers = marker::sorted(markers, false)?;
        }
        if !clip.effects.is_empty() {
            let mut effects = clip.effects.iter().cloned().map(Effect::tidy).collect::<Result<Vec<_>, _>>()?;
            for effect in effects.iter_mut().filter(|it| it.id == EffectId(0)) {
                effect.id = EffectId(self.id()?);
            }
            clip.effects = effects.into();
        }
        for turn in [&mut clip.opens, &mut clip.closes] {
            *turn = turn.take().map(Transition::tidy).transpose()?;
        }
        Ok(())
    }

    /// Takes note of an id, so that it is not given again.
    pub(crate) fn known(&mut self, highest: u64) -> Result<(), TimelineError> {
        if highest >= limits::ID {
            return Err(TimelineError::TooMany { what: "ids given", limit: limits::ID });
        }
        self.next = self.next.max(highest + 1);
        Ok(())
    }

    /// Puts `sequence` in the place of the one with its id.
    pub(crate) fn put(&mut self, sequence: Sequence) {
        self.sequences.insert(sequence.id, Arc::new(sequence));
    }

    fn sequence_mut(&mut self, id: SequenceId) -> Result<&mut Sequence, TimelineError> {
        self.sequences.get_mut(&id).map(Arc::make_mut).ok_or(TimelineError::NoSuchSequence(id))
    }

    /// Every clip's id, with the track it is on.
    fn clips(&self) -> impl Iterator<Item = (TrackId, ClipId)> + '_ {
        self.sequences()
            .flat_map(|it| &it.tracks)
            .flat_map(|track| track.items.iter().filter_map(|(_, item)| Some((track.id, item.clip()?.id))))
    }

    /// Holds a clip to everything it must be to stand on a track of `kind` in a sequence on `clock`.
    pub(crate) fn check_clip(&self, clock: Clock, kind: Kind, clip: &Clip) -> Result<(), TimelineError> {
        check_text(&clip.name)?;
        marker::check(&clip.markers, false)?;
        effect::check(&clip.effects)?;
        effect::own_ids(&clip.effects)?;
        self.check_run(clock, kind, clip, (clip.head, clip.length))
    }

    /// Holds what a clip would show from `head` of its own time for `length` to what its source has.
    pub(crate) fn check_run(
        &self,
        clock: Clock,
        kind: Kind,
        clip: &Clip,
        (head, length): (i64, i64),
    ) -> Result<(), TimelineError> {
        whole(kind, clock, length)?;
        let end = head.checked_add(length).ok_or(TimelineError::Length)?;
        if head.saturating_abs() > limits::TICKS || end > limits::TICKS {
            return Err(TimelineError::Length);
        }
        clip.speed.check(clip.start)?;
        let id = match clip.source {
            Source::Sequence(id) => {
                return self.sequences.get(&id).map(|_| ()).ok_or(TimelineError::NoSuchSequence(id));
            }
            Source::Media(id) => id,
        };
        let (rate, count) = self.counted(kind, id)?;
        let Some(has) = count else { return Ok(()) };
        let shown = (head, end);
        let (first, last) = clip.speed.reach(clip.start.reduced(), clock.hz(), shown, kind.step(clock), rate);
        if first < 0 || last >= has {
            let what = if kind == Kind::Pictures { "frames" } else { "samples" };
            return Err(TimelineError::PastSource { what, first, last, has });
        }
        Ok(())
    }

    /// The rate a media's pictures or sound are counted at, and how many there are.
    fn counted(&self, kind: Kind, id: MediaId) -> Result<(FrameRate, Option<i64>), TimelineError> {
        let media = self.media(id).ok_or(TimelineError::NoSuchMedia(id))?;
        let has = match kind {
            Kind::Pictures => media.pictures.map(|it| (it.rate, it.count)),
            Kind::Sound => media.sound.map(|it| (FrameRate::integer(it.rate), it.count)),
        };
        has.ok_or(TimelineError::NothingOfKind { media: id, what: kind.name() })
    }

    /// What a source is counted at on a track of `kind`: its frames, or its samples.
    pub(crate) fn own_rate(&self, kind: Kind, source: Source) -> Result<FrameRate, TimelineError> {
        match source {
            Source::Media(id) => Ok(self.counted(kind, id)?.0),
            Source::Sequence(id) => {
                let clock = self.sequence(id).ok_or(TimelineError::NoSuchSequence(id))?.clock;
                Ok(if kind == Kind::Pictures { clock.rate() } else { FrameRate::integer(clock.samples()) })
            }
        }
    }

    /// Refuses a sequence inside itself, sequences nested too deep, and one a frame of which could come to too many
    /// layers. Each sequence is counted once, so ten inside ten inside ten cost thirty.
    pub(crate) fn check_nesting(&self) -> Result<(), TimelineError> {
        let mut counted = BTreeMap::new();
        for &id in self.sequences.keys() {
            self.layers(id, &mut Vec::new(), &mut counted)?;
        }
        Ok(())
    }

    /// The most layers a frame of `id` could come to, and how many sequences deep it goes.
    fn layers(
        &self,
        id: SequenceId,
        within: &mut Vec<SequenceId>,
        counted: &mut BTreeMap<SequenceId, (u64, usize)>,
    ) -> Result<(u64, usize), TimelineError> {
        if let Some(&known) = counted.get(&id) {
            return Ok(known);
        }
        if within.contains(&id) {
            return Err(TimelineError::InsideItself(id));
        }
        // A loop is said as one, so the depth of the walk is held past what a loop of the most sequences allowed takes.
        if within.len() > limits::DEPTH {
            return Err(TimelineError::TooDeep);
        }
        within.push(id);
        let sequence = self.sequence(id).ok_or(TimelineError::NoSuchSequence(id))?;
        let (mut layers, mut depth) = (0, 1);
        for track in &sequence.tracks {
            let mut widest = 1;
            for nested in track.items.nests() {
                let (inside, deep) = self.layers(nested, within, counted)?;
                (widest, depth) = (widest.max(1 + inside), depth.max(1 + deep));
            }
            // In a transition two clips are on at once.
            layers += if track.items.turns() { 2 * widest } else { widest };
        }
        within.pop();
        if depth > limits::DEPTH {
            return Err(TimelineError::TooDeep);
        }
        if layers > limits::LAYERS {
            return Err(TimelineError::TooManyLayers(id));
        }
        counted.insert(id, (layers, depth));
        Ok((layers, depth))
    }
}

fn room(there: usize, limit: usize, what: &'static str) -> Result<(), TimelineError> {
    if there < limit { Ok(()) } else { Err(TimelineError::TooMany { what, limit: limit as u64 }) }
}

/// Holds a length on a track of `kind` to whole frames, where it is of pictures.
fn whole(kind: Kind, clock: Clock, ticks: i64) -> Result<(), TimelineError> {
    if !(1..=limits::TICKS).contains(&ticks) {
        return Err(TimelineError::Length);
    }
    let each = kind.step(clock);
    if ticks % each != 0 {
        return Err(TimelineError::NotWhole { ticks, each });
    }
    Ok(())
}
