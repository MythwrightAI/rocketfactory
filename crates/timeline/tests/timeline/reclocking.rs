use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::{
    Clip, Clock, Item, Kind, Media, Moved, Ramp, SequenceId, Source, Speed, SpeedKey, Timecode, Timeline,
    TimelineError, limits,
};

use crate::{NTSC, Noise, at, clips, clock, cut, film, one, speed};

const FILM: FrameRate = FrameRate::integer(24);

/// What the old sequence had on screen at the moment frame `n` of the new clock starts, asked of its clips directly.
fn before(old: &Timeline, id: SequenceId, new: Clock, n: i64, asked: FrameRate) -> Option<i64> {
    let sequence = old.sequence(id).expect("the sequence");
    // The moment in ticks of a clock both share: the old one's, where the new one's frames are whole on it.
    let ticks = sequence.clock.ticks(new.time(new.frames(n))).expect("a moment on the old clock");
    let (_, start, item) = sequence.tracks[0].items.at(ticks)?;
    Some(item.clip()?.place(sequence.clock, ticks - start, asked).expect("a place"))
}

/// Random cuts at one rate, given another: every new frame shows what the old sequence showed at that moment, and
/// no cut is moved by as much as a frame.
#[test]
fn another_rate_keeps_what_is_on_screen_at_every_moment() {
    let mut noise = Noise(41);
    let rates = [24, 25, 30, 50, 60].map(FrameRate::integer);
    for (from, to) in rates.into_iter().flat_map(|a| rates.into_iter().map(move |b| (a, b))) {
        // 48,000 samples hold every one of these rates' frames whole, so both clocks have 48,000 ticks.
        let (old, new) = (clock(from), clock(to));
        assert_eq!(old.hz(), new.hz());
        let (mut timeline, id, track) = one(old);
        let media = timeline.add_media(Media::of_pictures("m", NTSC, None)).expect("media");
        let items: Vec<Item> = (0..60)
            .map(|_| {
                let length = noise.within(1, 12);
                if noise.below(5) == 0 {
                    return Item::Gap(old.frames(length));
                }
                let speed = [speed(1, 1), speed(-1, 1), speed(0, 1), speed(2, 3)][noise.below(4) as usize].clone();
                let head = old.frames(noise.within(-5, 5));
                cut(old, media, NTSC, noise.within(100, 900), 1)
                    .with_speed(speed)
                    .trimmed(head, old.frames(length))
                    .into()
            })
            .collect();
        timeline.lay(id, track, items).expect("laid");
        let (changed, said) = timeline.with_clock(id, new).expect("another clock");
        assert_eq!(changed.check(), Ok(()));
        let frames = changed.sequence(id).expect("it").frames();
        let shown = film(&changed, id, frames + 2);
        for (n, &shown) in shown.iter().enumerate() {
            assert_eq!(shown, before(&timeline, id, new, n as i64, NTSC), "{from} to {to}, frame {n}");
        }
        for moved in &said.moved {
            for by in [moved.start, moved.end] {
                assert!(by >= RationalTime::ZERO && by < to.interval(), "{from} to {to}: {moved:?}");
            }
        }
        let left = clips(&changed, id, track).len() + said.gone.len();
        assert_eq!(left, clips(&timeline, id, track).len(), "each clip is there or said to be gone");
        if from == to {
            assert_eq!((changed, said), (timeline, Default::default()), "its own rate changes nothing");
        } else if to.num() % from.num() == 0 {
            assert_eq!((said.moved.len(), said.gone.len()), (0, 0), "twice the rate has every cut whole");
        }
    }
}

/// From 60 to 24, a clip of one frame is on screen at the start of no new frame: it is named, and so is the one whose
/// cut it moves.
#[test]
fn what_cannot_be_kept_is_named() {
    let old = clock(FrameRate::integer(60));
    let (mut timeline, id, track) = one(old);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let lengths = [11, 1, 8].map(|n| Item::from(cut(old, media, FILM, 0, n)));
    timeline.lay(id, track, lengths).expect("laid");
    let was: Vec<_> = clips(&timeline, id, track).iter().map(|it| it.id).collect();
    let (changed, said) = timeline.with_clock(id, clock(FILM)).expect("another clock");
    assert_eq!(said.gone, [was[1]]);
    assert_eq!(clips(&changed, id, track).iter().map(|it| it.id).collect::<Vec<_>>(), [was[0], was[2]]);
    // The second was on from 4.4 to 4.8 frames of 24. The first now ends at the fifth, 1/40 s later, and the third begins
    // there, 1/120 s later, and ends where it did, at the eighth.
    let seconds = |num, den| RationalTime::new(num, den);
    let want = [(was[0], seconds(0, 1), seconds(1, 40)), (was[2], seconds(1, 120), seconds(0, 1))];
    assert_eq!(said.moved, want.map(|(clip, start, end)| Moved { clip, start, end }));
}

/// 29.97 to 24, whose clocks are not the same: nothing is lost of where anything is in its source.
#[test]
fn a_rate_with_another_clock_keeps_the_source_exact() {
    let old = clock(NTSC);
    let new = clock(FILM);
    assert_eq!((old.hz(), new.hz()), (240_000, 48_000));
    let (mut timeline, id, track) = one(old);
    let media = timeline.add_media(Media::of_pictures("m", NTSC, None)).expect("media");
    let clip = cut(old, media, NTSC, 50, 100).trimmed(old.frames(7), old.frames(100));
    timeline.lay(id, track, [Item::Gap(old.frames(1)), clip.into()]).expect("laid");
    let (changed, said) = timeline.with_clock(id, new).expect("another clock");
    assert!(said.bent.is_empty());
    for (n, shown) in film(&changed, id, 80).into_iter().enumerate() {
        // Frame n of 24 is n/24 s. The clip begins at 1001/30000 s, its source at frame 57.
        let n = n as i64;
        let want = (n >= 1).then(|| 57 + (n * 30_000 - 1001 * 24).div_euclid(24 * 1001));
        assert_eq!(shown, want, "frame {n}");
    }
}

/// The first frame keeps its label: the hour, the minute and the second, and as far into the second as it was. Where the
/// rate has drop-frame labels and they were drop-frame, they stay so.
#[test]
fn another_rate_keeps_the_label_of_the_first_frame() {
    let drop = |rate| Timecode::dropping(rate).expect("drops");
    let (sixty, plain) = (FrameRate::new(60_000, 1001), Timecode::of);
    for (rate, timecode, first, label, to, want) in [
        // An hour in drop-frame is frame 107,892, and 108,000 is 3.6 seconds past it.
        (NTSC, drop(NTSC), 107_892, "01:00:00;00", FILM, "01:00:00:00"),
        (NTSC, drop(NTSC), 108_000, "01:00:03;18", FILM, "01:00:03:14"),
        (NTSC, plain(NTSC), 108_000, "01:00:00:00", FILM, "01:00:00:00"),
        (NTSC, plain(NTSC), 108_017, "01:00:00:17", FILM, "01:00:00:13"),
        (NTSC, drop(NTSC), 107_892, "01:00:00;00", sixty, "01:00:00;00"),
        (NTSC, drop(NTSC), 1_800, "00:01:00;02", sixty, "00:01:00;04"),
        (sixty, drop(sixty), 3_600, "00:01:00;04", NTSC, "00:01:00;02"),
        (FILM, plain(FILM), 86_400, "01:00:00:00", NTSC, "01:00:00:00"),
        (FILM, plain(FILM), -36, "-00:00:01:12", NTSC, "-00:00:01:15"),
        (FILM, plain(FILM), 0, "00:00:00:00", sixty, "00:00:00:00"),
    ] {
        let (mut timeline, id, _) = one(clock(rate));
        timeline.set_timecode(id, timecode, first).expect("labelled");
        assert_eq!(timeline.sequence(id).expect("it").label(0), label);
        let (changed, _) = timeline.with_clock(id, clock(to)).expect("another clock");
        assert_eq!(changed.sequence(id).expect("it").label(0), want, "{label} at {rate}, to {to}");
    }
}

/// At the same frame rate the labels are not touched, whatever the sample rate, nor by the clock there already is.
#[test]
fn the_same_rate_keeps_its_labels() {
    let drop = Timecode::dropping(NTSC).expect("drops");
    for (timecode, first) in [(drop, 107_892), (drop, 17), (Timecode::of(NTSC), 108_017), (Timecode::of(NTSC), -5)] {
        let (mut timeline, id, _) = one(clock(NTSC));
        timeline.set_timecode(id, timecode, first).expect("labelled");
        for samples in [48_000, 44_100, 96_000] {
            let new = Clock::new(NTSC, samples).expect("a clock");
            let (changed, _) = timeline.with_clock(id, new).expect("another clock");
            let sequence = changed.sequence(id).expect("it");
            assert_eq!((sequence.timecode, sequence.first), (timecode, first), "{samples}");
            if samples == 48_000 {
                assert_eq!(changed, timeline);
            }
        }
    }
}

/// The sample rate changed alone: no picture moves, and a cut in the sound goes to the next tick of the new clock.
#[test]
fn another_sample_rate_moves_no_picture() {
    let old = clock(NTSC);
    let (mut timeline, id, track) = one(old);
    let sound = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    let media = timeline.add_media(Media::of_pictures("m", NTSC, None).with_sound(48_000, None)).expect("media");
    timeline.lay(id, track, [5, 6, 7].map(|n| cut(old, media, NTSC, n, n).into())).expect("laid");
    let hear = |ticks| Item::from(Clip::new(Source::Media(media), RationalTime::ZERO, ticks));
    timeline.lay(id, sound, [hear(old.frames(5)), hear(1), hear(7_999)]).expect("laid");
    let new = Clock::new(NTSC, 44_100).expect("a clock");
    assert_eq!(new.hz(), 4_410_000);
    let (changed, said) = timeline.with_clock(id, new).expect("another clock");
    assert_eq!(film(&changed, id, 20), film(&timeline, id, 20));
    // 40,040 ticks of 240,000 are 735,735 of 4,410,000. One more is 18.375 more, so 735,753.375, and goes to the next.
    let lengths: Vec<_> = clips(&changed, id, sound).iter().map(|it| it.length).collect();
    assert_eq!(lengths, [735_735, 19, 146_981]);
    let heard: Vec<_> = clips(&changed, id, sound).iter().map(|it| it.id).collect();
    assert_eq!(said.moved.iter().map(|it| it.clip).collect::<Vec<_>>(), heard[1..], "{said:?}");
    assert!(said.moved.iter().all(|it| it.start.max(it.end) < new.time(1)), "{said:?}");
    for n in 0..7_000 {
        let heard = changed.heard(id, n).expect("heard");
        // Sample n is at n × 800/147 ticks of the old clock, from where the clip there began, in samples of five ticks.
        let moment = (n * 800, 147);
        let begins = [40_041, 40_040, 0].into_iter().find(|it| moment.0 >= it * moment.1).expect("one");
        assert_eq!(crate::frames(&heard[0]), [(moment.0 - begins * 147).div_euclid(147 * 5)], "sample {n}");
    }
}

/// At a finer rate a clip cut to the last frame of its source would be asked past it. It ends where its source does.
#[test]
fn a_clip_ends_where_its_source_does() {
    let old = clock(FILM);
    let (mut timeline, id, track) = one(old);
    let media = timeline.add_media(Media::of_pictures("m", FrameRate::integer(30), Some(9))).expect("media");
    // Nine frames at 30 are 0.3 s; eight at 24 are 0.333 s, the last beginning at 0.292.
    timeline.lay(id, track, [cut(old, media, FILM, 0, 8).into(), cut(old, media, FILM, 0, 1).into()]).expect("laid");
    let (changed, said) = timeline.with_clock(id, clock(FrameRate::integer(60))).expect("another clock");
    let shown = film(&changed, id, 23);
    assert_eq!(shown[16..], [Some(8), Some(8), None, None, Some(0), Some(0), Some(1)]);
    assert_eq!(said.moved[0].end, RationalTime::new(-1, 30), "{said:?}");
}

/// The ramp with these speeds, in thousandths, going straight to the next where said.
fn ramp(keys: &[(i64, i32, bool)]) -> Speed {
    let keys: Vec<_> = keys.iter().map(|&(at, speed, straight)| SpeedKey { at, speed, straight }).collect();
    Speed::Ramp(Ramp::new(&keys).expect("a ramp"))
}

/// A speed that rises for four seconds and drops a tick later, on a clock of half the ticks, where both come to one: the
/// drop goes to the next tick, and what the rise ran through is kept. Were one of the two let go, the rise would go with
/// it, and the picture be six seconds out from there on.
#[test]
fn a_ramp_keeps_its_shape_where_two_speeds_meet() {
    let old = clock(FILM);
    let (mut timeline, id, track) = one(old);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let peak = old.frames(96);
    let speed = ramp(&[(0, 1000, true), (peak, 4000, false), (peak + 1, 1000, false)]);
    let clip = Clip::new(Source::Media(media), RationalTime::ZERO, old.frames(200)).with_speed(speed);
    timeline.lay(id, track, [clip.into()]).expect("laid");
    let (changed, said) = timeline.with_clock(id, Clock::new(FILM, 24_000).expect("a clock")).expect("another clock");
    let (was, is) = (film(&timeline, id, 200), film(&changed, id, 200));
    assert_eq!([24, 48, 96, 150].map(|n| was[n]), [33, 84, 240, 294].map(Some));
    assert_eq!(is, was);
    let clip = clips(&changed, id, track)[0].id;
    assert_eq!((said.bent, said.lost), (vec![clip], vec![]));
}

/// Each speed goes to the first tick after the one before it that is less than a tick from where it was. Only where none
/// is left does it take that one's place, and the clip is said to have lost one.
#[test]
fn speeds_are_lost_only_where_there_is_no_tick_for_them() {
    // Ten ticks of the old clock are one of the new.
    let (old, new) = (clock(FILM), Clock::new(FILM, 4_800).expect("a clock"));
    let cases: [(&[i64], &[i64], &[usize]); 9] = [
        (&[10, 20], &[1, 2], &[]),
        (&[13, 17], &[1, 2], &[]),
        // After one moved on, the next would go behind it were it only put at or before where it was.
        (&[13, 17, 19, 21], &[1, 2, 3], &[1]),
        (&[14, 15, 16], &[1, 2], &[1]),
        // One that is on a tick stays on it, though the one before it has to go.
        (&[13, 17, 20], &[1, 2], &[1]),
        (&[19, 20, 21], &[1, 2, 3], &[]),
        (&[1, 2, 3], &[1], &[0, 1]),
        (&[11, 12, 13, 14, 25], &[1, 2, 3], &[1, 2]),
        (&[15, 30], &[1, 3], &[]),
    ];
    for (at, want, gone) in cases {
        let (mut timeline, id, track) = one(old);
        let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
        let keys: Vec<_> = std::iter::once(0).chain(at.iter().copied()).zip(1..).map(|(at, n)| (at, n, true)).collect();
        let clip = Clip::new(Source::Media(media), RationalTime::ZERO, old.frames(10)).with_speed(ramp(&keys));
        timeline.lay(id, track, [clip.into()]).expect("laid");
        let (changed, said) = timeline.with_clock(id, new).expect("another clock");
        let clip = clips(&changed, id, track)[0].clone();
        let Speed::Ramp(left) = &clip.speed else { panic!("a ramp") };
        let left: Vec<_> = left.keys().iter().skip(1).map(|key| (key.at, key.speed)).collect();
        let stays = (0..at.len()).filter(|n| !gone.contains(n)).map(|n| n as i32 + 2);
        assert_eq!(left, want.iter().copied().zip(stays).collect::<Vec<_>>(), "{at:?}");
        assert_eq!(said.lost, if gone.is_empty() { vec![] } else { vec![clip.id] }, "{at:?}");
        assert_eq!(said.bent.is_empty(), at.iter().all(|it| it % 10 == 0), "{at:?}");
    }
}

/// Random ramps with their speeds in bunches, on coarser and finer clocks: at each moment the picture is where it was, to
/// what each speed's going less than a tick could change, which is less than a frame.
#[test]
fn a_ramp_is_where_it_was_on_any_clock() {
    let mut noise = Noise(87);
    let mut lost = 0;
    for round in 0..300 {
        let old = Clock::new(FILM, [48_000, 44_100, 96_000][noise.below(3) as usize]).expect("a clock");
        let new = Clock::new(FILM, [24_000, 44_100, 48_000, 8_000][noise.below(4) as usize]).expect("a clock");
        let (mut timeline, id, track) = one(old);
        let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
        let mut at = 0;
        let keys: Vec<_> = (0..8)
            .map(|n| {
                let apart =
                    if noise.below(2) == 0 { noise.within(1, 3) } else { noise.within(1, 30) * old.frame() + 1 };
                at += if n == 0 { 0 } else { apart };
                (at, noise.within(-4_000, 4_000) as i32, noise.below(3) > 0)
            })
            .collect();
        let clip = Clip::new(Source::Media(media), RationalTime::new(1_000, 1), old.frames(200));
        timeline.lay(id, track, [clip.with_speed(ramp(&keys)).into()]).expect("laid");
        let (changed, said) = timeline.with_clock(id, new).expect("another clock");
        assert_eq!(changed.check(), Ok(()));
        lost += said.lost.len();
        for (n, (was, is)) in film(&timeline, id, 200).iter().zip(film(&changed, id, 200)).enumerate() {
            let (was, is) = (was.expect("a frame"), is.expect("a frame"));
            assert!((was - is).abs() <= 1, "round {round}, frame {n}: {was} is {is}: {keys:?}");
        }
    }
    assert!((20..250).contains(&lost), "{lost} lost a speed");
}

/// A ramp's speeds go to the new clock's ticks: exactly where it has them, and said to be bent where it has not.
#[test]
fn a_ramp_is_kept_or_said_to_be_bent() {
    let old = clock(FILM);
    let (mut timeline, id, track) = one(old);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let ramp = |at: i64| {
        let keys = [(0, 1000), (at, 3000)].map(|(at, speed)| SpeedKey { at, speed, straight: true });
        Speed::Ramp(Ramp::new(&keys).expect("a ramp"))
    };
    let items =
        [old.frames(10), old.frames(10) + 1].map(|at| cut(old, media, FILM, 100, 24).with_speed(ramp(at)).into());
    timeline.lay(id, track, items).expect("laid");
    let second = clips(&timeline, id, track)[1].id;
    // 24 and 8,000 samples: 24,000 ticks, half as many, so an odd one is not there.
    let new = Clock::new(FILM, 8_000).expect("a clock");
    let (changed, said) = timeline.with_clock(id, new).expect("another clock");
    assert_eq!(said.bent, [second]);
    assert_eq!(film(&changed, id, 24), film(&timeline, id, 24));
}

#[test]
fn what_no_clock_can_hold_is_refused() {
    let old = Clock::new(FrameRate::integer(1), 1).expect("a clock");
    let (mut timeline, id, track) = one(old);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    timeline.lay(id, track, [Clip::new(Source::Media(media), at(0, FILM), 1 << 40).into()]).expect("laid");
    assert_eq!(timeline.with_clock(id, clock(NTSC)).map(|_| ()), Err(TimelineError::Length));
    let (mut labelled, id, _) = one(old);
    labelled.set_timecode(id, Timecode::of(FrameRate::integer(1)), limits::TICKS).expect("labelled");
    assert_eq!(labelled.with_clock(id, clock(FILM)).map(|_| ()), Err(TimelineError::Length));
    let none = SequenceId(77);
    assert_eq!(timeline.with_clock(none, old).map(|_| ()), Err(TimelineError::NoSuchSequence(none)));
}

/// A clip whose own zero falls between two ticks of the new clock: its source is put right by the part of a tick, so
/// asked at sixteen million a second it is where it was.
#[test]
fn a_zero_between_two_ticks_moves_nothing() {
    let mut noise = Noise(43);
    let (old, new) = (clock(FILM), Clock::new(FILM, 8_000).expect("a clock"));
    assert_eq!((old.hz(), new.hz()), (48_000, 24_000));
    let (mut timeline, id, track) = one(old);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let items = (0..100).map(|_| {
        let speed = speed(noise.within(-3_000, 3_000), noise.within(900, 1_100));
        let head = noise.within(-50_000, 50_000);
        Item::from(cut(old, media, FILM, 500, 1).with_speed(speed).trimmed(head, old.frames(noise.within(1, 4))))
    });
    timeline.lay(id, track, items).expect("laid");
    let (changed, said) = timeline.with_clock(id, new).expect("another clock");
    assert_eq!((said.moved.len(), said.gone.len(), said.bent.len()), (0, 0, 0));
    let fine = FrameRate::integer(16_000_000);
    let places = |timeline: &Timeline| -> Vec<i64> {
        let frames = timeline.sequence(id).expect("it").frames();
        (0..frames).map(|n| timeline.shown(id, n).expect("shown")[0].place(fine).expect("a place")).collect()
    };
    assert_eq!(places(&changed), places(&timeline));
}
