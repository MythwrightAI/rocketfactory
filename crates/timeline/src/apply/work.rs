//! One sequence being edited: the one way its items are changed, and what is put right once when an edit is made, the
//! links of what was cut and the transitions of what was parted.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use crate::transition::{kept, without};
use crate::{
    Clip, ClipId, Edge, Item, Items, Kind, LinkId, Said, Sequence, SequenceId, Tight, Timeline, TimelineError, Track,
    TrackId, limits,
};

use super::Done;

/// A clip an edit is to be made to, as it stood when the edit began.
pub(super) struct Member {
    pub(super) id: ClipId,
    pub(super) track: usize,
    pub(super) index: usize,
    pub(super) start: i64,
    pub(super) clip: Arc<Clip>,
}

impl Member {
    pub(super) fn end(&self) -> i64 {
        self.start + self.clip.length
    }
}

/// A linked clip that was cut at a place: what is left of it before that, and after.
pub(super) struct Piece {
    pub(super) link: LinkId,
    pub(super) place: i64,
    pub(super) before: Option<ClipId>,
    pub(super) after: Option<ClipId>,
}

/// The place in each track's list of the first clip that an edit moves, or none.
pub(super) type Moves = Vec<Option<usize>>;

/// One sequence being edited.
pub(super) struct Work<'a> {
    pub(super) timeline: &'a mut Timeline,
    pub(super) sequence: Sequence,
    pub(super) said: &'a mut Said,
    /// The linked clips that were cut, until [`Work::relink`].
    pub(super) pieces: Vec<Piece>,
    /// The later halves of clips cut in two, each with the clip it was cut from: at its end it is still that clip.
    pub(super) cut: Vec<(ClipId, ClipId)>,
    /// Whether a transition left too little room is taken away, where not the edit is refused.
    pub(super) yields: bool,
    /// The transition the edit was asked to change, which is not one it let go.
    pub(super) asked: Option<(ClipId, Edge)>,
}

/// A transition in a list: the clip that keeps it and at which edge, what is on the other side of its cut, and its track
/// and its clip's place there. A half is the clip it was cut from, and so is what is beside it.
pub(super) struct Kept {
    pub(super) of: (ClipId, Edge),
    pub(super) beside: Option<ClipId>,
    pub(super) track: usize,
    pub(super) index: usize,
}

impl<'a> Work<'a> {
    pub(super) fn on(timeline: &'a mut Timeline, id: SequenceId, said: &'a mut Said) -> Result<Self, TimelineError> {
        let sequence = timeline.sequence(id).cloned().ok_or(TimelineError::NoSuchSequence(id))?;
        Ok(Self { timeline, sequence, said, pieces: Vec::new(), cut: Vec::new(), yields: false, asked: None })
    }

    /// The same, for an edit that takes away a transition it leaves too little room.
    pub(super) fn yielding(self) -> Self {
        Self { yields: true, ..self }
    }

    /// The sequence `clip` is in, and the clips an edit of it is made to: itself where it is `alone`, or all that are
    /// linked together, one on each of some tracks. They come in an order that does not depend on which was named: the
    /// one whose place and length stand for all first, which is the lowest with pictures, or the lowest; then the others
    /// from the lowest track up.
    pub(super) fn to(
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

    pub(super) fn member(&self, track: usize, index: usize) -> Option<Member> {
        let (start, item) = self.items(track).nth(index)?;
        let clip = Arc::clone(item.clip()?);
        Some(Member { id: clip.id, track, index, start, clip })
    }

    /// Puts the sequence back, its transitions looked at.
    pub(super) fn finish(mut self) -> Done {
        self.settle()?;
        let before = self.timeline.sequence(self.sequence.id);
        let was = |track: &Track| before.and_then(|it| it.track(track.id)).map(|it| &it.items);
        let wider = self.sequence.tracks.iter().any(|track| track.items.wider_than(was(track)));
        self.timeline.put(self.sequence);
        if wider { self.timeline.check_nesting() } else { Ok(()) }
    }

    /// Takes away each transition whose cut is not the one it was made at, and holds the others to their room.
    ///
    /// It is done once, when the edit is made: two clips parted on the way and together again at the end have not parted.
    /// Only the runs the edit wrote are looked at, so it costs nothing where there is no transition near.
    pub(super) fn settle(&mut self) -> Done {
        let Some(before) = self.timeline.sequence(self.sequence.id) else { return Ok(()) };
        let was = |id: ClipId| self.cut.iter().find(|it| it.0 == id).map_or(id, |it| it.1);
        let (mut old, mut new) = (Vec::new(), Vec::new());
        for (index, track) in self.sequence.tracks.iter().enumerate() {
            let Some(there) = before.track(track.id) else { continue };
            if !there.items.turns() && !track.items.turns() {
                continue;
            }
            keeps(&there.items, there.items.unshared(&track.items), index, &was, &mut old);
            keeps(&track.items, track.items.unshared(&there.items), index, &was, &mut new);
        }
        let mut gone: Vec<(ClipId, Edge)> = Vec::new();
        let lost = old.iter().filter(|it| !new.iter().any(|now| now.of == it.of));
        gone.extend(lost.map(|it| it.of).filter(|of| Some(*of) != self.asked));
        for it in &new {
            let parted = old.iter().any(|then| then.of == it.of && then.beside != it.beside);
            if !parted {
                let place = (self.sequence.clock, self.sequence.tracks[it.track].kind);
                match self.timeline.check_transition(place, self.items(it.track), it.index, it.of.1) {
                    Ok(()) => continue,
                    Err(TimelineError::TransitionRoom { .. }) if self.yields => {}
                    Err(why) => return Err(why),
                }
            }
            let Some(clip) = self.items(it.track).item(it.index).and_then(Item::clip) else { continue };
            gone.push((clip.id, it.of.1));
            let items = self.items(it.track).splice(it.index..it.index + 1, vec![without(clip, it.of.1).into()])?;
            self.put(it.track, items);
        }
        self.said.transitions.extend(gone);
        Ok(())
    }

    pub(super) fn put(&mut self, track: usize, items: Items) {
        Arc::make_mut(&mut self.sequence.tracks[track]).items = items;
    }

    /// Divides each group of linked clips one of which was cut, at the place of the cut: what starts before it, the
    /// earlier halves among them, stays linked, and what starts at or after it, with the later halves, is linked anew.
    /// One by itself is linked with nothing. It is done before anything is moved, since it goes by places.
    pub(super) fn relink(&mut self) -> Done {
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
    pub(super) fn set_link(&mut self, id: ClipId, link: Option<LinkId>) -> Done {
        let Some((track, index)) = self.find(id) else { return Ok(()) };
        let Some(member) = self.member(track, index) else { return Ok(()) };
        let clip = Clip { link, ..Clip::clone(&member.clip) };
        let items = self.items(track).splice(index..index + 1, vec![clip.into()])?;
        self.put(track, items);
        Ok(())
    }

    pub(super) fn track(&self, id: TrackId) -> Result<usize, TimelineError> {
        self.sequence.tracks.iter().position(|it| it.id == id).ok_or(TimelineError::NoSuchTrack(id))
    }

    pub(super) fn items(&self, track: usize) -> &Items {
        &self.sequence.tracks[track].items
    }

    pub(super) fn find(&self, id: ClipId) -> Option<(usize, usize)> {
        (0..self.sequence.tracks.len()).find_map(|track| Some((track, self.items(track).find(id)?)))
    }

    /// The places of the tracks kept in step.
    pub(super) fn in_step(&self) -> Vec<usize> {
        (0..self.sequence.tracks.len()).filter(|&it| self.sequence.tracks[it].in_step).collect()
    }

    pub(super) fn unlocked(&self, track: usize) -> Done {
        let track = &self.sequence.tracks[track];
        if track.locked { Err(TimelineError::Locked(track.id)) } else { Ok(()) }
    }

    /// Holds a place or a distance on a track to what it may be: whole frames, where it is of pictures.
    pub(super) fn whole(&self, track: usize, ticks: i64) -> Done {
        if ticks.saturating_abs() > limits::TICKS {
            return Err(TimelineError::Length);
        }
        let each = self.sequence.tracks[track].kind.step(self.sequence.clock);
        if ticks % each == 0 { Ok(()) } else { Err(TimelineError::NotWhole { ticks, each }) }
    }

    /// Puts `with` in the place of the items at `places` of a track: the one way an item is changed.
    pub(super) fn splice(&mut self, track: usize, places: Range<usize>, with: Vec<Item>) -> Done {
        self.unlocked(track)?;
        let items = self.items(track).splice(places, with)?;
        self.put(track, items);
        Ok(())
    }

    /// A clip changed in its place, and checked.
    pub(super) fn change(&mut self, id: ClipId, change: impl FnOnce(&mut Clip)) -> Done {
        let (track, index) = self.find(id).ok_or(TimelineError::NoSuchClip(id))?;
        let Some(member) = self.member(track, index) else { return Err(TimelineError::NoSuchClip(id)) };
        let mut clip = Clip::clone(&member.clip);
        change(&mut clip);
        let item = self.checked(track, clip)?;
        self.splice(track, index..index + 1, vec![item])
    }

    pub(super) fn checked(&self, track: usize, clip: Clip) -> Result<Item, TimelineError> {
        self.timeline.check_clip(self.sequence.clock, self.sequence.tracks[track].kind, &clip)?;
        Ok(clip.into())
    }

    /// Puts `with` in the place of what a track has in a range of ticks, cutting the clips its ends fall inside. What
    /// follows moves by what `with` is longer or shorter than the range.
    pub(super) fn replace(&mut self, track: usize, (from, to): (i64, i64), with: Vec<Item>) -> Done {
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
                        self.cut.extend(begun.map(|whole| (half, whole)));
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

    pub(super) fn tight(
        &self,
        track: usize,
        room: i64,
        asked: i64,
        way: Option<usize>,
        out_of_step: Vec<ClipId>,
    ) -> Tight {
        let in_the_way = way.and_then(|it| self.items(track).nth(it)).and_then(|(_, item)| Some(item.clip()?.id));
        let track = &self.sequence.tracks[track];
        Tight { track: track.id, name: Arc::clone(&track.name), room, asked, in_the_way, out_of_step }
    }
}

/// The part of an item from `from` to `to` ticks into it. Nothing on screen in it changes, since its head is moved.
fn part(item: &Item, from: i64, to: i64) -> Item {
    match item {
        Item::Gap(_) => Item::Gap(to - from),
        Item::Clip(clip) => {
            // A transition stays with the end it is at.
            let (opens, closes) = (clip.opens.clone().filter(|_| from == 0), clip.closes.clone());
            let closes = closes.filter(|_| to == clip.length);
            Clip { opens, closes, ..Clip::clone(clip) }.trimmed(clip.head + from, to - from).into()
        }
    }
}

/// The transitions that clips at `places` of a list keep, added to `found`.
fn keeps(
    items: &Items,
    places: Vec<Range<usize>>,
    track: usize,
    was: &impl Fn(ClipId) -> ClipId,
    found: &mut Vec<Kept>,
) {
    let beside = |index: Option<usize>| index.and_then(|it| items.item(it)).and_then(Item::clip).map(|it| was(it.id));
    for index in places.into_iter().flatten().collect::<BTreeSet<_>>() {
        let Some(clip) = items.item(index).and_then(Item::clip) else { continue };
        for (edge, next) in [(Edge::Start, index.checked_sub(1)), (Edge::End, Some(index + 1))] {
            if kept(clip, edge).is_some() {
                found.push(Kept { of: (was(clip.id), edge), beside: beside(next), track, index });
            }
        }
    }
}
