//! How each edit is made. A timeline here is a copy its caller drops where an edit is refused, so nothing is put back.

use std::sync::Arc;

use rocketfactory_core::RationalTime;

use crate::media::check_text;
use crate::speed::moved;
use crate::{
    Clip, ClipId, Edge, Edit, Item, Items, Kind, LinkId, Said, Sequence, SequenceId, Source, Tight, Timeline,
    TimelineError, Track, TrackChange, TrackId, limits,
};

type Done = Result<(), TimelineError>;

impl Timeline {
    /// Makes `edit`, adding to `said`.
    pub(crate) fn apply(&mut self, edit: &Edit, said: &mut Said) -> Done {
        match edit {
            Edit::AddMedia(media) => said.media.push(self.add_media(media.clone())?),
            Edit::AddSequence { name, clock } => said.sequences.push(self.add_sequence(name, *clock)?),
            Edit::AddTrack { sequence, kind, name } => said.tracks.push(self.add_track(*sequence, *kind, name)?),
            Edit::SetClock { sequence, clock } => {
                let (timeline, reclocked) = self.with_clock(*sequence, *clock)?;
                *self = timeline;
                said.gone.extend(reclocked.gone);
            }
            Edit::RemoveTrack { sequence, track } => {
                let mut work = Work::on(self, *sequence, said)?;
                let place = work.track(*track)?;
                work.unlocked(place)?;
                let track = work.sequence.tracks.remove(place);
                work.said.gone.extend(track.items.iter().filter_map(|(_, item)| Some(item.clip()?.id)));
                return work.finish();
            }
            Edit::SetTrack { sequence, track, to } => {
                let mut work = Work::on(self, *sequence, said)?;
                let place = work.track(*track)?;
                let track = Arc::make_mut(&mut work.sequence.tracks[place]);
                match to {
                    TrackChange::Name(name) => {
                        check_text(name)?;
                        track.name = Arc::clone(name);
                    }
                    TrackChange::Enabled(on) => track.enabled = *on,
                    TrackChange::Locked(on) => track.locked = *on,
                    TrackChange::InStep(on) => track.in_step = *on,
                }
                return work.finish();
            }
            Edit::Overwrite { sequence, at, clips } => {
                let mut work = Work::on(self, *sequence, said)?;
                work.lay(*at, clips)?;
                return work.finish();
            }
            Edit::Insert { sequence, at, clips } => {
                let mut work = Work::on(self, *sequence, said)?;
                work.insert(*at, clips)?;
                return work.finish();
            }
            Edit::Lift { sequence, from, to, tracks } => {
                let mut work = Work::on(self, *sequence, said)?;
                for track in tracks {
                    let place = work.track(*track)?;
                    work.replace(place, (*from, *to), vec![Item::Gap(to.saturating_sub(*from))])?;
                }
                return work.finish();
            }
            Edit::Extract { sequence, from, to } => {
                let mut work = Work::on(self, *sequence, said)?;
                for place in work.in_step() {
                    work.replace(place, (*from, *to), Vec::new())?;
                }
                return work.finish();
            }
            Edit::Link { clips } => return self.link(clips, said),
            Edit::Name { clip, name } => {
                let (mut work, _) = Work::to(self, *clip, true, said)?;
                return work.change(*clip, |clip| clip.name = Arc::clone(name)).and_then(|()| work.finish());
            }
            Edit::Enable { clip, on, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                for member in members {
                    work.change(member.id, |clip| clip.enabled = *on)?;
                }
                return work.finish();
            }
            Edit::Remove { clip, close, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return work.remove(&members, *close).and_then(|()| work.finish());
            }
            Edit::Trim { clip, edge, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return members.iter().try_for_each(|it| work.trim(it, *edge, *by)).and_then(|()| work.finish());
            }
            Edit::Ripple { clip, edge, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return work.ripple(&members, *edge, *by).and_then(|()| work.finish());
            }
            Edit::Roll { clip, edge, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return members.iter().try_for_each(|it| work.roll(it, *edge, *by)).and_then(|()| work.finish());
            }
            Edit::Slide { clip, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return members.iter().try_for_each(|it| work.slide(it, *by)).and_then(|()| work.finish());
            }
            Edit::Slip { clip, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return members.iter().try_for_each(|it| work.slip(it, *by)).and_then(|()| work.finish());
            }
            Edit::Split { clip, at, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                return work.split(&members, *at).and_then(|()| work.finish());
            }
        }
        Ok(())
    }

    /// Where a clip is: its sequence, its track's place in it, and its own place on that.
    fn find(&self, id: ClipId) -> Option<(&Sequence, usize, usize)> {
        self.sequences().find_map(|sequence| {
            let found = |(place, track): (usize, &Arc<Track>)| Some((sequence, place, track.items.find(id)?));
            sequence.tracks.iter().enumerate().find_map(found)
        })
    }

    fn link(&mut self, clips: &[ClipId], said: &mut Said) -> Done {
        let Some(first) = clips.first() else { return Ok(()) };
        let link = if clips.len() > 1 { Some(LinkId(self.id()?)) } else { None };
        let (mut work, _) = Work::to(self, *first, true, said)?;
        let mut tracks: Vec<usize> = Vec::new();
        for &clip in clips {
            let (track, _) = work.find(clip).ok_or(TimelineError::NoSuchClip(clip))?;
            if tracks.contains(&track) {
                return Err(TimelineError::LinkedOnOneTrack(work.sequence.tracks[track].id));
            }
            tracks.push(track);
            work.change(clip, |clip| clip.link = link)?;
        }
        work.finish()
    }
}

/// A clip an edit is to be made to, as it stood when the edit began.
struct Member {
    id: ClipId,
    track: usize,
    index: usize,
    start: i64,
    clip: Arc<Clip>,
}

impl Member {
    fn end(&self) -> i64 {
        self.start + self.clip.length
    }
}

/// One sequence being edited.
struct Work<'a> {
    timeline: &'a mut Timeline,
    sequence: Sequence,
    said: &'a mut Said,
    /// The later halves of clips cut in two, each with the track it is on and what the clip was linked with.
    halves: Vec<(usize, ClipId, LinkId)>,
    /// Whether a clip laid shows a sequence, so that the nesting is to be looked at again.
    nests: bool,
}

impl<'a> Work<'a> {
    fn on(timeline: &'a mut Timeline, id: SequenceId, said: &'a mut Said) -> Result<Self, TimelineError> {
        let sequence = timeline.sequence(id).cloned().ok_or(TimelineError::NoSuchSequence(id))?;
        Ok(Self { timeline, sequence, said, halves: Vec::new(), nests: false })
    }

    /// The sequence `clip` is in, and the clips an edit of it is made to: itself first, then, unless it is `alone`,
    /// what is linked with it, one on each of some other tracks.
    fn to(
        timeline: &'a mut Timeline,
        clip: ClipId,
        alone: bool,
        said: &'a mut Said,
    ) -> Result<(Self, Vec<Member>), TimelineError> {
        let (sequence, track, index) = timeline.find(clip).ok_or(TimelineError::NoSuchClip(clip))?;
        let id = sequence.id;
        let work = Self::on(timeline, id, said)?;
        let first = work.member(track, index).ok_or(TimelineError::NoSuchClip(clip))?;
        let link = first.clip.link.filter(|_| !alone);
        let mut members = vec![first];
        if let Some(link) = link {
            let others = (0..work.sequence.tracks.len()).filter(|&it| it != track);
            let linked = others.flat_map(|it| work.items(it).linked(link).map(move |index| (it, index)));
            members.extend(linked.filter_map(|(track, index)| work.member(track, index)));
        }
        Ok((work, members))
    }

    fn member(&self, track: usize, index: usize) -> Option<Member> {
        let (start, item) = self.items(track).nth(index)?;
        let clip = Arc::clone(item.clip()?);
        Some(Member { id: clip.id, track, index, start, clip })
    }

    /// Puts the sequence back, what was cut in two linked as it was: the later halves with each other.
    fn finish(mut self) -> Done {
        let halves = std::mem::take(&mut self.halves);
        let mut links: Vec<(LinkId, Option<LinkId>)> = Vec::new();
        for &(_, _, old) in &halves {
            if links.iter().all(|it| it.0 != old) {
                let several = halves.iter().filter(|it| it.2 == old).count() > 1;
                links.push((old, if several { Some(LinkId(self.timeline.id()?)) } else { None }));
            }
        }
        for (_, half, old) in halves {
            let link = links.iter().find(|it| it.0 == old).and_then(|it| it.1);
            self.change(half, |clip| clip.link = link)?;
        }
        self.timeline.put(self.sequence);
        if self.nests { self.timeline.check_nesting() } else { Ok(()) }
    }

    fn track(&self, id: TrackId) -> Result<usize, TimelineError> {
        self.sequence.tracks.iter().position(|it| it.id == id).ok_or(TimelineError::NoSuchTrack(id))
    }

    fn items(&self, track: usize) -> &Items {
        &self.sequence.tracks[track].items
    }

    fn find(&self, id: ClipId) -> Option<(usize, usize)> {
        (0..self.sequence.tracks.len()).find_map(|track| Some((track, self.items(track).find(id)?)))
    }

    /// The places of the tracks kept in step.
    fn in_step(&self) -> Vec<usize> {
        (0..self.sequence.tracks.len()).filter(|&it| self.sequence.tracks[it].in_step).collect()
    }

    fn unlocked(&self, track: usize) -> Done {
        let track = &self.sequence.tracks[track];
        if track.locked { Err(TimelineError::Locked(track.id)) } else { Ok(()) }
    }

    /// Holds a place or a distance on a track to what it may be: whole frames, where it is of pictures.
    fn whole(&self, track: usize, ticks: i64) -> Done {
        if ticks.saturating_abs() > limits::TICKS {
            return Err(TimelineError::Length);
        }
        let each = self.sequence.tracks[track].kind.step(self.sequence.clock);
        if ticks % each == 0 { Ok(()) } else { Err(TimelineError::NotWhole { ticks, each }) }
    }

    /// Puts `with` in the place of the items at `places` of a track: the one way an item is changed.
    fn splice(&mut self, track: usize, places: std::ops::Range<usize>, with: Vec<Item>) -> Done {
        self.unlocked(track)?;
        let items = self.items(track).splice(places, with)?;
        Arc::make_mut(&mut self.sequence.tracks[track]).items = items;
        Ok(())
    }

    /// A clip changed in its place, and checked.
    fn change(&mut self, id: ClipId, change: impl FnOnce(&mut Clip)) -> Done {
        let (track, index) = self.find(id).ok_or(TimelineError::NoSuchClip(id))?;
        let Some(member) = self.member(track, index) else { return Err(TimelineError::NoSuchClip(id)) };
        let mut clip = Clip::clone(&member.clip);
        change(&mut clip);
        let item = self.checked(track, clip)?;
        self.splice(track, index..index + 1, vec![item])
    }

    fn checked(&self, track: usize, clip: Clip) -> Result<Item, TimelineError> {
        self.timeline.check_clip(self.sequence.clock, self.sequence.tracks[track].kind, &clip)?;
        Ok(clip.into())
    }

    /// Puts `with` in the place of what a track has in a range of ticks, cutting the clips its ends fall inside. What
    /// follows moves by what `with` is longer or shorter than the range.
    fn replace(&mut self, track: usize, (from, to): (i64, i64), with: Vec<Item>) -> Done {
        if from < 0 || to < from {
            return Err(TimelineError::NoSuchPlace);
        }
        self.whole(track, from)?;
        self.whole(track, to)?;
        let items = self.items(track).clone();
        let laid = with.iter().any(|item| item.clip().is_some());
        if from >= items.length() && !laid {
            return Ok(());
        }
        let mut put = Vec::with_capacity(with.len() + 2);
        let mut first = items.len();
        match items.at(from) {
            Some((index, start, item)) => {
                first = index;
                if start < from {
                    put.push(part(item, 0, from - start));
                }
            }
            None if from > items.length() => put.push(Item::Gap(from - items.length())),
            None => {}
        }
        let begun = put.last().and_then(Item::clip).map(|clip| clip.id);
        put.extend(with);
        let mut last = items.len();
        let mut over = None;
        // An empty range on a cut takes nothing; within an item it takes that one, cut in two.
        if let Some((index, start, item)) = items.at(to) {
            last = index;
            if start < to {
                last += 1;
                let mut rest = part(item, to - start, item.length());
                if let Item::Clip(clip) = &mut rest {
                    over = Some(clip.id);
                    if begun == over {
                        self.halve(track, Arc::make_mut(clip))?;
                    }
                }
                put.push(rest);
            }
        }
        for index in first..last {
            let gone = items.nth(index).and_then(|(_, item)| Some(item.clip()?.id));
            self.said.gone.extend(gone.filter(|&id| Some(id) != begun && Some(id) != over));
        }
        self.splice(track, first..last, put)
    }

    /// Makes `clip` the later half of one cut in two: another clip, to be linked with the other later halves.
    fn halve(&mut self, track: usize, clip: &mut Clip) -> Done {
        clip.id = ClipId(self.timeline.id()?);
        self.said.clips.push(clip.id);
        if let Some(link) = clip.link {
            self.halves.push((track, clip.id, link));
        }
        Ok(())
    }

    /// Lays each clip at `at`, over what is there.
    fn lay(&mut self, at: i64, clips: &[(TrackId, Clip)]) -> Done {
        for (id, clip) in clips {
            let track = self.track(*id)?;
            let mut clip = clip.clone();
            if clip.id == ClipId(0) {
                clip.id = ClipId(self.timeline.id()?);
            } else if self.timeline.find(clip.id).is_some_and(|it| it.0.id != self.sequence.id)
                || self.find(clip.id).is_some()
            {
                return Err(TimelineError::ClipTwice(clip.id));
            }
            self.timeline.known(&clip)?;
            self.nests |= matches!(clip.source, Source::Sequence(_));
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
        Ok(())
    }

    fn insert(&mut self, at: i64, clips: &[(TrackId, Clip)]) -> Done {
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
        for track in tracks {
            if at < self.items(track).length() {
                self.replace(track, (at, at), vec![Item::Gap(open)])?;
            }
        }
        self.lay(at, clips)
    }

    fn remove(&mut self, members: &[Member], close: bool) -> Done {
        for it in members {
            self.splice(it.track, it.index..it.index + 1, vec![Item::Gap(it.clip.length)])?;
            self.said.gone.push(it.id);
        }
        if close {
            // By the clip's own length on every track, so that what was in step before it stays so after.
            let clip = &members[0];
            self.close(clip.end(), clip.clip.length, self.moves_with(clip.track))?;
        }
        Ok(())
    }

    /// The tracks that move with an edit that takes time out of `track` or puts some in: every one kept in step, or
    /// it alone where it is not.
    fn moves_with(&self, track: usize) -> Vec<usize> {
        if self.sequence.tracks[track].in_step { self.in_step() } else { vec![track] }
    }

    /// Moves every clip that starts at or after `at` later by `by`, on `tracks`.
    fn open(&mut self, at: i64, by: i64, tracks: Vec<usize>) -> Done {
        for track in tracks {
            if let Some((index, _)) = self.items(track).clip_from(at) {
                self.whole(track, by)?;
                self.splice(track, index..index, vec![Item::Gap(by)])?;
            }
        }
        Ok(())
    }

    /// Moves every clip that starts at or after `at` earlier by `by`, on `tracks`; refused, naming each, where one has
    /// less than that empty before the first of them.
    fn close(&mut self, at: i64, by: i64, tracks: Vec<usize>) -> Done {
        let mut tight = Vec::new();
        if by == 0 {
            return Ok(());
        }
        for track in tracks {
            let items = self.items(track);
            let Some((index, _)) = items.clip_from(at) else { continue };
            let before = index.checked_sub(1).and_then(|it| items.nth(it)).map(|(_, item)| item.clone());
            let room = match before {
                Some(Item::Gap(ticks)) => ticks,
                _ => 0,
            };
            if room < by {
                let in_the_way = if room > 0 { index.checked_sub(2) } else { index.checked_sub(1) };
                let moving = items.iter().skip(index).filter_map(|(_, item)| Some(item.clip()?.id)).collect();
                tight.push(self.tight(track, room, by, in_the_way, moving));
                continue;
            }
            self.whole(track, by)?;
            let left = if room > by { vec![Item::Gap(room - by)] } else { Vec::new() };
            self.splice(track, index - 1..index, left)?;
        }
        if tight.is_empty() { Ok(()) } else { Err(TimelineError::NoRoom(tight)) }
    }

    fn tight(&self, track: usize, room: i64, asked: i64, way: Option<usize>, out_of_step: Vec<ClipId>) -> Tight {
        let in_the_way = way.and_then(|it| self.items(track).nth(it)).and_then(|(_, item)| Some(item.clip()?.id));
        let track = &self.sequence.tracks[track];
        Tight { track: track.id, name: Arc::clone(&track.name), room, asked, in_the_way, out_of_step }
    }

    /// A clip with one edge moved later by `by`, in its source and in its own time alike.
    fn edged(&self, track: usize, clip: &Clip, edge: Edge, by: i64) -> Result<Item, TimelineError> {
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
    fn beside(&self, it: &Member, edge: Edge) -> Option<(usize, Item)> {
        let place = match edge {
            Edge::Start => it.index.checked_sub(1)?,
            Edge::End => it.index + 1,
        };
        Some((place, self.items(it.track).nth(place)?.1.clone()))
    }

    /// The refusal of an edge that has `room` to move and was asked `asked`.
    fn no_room(&self, it: &Member, edge: Edge, room: i64, asked: i64) -> TimelineError {
        let past = usize::from(room > 0);
        let way = match edge {
            Edge::Start => it.index.checked_sub(1 + past),
            Edge::End => Some(it.index + 1 + past),
        };
        TimelineError::NoRoom(vec![self.tight(it.track, room, asked, way, Vec::new())])
    }

    fn trim(&mut self, it: &Member, edge: Edge, by: i64) -> Done {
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

    fn ripple(&mut self, members: &[Member], edge: Edge, by: i64) -> Done {
        for it in members {
            let clip = self.edged(it.track, &it.clip, edge, by)?;
            self.splice(it.track, it.index..it.index + 1, vec![clip])?;
        }
        // What was spliced moved its own track already.
        let clip = &members[0];
        let mut others = self.moves_with(clip.track);
        others.retain(|track| members.iter().all(|it| it.track != *track));
        match edge {
            Edge::End if by > 0 => self.open(clip.end(), by, others),
            Edge::End => self.close(clip.end(), -by, others),
            Edge::Start if by < 0 => self.open(clip.start, -by, others),
            // What went is from the clip's start to `by` after it, and what is in step with that stays.
            Edge::Start => self.close(clip.start + by, by, others),
        }
    }

    fn roll(&mut self, it: &Member, edge: Edge, by: i64) -> Done {
        let Some((place, Item::Clip(beside))) = self.beside(it, edge) else {
            // Against a gap the cut moves over it, or leaves more of it.
            return match self.beside(it, edge) {
                Some(_) => self.trim(it, edge, by),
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

    fn slide(&mut self, it: &Member, by: i64) -> Done {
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

    fn slip(&mut self, it: &Member, by: RationalTime) -> Done {
        let by = by.reduced();
        let start = moved(it.clip.start.reduced(), by.value().into(), by.rate().into());
        let clip = Clip { start: start.ok_or(TimelineError::SourceInstant)?, ..Clip::clone(&it.clip) };
        let clip = self.checked(it.track, clip)?;
        self.splice(it.track, it.index..it.index + 1, vec![clip])
    }

    fn split(&mut self, members: &[Member], at: i64) -> Done {
        for (n, it) in members.iter().enumerate() {
            if at <= it.start || at >= it.end() {
                if n == 0 {
                    return Err(TimelineError::NotWithin(it.id));
                }
                continue;
            }
            self.replace(it.track, (at, at), Vec::new())?;
        }
        Ok(())
    }
}

/// The part of an item from `from` to `to` ticks into it. Nothing on screen in it changes, since its head is moved.
fn part(item: &Item, from: i64, to: i64) -> Item {
    match item {
        Item::Gap(_) => Item::Gap(to - from),
        Item::Clip(clip) => Clip::clone(clip).trimmed(clip.head + from, to - from).into(),
    }
}
