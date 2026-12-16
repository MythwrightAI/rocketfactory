//! The oracle the edits are held to: each track written out as a row of slots, one a frame, each holding a clip and the
//! source's frame there, or nothing; and which clips are linked. It knows no list of items, no length and no place but
//! a slot's, and what an edit does to it is said in a line or two. So it shares nothing with the edits but the words.

use std::collections::{BTreeMap, BTreeSet};

use rocketfactory_timeline::{Clip, Clock, Edge, Edit, Kind, Sequence, SequenceId, Timeline, TrackId};

use crate::{NTSC, speed};

/// A clip, by the number of its id; a half made here gets a number of its own, past every id.
type Tag = u64;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rows {
    pub(crate) rows: Vec<Vec<Option<(Tag, i64)>>>,
    links: BTreeMap<Tag, u64>,
    back: BTreeSet<Tag>,
    pictures: Vec<bool>,
    in_step: Vec<bool>,
    tracks: Vec<TrackId>,
    next: u64,
}

/// What an edit would move, on each track: every clip that starts at that slot or after it.
type Moves = Vec<Option<usize>>;

fn frames(ticks: i64, clock: Clock) -> i64 {
    assert_eq!(ticks % clock.frame(), 0);
    ticks / clock.frame()
}

impl Rows {
    pub(crate) fn of(sequence: &Sequence) -> Self {
        let clock = sequence.clock;
        let mut it = Self {
            rows: Vec::new(),
            links: BTreeMap::new(),
            back: BTreeSet::new(),
            pictures: sequence.tracks.iter().map(|track| track.kind == Kind::Pictures).collect(),
            in_step: sequence.tracks.iter().map(|track| track.in_step).collect(),
            tracks: sequence.tracks.iter().map(|track| track.id).collect(),
            next: 1 << 60,
        };
        for track in &sequence.tracks {
            let mut row = Vec::new();
            for (_, item) in track.items.iter() {
                for n in 0..frames(item.length(), clock) {
                    let slot = |clip: &Clip| (clip.id.0, clip.place(clock, clock.frames(n), NTSC).expect("a place"));
                    row.push(item.clip().map(|clip| slot(clip)));
                }
                let Some(clip) = item.clip() else { continue };
                it.links.extend(clip.link.map(|link| (clip.id.0, link.0)));
                if clip.speed == speed(-1, 1) {
                    it.back.insert(clip.id.0);
                }
            }
            it.rows.push(row);
        }
        it
    }

    pub(crate) fn of_timeline(timeline: &Timeline, id: SequenceId) -> Self {
        Self::of(timeline.sequence(id).expect("the sequence"))
    }

    /// The same pictures at the same frames, cut at the same places, linked alike: whatever the clips are called.
    pub(crate) fn same(&self, other: &Self) -> Result<(), String> {
        let sources = |it: &Self| -> Vec<Vec<Option<i64>>> {
            it.rows.iter().map(|row| row.iter().map(|slot| slot.map(|it| it.1)).collect()).collect()
        };
        if sources(self) != sources(other) {
            return Err(format!("not the same pictures:\n{:?}\n{:?}", sources(self), sources(other)));
        }
        let (mut to, mut from) = (BTreeMap::new(), BTreeMap::new());
        for (a, b) in self.rows.iter().flatten().zip(other.rows.iter().flatten()) {
            let (Some((a, _)), Some((b, _))) = (a, b) else { continue };
            if *to.entry(*a).or_insert(*b) != *b || *from.entry(*b).or_insert(*a) != *a {
                return Err(format!("not cut at the same places: {a} is {b}"));
            }
        }
        let groups = |it: &Self, name: &dyn Fn(Tag) -> Tag| -> BTreeSet<Vec<Tag>> {
            let mut groups: BTreeMap<u64, Vec<Tag>> = BTreeMap::new();
            it.links.iter().for_each(|(&tag, &link)| groups.entry(link).or_default().push(name(tag)));
            groups.values_mut().for_each(|group| group.sort_unstable());
            groups.into_values().filter(|group| group.len() > 1).collect()
        };
        let (a, b) = (groups(self, &|tag| to[&tag]), groups(other, &|tag| tag));
        if a == b { Ok(()) } else { Err(format!("not linked alike: {a:?}, {b:?}")) }
    }

    fn find(&self, tag: Tag) -> (usize, usize, usize) {
        let is = |slot: &Option<(Tag, i64)>| slot.is_some_and(|it| it.0 == tag);
        let track = self.rows.iter().position(|row| row.iter().any(is)).expect("the clip");
        let start = self.rows[track].iter().position(is).expect("it");
        (track, start, start + self.rows[track][start..].iter().take_while(|slot| is(slot)).count())
    }

    fn way(&self, tag: Tag) -> i64 {
        if self.back.contains(&tag) { -1 } else { 1 }
    }

    /// Every clip with its track and where it starts.
    fn clips(&self) -> Vec<(Tag, usize, usize)> {
        let mut clips = Vec::new();
        for (track, row) in self.rows.iter().enumerate() {
            for (n, slot) in row.iter().enumerate() {
                let before = n.checked_sub(1).and_then(|it| row[it]).map(|it| it.0);
                clips.extend(slot.filter(|it| Some(it.0) != before).map(|it| (it.0, track, n)));
            }
        }
        clips
    }

    /// The clips an edit of `tag` is made to, the one whose place stands for all first.
    fn members(&self, tag: Tag, alone: bool) -> Vec<Tag> {
        let Some(link) = self.links.get(&tag).filter(|_| !alone) else { return vec![tag] };
        let mut members: Vec<Tag> = self.links.iter().filter(|it| it.1 == link).map(|it| *it.0).collect();
        members.sort_by_key(|&it| self.find(it).0);
        if let Some(first) = members.iter().position(|&it| self.pictures[self.find(it).0]) {
            let first = members.remove(first);
            members.insert(0, first);
        }
        members
    }

    /// The tracks that move with an edit of these clips.
    fn moved_by(&self, members: &[Tag]) -> Vec<usize> {
        let own: Vec<usize> = members.iter().map(|&it| self.find(it).0).collect();
        let any = own.iter().any(|&it| self.in_step[it]);
        (0..self.rows.len()).filter(|it| own.contains(it) || (any && self.in_step[*it])).collect()
    }

    fn at(&self, place: usize, tracks: &[usize]) -> Moves {
        (0..self.rows.len()).map(|it| tracks.contains(&it).then_some(place)).collect()
    }

    /// Takes in what is linked with a clip that moves, until nothing more is; `None` where one is on a track that is
    /// fixed.
    fn pull(&self, moves: &mut Moves, tracks: &[usize], fixed: &[usize], but: Option<Tag>) -> Option<()> {
        let clips = self.clips();
        loop {
            let moved = |it: &&(Tag, usize, usize)| moves[it.1].is_some_and(|place| it.2 >= place);
            let links: BTreeSet<u64> =
                clips.iter().filter(moved).filter_map(|it| self.links.get(&it.0).copied()).collect();
            let behind = clips.iter().find(|it| {
                let linked = self.links.get(&it.0).is_some_and(|link| links.contains(link)) && Some(it.0) != but;
                linked && !moved(it) && self.in_step[it.1] && tracks.contains(&it.1)
            });
            let Some(&(_, track, start)) = behind else { return Some(()) };
            if fixed.contains(&track) {
                return None;
            }
            moves[track] = Some(start);
        }
    }

    /// Moves what is to move; `None` where there is something in the way.
    fn shift(&mut self, moves: &Moves, by: i64) -> Option<()> {
        for (track, place) in moves.iter().enumerate() {
            let starts = self.clips().into_iter().filter(|it| it.1 == track).map(|it| it.2);
            let Some(start) = place.and_then(|place| starts.filter(|&it| it >= place).min()) else { continue };
            let row = &mut self.rows[track];
            if by > 0 {
                row.splice(start..start, vec![None; by as usize]);
            } else {
                let from = start.checked_sub(by.unsigned_abs() as usize)?;
                row.drain(from..start).all(|slot| slot.is_none()).then_some(())?;
            }
        }
        Some(())
    }

    /// Empties a range of a row. A clip it falls within is two after; gives the groups of it, and, with `ends`, of those
    /// the range took one end of.
    fn empty(&mut self, track: usize, from: usize, to: usize, ends: bool) -> Vec<u64> {
        let row = &mut self.rows[track];
        let len = row.len();
        let tag = |slot: Option<&Option<(Tag, i64)>>| slot.copied().flatten().map(|it| it.0);
        let before = from.checked_sub(1).and_then(|it| tag(row.get(it)));
        let (first, after) = (tag(row.get(from)), tag(row.get(to)));
        let last = to.checked_sub(1).and_then(|it| tag(row.get(it)));
        let mut cut = Vec::new();
        if let Some(whole) = after.filter(|_| after == before) {
            let half = self.next;
            self.next += 1;
            row[to..].iter_mut().flatten().filter(|it| it.0 == whole).for_each(|it| it.0 = half);
            if let Some(&link) = self.links.get(&whole) {
                self.links.insert(half, link);
                cut.push(link);
            }
            if self.back.contains(&whole) {
                self.back.insert(half);
            }
        } else if ends {
            let lost = [before.filter(|_| first == before), after.filter(|_| last == after)];
            cut.extend(lost.into_iter().flatten().filter_map(|it| self.links.get(&it).copied()));
        }
        row[from.min(len)..to.min(len)].fill(None);
        let there: BTreeSet<Tag> = self.rows.iter().flatten().flatten().map(|it| it.0).collect();
        self.links.retain(|tag, _| there.contains(tag));
        cut
    }

    /// Parts each of these groups at a place: what starts before it, and what starts at it or after.
    fn divide(&mut self, cut: Vec<u64>, place: usize) {
        for link in cut.into_iter().collect::<BTreeSet<_>>() {
            let group = self.clips().into_iter().filter(|it| self.links.get(&it.0) == Some(&link));
            let (after, before): (Vec<_>, Vec<_>) = group.partition(|it| it.2 >= place);
            if !before.is_empty() {
                self.links.extend(after.iter().map(|it| (it.0, self.next)));
                self.next += 1;
            }
        }
    }

    fn fill(&mut self, track: usize, at: usize, clip: &Clip, clock: Clock) {
        let (tag, way) = (self.next, if clip.speed == speed(-1, 1) { -1 } else { 1 });
        self.next += 1;
        if way < 0 {
            self.back.insert(tag);
        }
        let first = clip.place(clock, 0, NTSC).expect("a place");
        let count = frames(clip.length, clock) as usize;
        let row = &mut self.rows[track];
        row.resize(row.len().max(at + count), None);
        row.splice(at..at + count, (0..count).map(|n| Some((tag, first + n as i64 * way))));
    }

    /// Moves one edge of a clip over empty slots, or in a roll over the clip beside it.
    fn edge(&mut self, tag: Tag, edge: Edge, by: i64, rolls: bool) -> Option<()> {
        let (track, start, end) = self.find(tag);
        let at = if edge == Edge::Start { start } else { end } as i64;
        let beside = if edge == Edge::Start { start.checked_sub(1) } else { Some(end) };
        let beside = beside.and_then(|n| self.rows[track].get(n).copied().flatten()).map(|it| it.0);
        // The slots the edge passes over become the clip's where it grows; where it shrinks they are left empty, or in a
        // roll are the other clip's.
        let over = at.min(at + by)..at.max(at + by);
        let grows = (edge == Edge::End) == (by > 0);
        let other = beside.filter(|_| rolls);
        let (takes, gives) = if grows { (Some(tag), other) } else { (other, Some(tag)) };
        let over = usize::try_from(over.start).ok()?..over.end as usize;
        let zero = |tag: Tag| {
            let (_, start, _) = self.find(tag);
            (tag, self.rows[track][start].expect("its first").1 - start as i64 * self.way(tag), self.way(tag))
        };
        let takes = takes.map(zero);
        let row = &mut self.rows[track];
        row.resize(row.len().max(over.end), None);
        if row[over.clone()].iter().any(|slot| slot.map(|it| it.0) != gives) {
            return None;
        }
        over.for_each(|n| row[n] = takes.map(|(tag, zero, way)| (tag, zero + n as i64 * way)));
        Some(())
    }

    /// Makes `edit`, or gives `None` where there is no room for it.
    pub(crate) fn made(&self, edit: &Edit, clock: Clock) -> Option<Self> {
        let mut it = self.clone();
        let place = |ticks: i64| frames(ticks, clock) as usize;
        let track = |id: &TrackId| self.tracks.iter().position(|it| it == id).expect("the track");
        match edit {
            Edit::Ripple { clip, edge, by, alone } => {
                let (members, by) = (self.members(clip.0, *alone), frames(*by, clock));
                let much = by.unsigned_abs() as usize;
                let (_, start, end) = self.find(members[0]);
                let grows = (*edge == Edge::End) == (by > 0);
                let at = if *edge == Edge::End {
                    end
                } else if grows {
                    start
                } else {
                    start + much
                };
                let tracks = self.moved_by(&members);
                let mut moves = self.at(at, &tracks);
                let own: Vec<usize> = members.iter().map(|&it| self.find(it).0).collect();
                for &member in &members {
                    let (track, _, end) = self.find(member);
                    moves[track] = Some(end);
                }
                if by != 0 {
                    let parted = (*alone).then_some(clip.0);
                    self.pull(&mut moves, &tracks, &own, parted)?;
                }
                for &member in &members {
                    let (track, start, end) = self.find(member);
                    let way = self.way(member);
                    let edge = if *edge == Edge::End { end } else { start };
                    let first = self.rows[track][start]?.1 - start as i64 * way;
                    // New slots run on from the clip's own; going earlier, up to its start.
                    let new = |n: usize| {
                        let n = if edge == end { (end + n) as i64 } else { start as i64 - much as i64 + n as i64 };
                        Some((member, first + n * way))
                    };
                    let row = &mut it.rows[track];
                    match (grows, edge == end) {
                        (true, _) => drop(row.splice(edge..edge, (0..much).map(new).collect::<Vec<_>>())),
                        (false, true) => drop(row.drain(end - much..end)),
                        (false, false) => drop(row.drain(start..start + much)),
                    }
                    moves[track] = None;
                }
                it.shift(&moves, if grows { much as i64 } else { -(much as i64) })?;
            }
            Edit::Remove { clip, close, alone } => {
                let members = self.members(clip.0, *alone);
                let (_, start, end) = self.find(members[0]);
                let tracks = self.moved_by(&members);
                for member in members {
                    let (track, start, end) = self.find(member);
                    it.empty(track, start, end, false);
                }
                if *close {
                    let mut moves = it.at(end, &tracks);
                    it.pull(&mut moves, &tracks, &[], None)?;
                    it.shift(&moves, start as i64 - end as i64)?;
                }
            }
            Edit::Trim { clip, edge, by, alone } | Edit::Roll { clip, edge, by, alone } => {
                let rolls = matches!(edit, Edit::Roll { .. });
                let members = self.members(clip.0, *alone);
                members.into_iter().try_for_each(|member| it.edge(member, *edge, frames(*by, clock), rolls))?;
            }
            Edit::Slide { clip, by, alone } => {
                let by = frames(*by, clock);
                for member in self.members(clip.0, *alone) {
                    let (track, start, end) = it.find(member);
                    let slid: Vec<_> = it.rows[track][start..end].to_vec();
                    // As if the clip were drawn out over what it slides onto, and what it leaves were the other's.
                    let (first, second) = if by > 0 { (Edge::End, Edge::Start) } else { (Edge::Start, Edge::End) };
                    it.edge(member, first, by, true)?;
                    it.edge(member, second, by, true)?;
                    let to = (start as i64 + by) as usize;
                    it.rows[track].splice(to..to + slid.len(), slid);
                }
            }
            Edit::Slip { clip, by, alone } => {
                let members = self.members(clip.0, *alone);
                let by = NTSC.frame_at(*by);
                let slots = it.rows.iter_mut().flatten().flatten().filter(|slot| members.contains(&slot.0));
                slots.for_each(|slot| slot.1 += by);
            }
            Edit::Split { clip, at, alone } => {
                let at = place(*at);
                let mut cut = Vec::new();
                for (track, start, end) in self.members(clip.0, *alone).into_iter().map(|it| self.find(it)) {
                    if start < at && at < end {
                        cut.extend(it.empty(track, at, at, false));
                    }
                }
                it.divide(cut, at);
            }
            // At the source's own rate, one way or the other: each clip goes on from where it is in its source as the first
            // of them starts, or, where that one turns about, as it ends.
            Edit::SetSpeed { clip, speed: to, alone, .. } => {
                let way = if *to == speed(-1, 1) { -1 } else { 1 };
                let members = self.members(clip.0, *alone);
                let (_, first, end) = self.find(members[0]);
                let moment = if self.way(members[0]) == way { first } else { end } as i64;
                for member in members {
                    let (track, start, end) = self.find(member);
                    let was = self.way(member);
                    // Run backwards, a frame is shown from its end.
                    let instant = self.rows[track][start]?.1 + (moment - start as i64) * was + i64::from(was < 0);
                    for n in start..end {
                        let source = instant + (n as i64 - first as i64) * way - i64::from(way < 0);
                        it.rows[track][n] = Some((member, source));
                    }
                    if way < 0 {
                        it.back.insert(member)
                    } else {
                        it.back.remove(&member)
                    };
                }
            }
            // A transition changes no slot, only how two clips are shown about a cut.
            Edit::SetTransition { .. } => {}
            Edit::Move { clip, to, by, alone } => {
                let (members, by) = (self.members(clip.0, *alone), frames(*by, clock));
                let lifted: Vec<_> = members.iter().map(|&it| (it, self.find(it))).collect();
                if lifted.iter().any(|it| it.0 != clip.0 && to.as_ref().is_some_and(|to| track(to) == it.1.0)) {
                    return None;
                }
                for &(tag, (track, start, end)) in &lifted {
                    it.rows[track][start..end].fill(None);
                    it.links.extend(self.links.get(&tag).map(|&link| (tag, link)));
                }
                // Each cuts what it lands on; a group cut by two of them is parted at the first place, each earlier half
                // before it and each later one after.
                let mut cut: BTreeMap<u64, (usize, Vec<Tag>, Vec<Tag>)> = BTreeMap::new();
                for (tag, (from, start, end)) in lifted {
                    let onto = to.as_ref().filter(|_| tag == clip.0).map_or(from, track);
                    let at = usize::try_from(start as i64 + by).ok()?;
                    let row = &mut it.rows[onto];
                    row.resize(row.len().max(at + end - start), None);
                    let links = it.links.clone();
                    let here = it.empty(onto, at, at + end - start, false);
                    // What is still to be laid is in no row, and is not to lose its link for that.
                    it.links.extend(links.into_iter().filter(|link| members.contains(&link.0)));
                    for link in here {
                        let (place, earlier, later) = cut.entry(link).or_insert((at, Vec::new(), Vec::new()));
                        let half = |n: usize| it.rows[onto][n].expect("a half").0;
                        *place = at.min(*place);
                        earlier.push(half(at - 1));
                        later.push(half(at + end - start));
                    }
                    let slots: Vec<_> = self.rows[from][start..end].to_vec();
                    it.rows[onto].splice(at..at + slots.len(), slots);
                }
                for (link, (place, earlier, later)) in cut {
                    let group = it.clips().into_iter().filter(|clip| it.links.get(&clip.0) == Some(&link));
                    let after = group.filter(|clip| !earlier.contains(&clip.0));
                    let after = after.filter(|clip| later.contains(&clip.0) || clip.2 >= place);
                    let after: Vec<_> = after.map(|clip| (clip.0, it.next)).collect();
                    it.links.extend(after);
                    it.next += 1;
                }
            }
            Edit::Lift { from, to, tracks, .. } => {
                let (from, to) = (place(*from), place(*to));
                let cut = tracks.iter().flat_map(|id| it.empty(track(id), from, to, false)).collect();
                it.divide(cut, from);
            }
            Edit::Extract { from, to, .. } => {
                let (from, to) = (place(*from), place(*to));
                let tracks: Vec<usize> = (0..self.rows.len()).filter(|&it| self.in_step[it]).collect();
                let cut = tracks.iter().flat_map(|&track| it.empty(track, from, to, true)).collect();
                it.divide(cut, from);
                let mut moves = it.at(to, &tracks);
                it.pull(&mut moves, &tracks, &[], None)?;
                it.shift(&moves, from as i64 - to as i64)?;
            }
            Edit::Insert { at, clips, .. } | Edit::Overwrite { at, clips, .. } => {
                let at = place(*at);
                let named: Vec<usize> = clips.iter().map(|it| track(&it.0)).collect();
                if matches!(edit, Edit::Insert { .. }) {
                    let long = clips.iter().map(|it| frames(it.1.length, clock)).max()?;
                    let any = named.iter().any(|&it| self.in_step[it]);
                    let moved = |it: &usize| named.contains(it) || (any && self.in_step[*it]);
                    let tracks: Vec<usize> = (0..self.rows.len()).filter(moved).collect();
                    let cut = tracks.iter().flat_map(|&track| it.empty(track, at, at, false)).collect();
                    it.divide(cut, at);
                    let mut moves = it.at(at, &tracks);
                    it.pull(&mut moves, &tracks, &named, None)?;
                    it.shift(&moves, long)?;
                }
                let mut cut = Vec::new();
                for (clip, &track) in clips.iter().zip(&named) {
                    cut.extend(it.empty(track, at, at + frames(clip.1.length, clock) as usize, false));
                    it.fill(track, at, &clip.1, clock);
                }
                it.divide(cut, at);
            }
            _ => unreachable!("not among the random edits"),
        }
        for row in &mut it.rows {
            while row.last() == Some(&None) {
                row.pop();
            }
        }
        Some(it)
    }
}
