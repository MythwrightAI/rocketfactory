use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::{
    Clip, Clock, Item, Items, Kind, Media, MediaId, Ramp, Shows, Source, Speed, SpeedKey, Timeline,
};

use crate::{NTSC, Noise, at, clock, cut, end_to_end, film, frames, one, speed};

const FILM: FrameRate = FrameRate::integer(24);

/// What is at a tick, against a walk of the whole list, on lists of every size about a run's.
#[test]
fn what_is_at_a_tick_is_what_a_walk_finds() {
    let mut noise = Noise(1);
    for count in [0, 1, 2, 127, 128, 129, 255, 256, 257, 1_000] {
        let items: Vec<Item> = (0..count)
            .map(|_| {
                let ticks = noise.within(1, 9);
                if noise.below(4) == 0 {
                    Item::Gap(ticks)
                } else {
                    Clip::new(Source::Media(MediaId(1)), RationalTime::ZERO, ticks).into()
                }
            })
            .collect();
        let list = Items::new(items).expect("a list");
        let walked: Vec<(usize, i64, Item)> =
            list.iter().enumerate().map(|(i, (start, item))| (i, start, item.clone())).collect();
        assert_eq!(walked.len(), list.len());
        for ticks in -2..list.length() + 2 {
            let want = walked.iter().find(|(_, start, item)| (*start..start + item.length()).contains(&ticks));
            let found = list.at(ticks).map(|(i, start, item)| (i, start, item.clone()));
            assert_eq!(found.as_ref(), want, "{count} items at {ticks}");
        }
        assert_eq!(walked.last().map_or(0, |(_, start, item)| start + item.length()), list.length());
    }
}

/// There is one way to write a list, so two that show alike are equal however they were given.
#[test]
fn a_list_is_written_one_way() {
    let clip = |n| Item::from(Clip::new(Source::Media(MediaId(n)), RationalTime::ZERO, 5));
    let list = |items: Vec<Item>| Items::new(items).expect("a list");
    let tidy = list(vec![Item::Gap(3), clip(1), Item::Gap(7), clip(2)]);
    let loose = list(vec![
        Item::Gap(1),
        Item::Gap(2),
        clip(1),
        Item::Gap(4),
        Item::Gap(3),
        clip(2),
        Item::Gap(9),
        Item::Gap(1),
    ]);
    assert_eq!(tidy, loose);
    assert_eq!((loose.len(), loose.length()), (4, 20));
    assert_ne!(tidy, list(vec![Item::Gap(3), clip(1), Item::Gap(7), clip(1)]));
    assert_eq!(list(vec![Item::Gap(9)]), Items::default());
}

/// Cut anywhere and laid end to end again, a clip shows what it did uncut: forwards, backwards, slowed and ramped, of
/// a source whose rate does not divide the sequence's.
#[test]
fn a_cut_changes_nothing_on_screen() {
    let mut noise = Noise(9);
    let clock = clock(NTSC);
    let turning = [(0, 2000), (30, -1500), (70, 0), (90, 1000)].map(|(n, speed)| SpeedKey {
        at: clock.frames(n),
        speed,
        straight: n != 70,
    });
    let turning = Speed::Ramp(Ramp::new(&turning).expect("a ramp"));
    for speed in [speed(1, 1), speed(-1, 1), speed(0, 1), speed(1, 3), speed(-7, 5), speed(24, 25), turning] {
        let (mut timeline, id, track) = one(clock);
        let media = timeline.add_media(Media::of_pictures("film", FILM, Some(1_000))).expect("media");
        let whole = cut(clock, media, FILM, 400, 120).with_speed(speed.clone());
        timeline.lay(id, track, [whole.clone().into()]).expect("laid");
        let uncut = film(&timeline, id, 125);
        let (mut pieces, mut head) = (Vec::new(), 0);
        while head < 120 {
            let length = noise.within(1, 15).min(120 - head);
            pieces.push(whole.clone().trimmed(clock.frames(head), clock.frames(length)));
            head += length;
        }
        assert!(pieces.len() > 5);
        timeline.lay(id, track, end_to_end(pieces)).expect("laid");
        assert_eq!(film(&timeline, id, 125), uncut, "{speed:?}");
        assert_eq!(uncut[120..], [None; 5], "nothing is on after the end");
    }
}

/// 24, 29.97 and 60 in one sequence of 29.97, with a gap: each from its own first frame, to the frame before the cut.
#[test]
fn rates_mixed_on_one_track_each_begin_on_their_own_frame() {
    let clock = clock(NTSC);
    let (mut timeline, id, track) = one(clock);
    let sixty = FrameRate::integer(60);
    let media =
        [FILM, NTSC, sixty].map(|rate| timeline.add_media(Media::of_pictures("m", rate, Some(500))).expect("media"));
    let items = [
        cut(clock, media[0], FILM, 10, 5).into(),
        cut(clock, media[1], NTSC, 100, 4).into(),
        Item::Gap(clock.frames(2)),
        cut(clock, media[2], sixty, 200, 4).into(),
    ];
    timeline.lay(id, track, items).expect("laid");
    let want = [10, 10, 11, 12, 13, 100, 101, 102, 103, -1, -1, 200, 202, 204, 206, -1];
    assert_eq!(film(&timeline, id, 16), want.map(|n| (n >= 0).then_some(n)));
    assert_eq!(timeline.sequence(id).expect("it").frames(), 15);
    assert_eq!(film(&timeline, id, 0), []);
    assert!(timeline.shown(id, -1).expect("shown").is_empty());
    assert!(timeline.shown(id, i64::MAX).expect("shown").is_empty());
    assert!(timeline.shown(id, i64::MIN).expect("shown").is_empty());
}

/// Tracks come bottom first; one turned off, a clip turned off and a track of sound are not on screen.
#[test]
fn only_what_is_on_is_shown_bottom_first() {
    let clock = clock(FILM);
    let (mut timeline, id, bottom) = one(clock);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None).with_sound(48_000, None)).expect("media");
    let top = timeline.add_track(id, Kind::Pictures, "V2").expect("a track");
    let sound = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    timeline.lay(id, bottom, [cut(clock, media, FILM, 1, 10).into()]).expect("laid");
    let off = Clip { enabled: false, ..cut(clock, media, FILM, 30, 5) };
    timeline.lay(id, top, [cut(clock, media, FILM, 2, 5).into(), off.into()]).expect("laid");
    let heard = Clip::new(Source::Media(media), RationalTime::new(1, 2), 48_000 * clock.sample());
    timeline.lay(id, sound, [heard.into()]).expect("laid");
    let layers = timeline.shown(id, 3).expect("shown");
    assert_eq!(layers.iter().map(|it| it.track).collect::<Vec<_>>(), [bottom, top]);
    assert_eq!(layers.iter().flat_map(frames).collect::<Vec<_>>(), [4, 5]);
    assert_eq!(timeline.shown(id, 7).expect("shown").len(), 1, "a clip turned off is not shown");
    let heard = timeline.heard(id, 12_000).expect("heard");
    assert_eq!((heard.len(), frames(&heard[0])), (1, vec![36_000]));
    assert!(timeline.heard(id, 48_000).expect("heard").is_empty());
}

/// Three deep, each of another rate, the middle one slowed and the outer reversed: the frame is the three mappings,
/// one after the other, each the floor the one inside it is asked at.
#[test]
fn nested_three_deep_is_three_mappings() {
    let mut timeline = Timeline::new();
    let media = timeline.add_media(Media::of_pictures("m", FrameRate::integer(60), Some(100_000))).expect("media");
    let inner = clock(FILM);
    let a = timeline.add_sequence("a", inner).expect("a sequence");
    let track = timeline.add_track(a, Kind::Pictures, "V").expect("a track");
    timeline
        .lay(a, track, [Item::Gap(inner.frames(3)), cut(inner, media, FrameRate::integer(60), 500, 2_000).into()])
        .expect("laid");
    let middle = clock(NTSC);
    let b = timeline.add_sequence("b", middle).expect("a sequence");
    let track = timeline.add_track(b, Kind::Pictures, "V").expect("a track");
    let slowed = Clip::new(Source::Sequence(a), at(2, FILM), middle.frames(3_000)).with_speed(speed(1, 2));
    timeline.lay(b, track, [slowed.into()]).expect("laid");
    let outer = clock(FrameRate::integer(25));
    let c = timeline.add_sequence("c", outer).expect("a sequence");
    let track = timeline.add_track(c, Kind::Pictures, "V").expect("a track");
    let back = Clip::new(Source::Sequence(b), at(2_000, NTSC), outer.frames(1_500)).with_speed(speed(-1, 1));
    timeline.lay(c, track, [back.into()]).expect("laid");

    for n in 0..1_500i64 {
        let layers = timeline.shown(c, n).expect("shown");
        // Backwards: the frame before the boundary at 2000 × 1001/30000 − n/25 seconds, at 30000/1001 a second.
        let in_b = (2_000 * 1001 * 25 - n * 30_000 + 25_024).div_euclid(25_025) - 1;
        // Slowed: 2/24 + in_b × 1001/60000 seconds, at 24 a second.
        let in_a = (2 * 60_000 + in_b * 1001 * 24).div_euclid(60_000);
        let mut want = vec![in_b, in_a];
        if in_a >= 3 {
            // 500 and then (in_a − 3)/24 seconds at 60.
            want.push(500 + (in_a - 3) * 60 / 24);
        }
        assert_eq!(frames(&layers[0]), want, "frame {n}");
    }
}

/// A nested sequence is the sequence as it stands: changed in one place, it is changed wherever it is shown; and past
/// its end there is nothing.
#[test]
fn a_nested_sequence_is_seen_as_it_stands() {
    let clock = clock(FILM);
    let (mut timeline, inner, inner_track) = one(clock);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    timeline.lay(inner, inner_track, [cut(clock, media, FILM, 0, 5).into()]).expect("laid");
    let outer = timeline.add_sequence("outer", clock).expect("a sequence");
    let track = timeline.add_track(outer, Kind::Pictures, "V").expect("a track");
    let shows = || Item::from(Clip::new(Source::Sequence(inner), RationalTime::ZERO, clock.frames(7)));
    timeline.lay(outer, track, [shows(), shows()]).expect("laid");
    let before = timeline.clone();
    timeline.lay(inner, inner_track, [cut(clock, media, FILM, 40, 5).into()]).expect("laid");
    let at = |timeline: &Timeline, n| frames(&timeline.shown(outer, n).expect("shown")[0]);
    assert_eq!((at(&timeline, 2), at(&timeline, 9)), (vec![2, 42], vec![2, 42]));
    assert_eq!((at(&before, 2), at(&before, 9)), (vec![2, 2], vec![2, 2]), "the value kept from before is as it was");
    let Shows::Sequence { layers, frame, .. } = &timeline.shown(outer, 6).expect("shown")[0].shows else { panic!() };
    assert_eq!((*frame, layers.len()), (6, 0));
}

/// The frame a layer shows, asked in the ticks a file keeps time in.
#[test]
fn a_layer_is_asked_at_any_rate() {
    let clock = clock(NTSC);
    let (mut timeline, id, track) = one(clock);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    timeline.lay(id, track, [Item::Gap(clock.frames(1)), cut(clock, media, FILM, 24, 9).into()]).expect("laid");
    let layer = &timeline.shown(id, 4).expect("shown")[0];
    assert_eq!(layer.into, clock.frames(3));
    assert_eq!(layer.place(FrameRate::integer(90_000)), Ok(90_000 + 3 * 3_003));
}

/// Two sequences of one timeline on clocks of their own.
#[test]
fn places_are_on_the_sequences_own_clock() {
    let film = Clock::new(FILM, 44_100).expect("a clock");
    let (mut timeline, id, track) = one(film);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    timeline.lay(id, track, [cut(film, media, FILM, 0, 24).into()]).expect("laid");
    let sequence = timeline.sequence(id).expect("it");
    assert_eq!(sequence.clock.time(sequence.length()), RationalTime::new(1, 1));
    assert_eq!(sequence.label(24), "00:00:01:00");
}

/// Sound at the sequence's own rate, begun at each tick of a sample and cut at each: what is heard is the source's
/// samples one after another, none lost and none twice, and a cut through it changes none. So a cut between two samples
/// makes no click of its own.
#[test]
fn sound_is_whole_samples_wherever_it_is_cut() {
    let clock = clock(NTSC);
    let (mut timeline, id, _) = one(clock);
    let track = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    let media = timeline.add_media(Media::of_sound("m", 48_000, Some(10_000))).expect("media");
    let heard = |timeline: &Timeline| -> Vec<i64> {
        (0..420).filter_map(|n| Some(frames(timeline.heard(id, n).expect("heard").first()?)[0])).collect()
    };
    for begins in 1..=10 {
        let whole = Clip::new(Source::Media(media), RationalTime::new(100, 48_000), 2_000);
        timeline.lay(id, track, [Item::Gap(begins), whole.clone().into()]).expect("laid");
        let samples = heard(&timeline);
        assert_eq!(samples, (100..500).collect::<Vec<_>>(), "begun at {begins}");
        for at in 1..=10 {
            let halves = [whole.clone().trimmed(0, 990 + at), whole.clone().trimmed(990 + at, 1_010 - at)];
            timeline
                .lay(id, track, [Item::Gap(begins), halves[0].clone().into(), halves[1].clone().into()])
                .expect("cut");
            assert_eq!(heard(&timeline), samples, "begun at {begins}, cut at {at}");
        }
    }
}
