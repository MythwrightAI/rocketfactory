//! A sequence given another frame rate, or another sample rate, after it was cut.
//!
//! **What is on screen at a moment stays, and the cuts move.** Each cut goes to the first frame of the new rate that
//! starts at or after it (the first tick, on a track of sound). So every new frame shows what the old sequence
//! showed at the moment it starts, no cut moves as far as one new frame, and none drifts, since each is moved from
//! where it was and not from where the one before it came to.

use std::sync::Arc;

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::Rate;

use crate::keys::TOO_FAR;
use crate::speed::moved;
use crate::transition::{kept, without};
use crate::{
    Clip, ClipId, Clock, Edge, Item, Items, Key, Keys, Kind, Ramp, Sequence, SequenceId, Speed, SpeedKey, Timecode,
    Timeline, TimelineError, Transition, limits, marker,
};

/// How far a clip's cuts moved, in seconds later; below zero where its end came earlier for want of source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    /// The clip.
    pub clip: ClipId,
    /// Its start.
    pub start: RationalTime,
    /// Its end.
    pub end: RationalTime,
}

/// What another clock did to a sequence, to be said before it is taken.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reclocked {
    /// The clips a cut of which fell between two frames of the new rate, or two ticks of its clock.
    pub moved: Vec<Moved>,
    /// The clips that were on screen at the start of no frame of the new rate, so are gone.
    pub gone: Vec<ClipId>,
    /// The clips whose ramp has a speed, or whose effects have a key, at a place the new clock has no tick for, so moved by
    /// less than a tick.
    pub bent: Vec<ClipId>,
    /// The clips whose ramp lost a speed, or an effect of which lost a key: there were more of them close together than the
    /// new clock has ticks, and each that had none took the place of the one before it. That one was less than two ticks
    /// from the one before it.
    pub lost: Vec<ClipId>,
    /// The transitions taken away: the clip that kept each, and at which edge. One is, where what was beside its clip is
    /// gone, where it has no whole frame left, or where its cut no longer has the room for it.
    pub transitions: Vec<(ClipId, Edge)>,
}

/// The most frames a clip's end is taken back by for want of source, one at a time, before the change is refused.
const TAKEN_BACK: i64 = 10_000;

impl Timeline {
    /// This timeline with sequence `id` on another clock, and what that did to its clips. Its first frame keeps its
    /// label: the same one where the frame rate is the same, and at another the same hours, minutes and seconds, and as
    /// far into the second. Labels stay drop-frame where the new rate has them.
    ///
    /// Clips that show the sequence are not touched: they ask it for its frame at a moment, whatever its rate.
    ///
    /// # Errors
    ///
    /// [`TimelineError::NoSuchSequence`]; [`TimelineError::SourceInstant`] where a clip's start cannot be written
    /// exactly for the new clock; [`TimelineError::Length`] where the sequence, a marker, or the
    /// number of its first frame, is too long for it.
    pub fn with_clock(&self, id: SequenceId, clock: Clock) -> Result<(Self, Reclocked), TimelineError> {
        let old = self.sequence(id).ok_or(TimelineError::NoSuchSequence(id))?;
        let (mut new, mut said) = (old.clone(), Reclocked::default());
        new.clock = clock;
        if clock.rate() != old.clock.rate() {
            let dropping = Timecode::dropping(clock.rate()).ok().filter(|_| old.timecode.drops());
            new.timecode = dropping.unwrap_or_else(|| Timecode::of(clock.rate()));
            new.first = old.timecode.carried(old.first, new.timecode);
            if new.first.saturating_abs() > limits::TICKS {
                return Err(TimelineError::Length);
            }
        }
        let turn = Turn { timeline: self, old, new: clock, kind: Kind::Pictures };
        let cut = |at| turn.cut(at).unwrap_or(i64::MAX);
        if let Some(markers) = marker::moved(&old.markers, cut, cut) {
            new.markers = marker::sorted(markers, true)?;
        }
        for track in &mut new.tracks {
            let turn = Turn { timeline: self, old, new: clock, kind: track.kind };
            let items = turn.items(&track.items, &mut said)?;
            Arc::make_mut(track).items = items;
        }
        let mut timeline = self.clone();
        timeline.put(new);
        Ok((timeline, said))
    }
}

struct Turn<'a> {
    timeline: &'a Timeline,
    old: &'a Sequence,
    new: Clock,
    kind: Kind,
}

/// A clip on another clock, whether a speed of its ramp or a key moved by part of a tick, and whether one was lost.
struct Turned {
    clip: Clip,
    bent: bool,
    lost: bool,
}

/// Keys on another clock, whether one of them moved by part of a tick, and whether one was lost.
struct Keyed<K> {
    keys: Vec<K>,
    bent: bool,
    lost: bool,
}

impl Turn<'_> {
    fn items(&self, items: &Items, said: &mut Reclocked) -> Result<Items, TimelineError> {
        let mut laid = Vec::new();
        for (start, item) in items.iter() {
            let end = start + item.length();
            let (from, to) = (self.cut(start)?, self.cut(end)?);
            let Item::Clip(clip) = item else {
                if to > from {
                    laid.push(Item::Gap(to - from));
                }
                continue;
            };
            if to == from {
                said.gone.push(clip.id);
                continue;
            }
            let Turned { clip: changed, bent, lost } = self.clip(clip, start, from, to - from)?;
            if bent {
                said.bent.push(clip.id);
            }
            if lost {
                said.lost.push(clip.id);
            }
            let short = to - from - changed.length;
            let later = |old, new| self.new.time(new).minus(self.old.clock.time(old));
            let cuts = Moved { clip: clip.id, start: later(start, from), end: later(end, to - short) };
            if cuts.start != RationalTime::ZERO || cuts.end != RationalTime::ZERO {
                said.moved.push(cuts);
            }
            laid.push(changed.into());
            if short > 0 {
                laid.push(Item::Gap(short));
            }
        }
        self.turns(items, Items::new(laid)?, said)
    }

    /// The transitions of the old list on the new one: each as many whole frames as it has, at the cut it was at.
    fn turns(&self, old: &Items, mut new: Items, said: &mut Reclocked) -> Result<Items, TimelineError> {
        if !old.turns() {
            return Ok(new);
        }
        let place = (self.new, self.kind);
        let step = self.kind.step(self.new);
        let beside = |items: &Items, index: usize, edge: Edge| {
            let index = if edge == Edge::Start { index.checked_sub(1) } else { Some(index + 1) };
            index.and_then(|it| items.item(it)).and_then(Item::clip).map(|it| it.id)
        };
        // Every one is put on the new clock before any is held to its room, since that is what the next one leaves.
        let mut items: Vec<Item> = Vec::with_capacity(new.len());
        for (index, (_, item)) in new.iter().enumerate() {
            let Item::Clip(clip) = item else {
                items.push(item.clone());
                continue;
            };
            let mut clip = Clip::clone(clip);
            for edge in [Edge::Start, Edge::End] {
                let Some(turn) = kept(&clip, edge).cloned() else { continue };
                let whole = |ticks| self.tick(ticks).map(|it| it.0 / step * step);
                let turn = Transition { before: whole(turn.before)?, after: whole(turn.after)?, ..turn };
                let same = old.find(clip.id).is_some_and(|it| beside(old, it, edge) == beside(&new, index, edge));
                let turn = Some(turn).filter(|turn| same && turn.length() > 0);
                if turn.is_none() {
                    said.transitions.push((clip.id, edge));
                }
                *(if edge == Edge::Start { &mut clip.opens } else { &mut clip.closes }) = turn;
            }
            items.push(clip.into());
        }
        new = Items::new(items)?;
        for index in 0..new.len() {
            for edge in [Edge::Start, Edge::End] {
                let Some(clip) = new.item(index).and_then(Item::clip).cloned() else { continue };
                match self.timeline.check_transition(place, &new, index, edge) {
                    Ok(()) => {}
                    Err(TimelineError::TransitionRoom { .. }) => {
                        said.transitions.push((clip.id, edge));
                        new = new.splice(index..index + 1, vec![without(&clip, edge).into()])?;
                    }
                    Err(why) => return Err(why),
                }
            }
        }
        Ok(new)
    }

    /// Where a cut at `ticks` of the old clock goes: the first frame, or tick, at or after it.
    fn cut(&self, ticks: i64) -> Result<i64, TimelineError> {
        let step = self.kind.step(self.new);
        let (whole, part) = (i128::from(ticks) * i128::from(self.new.hz()), self.part(step));
        let n = whole.div_euclid(part) + i128::from(whole.rem_euclid(part) != 0);
        i64::try_from(n * i128::from(step)).map_err(|_| TimelineError::Length)
    }

    /// `step` ticks of the new clock, over the product of both rates.
    fn part(&self, step: i64) -> i128 {
        i128::from(self.old.clock.hz()) * i128::from(step)
    }

    /// `ticks` of the old clock on the new one, at or before, and whether it is whole there.
    fn tick(&self, ticks: i64) -> Result<(i64, bool), TimelineError> {
        let whole = i128::from(ticks) * i128::from(self.new.hz());
        let tick = i64::try_from(whole.div_euclid(self.part(1))).map_err(|_| TimelineError::Length)?;
        Ok((tick, whole.rem_euclid(self.part(1)) == 0))
    }

    /// The keys of one thing that changes along a clip whose zero is at `zero` of the old clock, in order, each put by
    /// `put` at its place from the clip's zero on the new clock.
    ///
    /// A key goes to the tick it is on. One between two goes to the first after the key before it: the tick before it, or
    /// the tick after it where that one is taken. So it moves by less than a tick, and no two come to one while there is
    /// another for them: a rise that ends in a drop keeps both, and all that was risen through. Where neither is left it
    /// takes the place of the key before it, which is lost. That key was less than two ticks from the one before it, so
    /// nothing longer is ever lost with it.
    fn keys<K>(
        &self,
        zero: i64,
        keys: &[K],
        at: impl Fn(&K) -> i64,
        put: impl Fn(&K, i64) -> K,
    ) -> Result<Keyed<K>, TimelineError> {
        let new_zero = self.tick(zero)?.0;
        let mut now = Keyed { keys: Vec::with_capacity(keys.len()), bent: false, lost: false };
        let mut last = None;
        for key in keys {
            let (before, whole) = self.tick(zero.saturating_add(at(key)))?;
            let free = last.map_or(before, |last: i64| before.max(last + 1));
            let after = before + i64::from(!whole);
            if free > after {
                now.keys.pop();
                now.lost = true;
            }
            let place = free.min(after);
            now.keys.push(put(key, place - new_zero));
            now.bent |= !whole;
            last = Some(place);
        }
        Ok(now)
    }

    /// `clip`, which started at `start` of the old clock, from `from` of the new for `length`: at every moment it
    /// shows what it did. Shortened where the old rate never asked for the frames past its source's end.
    fn clip(&self, clip: &Clip, start: i64, from: i64, length: i64) -> Result<Turned, TimelineError> {
        let zero = start - clip.head;
        let new_zero = self.tick(zero)?.0;
        let (mut bent, mut lost) = (false, false);
        let (speed, first) = match &clip.speed {
            Speed::Constant(rate) => (clip.speed.clone(), *rate),
            Speed::Ramp(ramp) => {
                let put = self.keys(zero, ramp.keys(), |key| key.at, |key, at| SpeedKey { at, ..*key })?;
                (bent, lost) = (put.bent, put.lost);
                let first = Rate::new(ramp.keys()[0].speed.into(), 1000);
                (Speed::Ramp(Ramp::new(&put.keys)?), first)
            }
        };
        // The new zero is less than a tick before the old one, so the source is that much earlier there.
        let (hz, new_hz) = (i128::from(self.old.clock.hz()), i128::from(self.new.hz()));
        let before = i128::from(zero) * new_hz - i128::from(new_zero) * hz;
        let start = moved(clip.start, -before * i128::from(first.num()), hz * new_hz * i128::from(first.den()))
            .ok_or(TimelineError::SourceInstant)?;
        let sent = |at: i64| self.tick(at).map_or(i64::MAX, |it| it.0);
        let markers = marker::moved(&clip.markers, sent, sent);
        // Two may come to one tick, where the one with the lower id goes first whichever did before.
        let markers = markers.map_or_else(|| Ok(Arc::clone(&clip.markers)), |it| marker::sorted(it, false))?;
        let mut sent_on = |keys: &Keys| {
            let put = self.keys(zero, keys.all(), |key| key.at, |key, at| Key { at, ..key.clone() });
            // A place there is no number for is past the most there may be too.
            let put = put.map_err(|_| TimelineError::Keys(TOO_FAR))?;
            (bent, lost) = (bent || put.bent, lost || put.lost);
            Keys::new(&put.keys)
        };
        let effects = clip.effects.iter().map(|it| it.moved(&mut sent_on)).collect::<Result<_, _>>()?;
        let mut changed = Clip { start, speed, effects, head: from - new_zero, length, markers, ..clip.clone() };
        let step = self.kind.step(self.new);
        for _ in 0..TAKEN_BACK {
            match self.timeline.check_clip(self.new, self.kind, &changed) {
                Err(TimelineError::PastSource { .. }) if changed.length > step => changed.length -= step,
                result => return result.map(|()| Turned { clip: changed, bent, lost }),
            }
        }
        self.timeline.check_clip(self.new, self.kind, &changed).map(|()| Turned { clip: changed, bent, lost })
    }
}
