//! Random edits against an oracle that knows no list of items: each track written out as a row of slots, one a frame,
//! each holding the clip and the source's frame there or nothing. What an edit does to such a row can be said in a
//! line, so the two share nothing but the question.

use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::{
    Clip, ClipId, Clock, Edge, Edit, History, Item, Items, Kind, Media, MediaId, SequenceId, Timeline, TimelineError,
    TrackChange, TrackId, limits,
};

use crate::{NTSC, Noise, clock, cut, speed};

type Slot = Option<(ClipId, i64)>;

/// A sequence of three tracks of pictures and two of sound, the last of each not kept in step.
struct World {
    timeline: Timeline,
    clock: Clock,
    id: SequenceId,
    tracks: Vec<TrackId>,
    media: MediaId,
}

const IN_STEP: [bool; 5] = [true, true, false, true, false];

fn world(noise: &mut Noise, clips: usize) -> World {
    let clock = clock(NTSC);
    let mut timeline = Timeline::new();
    let media = Media::of_pictures("m", NTSC, None).with_sound(48_000, None);
    let media = timeline.add_media(media).expect("media");
    let id = timeline.add_sequence("s", clock).expect("a sequence");
    let kinds = [Kind::Pictures, Kind::Pictures, Kind::Pictures, Kind::Sound, Kind::Sound];
    let tracks: Vec<_> = kinds.iter().map(|&kind| timeline.add_track(id, kind, "t").expect("a track")).collect();
    for (&track, in_step) in tracks.iter().zip(IN_STEP) {
        let edit = Edit::SetTrack { sequence: id, track, to: TrackChange::InStep(in_step) };
        timeline = timeline.edited(&[edit]).expect("set").0;
        let items = (0..clips).map(|_| {
            let length = noise.within(1, 12);
            if noise.below(3) == 0 { Item::Gap(clock.frames(length)) } else { clip(noise, clock, media, length).into() }
        });
        timeline.lay(id, track, items.collect::<Vec<_>>()).expect("laid");
    }
    World { timeline, clock, id, tracks, media }
}

/// A clip that runs through its source at its own rate, a third of them backwards.
fn clip(noise: &mut Noise, clock: Clock, media: MediaId, length: i64) -> Clip {
    let way = if noise.below(3) == 0 { -1 } else { 1 };
    cut(clock, media, NTSC, noise.within(1_000, 9_000), length)
        .with_speed(speed(way, 1))
        .trimmed(clock.frames(noise.within(-9, 9)), clock.frames(length))
}

impl World {
    /// Each track as slots, up to its last clip.
    fn rows(&self, timeline: &Timeline) -> Vec<Vec<Slot>> {
        let sequence = timeline.sequence(self.id).expect("the sequence");
        let row = |track: &TrackId| {
            let items = &sequence.track(*track).expect("the track").items;
            let frame = self.clock.frame();
            assert_eq!(items.length() % frame, 0);
            let slot = |n: i64| {
                let (_, start, item) = items.at(n * frame).expect("an item");
                let clip = item.clip()?;
                Some((clip.id, clip.place(self.clock, n * frame - start, NTSC).expect("a place")))
            };
            (0..items.length() / frame).map(slot).collect()
        };
        self.tracks.iter().map(row).collect()
    }
}

fn ends(row: &[Slot], id: ClipId) -> (usize, usize) {
    let is = |slot: &Slot| slot.is_some_and(|it| it.0 == id);
    let start = row.iter().position(is).expect("the clip");
    (start, start + row[start..].iter().take_while(|slot| is(slot)).count())
}

/// Where the first clip that starts at or after `at` starts.
fn next_start(row: &[Slot], at: usize) -> Option<usize> {
    (at..row.len()).find(|&n| row[n].is_some() && (n == 0 || row[n - 1].map(|it| it.0) != row[n].map(|it| it.0)))
}

/// Which way a clip runs, by two of its frames; forwards where it has one.
fn way(timeline: &Timeline, world: &World, id: ClipId) -> i64 {
    let sequence = timeline.sequence(world.id).expect("the sequence");
    let mut clips = sequence.tracks.iter().flat_map(|track| track.items.iter().filter_map(|(_, item)| item.clip()));
    if clips.find(|clip| clip.id == id).expect("the clip").speed == speed(-1, 1) { -1 } else { 1 }
}

fn trimmed(mut row: Vec<Slot>) -> Vec<Slot> {
    while row.last() == Some(&None) {
        row.pop();
    }
    row
}

/// What an edit is to do to the rows, or `None` where there is no room for it.
fn oracle(world: &World, rows: &[Vec<Slot>], edit: &Edit) -> Option<Vec<Vec<Slot>>> {
    let mut rows = rows.to_vec();
    let frames = |ticks: i64| ticks / world.clock.frame();
    let of = |rows: &[Vec<Slot>], id: ClipId| {
        rows.iter().position(|row| row.iter().flatten().any(|it| it.0 == id)).expect("the clip")
    };
    let moving = |track: usize| -> Vec<usize> {
        (0..IN_STEP.len()).filter(|&it| it != track && IN_STEP[track] && IN_STEP[it]).collect()
    };
    let close = |row: &mut Vec<Slot>, at: usize, by: usize| -> Option<()> {
        let Some(start) = next_start(row, at) else { return Some(()) };
        let from = start.checked_sub(by)?;
        row.drain(from..start).all(|slot| slot.is_none()).then_some(())
    };
    let open = |row: &mut Vec<Slot>, at: usize, by: usize| {
        if let Some(start) = next_start(row, at) {
            row.splice(start..start, vec![None; by]);
        }
    };
    let run = |from: i64, count: i64, way: i64, id| (0..count).map(move |n| Some((id, from + n * way)));
    match edit {
        Edit::Ripple { clip, edge, by, .. } => {
            let (track, by, way) = (of(&rows, *clip), frames(*by), way(&world.timeline, world, *clip));
            let (start, end) = ends(&rows[track], *clip);
            let (first, last) = (rows[track][start]?.1, rows[track][end - 1]?.1);
            let much = by.unsigned_abs() as usize;
            let (at, grows) = match (edge, by > 0) {
                (Edge::End, true) => {
                    rows[track].splice(end..end, run(last + way, by, way, *clip));
                    (end, true)
                }
                (Edge::End, false) => {
                    rows[track].drain(end - much..end);
                    (end, false)
                }
                (Edge::Start, true) => {
                    rows[track].drain(start..start + much);
                    (start + much, false)
                }
                (Edge::Start, false) => {
                    rows[track].splice(start..start, run(first + by * way, -by, way, *clip));
                    (start, true)
                }
            };
            for other in moving(track) {
                if grows { open(&mut rows[other], at, much) } else { close(&mut rows[other], at, much)? }
            }
        }
        Edit::Trim { clip, edge, by, .. } | Edit::Roll { clip, edge, by, .. } => {
            let rolls = matches!(edit, Edit::Roll { .. });
            let track = of(&rows, *clip);
            let (by, (start, end)) = (frames(*by), ends(&rows[track], *clip));
            let at = if *edge == Edge::Start { start } else { end } as i64;
            let beside = if *edge == Edge::Start { start.checked_sub(1) } else { Some(end) };
            let beside = beside.and_then(|n| rows[track].get(n).copied().flatten()).map(|it| it.0);
            // The slots the edge passes over: they become the clip's where it grows, and where it shrinks they are
            // empty, or in a roll the other clip's.
            let over = at.min(at + by)..at.max(at + by);
            let grows = (*edge == Edge::End) == (by > 0);
            let takes = if grows { Some(*clip) } else { beside.filter(|_| rolls) };
            let gives = if grows { beside.filter(|_| rolls) } else { Some(*clip) };
            if over.start < 0 {
                return None;
            }
            let slots = over.start as usize..over.end as usize;
            if slots.end > rows[track].len() {
                rows[track].resize(slots.end, None);
            }
            if rows[track][slots.clone()].iter().any(|slot| slot.map(|it| it.0) != gives) {
                return None;
            }
            let fill = takes.map(|id| {
                let way = way(&world.timeline, world, id);
                let (start, _) = ends(&rows[track], id);
                (id, rows[track][start].expect("its first").1 - start as i64 * way, way)
            });
            for n in slots {
                rows[track][n] = fill.map(|(id, zero, way)| (id, zero + n as i64 * way));
            }
        }
        Edit::Slide { clip, by, .. } => {
            let roll = |edge| Edit::Roll { clip: *clip, edge, by: *by, alone: true };
            let track = of(&rows, *clip);
            let (start, end) = ends(&rows[track], *clip);
            let slid: Vec<Slot> = rows[track][start..end].to_vec();
            // As if the clip were grown over what it slides onto, and what it leaves were the other's; then put back.
            let (first, second) = if *by > 0 { (Edge::End, Edge::Start) } else { (Edge::Start, Edge::End) };
            let grown = oracle(world, &rows, &roll(first))?;
            let long = if grown[track].len() < end { rows.clone() } else { grown };
            let mut left = oracle(world, &long, &roll(second))?;
            let to = (start as i64 + frames(*by)) as usize;
            if left[track].len() < to + slid.len() {
                left[track].resize(to + slid.len(), None);
            }
            left[track].splice(to..to + slid.len(), slid);
            rows = left;
        }
        Edit::Slip { clip, by, .. } => {
            let by = NTSC.frame_at(*by);
            let track = of(&rows, *clip);
            for slot in rows[track].iter_mut().flatten().filter(|slot| slot.0 == *clip) {
                slot.1 += by;
            }
        }
        Edit::Split { .. } => {}
        Edit::Remove { clip, close: up, .. } => {
            let track = of(&rows, *clip);
            let (start, end) = ends(&rows[track], *clip);
            rows[track][start..end].fill(None);
            if *up {
                rows[track].drain(start..end);
                for other in moving(track) {
                    close(&mut rows[other], end, end - start)?;
                }
            }
        }
        Edit::Lift { from, to, tracks, .. } => {
            for track in tracks {
                let row = &mut rows[world.tracks.iter().position(|it| it == track)?];
                let len = row.len();
                row[(frames(*from) as usize).min(len)..(frames(*to) as usize).min(len)].fill(None);
            }
        }
        Edit::Extract { from, to, .. } => {
            for (row, _) in rows.iter_mut().zip(IN_STEP).filter(|it| it.1) {
                let len = row.len();
                row.drain((frames(*from) as usize).min(len)..(frames(*to) as usize).min(len));
            }
        }
        Edit::Insert { at, clips, .. } | Edit::Overwrite { at, clips, .. } => {
            let at = frames(*at) as usize;
            let place = |id: &TrackId| world.tracks.iter().position(|it| it == id).expect("the track");
            if matches!(edit, Edit::Insert { .. }) {
                let long = clips.iter().map(|it| frames(it.1.length)).max()? as usize;
                let any = clips.iter().any(|it| IN_STEP[place(&it.0)]);
                for (n, row) in rows.iter_mut().enumerate() {
                    if at < row.len() && ((any && IN_STEP[n]) || clips.iter().any(|it| place(&it.0) == n)) {
                        row.splice(at..at, vec![None; long]);
                    }
                }
            }
            for (track, clip) in clips {
                let (row, length) = (&mut rows[place(track)], frames(clip.length));
                let end = at + length as usize;
                row.resize(row.len().max(end), None);
                let way = if clip.speed == speed(-1, 1) { -1 } else { 1 };
                let first = clip.place(world.clock, 0, NTSC).expect("a place");
                row.splice(at..end, run(first, length, way, ClipId(0)));
            }
        }
        _ => unreachable!("not among the random edits"),
    }
    Some(rows.into_iter().map(trimmed).collect())
}

/// An edit of any kind that cuts, of a clip or a place taken at random.
fn random(noise: &mut Noise, world: &World) -> Edit {
    let sequence = world.timeline.sequence(world.id).expect("the sequence");
    let all: Vec<(i64, ClipId, i64)> = sequence
        .tracks
        .iter()
        .flat_map(|it| it.items.iter().filter_map(|(start, item)| Some((start, item.clip()?.id, item.length()))))
        .collect();
    let (start, clip, length) = all[noise.below(all.len() as u64) as usize];
    let frames = |n| world.clock.frames(n);
    let last = sequence.frames();
    let by = frames(noise.within(-4, 4));
    let edge = if noise.below(2) == 0 { Edge::Start } else { Edge::End };
    let from = noise.within(0, last + 3);
    let (from, to) = (frames(from), frames(from + noise.within(1, 9)));
    let laid = |noise: &mut Noise| {
        let first = noise.below(5) as usize;
        let count = if noise.below(3) == 0 { 2 } else { 1 };
        (0..count)
            .map(|n| {
                let length = noise.within(1, 9);
                (world.tracks[(first + n) % 5], self::clip(noise, world.clock, world.media, length))
            })
            .collect::<Vec<_>>()
    };
    let (id, alone) = (world.id, true);
    match noise.below(12) {
        0 | 1 => Edit::Ripple { clip, edge, by, alone },
        2 => Edit::Trim { clip, edge, by, alone },
        3 => Edit::Roll { clip, edge, by, alone },
        4 => Edit::Slide { clip, by, alone },
        5 => Edit::Slip { clip, by: NTSC.frame_time(noise.within(-9, 9)), alone },
        6 => Edit::Split { clip, at: start + frames(noise.within(0, length / frames(1))), alone },
        7 => Edit::Remove { clip, close: noise.below(2) == 0, alone },
        8 => Edit::Lift { sequence: id, from, to, tracks: vec![world.tracks[noise.below(5) as usize]] },
        9 => Edit::Extract { sequence: id, from, to },
        10 => Edit::Insert { sequence: id, at: from, clips: laid(noise) },
        _ => Edit::Overwrite { sequence: id, at: from, clips: laid(noise) },
    }
}

/// Everything a timeline must be, whatever was done to it.
fn whole(world: &World, timeline: &Timeline) {
    let sequence = timeline.sequence(world.id).expect("the sequence");
    let mut ids = std::collections::BTreeSet::new();
    let mut again = world.timeline.clone();
    for track in &sequence.tracks {
        let items: Vec<Item> = track.items.iter().map(|(_, item)| item.clone()).collect();
        let gaps = items.windows(2).any(|pair| pair[0].clip().is_none() && pair[1].clip().is_none());
        assert!(!gaps && items.last().is_none_or(|item| item.clip().is_some()), "a list that is not tidy");
        assert_eq!(Items::new(items.clone()).expect("a list"), track.items);
        assert_eq!((items.len(), items.iter().map(Item::length).sum()), (track.items.len(), track.items.length()));
        assert!(items.iter().filter_map(Item::clip).all(|clip| ids.insert(clip.id)), "an id given twice");
        // Every clip is one that could be laid: checked again, each by itself.
        let bare = items.into_iter().map(|item| match item {
            Item::Clip(clip) => Clip { id: ClipId(0), link: None, ..Clip::clone(&clip) }.into(),
            gap => gap,
        });
        again.lay(world.id, track.id, bare.collect::<Vec<_>>()).expect("laid again");
    }
}

/// Every edit does to the rows what the oracle says, and is refused for want of room where that says there is none.
#[test]
fn each_edit_does_what_its_words_say() {
    let mut noise = Noise(101);
    let mut done = std::collections::BTreeMap::new();
    for round in 0..15 {
        let mut world = world(&mut noise, [3, 12, 60][round % 3]);
        for step in 0..150 {
            let edit = random(&mut noise, &world);
            let before = world.rows(&world.timeline);
            // A trim that leaves nothing of a clip is refused for that, and the oracle has no word for it.
            let edited = world.timeline.edited(std::slice::from_ref(&edit));
            let name = format!("{edit:?}").split([' ', '{']).next().expect("a name").to_owned();
            let count = done.entry(name).or_insert((0, 0));
            let (after, said) = match edited {
                Ok(it) => it,
                Err(refused) => {
                    count.1 += 1;
                    match refused.why {
                        TimelineError::NoRoom(_) => {
                            assert_eq!(oracle(&world, &before, &edit), None, "round {round}, step {step}: {edit:?}");
                        }
                        TimelineError::TooShort { .. }
                        | TimelineError::NothingBeside(_)
                        | TimelineError::NotWithin(_) => {}
                        why => panic!("{edit:?}: {why}"),
                    }
                    continue;
                }
            };
            count.0 += 1;
            let Some(want) = oracle(&world, &before, &edit) else {
                panic!("round {round}, step {step}: {edit:?} was let in")
            };
            let rows = world.rows(&after);
            let pictures = |rows: &[Vec<Slot>]| -> Vec<Vec<Option<i64>>> {
                rows.iter().map(|row| row.iter().map(|slot| slot.map(|it| it.1)).collect()).collect()
            };
            assert_eq!(pictures(&rows), pictures(&want), "round {round}, step {step}: {edit:?}");
            // Each slot is the clip it was, or one the edit says it made.
            for (slot, want) in rows.iter().flatten().zip(want.iter().flatten()) {
                let (Some((id, _)), Some((was, _))) = (slot, want) else { continue };
                assert!(id == was || said.clips.contains(id), "{edit:?}: {id} was {was}");
            }
            let ids = |rows: &[Vec<Slot>]| {
                rows.iter().flatten().flatten().map(|it| it.0).collect::<std::collections::BTreeSet<_>>()
            };
            let (had, has) = (ids(&before), ids(&rows));
            assert!(
                said.gone.iter().eq(had.difference(&has)) || sorted(&said.gone).iter().eq(had.difference(&has)),
                "{edit:?}"
            );
            assert!(sorted(&said.clips).iter().eq(has.difference(&had)), "{edit:?}");
            whole(&world, &after);
            world.timeline = after;
            if world.timeline.sequence(world.id).expect("it").length() == 0 {
                break;
            }
        }
    }
    for (name, (made, refused)) in done {
        assert!(made > 40, "{name} was made {made} times and refused {refused}");
    }
}

/// A list is kept in runs of 128, and is tidy across where one ends: a clip taken away beside a gap that is in the
/// next run or the last leaves one gap, at every place about two such ends.
#[test]
fn a_list_is_tidy_where_its_runs_meet() {
    let clock = clock(NTSC);
    for shift in 0..2 {
        let (mut timeline, id, track) = crate::one(clock);
        let media = timeline.add_media(Media::of_pictures("m", NTSC, None)).expect("media");
        let frames = clock.frames(2);
        let item = |n| if n % 2 == shift { cut(clock, media, NTSC, 9, 2).into() } else { Item::Gap(frames) };
        timeline.lay(id, track, (0..301).map(item).collect::<Vec<_>>()).expect("laid");
        let items = timeline.sequence(id).and_then(|it| it.track(track)).expect("it").items.clone();
        for (index, (start, item)) in items.iter().enumerate().filter(|(n, _)| (120..136).contains(&(n % 128))) {
            let Some(clip) = item.clip().map(|it| it.id) else { continue };
            for edit in [
                Edit::Remove { clip, close: false, alone: true },
                Edit::Remove { clip, close: true, alone: true },
                Edit::Trim { clip, edge: Edge::Start, by: clock.frames(1), alone: true },
                Edit::Trim { clip, edge: Edge::End, by: clock.frames(1), alone: true },
                Edit::Extract { sequence: id, from: start - frames, to: start + clock.frames(1) },
            ] {
                let after = timeline.edited(std::slice::from_ref(&edit)).expect("made").0;
                let items = &after.sequence(id).and_then(|it| it.track(track)).expect("it").items;
                let walked: Vec<Item> = items.iter().map(|(_, item)| item.clone()).collect();
                assert_eq!(Items::new(walked.clone()).expect("a list"), *items);
                let gaps =
                    walked.windows(2).filter(|pair| pair[0].clip().is_none() && pair[1].clip().is_none()).count();
                assert_eq!(gaps, 0, "item {index}: {edit:?}");
            }
        }
    }
}

fn sorted(ids: &[ClipId]) -> Vec<ClipId> {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids
}

/// Undone one after the other, a hundred random steps give back every timeline there was, and redone every one again.
#[test]
fn undo_gives_back_what_was() {
    let mut noise = Noise(103);
    for _ in 0..10 {
        let mut world = world(&mut noise, 20);
        let mut history = History::new(world.timeline.clone());
        let mut states = vec![(String::new(), world.timeline.clone())];
        for n in 0..100 {
            let edits: Vec<Edit> = (0..=noise.below(2)).map(|_| random(&mut noise, &world)).collect();
            let before = history.now().clone();
            if history.edit(&format!("step {n}"), &edits).is_ok() {
                states.push((format!("step {n}"), history.now().clone()));
            } else {
                assert_eq!(history.now(), &before, "a refusal changed the timeline");
            }
            world.timeline = history.now().clone();
            if world.timeline.sequence(world.id).expect("it").length() == 0 {
                break;
            }
        }
        assert!(states.len() > 20);
        for pair in states.windows(2).rev() {
            assert_eq!(history.now(), &pair[1].1);
            assert_eq!(history.undo(), Some(pair[1].0.as_str()));
            assert_eq!(history.now(), &pair[0].1);
        }
        assert_eq!(history.undo(), None);
        for state in &states[1..] {
            assert_eq!(history.redo(), Some(state.0.as_str()));
            assert_eq!(history.now(), &state.1);
        }
        assert_eq!(history.redo(), None);
    }
}

/// In a track of 10,000 clips an edit writes a run or two and shares the rest, so undo costs little to keep.
#[test]
fn an_edit_shares_what_it_did_not_touch() {
    let clock = clock(FrameRate::integer(24));
    let (mut timeline, id, track) = crate::one(clock);
    let media = timeline.add_media(Media::of_pictures("m", NTSC, None)).expect("media");
    let clips: Vec<Item> = (0..10_000).map(|n| cut(clock, media, NTSC, n, 5).into()).collect();
    timeline.lay(id, track, clips).expect("laid");
    let items = |timeline: &Timeline| timeline.sequence(id).and_then(|it| it.track(track)).expect("it").items.clone();
    let before = items(&timeline);
    for index in [0, 1, 127, 128, 5_000, 9_999] {
        let clip = before.iter().nth(index).and_then(|(_, item)| Some(item.clip()?.id)).expect("a clip");
        let edit = Edit::Ripple { clip, edge: Edge::End, by: clock.frames(3), alone: true };
        let after = items(&timeline.edited(&[edit]).expect("made").0);
        let (shared, of) = after.shared_with(&before);
        assert!(of - shared <= 3 && of > 70, "clip {index}: {shared} of {of} runs shared");
        assert_eq!(after.length(), before.length() + clock.frames(3));
    }
    // And a thousand edits in one place do not leave a thousand runs.
    let mut now = timeline;
    for n in 0..1_000 {
        let at = clock.frames(2_503 + 7 * n);
        let laid = vec![(track, cut(clock, media, NTSC, 5, 1))];
        now = now.edited(&[Edit::Insert { sequence: id, at, clips: laid }]).expect("inserted").0;
    }
    let after = items(&now);
    assert!(after.len() > 11_500 && after.len() <= limits::ITEMS);
    assert!(
        after.shared_with(&after).1 < after.len() / 40,
        "{} runs of {} items",
        after.shared_with(&after).1,
        after.len()
    );
}
