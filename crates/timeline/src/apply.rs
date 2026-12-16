//! How each edit is made. A timeline here is a copy its caller drops where an edit is refused, so nothing is put back.

use std::collections::HashMap;
use std::sync::Arc;

use rocketfactory_core::RationalTime;

use crate::items::Spans;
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
                said.gone.extend(reclocked.gone.iter().copied());
                said.reclocked.push((*sequence, reclocked));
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
                work.relink()?;
                return work.finish();
            }
            Edit::Extract { sequence, from, to } => {
                let mut work = Work::on(self, *sequence, said)?;
                work.extract(*from, *to)?;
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
                return work.ripple(&members, *edge, *by, *alone).and_then(|()| work.finish());
            }
            Edit::Roll { clip, edge, by, alone } => {
                let (mut work, members) = Work::to(self, *clip, *alone, said)?;
                let mut each = members.iter().enumerate();
                return each.try_for_each(|(n, it)| work.roll(it, *edge, *by, n > 0)).and_then(|()| work.finish());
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
                return work.split(&members, *clip, *at).and_then(|()| work.finish());
            }
        }
        Ok(())
    }

    /// Where a clip is: its sequence, its track's place in it, and its own place on that.
    pub(crate) fn find(&self, id: ClipId) -> Option<(&Sequence, usize, usize)> {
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

/// A linked clip that was cut at a place: what is left of it before that, and after.
struct Piece {
    link: LinkId,
    place: i64,
    before: Option<ClipId>,
    after: Option<ClipId>,
}

/// The place in each track's list of the first clip that an edit moves, or none.
type Moves = Vec<Option<usize>>;

/// One sequence being edited.
struct Work<'a> {
    timeline: &'a mut Timeline,
    sequence: Sequence,
    said: &'a mut Said,
    /// The linked clips that were cut, until [`Work::relink`].
    pieces: Vec<Piece>,
    /// Whether a clip laid shows a sequence, so that the nesting is to be looked at again.
    nests: bool,
}

impl<'a> Work<'a> {
    fn on(timeline: &'a mut Timeline, id: SequenceId, said: &'a mut Said) -> Result<Self, TimelineError> {
        let sequence = timeline.sequence(id).cloned().ok_or(TimelineError::NoSuchSequence(id))?;
        Ok(Self { timeline, sequence, said, pieces: Vec::new(), nests: false })
    }

    /// The sequence `clip` is in, and the clips an edit of it is made to: itself where it is `alone`, or all that are
    /// linked together, one on each of some tracks. They come in an order that does not depend on which was named: the
    /// one whose place and length stand for all first, which is the lowest with pictures, or the lowest; then the others
    /// from the lowest track up.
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
            let sound = |it: &Member| work.sequence.tracks[it.track].kind == Kind::Sound;
            members.sort_by_key(|it| (sound(it), it.track));
            members[1..].sort_by_key(|it| it.track);
        }
        Ok((work, members))
    }

    fn member(&self, track: usize, index: usize) -> Option<Member> {
        let (start, item) = self.items(track).nth(index)?;
        let clip = Arc::clone(item.clip()?);
        Some(Member { id: clip.id, track, index, start, clip })
    }

    /// Puts the sequence back.
    fn finish(self) -> Done {
        self.timeline.put(self.sequence);
        if self.nests { self.timeline.check_nesting() } else { Ok(()) }
    }

    /// Divides each group of linked clips one of which was cut, at the place of the cut: what starts before it, the
    /// earlier halves among them, stays linked, and what starts at or after it, with the later halves, is linked anew.
    /// One by itself is linked with nothing. It is done before anything is moved, since it goes by places.
    fn relink(&mut self) -> Done {
        let mut pieces = std::mem::take(&mut self.pieces);
        while let Some(first) = pieces.first() {
            let link = first.link;
            let cut: Vec<Piece> = pieces.extract_if(.., |it| it.link == link).collect();
            let place = cut.iter().map(|it| it.place).min().unwrap_or(0);
            let (mut before, mut after): (Vec<ClipId>, Vec<ClipId>) = (Vec::new(), Vec::new());
            for track in 0..self.sequence.tracks.len() {
                let items = self.items(track);
                for (start, item) in items.linked(link).filter_map(|index| items.nth(index)) {
                    let Some(id) = item.clip().map(|it| it.id) else { continue };
                    let earlier = cut.iter().any(|it| it.before == Some(id));
                    let later = cut.iter().any(|it| it.after == Some(id)) || start >= place;
                    if later && !earlier { after.push(id) } else { before.push(id) }
                }
            }
            if before.is_empty() || after.is_empty() {
                continue;
            }
            let anew = if after.len() > 1 { Some(LinkId(self.timeline.id()?)) } else { None };
            after.into_iter().try_for_each(|id| self.set_link(id, anew))?;
            if let [alone] = before[..] {
                self.set_link(alone, None)?;
            }
        }
        Ok(())
    }

    /// Changes what a clip is linked with, on a locked track too: a link is between tracks, and changes nothing on one.
    fn set_link(&mut self, id: ClipId, link: Option<LinkId>) -> Done {
        let Some((track, index)) = self.find(id) else { return Ok(()) };
        let Some(member) = self.member(track, index) else { return Ok(()) };
        let clip = Clip { link, ..Clip::clone(&member.clip) };
        let items = self.items(track).splice(index..index + 1, vec![clip.into()])?;
        Arc::make_mut(&mut self.sequence.tracks[track]).items = items;
        Ok(())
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
        let link = put.last().and_then(Item::clip).and_then(|clip| clip.link);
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
                        // Another clip, though nothing on screen says so.
                        let half = ClipId(self.timeline.id()?);
                        Arc::make_mut(clip).id = half;
                        self.said.clips.push(half);
                        self.pieces.extend(link.map(|link| Piece {
                            link,
                            place: from,
                            before: begun,
                            after: Some(half),
                        }));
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
        self.relink()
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
        self.lay(at, clips)
    }

    fn extract(&mut self, from: i64, to: i64) -> Done {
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
        self.shift(&moves, from - to)
    }

    fn remove(&mut self, members: &[Member], close: bool) -> Done {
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
        self.shift(&moves, -first.clip.length)
    }

    /// The tracks an edit of `members` that takes time out or puts some in moves: their own, and every one kept in step
    /// where one of theirs is.
    fn moved_by(&self, members: &[Member]) -> Vec<usize> {
        let in_step = members.iter().any(|it| self.sequence.tracks[it.track].in_step);
        let own = |track: usize| members.iter().any(|it| it.track == track);
        let moved = |&it: &usize| own(it) || (in_step && self.sequence.tracks[it].in_step);
        (0..self.sequence.tracks.len()).filter(moved).collect()
    }

    /// The first clip that starts at or after `at` on each of `tracks`.
    fn moves_at(&self, at: i64, tracks: &[usize]) -> Moves {
        let first = |it| if tracks.contains(&it) { self.items(it).clip_from(at).map(|it| it.0) } else { None };
        (0..self.sequence.tracks.len()).map(first).collect()
    }

    /// Takes into `moves` what is linked with a clip that moves and stands before the first that does on its own track,
    /// on those of `tracks` that are kept in step; with it goes all that follows it there, and what is linked with those in turn. `fixed` are
    /// the tracks on which nothing more can, and `but` the clip an edit was asked to part from what it is
    /// linked with.
    fn pull(&self, moves: &mut Moves, tracks: &[usize], fixed: &[usize], but: Option<ClipId>) -> Done {
        let in_step: Vec<usize> = self.in_step().into_iter().filter(|it| tracks.contains(it)).collect();
        loop {
            let len = |track: usize| self.items(track).len();
            let moving = |track: usize| moves[track].unwrap_or(len(track))..len(track);
            let still = |track: usize| 0..moves[track].unwrap_or(len(track));
            // Most runs have no link that could be on both sides, and their lowest and highest say so.
            let stays = Spans::new(in_step.iter().flat_map(|&it| self.items(it).spans(still(it))));
            let moved: HashMap<LinkId, ClipId> = (0..moves.len())
                .flat_map(|it| self.items(it).links(moving(it), &stays).map(|(_, id, link)| (link, id)))
                .collect();
            if moved.is_empty() {
                return Ok(());
            }
            let near = Spans::new((0..moves.len()).flat_map(|it| self.items(it).spans(moving(it))));
            let mut pulled = Vec::new();
            for &track in &in_step {
                let mut linked = self.items(track).links(still(track), &near).filter(|it| Some(it.1) != but);
                let Some((place, clip, with)) = linked.find_map(|(at, id, link)| Some((at, id, *moved.get(&link)?)))
                else {
                    continue;
                };
                if fixed.contains(&track) {
                    let track = self.sequence.tracks[track].id;
                    return Err(TimelineError::HeldByLink { clip, track, with });
                }
                pulled.push((track, place));
            }
            if pulled.is_empty() {
                return Ok(());
            }
            pulled.into_iter().for_each(|(track, place)| moves[track] = Some(place));
        }
    }

    /// Moves what `moves` says by `by`, later or, below nothing, earlier. Earlier is refused, naming each track, where one
    /// has less than that empty before the first clip to move.
    fn shift(&mut self, moves: &Moves, by: i64) -> Done {
        let mut tight = Vec::new();
        for (track, index) in moves.iter().enumerate().filter_map(|(track, it)| Some((track, (*it)?))) {
            self.whole(track, by)?;
            if by > 0 {
                self.splice(track, index..index, vec![Item::Gap(by)])?;
            }
            if by >= 0 {
                continue;
            }
            let items = self.items(track);
            let room = match index.checked_sub(1).and_then(|it| items.nth(it)) {
                Some((_, Item::Gap(ticks))) => *ticks,
                _ => 0,
            };
            if room < -by {
                let in_the_way = index.checked_sub(if room > 0 { 2 } else { 1 });
                let moving = items.iter().skip(index).filter_map(|(_, item)| Some(item.clip()?.id)).collect();
                tight.push(self.tight(track, room, -by, in_the_way, moving));
                continue;
            }
            let left = if room > -by { vec![Item::Gap(room + by)] } else { Vec::new() };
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

    fn ripple(&mut self, members: &[Member], edge: Edge, by: i64, alone: bool) -> Done {
        members.iter().try_for_each(|it| self.whole(it.track, by))?;
        // What went, or where what came is put in: from the clip's start, or up to its end. What starts in what went, on
        // another track, stays.
        let first = &members[0];
        let (place, later) = match edge {
            Edge::End => (first.end(), by),
            Edge::Start => (first.start + by.max(0), -by),
        };
        let tracks = self.moved_by(members);
        let own: Vec<usize> = members.iter().map(|it| it.track).collect();
        let mut moves = self.moves_at(place.min(limits::TICKS), &tracks);
        for it in members {
            // Its own track moves by the clip's being longer or shorter, from the clip after it.
            moves[it.track] = Some(it.index + 1);
        }
        if by != 0 {
            let parted = if alone { Some(first.id) } else { None };
            self.pull(&mut moves, &tracks, &own, parted)?;
        }
        for it in members {
            let clip = self.edged(it.track, &it.clip, edge, by)?;
            self.splice(it.track, it.index..it.index + 1, vec![clip])?;
            moves[it.track] = None;
        }
        self.shift(&moves, later)
    }

    /// `along` where the clip is rolled with another: then one with nothing after it is trimmed, as against a gap.
    fn roll(&mut self, it: &Member, edge: Edge, by: i64, along: bool) -> Done {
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

    fn split(&mut self, members: &[Member], named: ClipId, at: i64) -> Done {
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

/// The part of an item from `from` to `to` ticks into it. Nothing on screen in it changes, since its head is moved.
fn part(item: &Item, from: i64, to: i64) -> Item {
    match item {
        Item::Gap(_) => Item::Gap(to - from),
        Item::Clip(clip) => Clip::clone(clip).trimmed(clip.head + from, to - from).into(),
    }
}
