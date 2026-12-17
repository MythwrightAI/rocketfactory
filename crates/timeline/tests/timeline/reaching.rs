//! Where a clip stands in its source for sound, and what is heard until when (commit 3 of card 93).
//!
//! `Clip::reach` is held to `Clip::place` at every tick, and, exactly, to a sum from the clip's zero: its place at the
//! zero is its start, and each tick on it moves by `Clip::motion`'s `v + a/2`. `Timeline::heard_until` is held to
//! `Timeline::heard` at every sample it says nothing changes over, on random sequences of sound with every kind of
//! speed, transitions, and sequences nested three deep.

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_timeline::{
    Clip, Clock, Item, Kind, Layer, Media, Ramp, Reach, SequenceId, Shows, Source, Speed, SpeedKey, Timeline,
    TimelineError, Transition,
};

use crate::{Noise, speed};

/// A fraction in lowest terms, its denominator positive; every operation checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Exact(i128, i128);

impl Exact {
    fn new(num: i128, den: i128) -> Self {
        let (mut a, mut b) = (num.unsigned_abs(), den.unsigned_abs());
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let by = a.max(1) as i128 * den.signum();
        Self(num / by, den / by)
    }

    fn plus(self, other: Self) -> Self {
        let num = self.0.checked_mul(other.1).and_then(|it| it.checked_add(other.0.checked_mul(self.1)?));
        Self::new(num.expect("fits"), self.1.checked_mul(other.1).expect("fits"))
    }

    fn of(reach: &Reach) -> Self {
        let [(a, b), (c, d)] = reach.parts();
        Self::new(i128::from(reach.index()), 1).plus(Self::new(a, b)).plus(Self::new(c, d))
    }
}

/// Ramps of every kind: straight and held, turning about, frozen, a freeze of many speeds.
fn ramps() -> Vec<Speed> {
    let ramp = |keys: &[(i64, i32, bool)]| {
        let keys: Vec<SpeedKey> = keys.iter().map(|&(at, speed, straight)| SpeedKey { at, speed, straight }).collect();
        Speed::Ramp(Ramp::new(&keys).expect("a ramp"))
    };
    let mut frozen = vec![(0, 2_000, true), (300, 0, false)];
    frozen.extend((1..40).map(|i| (300 + 7 * i, 0, false)));
    frozen.push((700, -700, true));
    vec![
        ramp(&[
            (0, 1_000, true),
            (500, 3_000, false),
            (1_200, 250, true),
            (2_000, -1_500, true),
            (3_000, 4_000, false),
        ]),
        ramp(&[(0, -2_500, true), (777, 2_500, true), (1_500, 0, false)]),
        ramp(&frozen),
        speed(3, 2),
        speed(-7, 10),
        speed(0, 1),
        speed(1, 1),
    ]
}

/// A sound clock at a rate of frames and of samples.
fn sound(rate: FrameRate, samples: i64) -> Clock {
    Clock::new(rate, samples).expect("a clock")
}

#[test]
fn a_reach_is_the_place_and_the_fraction_past_it_and_each_tick_moves_it_by_its_motion() {
    for (clock, asked) in [
        (sound(FrameRate::integer(25), 48_000), FrameRate::integer(48_000)),
        (sound(FrameRate::new(30_000, 1001), 44_100), FrameRate::integer(44_100)),
        (sound(FrameRate::integer(24), 32_000), FrameRate::integer(96_000)),
    ] {
        for (n, speed) in ramps().into_iter().enumerate() {
            let start = RationalTime::new(5_000 + 37 * n as i64, 48_000);
            let clip =
                Clip::new(Source::Media(Default::default()), start, 1 << 20).with_speed(speed).trimmed(-40, 1 << 20);
            // At the zero the place is the start, exactly; the walk goes on from there a tick at a time.
            let zero = clip.reach(clock, 40, asked).expect("a reach");
            let first = Exact::new(i128::from(start.value()) * i128::from(asked.num()), i128::from(start.rate()));
            assert_eq!(Exact::of(&zero), first, "speed {n}");
            let mut walked = first;
            for into in 40..3_500 {
                let motion = clip.motion(clock, into, asked).expect("a motion");
                let reach = motion.reach;
                assert_eq!(Exact::of(&reach), walked, "speed {n} at {into}");
                let place = clip.place(clock, into, asked).expect("a place");
                assert!(
                    place == reach.index() || (reach.is_whole() && place == reach.index() - 1),
                    "speed {n} at {into}: {place} against {reach:?}"
                );
                let fraction = reach.fraction();
                assert!((0.0..1.0).contains(&fraction), "{fraction}");
                // A tick on: `v + a/2`, the integral of a speed that is straight within the tick.
                let (v, a) =
                    (Exact::new(motion.speed.0, motion.speed.1), Exact::new(motion.change.0, 2 * motion.change.1));
                walked = walked.plus(v).plus(a);
            }
        }
    }
}

#[test]
fn a_reach_turned_into_ticks_is_the_whole_ticks_exactly_and_what_is_left() {
    let clock = sound(FrameRate::integer(25), 48_000);
    let asked = FrameRate::integer(44_100);
    for speed in ramps() {
        let clip =
            Clip::new(Source::Media(Default::default()), RationalTime::new(9_001, 44_100), 1 << 20).with_speed(speed);
        for into in (0..3_000).step_by(7) {
            let reach = clip.reach(clock, into, asked).expect("a reach");
            for by in [1, 3, 100, 1 << 25] {
                let (whole, left) = reach.times(by);
                let [(a, b), (c, d)] = reach.parts();
                let exact = Exact::new(a * i128::from(by), b).plus(Exact::new(c * i128::from(by), d));
                assert_eq!(i128::from(whole), exact.0.div_euclid(exact.1), "{reach:?} times {by}");
                let want = exact.0.rem_euclid(exact.1) as f64 / exact.1 as f64;
                assert!((left - want).abs() < 1e-12 && (0.0..1.0).contains(&left), "{left} against {want}");
            }
        }
    }
}

#[test]
fn the_motion_of_a_held_speed_does_not_change_and_a_constant_one_is_its_rate() {
    let clock = sound(FrameRate::integer(25), 48_000);
    let asked = FrameRate::integer(48_000);
    let constant = Clip::new(Source::Media(Default::default()), RationalTime::ZERO, 1_000).with_speed(speed(-3, 4));
    let motion = constant.motion(clock, 500, asked).expect("a motion");
    let v = Exact::new(motion.speed.0, motion.speed.1);
    assert_eq!((v, motion.change.0), (Exact::new(-3 * 48_000, 4 * clock.hz() as i128), 0));
    let held = SpeedKey { at: 0, speed: 1_500, straight: false };
    let ramp = Speed::Ramp(Ramp::new(&[held, SpeedKey { at: 100, speed: 0, straight: false }]).expect("a ramp"));
    let clip = Clip::new(Source::Media(Default::default()), RationalTime::ZERO, 1_000).with_speed(ramp);
    for into in [-5, 0, 50, 99] {
        let motion = clip.motion(clock, into, asked).expect("a motion");
        let v = Exact::new(motion.speed.0, motion.speed.1);
        assert_eq!((v, motion.change.0), (Exact::new(1_500 * 48_000, 1_000 * clock.hz() as i128), 0), "{into}");
    }
    assert_eq!(clip.motion(clock, 100, asked).expect("a motion").speed.0, 0);
    // Before its zero a ramp runs at its first speed, unchanging, even where that speed goes straight to the next.
    let straight =
        [SpeedKey { at: 0, speed: 800, straight: true }, SpeedKey { at: 100, speed: 2_000, straight: false }];
    let clip = Clip::new(Source::Media(Default::default()), RationalTime::ZERO, 1_000)
        .with_speed(Speed::Ramp(Ramp::new(&straight).expect("a ramp")));
    let before = clip.motion(clock, -5, asked).expect("a motion");
    let v = Exact::new(before.speed.0, before.speed.1);
    assert_eq!((v, before.change.0), (Exact::new(800 * 48_000, 1_000 * clock.hz() as i128), 0));
    assert!(clip.motion(clock, 5, asked).expect("a motion").change.0 > 0);
}

/// What is heard, as what decides it: each layer's track, clip and transition, through every nested sequence.
fn key(layers: &[Layer<'_>]) -> Vec<String> {
    layers
        .iter()
        .flat_map(|layer| {
            let within = layer.within.map(|it| (it.leaves, it.transition.before, it.transition.after));
            let mine = format!("{:?} {:?} {within:?}", layer.track, layer.clip.id);
            let inner = match &layer.shows {
                Shows::Sequence { layers, .. } => key(layers),
                Shows::Media { .. } => Vec::new(),
            };
            std::iter::once(mine).chain(inner.into_iter().map(|it| format!("  {it}")))
        })
        .collect()
}

/// A random timeline: three sequences of sound, each at its own rates, the second showing the first and the third both,
/// with clips at every kind of speed, gaps, and transitions; whatever will not lay is left plain.
fn random(noise: &mut Noise) -> (Timeline, SequenceId) {
    let mut timeline = Timeline::new();
    let media = timeline.add_media(Media::of_sound("m", 48_000, None)).expect("media");
    let clocks = [
        sound(FrameRate::integer(25), 48_000),
        sound(FrameRate::new(30_000, 1001), 44_100),
        sound(FrameRate::integer(24), 32_000),
    ];
    let mut sequences: Vec<SequenceId> = Vec::new();
    for (depth, clock) in clocks.into_iter().enumerate() {
        let id = timeline.add_sequence(&format!("s{depth}"), clock).expect("a sequence");
        for t in 0..2 {
            let track = timeline.add_track(id, Kind::Sound, &format!("A{t}")).expect("a track");
            let mut items: Vec<Item> = Vec::new();
            for _ in 0..noise.within(2, 6) {
                if noise.below(4) == 0 {
                    items.push(Item::Gap(clock.sample() * noise.within(1, 300)));
                    continue;
                }
                let source = match sequences.get(noise.below(4) as usize) {
                    Some(&inner) if noise.below(2) == 0 => Source::Sequence(inner),
                    _ => Source::Media(media),
                };
                // A media from well in; a nested sequence from near its start, where it is short.
                let start = match source {
                    Source::Media(_) => RationalTime::new(noise.within(20_000, 40_000), 48_000),
                    Source::Sequence(_) => RationalTime::new(noise.within(0, 400), 48_000),
                };
                let length = clock.sample() * noise.within(40, 900);
                let speeds = ramps();
                let chosen = speeds[noise.below(speeds.len() as u64) as usize].clone();
                let mut clip = Clip::new(source, start, length).with_speed(chosen);
                clip.enabled = noise.below(8) != 0;
                if noise.below(3) == 0 {
                    let (before, after) = (clock.sample() * noise.within(0, 30), clock.sample() * noise.within(1, 30));
                    clip.opens = Some(Transition::new("audio.transition.crossfade", before, after));
                }
                if noise.below(5) == 0 {
                    clip.closes =
                        Some(Transition::new("audio.transition.crossfade", clock.sample() * noise.within(1, 20), 0));
                }
                let mut tried = items.clone();
                tried.push(clip.clone().into());
                let laid = timeline.clone().lay(id, track, tried.clone()).is_ok();
                if laid {
                    items = tried;
                } else {
                    // Plain: forwards at its own speed, no transition, from the same source.
                    let plain = Clip::new(clip.source, start, length);
                    let mut tried = items.clone();
                    tried.push(plain.into());
                    if timeline.clone().lay(id, track, tried.clone()).is_ok() {
                        items = tried;
                    }
                }
            }
            timeline.lay(id, track, items).expect("laid");
        }
        sequences.push(id);
    }
    (timeline, sequences[2])
}

#[test]
fn what_is_heard_stays_the_same_until_the_sample_heard_until_gives() {
    let mut noise = Noise(93);
    let (mut changes, mut nested, mut calls) = (0, 0, 0);
    for round in 0..24 {
        let (timeline, id) = random(&mut noise);
        let mut sample = -3;
        while sample < 6_000 {
            let until = timeline.heard_until(id, sample).expect("heard");
            calls += 1;
            assert!(until.next > sample, "round {round} at {sample}");
            assert_eq!(key(&until.layers), key(&timeline.heard(id, sample).expect("heard")));
            let here = key(&until.layers);
            nested += usize::from(here.iter().any(|it| it.starts_with("  ")));
            let end = until.next.min(sample + 2_000);
            for m in sample + 1..end {
                assert_eq!(
                    key(&timeline.heard(id, m).expect("heard")),
                    here,
                    "round {round}: from {sample} to {}, at {m}",
                    until.next
                );
            }
            if until.next == i64::MAX {
                break;
            }
            changes += usize::from(key(&timeline.heard(id, until.next).expect("heard")) != here);
            sample = until.next.max(end);
        }
    }
    // The walks crossed nested sequences, and most of the samples given were real changes.
    assert!(
        nested >= 120 && changes >= 250 && 4 * changes >= 3 * calls,
        "{nested} nested, {changes} changes of {calls}"
    );
}

#[test]
fn heard_until_gives_each_cut_and_each_transitions_edges_exactly() {
    let clock = sound(FrameRate::integer(25), 48_000);
    let s = clock.sample();
    let mut timeline = Timeline::new();
    let media = timeline.add_media(Media::of_sound("m", 48_000, None)).expect("media");
    let id = timeline.add_sequence("a", clock).expect("a sequence");
    let track = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    let clip = |length| Clip::new(Source::Media(media), RationalTime::new(30_000, 48_000), length * s);
    let crossed = Clip { opens: Some(Transition::new("audio.transition.crossfade", 10 * s, 15 * s)), ..clip(200) };
    timeline.lay(id, track, [clip(100).into(), Item::Gap(50 * s), clip(100).into(), crossed.into()]).expect("laid");
    let next = |n| timeline.heard_until(id, n).expect("heard").next;
    // Ends of the first clip and of the gap; the cross from 240 to 265, with the cut at 250 within it, where nothing
    // heard changes but the item does, so it may; the end of the last, then nothing for good.
    let edges = [(-5, 0), (0, 100), (99, 100), (100, 150), (150, 240), (240, 250), (250, 265), (264, 265), (265, 450)];
    for (at, want) in edges {
        assert_eq!(next(at), want, "at {at}");
    }
    assert_eq!(next(450), i64::MAX);
    // One track stepped over in each of the two walks, and the one clip's place asked by the first: nothing is nested.
    let until = timeline.heard_until(id, 10).expect("heard");
    assert_eq!((until.visits, until.asked), (2, 1));
}

#[test]
fn heard_until_finds_where_a_nested_clip_leaves_what_it_hears_through_a_turn() {
    let clock = sound(FrameRate::integer(25), 48_000);
    let s = clock.sample();
    let mut timeline = Timeline::new();
    let media = timeline.add_media(Media::of_sound("m", 48_000, None)).expect("media");
    let inner = timeline.add_sequence("inner", clock).expect("a sequence");
    let track = timeline.add_track(inner, Kind::Sound, "A1").expect("a track");
    let clip = |length| Clip::new(Source::Media(media), RationalTime::new(30_000, 48_000), length * s);
    timeline.lay(inner, track, [clip(1_000).into(), clip(1_000).into()]).expect("laid");
    // Outside, the inner sequence from its sample 900, run forwards at twice its speed and then back at the same.
    let outer = timeline.add_sequence("outer", clock).expect("a sequence");
    let track = timeline.add_track(outer, Kind::Sound, "A1").expect("a track");
    let keys =
        [SpeedKey { at: 0, speed: 2_000, straight: false }, SpeedKey { at: 200 * s, speed: -2_000, straight: false }];
    let turned = Speed::Ramp(Ramp::new(&keys).expect("a ramp"));
    let nested = Clip::new(Source::Sequence(inner), RationalTime::new(900, 48_000), 400 * s).with_speed(turned);
    timeline.lay(outer, track, [nested.into()]).expect("laid");
    // Inner sample 1000, the cut, is reached at outer 50; it is left at 350 on the way back; the clip ends at 400.
    let next = |n| timeline.heard_until(outer, n).expect("heard").next;
    assert_eq!([next(0), next(49), next(50), next(200), next(349), next(350)], [50, 50, 350, 350, 350, 400]);
    let until = timeline.heard_until(outer, 100).expect("heard");
    assert!(until.visits == 4 && until.asked > 2, "{until:?}");
    let _ = Rate::ONE;
}

/// A ramp from `keys` of `(at, speed, straight)`.
fn ramp(keys: &[(i64, i32, bool)]) -> Speed {
    let keys: Vec<SpeedKey> = keys.iter().map(|&(at, speed, straight)| SpeedKey { at, speed, straight }).collect();
    Speed::Ramp(Ramp::new(&keys).expect("a ramp"))
}

/// From 9 times forwards down to 91 times backwards over ten ticks: the speed crosses nothing 0.9 of a tick in, which
/// is put on tick 0. From sample 997 the clip is at 1001 one sample on, and back at 995 the sample after.
fn turned_in_its_first_tick() -> Speed {
    ramp(&[(0, 9_000, true), (10, -91_000, false)])
}

/// Every sample from `sample` to before the `next` `heard_until` gives, up to `most`, hears what `sample` does.
fn holds_until(timeline: &Timeline, id: SequenceId, sample: i64, most: i64) -> Result<i64, String> {
    let until = timeline.heard_until(id, sample).expect("heard");
    let here = key(&until.layers);
    match (sample + 1..until.next.min(most)).find(|&m| key(&timeline.heard(id, m).expect("heard")) != here) {
        Some(m) => Err(format!("from {sample} next is {}, but what is heard changes at {m}", until.next)),
        None => Ok(until.next),
    }
}

/// Three deep at one tick a sample. Inside, a cut at sample 1000. In the middle, the inside from 997 by a ramp that
/// turns in its first tick, 12 samples: clip A at 0, B at 1, A from 2 on. Outside, the middle from 10 backwards, 10
/// samples: what is heard changes at 8, where the middle's sample 1 is, and nothing outside may say later.
#[test]
fn heard_until_keeps_a_turn_in_a_nested_clips_first_tick() {
    let clock = sound(FrameRate::integer(25), 48_000);
    assert_eq!(clock.sample(), 1, "one tick a sample");
    let mut timeline = Timeline::new();
    let media = timeline.add_media(Media::of_sound("m", 48_000, None)).expect("media");
    let clip = |length| Clip::new(Source::Media(media), RationalTime::new(30_000, 48_000), length);
    let inner = timeline.add_sequence("inner", clock).expect("a sequence");
    let track = timeline.add_track(inner, Kind::Sound, "A1").expect("a track");
    timeline.lay(inner, track, [clip(1_000).into(), clip(1_000).into()]).expect("laid");
    let middle = timeline.add_sequence("middle", clock).expect("a sequence");
    let track = timeline.add_track(middle, Kind::Sound, "A1").expect("a track");
    let nested =
        Clip::new(Source::Sequence(inner), RationalTime::new(997, 48_000), 12).with_speed(turned_in_its_first_tick());
    timeline.lay(middle, track, [nested.into()]).expect("laid");
    let outer = timeline.add_sequence("outer", clock).expect("a sequence");
    let track = timeline.add_track(outer, Kind::Sound, "A1").expect("a track");
    let back = Clip::new(Source::Sequence(middle), RationalTime::new(10, 48_000), 10).with_speed(speed(-1, 1));
    timeline.lay(outer, track, [back.into()]).expect("laid");
    // The middle hears A, then B for one sample, then A.
    let inside = |id, n| key(&timeline.heard(id, n).expect("heard"));
    assert!(inside(middle, 0) != inside(middle, 1) && inside(middle, 0) == inside(middle, 2));
    assert!(inside(outer, 7) != inside(outer, 8));
    for sample in 0..8 {
        assert_eq!(holds_until(&timeline, outer, sample, 100), Ok(8), "at {sample}");
    }
}

/// A sound clip whose speed turns in its first tick reaches past 998 samples of media at its very first sample, and is
/// refused, wherever its head is; on media of 1,001 samples it is laid.
#[test]
fn a_clip_that_turns_in_its_first_tick_past_its_medias_end_is_refused() {
    let clock = sound(FrameRate::integer(25), 48_000);
    for (has, laid) in [(998, false), (1_000, false), (1_001, true)] {
        for head in [0, -1] {
            let mut timeline = Timeline::new();
            let media = timeline.add_media(Media::of_sound("m", 48_000, Some(has))).expect("media");
            let id = timeline.add_sequence("s", clock).expect("a sequence");
            let track = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
            let clip = Clip::new(Source::Media(media), RationalTime::new(997, 48_000), 12)
                .with_speed(turned_in_its_first_tick())
                .trimmed(head, 12 - head);
            match timeline.lay(id, track, [clip.into()]) {
                Ok(_) => assert!(laid, "{has} samples, head {head}: laid"),
                Err(TimelineError::PastSource { what, last, has: told, .. }) => {
                    assert!(!laid, "{has} samples, head {head}: refused");
                    assert_eq!((what, last, told), ("samples", 1_000, has), "head {head}");
                }
                Err(other) => panic!("{has} samples, head {head}: {other}"),
            }
        }
    }
}

/// A random timeline whose middle sequence is at one tick a sample, its clips showing the inside from just before a cut
/// by ramps that turn in their first tick, either way; outside, the middle is shown backwards, forwards, and turned.
fn turning_first(noise: &mut Noise) -> (Timeline, SequenceId) {
    let mut timeline = Timeline::new();
    let media = timeline.add_media(Media::of_sound("m", 48_000, None)).expect("media");
    let one = sound(FrameRate::integer(25), 48_000);
    let others = [sound(FrameRate::new(30_000, 1001), 48_000), sound(FrameRate::integer(24), 32_000), one];
    let (inside, outside) = (others[noise.below(3) as usize], others[noise.below(3) as usize]);
    // Inside: short clips at 48,000 samples, so there are cuts every few samples to cross.
    let inner = timeline.add_sequence("inner", inside).expect("a sequence");
    let track = timeline.add_track(inner, Kind::Sound, "A1").expect("a track");
    let mut cuts = vec![0];
    let mut items: Vec<Item> = Vec::new();
    for _ in 0..12 {
        let length = noise.within(2, 40);
        items.push(Clip::new(Source::Media(media), RationalTime::new(30_000, 48_000), inside.sample() * length).into());
        cuts.push(cuts[cuts.len() - 1] + length);
    }
    timeline.lay(inner, track, items).expect("laid");
    // In the middle, one tick a sample: each clip from a few samples before a cut, turning in its first tick.
    let middle = timeline.add_sequence("middle", one).expect("a sequence");
    let track = timeline.add_track(middle, Kind::Sound, "A1").expect("a track");
    let mut items: Vec<Item> = Vec::new();
    for _ in 0..noise.within(2, 5) {
        let ticks = noise.within(1, 12);
        let first = noise.within(500, (90_000 / ticks).max(600)).min(99_000);
        let then = noise.within(first * (ticks - 1) + 1, 100_000);
        let way = if noise.below(2) == 0 { 1 } else { -1 };
        let turned = ramp(&[(0, (way * first) as i32, true), (ticks, (-way * then) as i32, false)]);
        let cut = cuts[noise.within(1, 11) as usize];
        let start = (cut - way * noise.within(1, 6)).max(0);
        let length = noise.within(3, 30);
        let mut tried = items.clone();
        tried.push(
            Clip::new(Source::Sequence(inner), RationalTime::new(start, inside.samples()), length)
                .with_speed(turned)
                .into(),
        );
        if timeline.clone().lay(middle, track, tried.clone()).is_ok() {
            items = tried;
        }
        if noise.below(3) == 0 {
            items.push(Item::Gap(noise.within(1, 5)));
        }
    }
    let middle_length = items.iter().map(Item::length).sum::<i64>();
    timeline.lay(middle, track, items).expect("laid");
    // Outside: the middle from anywhere in it, backwards most often.
    let outer = timeline.add_sequence("outer", outside).expect("a sequence");
    let track = timeline.add_track(outer, Kind::Sound, "A1").expect("a track");
    let mut items: Vec<Item> = Vec::new();
    for _ in 0..3 {
        let chosen = match noise.below(4) {
            0 => speed(1, 1),
            1 => ramp(&[(0, -2_000, true), (outside.sample() * 20, 1_500, false)]),
            _ => speed(-1, 1),
        };
        let from = noise.within(1, middle_length.max(1));
        let length = outside.sample() * noise.within(5, 40);
        let mut tried = items.clone();
        tried.push(
            Clip::new(Source::Sequence(middle), RationalTime::new(from, 48_000), length).with_speed(chosen).into(),
        );
        if timeline.clone().lay(outer, track, tried.clone()).is_ok() {
            items = tried;
        }
    }
    timeline.lay(outer, track, items).expect("laid");
    (timeline, outer)
}

/// The random walk again, its middle sequence at one tick a sample, its ramps turning in their first tick.
#[test]
fn what_is_heard_stays_the_same_until_heard_until_gives_where_a_middle_ramp_turns_in_its_first_tick() {
    let mut noise = Noise(931);
    let (mut calls, mut nested) = (0, 0);
    for round in 0..200 {
        let (timeline, id) = turning_first(&mut noise);
        let mut sample = -2;
        while sample < 400 {
            let next =
                holds_until(&timeline, id, sample, sample + 400).unwrap_or_else(|it| panic!("round {round}: {it}"));
            calls += 1;
            nested +=
                usize::from(key(&timeline.heard(id, sample).expect("heard")).iter().any(|it| it.starts_with("    ")));
            if next == i64::MAX {
                break;
            }
            sample = next;
        }
    }
    assert!(nested >= 200, "{nested} three deep of {calls}");
}
