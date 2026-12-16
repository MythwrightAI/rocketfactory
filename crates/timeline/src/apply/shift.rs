//! What moves with an edit that takes time out of a sequence or puts some in.

use std::collections::HashMap;
use std::ops::Range;

use crate::items::Spans;
use crate::{ClipId, Item, LinkId, TimelineError, marker};

use super::Done;
use super::work::{Member, Moves, Work};

/// Linked clips by their links: the track of each, its place there and its id.
type Partners = HashMap<LinkId, Vec<(usize, usize, ClipId)>>;

/// How many times what is pulled along is looked for run by run before every link is looked up.
const PASSES: usize = 8;

impl Work<'_> {
    /// The tracks an edit of `members` that takes time out or puts some in moves: their own, and every one kept in step
    /// where one of theirs is.
    pub(super) fn moved_by(&self, members: &[Member]) -> Vec<usize> {
        let in_step = self.any_in_step(members);
        let own = |track: usize| members.iter().any(|it| it.track == track);
        let moved = |&it: &usize| own(it) || (in_step && self.sequence.tracks[it].in_step);
        (0..self.sequence.tracks.len()).filter(moved).collect()
    }

    /// The first clip that starts at or after `at` on each of `tracks`.
    pub(super) fn moves_at(&self, at: i64, tracks: &[usize]) -> Moves {
        let first = |it| if tracks.contains(&it) { self.items(it).clip_from(at).map(|it| it.0) } else { None };
        (0..self.sequence.tracks.len()).map(first).collect()
    }

    /// Takes into `moves` what is linked with a clip that moves and stands before the first that does on its own track,
    /// on those of `tracks` that are kept in step. With it goes all that follows it there, and what is linked with those
    /// in turn. `fixed` are the tracks on which nothing more can, and `but` the clip an edit was asked to part from what
    /// it is linked with.
    ///
    /// Each pass looks only at what the one before it pulled along, so no clip is looked at twice as one that moves. The
    /// first few find its partners by the lowest and highest links of each run, which is quick where one or two clips go
    /// along. Where links cross for a long way, as no one cuts them but a file may have them, they are then looked up.
    pub(super) fn pull(&self, moves: &mut Moves, tracks: &[usize], fixed: &[usize], but: Option<ClipId>) -> Done {
        let in_step: Vec<usize> = self.in_step().into_iter().filter(|it| tracks.contains(it)).collect();
        let len = |track: usize| self.items(track).len();
        let mut fresh: Vec<(usize, Range<usize>)> =
            moves.iter().enumerate().filter_map(|(track, from)| Some((track, (*from)?..len(track)))).collect();
        let mut looked_up: Option<Partners> = None;
        for pass in 0.. {
            let still = |track: usize| 0..moves[track].unwrap_or(len(track));
            let mut pulled: Vec<Option<(usize, ClipId, ClipId)>> = vec![None; moves.len()];
            if pass < PASSES {
                // Most runs have no link that could be on both sides, and their lowest and highest say so.
                let stays = Spans::new(in_step.iter().flat_map(|&it| self.items(it).spans(still(it))));
                let moved: HashMap<LinkId, ClipId> = fresh
                    .iter()
                    .flat_map(|(it, places)| {
                        self.items(*it).links(places.clone(), &stays).map(|(_, id, link)| (link, id))
                    })
                    .collect();
                if moved.is_empty() {
                    return Ok(());
                }
                let near = Spans::new(fresh.iter().flat_map(|(it, places)| self.items(*it).spans(places.clone())));
                for &track in &in_step {
                    let mut linked = self.items(track).links(still(track), &near).filter(|it| Some(it.1) != but);
                    pulled[track] = linked.find_map(|(at, id, link)| Some((at, id, *moved.get(&link)?)));
                }
            } else {
                let partners = looked_up.get_or_insert_with(|| self.partners(&in_step));
                let every = Spans::every();
                for (track, places) in &fresh {
                    for (_, with, link) in self.items(*track).links(places.clone(), &every) {
                        let linked = partners.get(&link).into_iter().flatten().copied();
                        for (other, at, id) in linked.filter(|it| Some(it.2) != but && still(it.0).contains(&it.1)) {
                            if pulled[other].is_none_or(|it| at < it.0) {
                                pulled[other] = Some((at, id, with));
                            }
                        }
                    }
                }
            }
            fresh.clear();
            for (track, found) in pulled.into_iter().enumerate() {
                let Some((place, clip, with)) = found else { continue };
                if fixed.contains(&track) {
                    let track = self.sequence.tracks[track].id;
                    return Err(TimelineError::HeldByLink { clip, track, with });
                }
                fresh.push((track, place..moves[track].unwrap_or(len(track))));
                moves[track] = Some(place);
            }
            if fresh.is_empty() {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Every linked clip on `tracks`.
    fn partners(&self, tracks: &[usize]) -> Partners {
        let mut partners = Partners::new();
        let every = Spans::every();
        for &track in tracks {
            for (place, id, link) in self.items(track).links(0..self.items(track).len(), &every) {
                partners.entry(link).or_default().push((track, place, id));
            }
        }
        partners
    }

    /// Moves what `moves` says by `by`, later or, below nothing, earlier. Earlier is refused, naming each track, where one
    /// has less than that empty before the first clip to move.
    pub(super) fn shift(&mut self, moves: &Moves, by: i64) -> Done {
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

    pub(super) fn any_in_step(&self, members: &[Member]) -> bool {
        members.iter().any(|it| self.sequence.tracks[it.track].in_step)
    }

    /// Moves the sequence's markers with what moves as `by` ticks come in at `at`.
    /// A range that ends there ends there still, unless it is what it marks that `grew`.
    pub(super) fn came(&mut self, at: i64, by: i64, grew: bool) -> Done {
        let later = |it: i64, moves: bool| if moves { it.saturating_add(by) } else { it };
        self.markers(|it| later(it, it >= at), |it| later(it, it > at || (it == at && grew)))
    }

    /// Moves the sequence's markers with what moves as a range is taken out; those in it go to its start.
    pub(super) fn taken(&mut self, from: i64, to: i64) -> Done {
        let sent = |it: i64| if it >= to { it - (to - from) } else { it.min(from) };
        self.markers(sent, sent)
    }

    /// Sends each marker's start through `start`, and the end of one with a length through `end`.
    pub(super) fn markers(&mut self, start: impl Fn(i64) -> i64, end: impl Fn(i64) -> i64) -> Done {
        if let Some(markers) = marker::moved(&self.sequence.markers, start, end) {
            self.sequence.markers = marker::sorted(markers, true)?;
        }
        Ok(())
    }
}
