//! The edits that cut, trim and move clips, each made of splices and a shift.

use std::sync::Arc;

use rocketfactory_core::RationalTime;

use crate::clip::About;
use crate::speed::moved;
use crate::{Clip, ClipId, Edge, Item, Kind, Speed, TimelineError, TrackId, Transition, limits};

use super::Done;
use super::work::{Member, Piece, Work};

impl Work<'_> {
    /// Lays each clip at `at`, over what is there.
    pub(super) fn lay(&mut self, at: i64, clips: &[(TrackId, Clip)]) -> Done {
        for (id, clip) in clips {
            let track = self.track(*id)?;
            let mut clip = clip.clone();
            // One with no id yet is nowhere, and is not looked for.
            let elsewhere = |id| self.timeline.find(id).is_some_and(|it| it.0.id != self.sequence.id);
            if clip.id != ClipId(0) && (self.find(clip.id).is_some() || elsewhere(clip.id)) {
                return Err(TimelineError::ClipTwice(clip.id));
            }
            self.timeline.settle(&mut clip)?;
            let (id, link, length) = (clip.id, clip.link, clip.length);
            let item = self.checked(track, clip)?;
            if at > limits::TICKS {
                return Err(TimelineError::Length);
            }
            self.replace(track, (at, at + length), vec![item])?;
            if link.is_some_and(|link| self.items(track).linked(link).count() > 1) {
                return Err(TimelineError::LinkedOnOneTrack(self.sequence.tracks[track].id));
            }
            self.said.clips.push(id);
        }
        self.relink()
    }

    pub(super) fn insert(&mut self, at: i64, clips: &[(TrackId, Clip)]) -> Done {
        let named = clips.iter().map(|(id, _)| self.track(*id)).collect::<Result<Vec<_>, _>>()?;
        let mut tracks =
            if named.iter().any(|&it| self.sequence.tracks[it].in_step) { self.in_step() } else { Vec::new() };
        tracks.extend(named);
        tracks.sort_unstable();
        tracks.dedup();
        let length = clips.iter().map(|(_, clip)| clip.length).max().unwrap_or(0);
        if !(1..=limits::TICKS).contains(&length) {
            return if clips.is_empty() { Ok(()) } else { Err(TimelineError::Length) };
        }
        // Sound may end part way through a frame, and pictures open by whole ones.
        let frame = self.sequence.clock.frame();
        let pictures = tracks.iter().any(|&it| self.sequence.tracks[it].kind == Kind::Pictures);
        let open = if pictures { (length + frame - 1) / frame * frame } else { length };
        if at < 0 {
            return Err(TimelineError::NoSuchPlace);
        }
        for &track in &tracks {
            if at < self.items(track).length() {
                self.replace(track, (at, at), Vec::new())?;
            }
        }
        self.relink()?;
        // On a track a clip is laid on, what comes before the place cannot move over it.
        let mut moves = self.moves_at(at, &tracks);
        let fixed: Vec<usize> = clips.iter().map(|(id, _)| self.track(*id)).collect::<Result<_, _>>()?;
        self.pull(&mut moves, &tracks, &fixed, None)?;
        self.shift(&moves, open)?;
        if clips.iter().any(|(id, _)| self.sequence.track(*id).is_some_and(|it| it.in_step)) {
            self.came(at, open, false)?;
        }
        self.lay(at, clips)
    }

    pub(super) fn extract(&mut self, from: i64, to: i64) -> Done {
        if from < 0 || to < from {
            return Err(TimelineError::NoSuchPlace);
        }
        if to > limits::TICKS {
            return Err(TimelineError::Length);
        }
        let tracks = self.in_step();
        for &track in &tracks {
            // A clip the range takes one end of is cut as one it falls inside is: what it was linked with on the other
            // side of the range comes nearer, and it does not.
            for (at, ends) in [(from, true), (to, false)] {
                let Some((_, start, item)) = self.items(track).at(at) else { continue };
                let Some((id, link)) = item.clip().and_then(|it| Some((it.id, it.link?))) else { continue };
                let one = if ends { start < from && start + item.length() <= to } else { start >= from && start < to };
                if one {
                    let (before, after) = if ends { (Some(id), None) } else { (None, Some(id)) };
                    self.pieces.push(Piece { link, place: from, before, after });
                }
            }
            self.replace(track, (from, to), vec![Item::Gap(to - from)])?;
        }
        self.relink()?;
        let mut moves = self.moves_at(to, &tracks);
        self.pull(&mut moves, &tracks, &[], None)?;
        self.shift(&moves, from - to)?;
        self.taken(from, to)
    }

    pub(super) fn remove(&mut self, members: &[Member], close: bool) -> Done {
        for it in members {
            self.splice(it.track, it.index..it.index + 1, vec![Item::Gap(it.clip.length)])?;
            self.said.gone.push(it.id);
        }
        if !close {
            return Ok(());
        }
        // By one length on every track, so that what was in step before it stays so after.
        let first = &members[0];
        let tracks = self.moved_by(members);
        let mut moves = self.moves_at(first.end(), &tracks);
        self.pull(&mut moves, &tracks, &[], None)?;
        self.shift(&moves, -first.clip.length)?;
        if self.any_in_step(members) {
            self.taken(first.start, first.end())?;
        }
        Ok(())
    }

    /// A clip with one edge moved later by `by`, in its source and in its own time alike.
    pub(super) fn edged(&self, track: usize, clip: &Clip, edge: Edge, by: i64) -> Result<Item, TimelineError> {
        self.whole(track, by)?;
        let (head, length) = match edge {
            Edge::Start => (clip.head + by, clip.length - by),
            Edge::End => (clip.head, clip.length + by),
        };
        if length < 1 {
            return Err(TimelineError::TooShort { clip: clip.id, length: clip.length, by: clip.length - length });
        }
        self.checked(track, clip.clone().trimmed(head, length))
    }

    /// What is beside a place in the list, at an edge of it.
    pub(super) fn beside(&self, it: &Member, edge: Edge) -> Option<(usize, Item)> {
        let place = match edge {
            Edge::Start => it.index.checked_sub(1)?,
            Edge::End => it.index + 1,
        };
        Some((place, self.items(it.track).nth(place)?.1.clone()))
    }

    /// The refusal of an edge that has `room` to move and was asked `asked`.
    pub(super) fn no_room(&self, it: &Member, edge: Edge, room: i64, asked: i64) -> TimelineError {
        let past = usize::from(room > 0);
        let way = match edge {
            Edge::Start => it.index.checked_sub(1 + past),
            Edge::End => Some(it.index + 1 + past),
        };
        TimelineError::NoRoom(vec![self.tight(it.track, room, asked, way, Vec::new())])
    }

    pub(super) fn trim(&mut self, it: &Member, edge: Edge, by: i64) -> Done {
        let clip = self.edged(it.track, &it.clip, edge, by)?;
        let grows = if edge == Edge::End { by } else { -by };
        let beside = self.beside(it, edge);
        // Past the last clip there is nothing in the way; before the sequence's start there is nowhere.
        let endless = beside.is_none() && edge == Edge::End;
        let room = match &beside {
            Some((_, Item::Gap(ticks))) => *ticks,
            _ => 0,
        };
        if grows > room && !endless {
            return Err(self.no_room(it, edge, room, grows));
        }
        let (mut from, mut to) = (it.index, it.index + 1);
        if room > 0 {
            (from, to) = if edge == Edge::End { (from, to + 1) } else { (from - 1, to) };
        }
        let mut put = vec![clip];
        if room - grows > 0 && !endless {
            put.insert(usize::from(edge == Edge::End), Item::Gap(room - grows));
        }
        self.splice(it.track, from..to, put)
    }

    pub(super) fn ripple(&mut self, members: &[Member], edge: Edge, by: i64, alone: bool) -> Done {
        members.iter().try_for_each(|it| self.whole(it.track, by))?;
        // What went, or where what came is put in: from the clip's start, or up to its end. What starts in what went, on
        // another track, stays.
        let first = &members[0];
        let (place, later) = match edge {
            Edge::End => (first.end(), by),
            Edge::Start => (first.start + by.max(0), -by),
        };
        self.longer(members, (place, later), alone, |work, it| work.edged(it.track, &it.clip, edge, by))
    }

    /// Puts a clip longer or shorter by `later` in the place of each of `members`, and moves what follows with it: what
    /// starts at or after `place`, on the tracks that move, and the sequence's markers.
    pub(super) fn longer(
        &mut self,
        members: &[Member],
        (place, later): (i64, i64),
        alone: bool,
        mut change: impl FnMut(&mut Self, &Member) -> Result<Item, TimelineError>,
    ) -> Done {
        let tracks = self.moved_by(members);
        let own: Vec<usize> = members.iter().map(|it| it.track).collect();
        let mut moves = self.moves_at(place.min(limits::TICKS), &tracks);
        for it in members {
            // Its own track moves by the clip's being longer or shorter, from the clip after it.
            moves[it.track] = Some(it.index + 1);
        }
        if later != 0 {
            let parted = if alone { Some(members[0].id) } else { None };
            self.pull(&mut moves, &tracks, &own, parted)?;
        }
        for it in members {
            let clip = change(self, it)?;
            self.splice(it.track, it.index..it.index + 1, vec![clip])?;
            moves[it.track] = None;
        }
        self.shift(&moves, later)?;
        if self.any_in_step(members) {
            // What grew at its own end takes a range that ends there along; what came before a clip's start does not.
            let grew = place == members[0].end();
            if later > 0 { self.came(place, later, grew)? } else { self.taken(place + later, place)? }
        }
        Ok(())
    }

    /// `along` where the clip is rolled with another: then one with nothing after it is trimmed, as against a gap.
    pub(super) fn roll(&mut self, it: &Member, edge: Edge, by: i64, along: bool) -> Done {
        let Some((place, Item::Clip(beside))) = self.beside(it, edge) else {
            // Against a gap the cut moves over it, or leaves more of it.
            return match self.beside(it, edge) {
                Some(_) => self.trim(it, edge, by),
                None if along && edge == Edge::End => self.trim(it, edge, by),
                None => Err(TimelineError::NothingBeside(it.id)),
            };
        };
        let clip = self.edged(it.track, &it.clip, edge, by)?;
        let (from, put) = match edge {
            Edge::Start => (place, vec![self.edged(it.track, &beside, Edge::End, by)?, clip]),
            Edge::End => (it.index, vec![clip, self.edged(it.track, &beside, Edge::Start, by)?]),
        };
        self.splice(it.track, from..from + 2, put)
    }

    pub(super) fn slide(&mut self, it: &Member, by: i64) -> Done {
        self.whole(it.track, by)?;
        let (mut from, mut to) = (it.index, it.index + 1);
        let mut put = vec![Item::Clip(Arc::clone(&it.clip))];
        match self.beside(it, Edge::Start) {
            Some((_, Item::Clip(clip))) => put.insert(0, self.edged(it.track, &clip, Edge::End, by)?),
            before => {
                let room = before.as_ref().map_or(0, |(_, gap)| gap.length());
                if room + by < 0 {
                    return Err(self.no_room(it, Edge::Start, room, -by));
                }
                if room + by > 0 {
                    put.insert(0, Item::Gap(room + by));
                }
            }
        }
        from -= usize::from(it.index > 0);
        if let Some((_, after)) = self.beside(it, Edge::End) {
            to += 1;
            match after {
                Item::Clip(clip) => put.push(self.edged(it.track, &clip, Edge::Start, by)?),
                Item::Gap(room) if room < by => return Err(self.no_room(it, Edge::End, room, by)),
                Item::Gap(room) if room > by => put.push(Item::Gap(room - by)),
                Item::Gap(_) => {}
            }
        }
        self.splice(it.track, from..to, put)
    }

    pub(super) fn slip(&mut self, it: &Member, by: RationalTime) -> Done {
        let by = by.reduced();
        let start = moved(it.clip.start.reduced(), by.value().into(), by.rate().into());
        let clip = Clip { start: start.ok_or(TimelineError::SourceInstant)?, ..Clip::clone(&it.clip) };
        let clip = self.checked(it.track, clip)?;
        self.splice(it.track, it.index..it.index + 1, vec![clip])
    }

    /// Moves clips `by` ticks later, the one named to track `to`. What each kept of transitions is looked at with the
    /// rest: one shared with another clip was parted, and a fade goes along where nothing is beside it there.
    pub(super) fn travel(mut self, members: &[Member], named: ClipId, to: Option<TrackId>, by: i64) -> Done {
        let to = to.map(|id| self.track(id)).transpose()?;
        if let Some(it) = members.iter().filter(|it| by.saturating_add(it.start) < 0).min_by_key(|it| it.start) {
            let (asked, room) = (by.saturating_neg(), it.start);
            return Err(TimelineError::MovedBeforeStart { clip: it.id, asked, room });
        }
        // On the track of one it is linked with it would cover that one, or be covered, as far as both go together.
        if let Some(it) = members.iter().find(|it| it.id != named && Some(it.track) == to) {
            let track = self.sequence.tracks[it.track].id;
            let why = Box::new(TimelineError::LinkedOnOneTrack(track));
            return Err(TimelineError::NoMove { clip: named, track, why });
        }
        // All are lifted before any is laid, so that none lands on what is yet to go.
        for it in members {
            self.whole(it.track, by)?;
            self.splice(it.track, it.index..it.index + 1, vec![Item::Gap(it.clip.length)])?;
        }
        for it in members {
            let track = to.filter(|_| it.id == named).unwrap_or(it.track);
            let id = self.sequence.tracks[track].id;
            let refuse = |why| TimelineError::NoMove { clip: it.id, track: id, why: Box::new(why) };
            let item = self.checked(track, Clip::clone(&it.clip)).map_err(refuse)?;
            let at = it.start + by;
            self.replace(track, (at, at + it.clip.length), vec![item]).map_err(refuse)?;
            if it.clip.link.is_some_and(|link| self.items(track).linked(link).count() > 1) {
                return Err(refuse(TimelineError::LinkedOnOneTrack(id)));
            }
        }
        self.relink()?;
        self.finish()
    }

    pub(super) fn transition(&mut self, it: &Member, edge: Edge, to: Option<&Transition>) -> Done {
        // Between two clips a transition is kept by the later, whichever the edit named.
        let after = self.beside(it, Edge::End).and_then(|(_, item)| item.clip().cloned());
        let (keeper, edge) = match (edge, after) {
            (Edge::End, Some(next)) => (next.id, Edge::Start),
            _ => (it.id, edge),
        };
        self.asked = Some((keeper, edge));
        let to = to.cloned().map(Transition::tidy).transpose()?;
        self.change(keeper, |clip| match edge {
            Edge::Start => clip.opens = to,
            Edge::End => clip.closes = to,
        })
    }

    pub(super) fn speed(&mut self, members: &[Member], speed: &Speed, stretch: bool, alone: bool) -> Done {
        let first = &members[0];
        speed.check(first.clip.start)?;
        let long = if stretch { self.stretched(members, speed)? } else { first.clip.length };
        let later = long - first.clip.length;
        let mut about: Option<About> = None;
        self.longer(members, (first.end(), later), alone, |work, it| {
            let own = work.timeline.own_rate(work.sequence.tracks[it.track].kind, it.clip.source)?;
            let clock = work.sequence.clock;
            // The first is changed about its own head, or its end, and the others about the same moment.
            let (clip, rounded) = match &about {
                Some(about) => it.clip.follows(clock, it.start, speed, about)?,
                None => {
                    let (clip, its) = it.clip.leads(clock, it.start, speed, own)?;
                    let rounded = its.was_put();
                    about = Some(its);
                    (clip, rounded)
                }
            };
            if rounded {
                work.said.rounded.push(it.id);
            }
            work.checked(it.track, Clip { length: it.clip.length + later, ..clip })
        })
    }

    /// How long clips of one length are at another speed, for the same stretch of their source.
    pub(super) fn stretched(&self, members: &[Member], speed: &Speed) -> Result<i64, TimelineError> {
        let first = &members[0];
        let alike = |it: &&Member| (it.start, it.clip.length) == (first.start, first.clip.length);
        if let Some(it) = members.iter().find(|it| !alike(it)) {
            return Err(TimelineError::Unalike(it.id));
        }
        let (old, new) = match (&first.clip.speed, speed) {
            (Speed::Constant(old), Speed::Constant(new)) if !old.is_freeze() && !new.is_freeze() => (old, new),
            _ => return Err(TimelineError::NoOneLength(first.id)),
        };
        let pictures = members.iter().any(|it| self.sequence.tracks[it.track].kind == Kind::Pictures);
        let step = if pictures { self.sequence.clock.frame() } else { 1 };
        let over = i128::from(first.clip.length) * i128::from(old.num().abs()) * i128::from(new.den());
        let ticks = i64::try_from(over / (i128::from(new.num().abs()) * i128::from(old.den())));
        // Down to whole frames, so it never asks for more of its source than it showed; one at the least.
        Ok((ticks.map_err(|_| TimelineError::Length)? / step * step).max(step))
    }

    pub(super) fn split(&mut self, members: &[Member], named: ClipId, at: i64) -> Done {
        for it in members {
            if at > it.start && at < it.end() {
                self.replace(it.track, (at, at), Vec::new())?;
            } else if it.id == named {
                return Err(TimelineError::NotWithin(it.id));
            }
        }
        self.relink()
    }
}
