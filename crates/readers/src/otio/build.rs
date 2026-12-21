//! What a file says, made the parts of a timeline, every number an exact fraction checked at each step and everything
//! kept charged before it is kept. Media are found first, joined within a kind ([`super`]); then each sequence is made,
//! its tracks, their clips, gaps and transitions, and its markers.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::Arc;

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_timeline::{
    Clip, ClipId, Clock, DISSOLVE, Effect, EffectId, Item, Items, Kind, Marker, MarkerId, Media, MediaId, Parts,
    Pictures, Sequence, SequenceId, Sound, Source, Speed, Timecode, TimelineError, Track, TrackId, Transition, limits,
};

use super::numbers::{Q, exact, fraction, is, nearest};
use super::parse::{Meta, Thing, Time};
use super::{FORMAT, Unread};
use crate::ReadError;
use crate::json::Json;
use crate::timeline::{CHECKED, SHARED, TRACKED};

/// What a reference says of its media within its kind: its rate, its count and first where it says them, and which
/// media it is where the timeline that wrote it says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Said {
    rate: (i64, i64),
    count: Option<i64>,
    first: Option<Q>,
    own: Option<i64>,
}

/// A media as it is found: its target and name, by their number here, each kind as the references joining it say, and
/// the next media found of its target and name.
pub(super) struct Found {
    id: MediaId,
    key: usize,
    kinds: [Option<Said>; 2],
    next: Option<usize>,
}

/// A target and name: the texts, the first and last media found of it, and for each kind the first whose kind may not
/// be said yet.
pub(super) struct Key {
    target: String,
    name: String,
    first: Option<usize>,
    last: Option<usize>,
    free: [Option<usize>; 2],
}

/// What a clip on a track comes to: itself, or where it is not read the length of the gap that stands for it, if it
/// says one.
type Made = Result<Clip, Option<i64>>;

pub(super) struct Build<'a> {
    json: Json<'a>,
    parts: Parts,
    next: u64,
    /// The steps taken: one a thing visited, a step of the media's cursor, or a sequence looked at to find one. What a
    /// file asks is held to its bytes by these ([`super::tests`]).
    steps: Cell<u64>,
    /// The rates the timeline crate wrote as floats, each as it was.
    rates: Vec<FrameRate>,
    unread: Vec<Unread>,
    /// Each target and name, by the number it is known by here, and the other way.
    keys: BTreeMap<(String, String), usize>,
    names: Vec<Key>,
    found: Vec<Found>,
    /// A media by its target and name, kind, and what was said of it.
    said: BTreeMap<(usize, usize, Said), usize>,
    /// The first media of a target and name, kind and rate, for a reference that says no range nor first of its own.
    by_rate: BTreeMap<(usize, usize, (i64, i64)), usize>,
    /// A media by its target and name and the number the timeline that wrote it gave it.
    owned: BTreeMap<(usize, i64), usize>,
}

impl<'a> Build<'a> {
    pub(super) fn new(json: Json<'a>) -> Self {
        Self {
            json,
            parts: Parts::default(),
            next: 1,
            steps: Cell::new(0),
            rates: Vec::new(),
            unread: Vec::new(),
            keys: BTreeMap::new(),
            names: Vec::new(),
            found: Vec::new(),
            said: BTreeMap::new(),
            by_rate: BTreeMap::new(),
            owned: BTreeMap::new(),
        }
    }

    /// The parts of the timeline the top object says, its top sequence, what was not read, and the bytes charged.
    pub(super) fn timeline(mut self, top: &Thing) -> Result<(Parts, SequenceId, Vec<Unread>, u64, u64), ReadError> {
        // The rates listed, each kept as the one it was: a list as long as the list said, charged before it is made.
        if !top.meta.rates.is_empty() {
            self.json.block(top.meta.rates.len() * size_of::<FrameRate>())?;
        }
        self.rates = crate::error::buffer(top.meta.rates.len())?;
        self.rates.extend(top.meta.rates.iter().filter_map(|it| fraction(it)));
        // In place, so it holds nothing more; two of one value as floats are put in the order of their fractions.
        self.rates
            .sort_unstable_by(|a, b| value(*a).total_cmp(&value(*b)).then((a.num(), a.den()).cmp(&(b.num(), b.den()))));
        let Some(stack) = top.tracks.as_deref() else { return Err(self.corrupt("a timeline has no tracks")) };
        if top.foreign {
            self.say(Unread::Metadata)?;
        }
        if stack.source_range.is_some() {
            self.say(Unread::Own { what: "range", of: crate::error::copied(&stack.name)? })?;
        }
        if !stack.effects.is_empty() {
            self.say(Unread::Own { what: "effects", of: crate::error::copied(&stack.name)? })?;
        }
        if stack.enabled == Some(false) {
            self.say(Unread::StackOff(crate::error::copied(&stack.name)?))?;
        }
        self.media(stack, None)?;
        let rate = match (top.meta.rate.as_deref().and_then(fraction), &top.global_start_time) {
            (Some(rate), _) => rate,
            (None, Some(start)) => self.rate(start.rate)?,
            (None, None) => {
                self.say(Unread::Guessed("its frame rate"))?;
                FrameRate::integer(24)
            }
        };
        let clock = self.clock(rate, top.meta.samples)?;
        let id = self.sequence(&top.name, stack, clock, 0)?;
        let first = match &top.global_start_time {
            Some(start) => {
                let seconds = self.seconds(start)?;
                self.ticks(seconds, clock, clock.frame(), "The timeline's first frame")? / clock.frame()
            }
            None => 0,
        };
        self.label(id, rate, &top.meta, first)?;
        for n in 0..self.found.len() {
            self.step(1);
            let media = self.made_media(n)?;
            self.parts.media.try_reserve(1)?;
            self.parts.media.push((self.found[n].id, media));
        }
        self.parts.next = self.next;
        let kept = self.json.kept();
        Ok((self.parts, id, self.unread, kept, self.steps.get()))
    }

    /// The labels of sequence `id`, the last made, at `rate`: as many a second as `meta` says, or the rate rounded;
    /// dropping some where it says so; from frame `first`.
    fn label(&mut self, id: SequenceId, rate: FrameRate, meta: &Meta, first: i64) -> Result<(), ReadError> {
        let labels = meta.labels.unwrap_or_else(|| rate.rounded());
        if !(1..=limits::RATE).contains(&labels) {
            return Err(self.corrupt("timecode labels are no rate there may be"));
        }
        if first.unsigned_abs() > limits::TICKS.unsigned_abs() {
            return Err(self.past());
        }
        let timecode = if meta.drop {
            Timecode::dropping(FrameRate::new(labels.saturating_mul(1000), 1001))
                .map_err(|_| self.corrupt("drop-frame labels are 30 a second, or a multiple"))?
        } else {
            Timecode::of(FrameRate::integer(labels))
        };
        if let Some(sequence) = self.parts.sequences.last_mut().filter(|it| it.id == id) {
            (sequence.timecode, sequence.first) = (timecode, first);
        }
        Ok(())
    }

    fn step(&self, steps: u64) {
        self.steps.set(self.steps.get() + steps);
    }

    fn id(&mut self) -> Result<u64, ReadError> {
        let id = self.next;
        if id >= limits::ID {
            return Err(self.corrupt("it holds more things than ids may be given"));
        }
        self.next += 1;
        Ok(id)
    }

    fn corrupt(&self, what: &'static str) -> ReadError {
        ReadError::Corrupt { format: FORMAT, what }
    }

    fn past(&self) -> ReadError {
        self.corrupt("a time is past any there may be")
    }

    /// Says what was not read, charged as it is kept: the saying, and the text it keeps of its own.
    fn say(&mut self, unread: Unread) -> Result<(), ReadError> {
        let own = match &unread {
            Unread::Schema(it)
            | Unread::ClipMarkers(it)
            | Unread::Transition(it)
            | Unread::Frames(it)
            | Unread::Unattached(it)
            | Unread::References { clip: it, .. } => it.len(),
            Unread::DissolveName(it) | Unread::WarpOff(it) | Unread::StackOff(it) => it.len(),
            Unread::Active { clip, key } => clip.len() + key.len(),
            Unread::NoSource { clip, .. } => clip.len(),
            Unread::Own { of, .. } => of.len(),
            Unread::Rounded(_) | Unread::Guessed(_) | Unread::Metadata => 0,
        };
        self.json.charge(2 * size_of::<Unread>())?;
        if own > 0 {
            self.json.block(own)?;
        }
        self.unread.try_reserve(1)?;
        self.unread.push(unread);
        Ok(())
    }

    /// A rate written as a float, taken back to the exact one.
    fn rate(&self, rate: f64) -> Result<FrameRate, ReadError> {
        if !(rate.is_finite() && rate > 0.0) {
            return Err(self.corrupt("a rate is not above 0"));
        }
        // The rates listed, sorted by their value as floats: found by halving, never by walking the list.
        let at = self.rates.partition_point(|it| {
            self.step(1);
            value(*it) < rate
        });
        if let Some(&exact) = self.rates.get(at).filter(|it| value(**it) == rate) {
            return Ok(exact);
        }
        // A whole number a float holds exactly: a start in its source is written at its own rate, which may be far past
        // any frame rate.
        if rate.fract() == 0.0 && rate <= (1u64 << 53) as f64 {
            return Ok(FrameRate::integer(rate as i64));
        }
        let thousands = (rate * 1.001).round();
        if thousands >= 1.0
            && thousands <= (limits::SOURCE_RATE / 1000) as f64
            && (rate - thousands * 1000.0 / 1001.0).abs() < 1e-3
        {
            return Ok(FrameRate::new(thousands as i64 * 1000, 1001));
        }
        if let Some((num, den)) = nearest(rate, i128::from(limits::RATE_DENOMINATOR)).filter(|&it| is(rate, it))
            && let (Ok(num), Ok(den)) = (i64::try_from(num), i64::try_from(den))
            && (1..=limits::SOURCE_RATE).contains(&num)
        {
            return Ok(FrameRate::new(num, den));
        }
        Err(self.corrupt("a rate is no fraction that can be held"))
    }

    /// A time in seconds, as an exact fraction.
    fn seconds(&self, time: &Time) -> Result<Q, ReadError> {
        let rate = self.rate(time.rate)?;
        let value = exact(time.value).ok_or_else(|| self.corrupt("a time is no fraction that can be held"))?;
        value.over(Q::rate(rate)).ok_or_else(|| self.past())
    }

    /// Seconds in ticks of `clock`, on whole steps of `step` ticks; put to the nearest, and said, where they fall between.
    fn ticks(&mut self, seconds: Q, clock: Clock, step: i64, what: &'static str) -> Result<i64, ReadError> {
        let per = Q::new(step.into(), clock.hz().into()).ok_or_else(|| self.past())?;
        let (steps, whole) = seconds.steps(per).ok_or_else(|| self.past())?;
        if !whole {
            self.say(Unread::Rounded(what))?;
        }
        let ticks = steps.checked_mul(step.into()).ok_or_else(|| self.past())?;
        i64::try_from(ticks)
            .ok()
            .filter(|it| it.unsigned_abs() <= limits::TICKS.unsigned_abs())
            .ok_or_else(|| self.past())
    }

    fn clock(&mut self, rate: FrameRate, samples: Option<i64>) -> Result<Clock, ReadError> {
        let samples = match samples {
            Some(samples) => samples,
            None => {
                self.say(Unread::Guessed("a sequence's sample rate"))?;
                48_000
            }
        };
        Clock::new(rate, samples).map_err(ReadError::Timeline)
    }

    /// The media the clips under a stack show, found before any sequence is made.
    fn media(&mut self, stack: &Thing, kind: Option<Kind>) -> Result<(), ReadError> {
        for child in &stack.children {
            self.step(1);
            let kind = match child.kind.as_str() {
                "Video" => Some(Kind::Pictures),
                "Audio" => Some(Kind::Sound),
                _ => kind,
            };
            if child.schema.starts_with("Clip.")
                && let (Some(kind), Some(reference)) = (kind, reference(child))
            {
                self.find(reference, kind, child)?;
            }
            self.media(child, kind)?;
        }
        Ok(())
    }

    /// The rate a reference counts its media in, where it says one.
    fn rate_of(&self, reference: &Thing, clip: &Thing) -> Result<Option<FrameRate>, ReadError> {
        Ok(match (reference.meta.rate.as_deref().and_then(fraction), reference.available_range.or(clip.source_range)) {
            (Some(rate), _) => Some(rate),
            (None, Some(range)) => Some(self.rate(range.start.rate)?),
            (None, None) => None,
        })
    }

    /// Whether sound is counted in frames, not samples: at a rate below a thousand, or one not whole.
    fn in_frames(&self, reference: &Thing, clip: &Thing) -> Result<bool, ReadError> {
        let rate = self.rate_of(reference, clip)?;
        Ok(rate.is_some_and(|it| !(it.is_integral() && (1_000..=limits::RATE).contains(&it.num()))))
    }

    /// What a reference says of its media on a track of `kind`; nothing for sound counted in frames.
    fn said(&self, reference: &Thing, kind: Kind, clip: &Thing) -> Result<Option<Said>, ReadError> {
        let Some(rate) = self.rate_of(reference, clip)? else { return Ok(None) };
        if kind == Kind::Sound && self.in_frames(reference, clip)? {
            return Ok(None);
        }
        let per = Q::rate(rate);
        let said = match reference.available_range {
            Some(range) => {
                let count = self.seconds(&range.duration)?.times(per).ok_or_else(|| self.past())?;
                let count = i64::try_from(count.num.div_euclid(count.den)).ok().filter(|it| *it > 0);
                let first = Some(self.seconds(&range.start)?);
                Said { rate: (rate.num(), rate.den()), count, first, own: reference.meta.media }
            }
            None => {
                let first = match reference.meta.first {
                    Some(first) => {
                        Some(Q::new(first.into(), 1).and_then(|it| it.over(per)).ok_or_else(|| self.past())?)
                    }
                    None => None,
                };
                Said { rate: (rate.num(), rate.den()), count: None, first, own: reference.meta.media }
            }
        };
        Ok(Some(said))
    }

    /// The number a target and name are known by, made where it is new.
    fn key(&mut self, reference: &Thing) -> Result<usize, ReadError> {
        let key = (crate::error::copied(&reference.target)?, crate::error::copied(&reference.name)?);
        if let Some(&known) = self.keys.get(&key) {
            return Ok(known);
        }
        // Each text kept twice here, as the map's key and beside what is found of it, and once as a name in the
        // timeline; the map's entry, and room for its own in the list, which grows by doubling.
        for len in [key.0.len(), key.1.len()] {
            if len > 0 {
                self.json.block(len)?;
                self.json.block(len)?;
            }
            self.json.name(len)?;
        }
        let n = self.keys.len();
        self.json.node::<(String, String), usize>(n)?;
        self.json.charge(2 * size_of::<Key>())?;
        let (target, name) = (crate::error::copied(&key.0)?, crate::error::copied(&key.1)?);
        self.keys.insert(key, n);
        self.names.try_reserve(1)?;
        self.names.push(Key { target, name, first: None, last: None, free: [None; 2] });
        Ok(n)
    }

    /// Finds the media a reference of a clip on a track of `kind` says, joining it within the kind: to the media of its
    /// target and name that says the same of the kind, else to the first whose kind is not said yet, else to a new one.
    fn find(&mut self, reference: &Thing, kind: Kind, clip: &Thing) -> Result<(), ReadError> {
        let Some(said) = self.said(reference, kind, clip)? else { return Ok(()) };
        let key = self.key(reference)?;
        let side = usize::from(kind == Kind::Sound);
        let unsaid = said.first.is_none() && said.count.is_none() && said.own.is_none();
        if self.said.contains_key(&(key, side, said)) || (unsaid && self.by_rate.contains_key(&(key, side, said.rate)))
        {
            return Ok(());
        }
        let free = match said.own {
            // The media of that number, where its kind is not said yet.
            Some(own) => self.owned.get(&(key, own)).copied().filter(|&n| self.found[n].kinds[side].is_none()),
            None => {
                // The cursor only moves on: a media whose kind is said stays said.
                let mut free = self.names[key].free[side].or(self.names[key].first);
                while let Some(n) = free.filter(|&n| self.found[n].kinds[side].is_some()) {
                    self.step(1);
                    free = self.found[n].next;
                }
                free
            }
        };
        let n = match free {
            Some(n) => n,
            None => {
                let n = self.found.len();
                // Its entry here and among the parts, each in a list that grows by doubling, and its share of a node of
                // the timeline's map of media.
                self.json.charge(2 * size_of::<(MediaId, Media)>() + 2 * size_of::<Found>())?;
                self.json.node::<MediaId, Media>(n)?;
                let id = MediaId(self.id()?);
                self.found.try_reserve(1)?;
                self.found.push(Found { id, key, kinds: [None; 2], next: None });
                match self.names[key].last {
                    Some(last) => self.found[last].next = Some(n),
                    None => self.names[key].first = Some(n),
                }
                self.names[key].last = Some(n);
                let o = self.owned.len();
                if let Some(own) = said.own
                    && let Entry::Vacant(entry) = self.owned.entry((key, own))
                {
                    self.json.node::<(usize, i64), usize>(o)?;
                    entry.insert(n);
                }
                n
            }
        };
        if said.own.is_none() {
            self.names[key].free[side] = Some(n);
        }
        self.found[n].kinds[side] = Some(said);
        let (s, r) = (self.said.len(), self.by_rate.len());
        self.json.node::<(usize, usize, Said), usize>(s)?;
        self.said.insert((key, side, said), n);
        if let Entry::Vacant(entry) = self.by_rate.entry((key, side, said.rate)) {
            self.json.node::<(usize, usize, (i64, i64)), usize>(r)?;
            entry.insert(n);
        }
        Ok(())
    }

    /// The media a reference says, and where its range is counted from; nothing for sound counted in frames.
    fn media_of(&self, reference: &Thing, kind: Kind, clip: &Thing) -> Result<Option<(MediaId, Q)>, ReadError> {
        let Some(said) = self.said(reference, kind, clip)? else { return Ok(None) };
        let key = (crate::error::copied(&reference.target)?, crate::error::copied(&reference.name)?);
        let Some(&key) = self.keys.get(&key) else { return Ok(None) };
        let side = usize::from(kind == Kind::Sound);
        let n = self.said.get(&(key, side, said)).or_else(|| self.by_rate.get(&(key, side, said.rate)));
        let Some(&n) = n else { return Ok(None) };
        // A media is joined only by references that say the same of it, or, by its rate, by one that says no first.
        let first = self.found[n].kinds[side].and_then(|it| it.first).unwrap_or(Q::ZERO);
        Ok(Some((self.found[n].id, first)))
    }

    /// The media found as `n`, its pictures and sound as they were said, numbered from its first.
    fn made_media(&mut self, n: usize) -> Result<Media, ReadError> {
        let key = &self.names[self.found[n].key];
        let (target, name) = (crate::error::copied(&key.target)?, crate::error::copied(&key.name)?);
        let [pictures, sound] = self.found[n].kinds;
        let picture = |it: Said| Pictures { rate: FrameRate::new(it.rate.0, it.rate.1), count: it.count };
        let audio = |it: Said| Sound { rate: it.rate.0, count: it.count };
        let first = pictures.or(sound).and_then(|it| Some((it.first?, it.rate)));
        let first = match first {
            Some((first, (num, den))) => {
                let at = first.times(Q::new(num.into(), den.into()).ok_or_else(|| self.past())?);
                let (frames, whole) = at.and_then(|it| it.steps(Q::new(1, 1)?)).ok_or_else(|| self.past())?;
                if !whole {
                    self.say(Unread::Rounded("A media's first frame"))?;
                }
                i64::try_from(frames).map_err(|_| self.past())?
            }
            None => 0,
        };
        Ok(Media {
            name: name.into(),
            target: target.into(),
            pictures: pictures.map(picture),
            sound: sound.map(audio),
            first,
        })
    }

    /// A sequence of a stack's tracks, and its markers, put among the parts.
    fn sequence(&mut self, name: &str, stack: &Thing, clock: Clock, depth: usize) -> Result<SequenceId, ReadError> {
        if depth > limits::DEPTH {
            return Err(ReadError::Timeline(TimelineError::TooDeep));
        }
        let id = SequenceId(self.id()?);
        let n = self.parts.sequences.len();
        self.json.node::<SequenceId, Arc<Sequence>>(n)?;
        self.json.keeps::<Sequence>(SHARED)?;
        self.json.name(name.len())?;
        let mut tracks = Vec::new();
        for child in &stack.children {
            self.step(1);
            if !child.schema.starts_with("Track.") {
                self.say(Unread::Schema(crate::error::copied(&child.schema)?))?;
                continue;
            }
            let kind = match child.kind.as_str() {
                "Video" => Kind::Pictures,
                "Audio" => Kind::Sound,
                _ => {
                    self.say(Unread::Schema(format!("{} of {}", child.schema, child.kind)))?;
                    continue;
                }
            };
            // The room the list of tracks grows into, as any list's is charged.
            if tracks.len() == tracks.capacity() {
                let room = (2 * tracks.capacity()).max(4);
                self.json.block(room * size_of::<Arc<Track>>())?;
                tracks.try_reserve_exact(room - tracks.len())?;
            }
            tracks.push(self.track(child, clock, kind, depth)?);
        }
        let mut markers = Vec::new();
        for marker in &stack.markers {
            self.step(1);
            markers.try_reserve(1)?;
            markers.push(self.marker(marker, clock, Q::ZERO)?);
        }
        // Its markers, kept in a shared list of their own, an empty one too.
        self.json.block(SHARED)?;
        let markers = sorted(markers);
        let timecode = Timecode::of(clock.rate());
        self.parts.sequences.try_reserve(1)?;
        self.parts.sequences.push(Sequence { id, name: name.into(), clock, timecode, first: 0, markers, tracks });
        Ok(id)
    }

    fn track(&mut self, track: &Thing, clock: Clock, kind: Kind, depth: usize) -> Result<Arc<Track>, ReadError> {
        for (said, what) in [
            (track.source_range.is_some(), "range"),
            (!track.effects.is_empty(), "effects"),
            (!track.markers.is_empty(), "markers"),
        ] {
            if said {
                self.say(Unread::Own { what, of: crate::error::copied(&track.name)? })?;
            }
        }
        let id = TrackId(self.id()?);
        let step = kind.step(clock);
        let mut items: Vec<Item> = Vec::new();
        let mut opens: Option<(Transition, usize)> = None;
        // The child the last clip read came from: a transition after it is its own only right after it.
        let mut last_clip: Option<usize> = None;
        let children = &track.children;
        for (n, child) in children.iter().enumerate() {
            self.step(1);
            let schema = child.schema.as_str();
            if schema.starts_with("Transition.") {
                let turn = self.transition(child, clock, step)?;
                let next = children
                    .get(n + 1)
                    .is_some_and(|it| it.schema.starts_with("Clip.") || it.schema.starts_with("Stack."));
                let after = n.checked_sub(1).is_some_and(|before| last_clip == Some(before));
                match items.last_mut() {
                    _ if next => opens = Some((turn, n + 1)),
                    // Only the transition right after a clip can close it, so it closes nothing yet.
                    Some(Item::Clip(clip)) if after => Arc::make_mut(clip).closes = Some(turn),
                    _ => self.say(Unread::Unattached(crate::error::copied(&child.name)?))?,
                }
                continue;
            }
            self.json.charge(3 * size_of::<Item>() + 3 * size_of::<u64>())?;
            let made = if schema.starts_with("Clip.") || schema.starts_with("Stack.") {
                self.clip(child, clock, kind, step, depth)?
            } else {
                if schema.starts_with("Gap.") {
                    for (said, what) in [(!child.effects.is_empty(), "effects"), (!child.markers.is_empty(), "markers")]
                    {
                        if said {
                            self.say(Unread::Own { what, of: crate::error::copied(&child.name)? })?;
                        }
                    }
                } else {
                    self.say(Unread::Schema(crate::error::copied(&child.schema)?))?;
                }
                match child.source_range {
                    Some(range) => {
                        let seconds = self.seconds(&range.duration)?;
                        Err(Some(self.ticks(seconds, clock, step, "A length")?))
                    }
                    None => Err(None),
                }
            };
            // A transition goes with the clip it leads into, or with nothing where that clip is not read.
            let turn = opens.take().filter(|(_, into)| *into == n).map(|it| it.0);
            match made {
                Ok(mut clip) => {
                    clip.opens = turn;
                    items.try_reserve(1)?;
                    items.push(clip.into());
                    last_clip = Some(n);
                }
                Err(gap) => {
                    if turn.is_some() {
                        self.say(Unread::Transition(crate::error::copied(&child.name)?))?;
                    }
                    if let Some(length) = gap.filter(|it| *it > 0) {
                        items.try_reserve(1)?;
                        items.push(Item::Gap(length));
                    }
                }
            }
        }
        // The track itself, its name, its place in the checks, the copy its items are tidied into, and its runs: all
        // before they are made.
        self.json.keeps::<Track>(SHARED)?;
        self.json.name(track.name.len())?;
        self.json.charge(TRACKED + Items::cost(items.len()))?;
        if !items.is_empty() {
            self.json.block(0)?;
        }
        let items = Items::new(items).map_err(ReadError::Timeline)?;
        let enabled = track.enabled.unwrap_or(true);
        let made = Track { id, name: track.name.as_str().into(), kind, enabled, locked: false, in_step: true, items };
        Ok(Arc::new(made))
    }

    fn transition(&mut self, it: &Thing, clock: Clock, step: i64) -> Result<Transition, ReadError> {
        let ticks = |me: &mut Self, time: &Option<Time>| match time {
            Some(time) => {
                let seconds = me.seconds(time)?;
                me.ticks(seconds, clock, step, "A transition's length")
            }
            None => Ok(0),
        };
        let (before, after) = (ticks(self, &it.in_offset)?, ticks(self, &it.out_offset)?);
        // The type decides a dissolve, whatever it is named; any other is known by its name, else by its type.
        let handle = match (it.name.as_str(), it.transition_type.as_str()) {
            (name, "SMPTE_Dissolve") => {
                if !name.is_empty() && name != DISSOLVE {
                    self.say(Unread::DissolveName(crate::error::copied(name)?))?;
                }
                DISSOLVE
            }
            ("", kind) => kind,
            (name, _) => name,
        };
        self.json.keeps::<Transition>(0)?;
        self.json.name(handle.len())?;
        Ok(Transition::new(handle, before, after))
    }

    /// Its speed, from the time warps among its effects, and the effects that are no time warp.
    fn speed(&mut self, it: &Thing) -> Result<(Rate, Vec<Effect>), ReadError> {
        let (mut speed, mut effects) = (Q { num: 1, den: 1 }, Vec::new());
        let slow = || ReadError::Corrupt { format: FORMAT, what: "a speed is no fraction that can be held" };
        for effect in &it.effects {
            self.step(1);
            match effect.schema.as_str() {
                schema if schema.starts_with("LinearTimeWarp.") || schema.starts_with("FreezeFrame.") => {
                    if effect.enabled == Some(false) {
                        self.say(Unread::WarpOff(crate::error::copied(&it.name)?))?;
                        continue;
                    }
                    let scalar = effect.time_scalar.unwrap_or(if schema.starts_with("Freeze") { 0.0 } else { 1.0 });
                    let (num, den) = nearest(scalar, i128::from(limits::SPEED_DENOMINATOR))
                        .filter(|&it| scalar == 0.0 || is(scalar, it))
                        .ok_or_else(slow)?;
                    speed = Q::new(num, den).and_then(|it| speed.times(it)).ok_or_else(slow)?;
                }
                schema if schema.starts_with("Effect.") => {
                    self.json.charge(size_of::<Effect>())?;
                    self.json.name(effect.effect_name.len())?;
                    let id = EffectId(self.id()?);
                    let made =
                        Effect { id, enabled: effect.enabled.unwrap_or(true), ..Effect::new(&effect.effect_name) };
                    effects.try_reserve(1)?;
                    effects.push(made);
                }
                schema => self.say(Unread::Schema(crate::error::copied(schema)?))?,
            }
        }
        let (num, den) = (i64::try_from(speed.num).map_err(|_| slow())?, i64::try_from(speed.den).map_err(|_| slow())?);
        Ok((Rate::new(num, den), effects))
    }

    /// A clip of a media or of a nested stack; a gap where it shows nothing read and says a length; else nothing.
    fn clip(&mut self, it: &Thing, clock: Clock, kind: Kind, step: i64, depth: usize) -> Result<Made, ReadError> {
        self.json.keeps::<Clip>(SHARED)?;
        self.json.name(it.name.len())?;
        self.json.charge(CHECKED)?;
        let (speed, effects) = self.speed(it)?;
        let said = match it.source_range {
            Some(range) => {
                let length = self.seconds(&range.duration)?;
                Some((self.seconds(&range.start)?, self.ticks(length, clock, step, "A length")?))
            }
            None => None,
        };
        let not_read = |me: &mut Self| -> Result<Made, ReadError> {
            me.say(Unread::NoSource { clip: crate::error::copied(&it.name)?, gap: said.is_some() })?;
            Ok(Err(said.map(|(_, length)| length)))
        };
        let (source, first, at, length) = if it.schema.starts_with("Stack.") {
            let rate = match it.meta.rate.as_deref().and_then(fraction) {
                Some(rate) => rate,
                None => {
                    self.say(Unread::Guessed("a nested sequence's frame rate"))?;
                    clock.rate()
                }
            };
            let inner = self.clock(rate, it.meta.samples.or(Some(clock.samples())))?;
            let name = it.meta.sequence.as_deref().unwrap_or(&it.name);
            let id = self.sequence(name, it, inner, depth + 1)?;
            self.label(id, rate, &it.meta, it.meta.first.unwrap_or(0))?;
            let (at, length) = match said {
                Some(said) => said,
                None => {
                    // The whole of the stack: as long as its longest track.
                    // The stack's sequence was made last of all so far: looked for from the end, it is the first.
                    let mut looked = 0;
                    let made = self.parts.sequences.iter().rev().find(|it| {
                        looked += 1;
                        it.id == id
                    });
                    self.step(looked);
                    let ticks = made.and_then(|it| it.tracks.iter().map(|it| it.items.length()).max()).unwrap_or(0);
                    let seconds = Q::new(ticks.into(), inner.hz().into()).ok_or_else(|| self.past())?;
                    (Q::ZERO, self.ticks(seconds, clock, step, "A nested sequence's length")?)
                }
            };
            (Source::Sequence(id), Q::ZERO, at, length)
        } else {
            // One reference is shown; the others a clip has, and an active key it does not have, are said.
            if it.references.len() > 1 {
                self.say(Unread::References {
                    clip: crate::error::copied(&it.name)?,
                    more: it.references.len() as u64 - 1,
                })?;
            }
            if !it.active.is_empty()
                && !it.references.is_empty()
                && !it.references.iter().any(|(key, _)| *key == it.active)
            {
                self.say(Unread::Active {
                    clip: crate::error::copied(&it.name)?,
                    key: crate::error::copied(&it.active)?,
                })?;
            }
            let Some(reference) = reference(it) else { return not_read(self) };
            if kind == Kind::Sound && self.in_frames(reference, it)? {
                self.say(Unread::Frames(crate::error::copied(&it.name)?))?;
                return Ok(Err(said.map(|(_, length)| length)));
            }
            let Some((id, first)) = self.media_of(reference, kind, it)? else { return not_read(self) };
            let (at, length) = match (said, reference.available_range) {
                (Some(said), _) => said,
                // The whole of the media, as its reference says it.
                (None, Some(whole)) => {
                    let length = self.seconds(&whole.duration)?;
                    (self.seconds(&whole.start)?, self.ticks(length, clock, step, "A length")?)
                }
                (None, None) => return not_read(self),
            };
            (Source::Media(id), first, at, length)
        };
        let start = at.minus(first).ok_or_else(|| self.past())?;
        let instant = |q: Q| match (i64::try_from(q.num), i64::try_from(q.den)) {
            (Ok(num), Ok(den)) => Some(RationalTime::new(num, den)),
            _ => None,
        };
        let start =
            instant(start).ok_or_else(|| self.corrupt("where a clip starts in its source is past any there may be"))?;
        let mut markers = Vec::new();
        if !it.markers.is_empty() {
            if speed.num() == speed.den() && matches!(source, Source::Media(_)) {
                // Its markers are in its source's time, as the clip's range is, counted from where its range is.
                let zero = Q::new(start.value().into(), start.rate().into()).ok_or_else(|| self.past())?;
                let from = zero.plus(first).ok_or_else(|| self.past())?;
                for marker in &it.markers {
                    self.step(1);
                    markers.try_reserve(1)?;
                    markers.push(self.marker(marker, clock, from)?);
                }
            } else {
                self.say(Unread::ClipMarkers(crate::error::copied(&it.name)?))?;
            }
        }
        let id = ClipId(self.id()?);
        // Its effects and its markers, each kept in a shared list of their own, an empty one too.
        self.json.block(effects.len() * size_of::<Effect>() + SHARED)?;
        self.json.block(SHARED)?;
        Ok(Ok(Clip {
            id,
            name: it.name.as_str().into(),
            enabled: it.enabled.unwrap_or(true),
            speed: Speed::Constant(speed),
            effects: effects.into(),
            markers: sorted(markers),
            ..Clip::new(source, start, length)
        }))
    }

    /// A marker, its place taken from `from` seconds.
    fn marker(&mut self, it: &Thing, clock: Clock, from: Q) -> Result<Marker, ReadError> {
        let range = it.marked_range.unwrap_or_default();
        let at = self.seconds(&range.start)?.minus(from).ok_or_else(|| self.past())?;
        let at = self.ticks(at, clock, 1, "A marker")?;
        let length = if range.duration.rate > 0.0 {
            let seconds = self.seconds(&range.duration)?;
            self.ticks(seconds, clock, 1, "A marker's length")?
        } else {
            0
        };
        self.json.charge(2 * size_of::<Marker>())?;
        for len in [it.name.len(), it.comment.len(), it.color.len()] {
            self.json.name(len)?;
        }
        let id = MarkerId(self.id()?);
        let colour = it.color.as_str();
        Ok(Marker { id, length, note: it.comment.as_str().into(), colour: colour.into(), ..Marker::new(at, &it.name) })
    }
}

/// A rate as the float it is written as.
fn value(rate: FrameRate) -> f64 {
    rate.num() as f64 / rate.den() as f64
}

/// The reference a clip shows: its active one, or its only one.
fn reference(clip: &Thing) -> Option<&Thing> {
    let found = clip.references.iter().find(|(key, _)| *key == clip.active).or(clip.references.first());
    found
        .map(|(_, it)| it)
        .or(clip.reference.as_deref())
        .filter(|it| it.schema.starts_with("ExternalReference.") || it.schema.starts_with("MissingReference."))
}

fn sorted(mut markers: Vec<Marker>) -> Arc<[Marker]> {
    markers.sort_by_key(|it| (it.at, it.id));
    markers.into()
}
