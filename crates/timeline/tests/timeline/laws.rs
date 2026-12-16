//! Random edits against an oracle that knows no list of items (`rows`), linked clips and all; and undo.

use std::collections::{BTreeMap, BTreeSet};

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::{
    Clip, ClipId, Clock, Edge, Edit, Effect, History, Item, Items, Key, Keys, Kind, Leaves, LinkId, Marker, MarkerId,
    Media, MediaId, On, Param, Refused, SequenceId, Setting, Source, Timecode, Timeline, TimelineError, TrackChange,
    TrackId, Transition, limits,
};

use crate::rows::Rows;
use crate::{NTSC, Noise, clock, cut, speed};

/// A sequence of three tracks of pictures and two of sound, all kept in step or the last of each not.
struct World {
    timeline: Timeline,
    clock: Clock,
    id: SequenceId,
    tracks: Vec<TrackId>,
    media: MediaId,
}

fn world(noise: &mut Noise, clips: usize) -> World {
    let last = noise.below(2) == 0;
    let in_step = [true, true, last, true, last];
    let clock = clock(NTSC);
    let mut timeline = Timeline::new();
    let media = Media::of_pictures("m", NTSC, None).with_sound(48_000, None);
    let media = timeline.add_media(media).expect("media");
    let id = timeline.add_sequence("s", clock).expect("a sequence");
    let kinds = [Kind::Pictures, Kind::Pictures, Kind::Pictures, Kind::Sound, Kind::Sound];
    let tracks: Vec<_> = kinds.iter().map(|&kind| timeline.add_track(id, kind, "t").expect("a track")).collect();
    for (&track, in_step) in tracks.iter().zip(in_step) {
        let edit = Edit::SetTrack { sequence: id, track, to: TrackChange::InStep(in_step) };
        timeline = timeline.edited(&[edit]).expect("set").0;
        let items = (0..clips).map(|_| {
            let length = noise.within(1, 12);
            if noise.below(3) == 0 { Item::Gap(clock.frames(length)) } else { clip(noise, clock, media, length).into() }
        });
        timeline.lay(id, track, items.collect::<Vec<_>>()).expect("laid");
    }
    let mut world = World { timeline, clock, id, tracks, media };
    for _ in 0..clips {
        world.link(noise);
    }
    world
}

impl World {
    /// Links clips of two or three tracks that stand near each other, so that some start together, and more start before
    /// or after the others, as sound is cut earlier or later than its picture.
    fn link(&mut self, noise: &mut Noise) {
        let sequence = self.timeline.sequence(self.id).expect("the sequence");
        let near = noise.within(0, sequence.length());
        let first = noise.below(5) as usize;
        let on = |track: usize| Some(sequence.tracks[track].items.at(near)?.2.clip()?.id);
        let clips: Vec<ClipId> = (0..=1 + noise.below(2) as usize).filter_map(|n| on((first + 2 * n) % 5)).collect();
        self.timeline = self.timeline.edited(&[Edit::Link { clips }]).expect("linked").0;
    }

    /// Each linked clip on a track kept in step, with its link and the tick its own zero is at.
    fn zeros(&self, timeline: &Timeline) -> BTreeMap<ClipId, (LinkId, i64)> {
        let sequence = timeline.sequence(self.id).expect("the sequence");
        let tracks = sequence.tracks.iter().filter(|track| track.in_step);
        let zero = |(start, item): (i64, &Item)| {
            let clip = item.clip()?;
            Some((clip.id, (clip.link?, start - clip.head)))
        };
        tracks.flat_map(|track| track.items.iter().filter_map(zero)).collect()
    }
}

/// The clip an edit names and whether it is alone, where it names one, and the same edit naming another.
fn named(edit: &Edit) -> Option<(ClipId, bool)> {
    match edit {
        Edit::Ripple { clip, alone, .. }
        | Edit::Trim { clip, alone, .. }
        | Edit::Roll { clip, alone, .. }
        | Edit::Slide { clip, alone, .. }
        | Edit::Slip { clip, alone, .. }
        | Edit::Split { clip, alone, .. }
        | Edit::Move { clip, alone, .. }
        | Edit::SetSpeed { clip, alone, .. }
        | Edit::Remove { clip, alone, .. } => Some((*clip, *alone)),
        _ => None,
    }
}

/// Whether a refusal is one this edit of this timeline may come to, in these random runs. Any other is a fault, though it
/// is said in a sentence: an edit that would leave what the timeline's own checks refuse is refused by them, and to
/// count that as fair would hide the very fault that is looked for. Each pair here was seen in a run of forty times as
/// many; what was not seen is not let in.
pub(crate) fn fair(edit: &Edit, why: &TimelineError, before: &Timeline) -> bool {
    use TimelineError as Why;
    // Numbers near the most there may be, which moving on, or a finer clock, takes past it.
    let far = before.sequences().any(|it| {
        let last = it.markers.iter().map(|marker| marker.at).max().unwrap_or(0);
        last.max(it.first) > limits::TICKS / 100
    });
    let settings = || clips_in(before).flat_map(|clip| clip.effects.iter()).flat_map(|it| it.params.values());
    let far_key = || {
        let keys = settings().filter_map(|it| if let Param::Keyed(keys) = it { Some(keys.all()) } else { None });
        keys.flatten().any(|key| key.at.abs() > limits::TICKS / 100)
    };
    let trims = matches!(edit, Edit::Trim { .. } | Edit::Ripple { .. } | Edit::Roll { .. } | Edit::Slide { .. });
    match why {
        Why::NoRoom(_) => trims || matches!(edit, Edit::Remove { close: true, .. } | Edit::Extract { .. }),
        Why::HeldByLink { .. } => matches!(edit, Edit::Ripple { .. } | Edit::Insert { .. }),
        Why::TooShort { .. } => trims,
        Why::NothingBeside(_) => matches!(edit, Edit::Roll { .. }),
        Why::NotWithin(_) => matches!(edit, Edit::Split { .. }),
        Why::TransitionRoom { .. } => trims || matches!(edit, Edit::Split { .. } | Edit::SetTransition { .. }),
        Why::Unalike(_) => matches!(edit, Edit::SetSpeed { stretch: true, .. }),
        Why::MovedBeforeStart { .. } => matches!(edit, Edit::Move { .. }),
        // Onto the track of one it is linked with, or sound cut within a frame onto a track of pictures.
        Why::NoMove { why, .. } => matches!(**why, Why::LinkedOnOneTrack(_) | Why::NotWhole { .. }),
        // Where another clock left sound cut within a frame: pictures are not cut there, nor moved by its length.
        Why::NotWhole { .. } => matches!(edit, Edit::Split { .. } | Edit::Remove { close: true, .. }),
        Why::Length => match edit {
            Edit::SetTransition { to: Some(turn), .. } => turn.length() == 0,
            Edit::SetClock { .. } | Edit::Ripple { .. } | Edit::Insert { .. } => far,
            _ => false,
        },
        // A key goes where the moment it was on goes, which a finer clock takes past the most.
        Why::Keys("A key is too far from its clip.") => matches!(edit, Edit::SetClock { .. }) && far_key(),
        _ => false,
    }
}

/// Every clip of every sequence.
fn clips_in(timeline: &Timeline) -> impl Iterator<Item = &Clip> {
    let tracks = timeline.sequences().flat_map(|it| it.tracks.iter());
    tracks.flat_map(|track| track.items.iter().filter_map(|it| it.1.clip().map(AsRef::as_ref)))
}

fn naming(edit: &Edit, id: ClipId) -> Edit {
    let mut edit = edit.clone();
    match &mut edit {
        Edit::Ripple { clip, .. }
        | Edit::Trim { clip, .. }
        | Edit::Roll { clip, .. }
        | Edit::Slide { clip, .. }
        | Edit::Slip { clip, .. }
        | Edit::Split { clip, .. }
        | Edit::Move { clip, to: None, .. }
        | Edit::SetSpeed { clip, .. }
        | Edit::Remove { clip, .. } => *clip = id,
        _ => {}
    }
    edit
}

/// A clip that runs through its source at its own rate, a third of them backwards.
fn clip(noise: &mut Noise, clock: Clock, media: MediaId, length: i64) -> Clip {
    let way = if noise.below(3) == 0 { -1 } else { 1 };
    // Some with markers of their own in any order, as near as a tick apart, and their ids in any order or none yet.
    let marker = |noise: &mut Noise| {
        let each = if noise.below(2) == 0 { clock.frame() } else { 1 };
        let id = if noise.below(2) == 0 { noise.below(1 << 40) } else { 0 };
        Marker { id: MarkerId(id), ..Marker::new(noise.within(-9, 9) * each, "m") }
    };
    let markers = (0..noise.below(6).saturating_sub(2)).map(|_| marker(noise)).collect();
    let link = (noise.below(6) == 0).then_some(LinkId(0));
    let clip = cut(clock, media, NTSC, noise.within(1_000, 9_000), length)
        .with_speed(speed(way, 1))
        .trimmed(clock.frames(noise.within(-9, 9)), clock.frames(length));
    Clip { markers, link, ..clip }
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
    let (id, alone) = (world.id, noise.below(4) == 0);
    match noise.below(19) {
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
        11 => Edit::Overwrite { sequence: id, at: from, clips: laid(noise) },
        12 | 13 => {
            let to = (noise.below(2) == 0).then(|| world.tracks[noise.below(5) as usize]);
            Edit::Move { clip, to, by: frames(noise.within(-12, 12)), alone }
        }
        14 | 15 => {
            let speed = speed([-1, 1][noise.below(2) as usize], 1);
            Edit::SetSpeed { clip, speed, stretch: noise.below(3) == 0, alone }
        }
        _ => {
            let (before, after) = (frames(noise.within(0, 3)), frames(noise.within(0, 3)));
            let to = Some(Transition::new("x", before, after));
            Edit::SetTransition { clip, edge, to: to.filter(|_| noise.below(5) > 0) }
        }
    }
}

/// Everything a timeline must be, whatever was done to it.
fn whole(world: &World, timeline: &Timeline) {
    assert_eq!(timeline.check(), Ok(()));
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
        // Every clip is one that could be laid, and every transition fits its cut: checked again.
        let bare = items.into_iter().map(|item| match item {
            Item::Clip(clip) => Clip { id: ClipId(0), link: None, ..Clip::clone(&clip) }.into(),
            gap => gap,
        });
        again.lay(world.id, track.id, bare.collect::<Vec<_>>()).expect("laid again");
    }
}

/// Every edit does to the rows what the oracle says, links and all, and is refused for want of room where that says
/// there is none. An edit of linked clips is the same whichever of them it names. And clips linked before it and after
/// are as far from each other as they were, but those one of which it was asked to edit alone.
#[test]
fn each_edit_does_what_its_words_say() {
    let mut noise = Noise(101);
    let mut done: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    let (mut apart, mut pulled) = (0, 0);
    for round in 0..24 {
        let mut world = world(&mut noise, [3, 12, 60][round % 3]);
        for step in 0..150 {
            if noise.below(6) == 0 {
                world.link(&mut noise);
            }
            let edit = random(&mut noise, &world);
            let at = format!("round {round}, step {step}: {edit:?}");
            let before = Rows::of_timeline(&world.timeline, world.id);
            let edited = world.timeline.edited(std::slice::from_ref(&edit));
            let name = format!("{edit:?}").split([' ', '{']).next().expect("a name").to_owned();
            let count = done.entry(name).or_default();

            let linked = named(&edit).filter(|it| !it.1).map(|it| it.0);
            let zeros = world.zeros(&world.timeline);
            let sequence = world.timeline.sequence(world.id).expect("the sequence");
            let clips = || sequence.tracks.iter().flat_map(|track| track.items.iter().filter_map(|(_, it)| it.clip()));
            let link = named(&edit).and_then(|it| clips().find(|clip| clip.id == it.0)?.link);
            for other in clips().filter(|clip| linked.is_some() && link.is_some() && clip.link == link) {
                let same = world.timeline.edited(&[naming(&edit, other.id)]);
                // A split is refused where the clip named is not at its place, though another linked with it is; and
                // for that alone may one be let in and the other not.
                let outside =
                    |it: &Result<_, Refused>| matches!(it, Err(Refused { why: TimelineError::NotWithin(_), .. }));
                let split = matches!(edit, Edit::Split { .. });
                let within = !split || !(outside(&edited) || outside(&same));
                if within {
                    assert_eq!(same, edited, "{at}: named by {}", other.id);
                    count[2] += usize::from(Some(other.id) != linked);
                }
            }

            let (after, said) = match edited {
                Ok(it) => it,
                Err(refused) => {
                    count[1] += 1;
                    assert!(fair(&edit, &refused.why, &world.timeline), "{at}: {refused}");
                    let room = matches!(
                        refused.why,
                        TimelineError::NoRoom(_)
                            | TimelineError::HeldByLink { .. }
                            | TimelineError::MovedBeforeStart { .. }
                    );
                    if room {
                        assert_eq!(before.made(&edit, world.clock), None, "{at}");
                    }
                    continue;
                }
            };
            count[0] += 1;
            let Some(want) = before.made(&edit, world.clock) else { panic!("{at} was let in") };
            let rows = Rows::of_timeline(&after, world.id);
            if let Err(why) = rows.same(&want) {
                panic!("{at}: {why}");
            }

            let ids =
                |rows: &Rows| rows.rows.iter().flatten().flatten().map(|it| ClipId(it.0)).collect::<BTreeSet<_>>();
            let (had, has) = (ids(&before), ids(&rows));
            assert!(sorted(&said.gone).iter().eq(had.difference(&has)), "{at}");
            assert!(sorted(&said.clips).iter().eq(has.difference(&had)), "{at}");

            let now = world.zeros(&after);
            // A change of speed puts the zero of every one at one place; the oracle has where each is in its source.
            let zeros = if matches!(edit, Edit::SetSpeed { .. }) { BTreeMap::new() } else { zeros };
            for (a, (link, zero)) in &zeros {
                for (b, (_, other)) in zeros.iter().filter(|it| it.1.0 == *link && it.0 > a) {
                    let (Some(x), Some(y)) = (now.get(a), now.get(b)) else { continue };
                    let alone = named(&edit).is_some_and(|it| it.1 && (it.0 == *a || it.0 == *b));
                    if x.0 == y.0 && !alone {
                        assert_eq!(x.1 - y.1, zero - other, "{at}: {a} and {b} are out of step");
                        apart += usize::from(zero != other);
                        pulled += usize::from(x.1 != *zero);
                    }
                }
            }
            whole(&world, &after);
            world.timeline = after;
            if world.timeline.sequence(world.id).expect("it").length() == 0 {
                break;
            }
        }
    }
    for (name, [made, refused, others]) in done {
        assert!(made > 40, "{name} was made {made} times, refused {refused} and named by another {others}");
    }
    assert!(apart > 1_000 && pulled > 1_000, "{apart} and {pulled}");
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

/// Through random edits, changes of clock and all, of sequences that show each other, with markers and transitions in
/// them and some of their numbers near the most there may be: whatever is let in passes every check a timeline is held
/// to as it is laid, and whatever is refused changes nothing.
#[test]
fn whatever_is_let_in_passes_every_check() {
    let mut noise = Noise(109);
    let rates = [(24, 1), (25, 1), (30_000, 1001), (30, 1), (50, 1), (60, 1)].map(|it| FrameRate::new(it.0, it.1));
    let (mut made, mut refused, mut clocks) = (0, 0, 0);
    for _ in 0..40 {
        let mut world = world(&mut noise, 8);
        // A parent that shows it twice on each of three tracks, and what is far along it.
        let parent = world.timeline.add_sequence("parent", clock(rates[noise.below(6) as usize])).expect("a sequence");
        let clock = world.timeline.sequence(parent).expect("it").clock;
        for _ in 0..3 {
            let track = world.timeline.add_track(parent, Kind::Pictures, "V").expect("a track");
            let clip = || Clip::new(Source::Sequence(world.id), RationalTime::new(2, 1), clock.frames(12)).into();
            world.timeline.lay(parent, track, [clip(), clip()]).expect("laid");
        }
        let far = [0, limits::TICKS / 5, limits::TICKS - 1][noise.below(3) as usize];
        world.timeline.set_timecode(world.id, Timecode::of(NTSC), far).expect("labelled");
        for step in 0..60 {
            let now = world.timeline.sequence(world.id).expect("the sequence").clock;
            let sequence = [world.id, world.id, parent][noise.below(3) as usize];
            let edit = match noise.below(10) {
                0 => {
                    let samples = [8_000, 44_100, 48_000, 96_000][noise.below(4) as usize];
                    let clock = Clock::new(rates[noise.below(6) as usize], samples).expect("a clock");
                    Edit::SetClock { sequence, clock }
                }
                1 | 2 => {
                    let at = [noise.within(0, 400) * now.frame(), limits::TICKS - noise.within(0, 9)];
                    let length = noise.within(0, 30) * now.frame();
                    let marker = Marker { length, ..Marker::new(at[usize::from(noise.below(6) == 0)], "m") };
                    Edit::SetMarker { on: On::Sequence(sequence), marker }
                }
                3 | 4 if clips_of(&world) > 0 => {
                    let sequence = world.timeline.sequence(world.id).expect("the sequence");
                    let all = sequence.tracks.iter().flat_map(|track| track.items.iter().filter_map(|it| it.1.clip()));
                    let all: Vec<_> = all.collect();
                    let clip = all[noise.below(all.len() as u64) as usize];
                    // Some near the most there may be, and some so near each other that another clock brings two to one tick.
                    let far = [limits::TICKS, 40 * now.frame(), 9, 9][noise.below(4) as usize];
                    let key = Key {
                        at: noise.within(-far, far),
                        value: Setting::Number(noise.within(-9, 9) as f64),
                        leaves: [Leaves::Held, Leaves::Straight, Leaves::EASE][noise.below(3) as usize],
                    };
                    match clip.effects.first().filter(|_| noise.below(4) > 0) {
                        Some(effect) => {
                            let name = ["a", "b"][noise.below(2) as usize].into();
                            Edit::SetKey { clip: clip.id, effect: effect.id, name, key }
                        }
                        None => {
                            // Half with a second key a tick or a few after the first.
                            let next = Key { at: key.at + 1 + noise.below(5) as i64, ..key.clone() };
                            let two = noise.below(2) == 0 && next.at <= limits::TICKS;
                            let keys = if two { vec![key, next] } else { vec![key] };
                            let effect = Effect::new("x").with("a", Param::Keyed(Keys::new(&keys).expect("keys")));
                            Edit::SetEffect { clip: clip.id, effect, place: None }
                        }
                    }
                }
                _ => {
                    world.clock = now;
                    if clips_of(&world) == 0 {
                        break;
                    }
                    random(&mut noise, &world)
                }
            };
            let before = world.timeline.clone();
            match world.timeline.edited(std::slice::from_ref(&edit)) {
                Ok((timeline, _)) => {
                    assert_eq!(timeline.check(), Ok(()), "step {step}: {edit:?}");
                    made += 1;
                    clocks += usize::from(matches!(edit, Edit::SetClock { .. }));
                    world.timeline = timeline;
                }
                Err(why) => {
                    assert!(fair(&edit, &why.why, &world.timeline), "step {step}: {edit:?}: {why}");
                    refused += 1;
                }
            }
            assert_eq!(before.check(), Ok(()));
        }
    }
    assert!(made > 800 && refused > 100 && clocks > 60, "{made} made, {refused} refused, {clocks} of them clocks");
}

fn clips_of(world: &World) -> usize {
    let sequence = world.timeline.sequence(world.id).expect("the sequence");
    sequence.tracks.iter().flat_map(|track| track.items.iter()).filter(|it| it.1.clip().is_some()).count()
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
            match history.edit(&format!("step {n}"), &edits) {
                Ok(_) => states.push((format!("step {n}"), history.now().clone())),
                Err(refused) => {
                    let (edit, why) = (&edits[refused.edit], &refused.why);
                    // The first of a list may take away what the next one names.
                    let gone = refused.edit > 0 && matches!(why, TimelineError::NoSuchClip(_));
                    assert!(gone || fair(edit, why, &before), "{edit:?}: {why}");
                    assert_eq!(history.now(), &before, "a refusal changed the timeline");
                }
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
