use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::{
    Clip, ClipId, Item, Kind, Media, MediaId, Ramp, SequenceId, Source, Speed, SpeedKey, Timecode, Timeline,
    TimelineError, TrackId, limits,
};

use crate::{NTSC, Noise, at, clips, clock, cut, one, speed};

const FILM: FrameRate = FrameRate::integer(24);

/// Lays `items`, which must be refused and change nothing, and gives the refusal.
fn refused(timeline: &Timeline, id: SequenceId, track: TrackId, items: Vec<Item>) -> TimelineError {
    let mut changed = timeline.clone();
    let refusal = changed.lay(id, track, items).expect_err("laid what must be refused");
    assert_eq!(&changed, timeline, "a refusal changed the timeline");
    let sentence = refusal.to_string();
    assert!(sentence.ends_with('.') && sentence.len() > 20, "{sentence}");
    refusal
}

/// A source of ten frames, its every end asked past by one, at speeds that reach it in each way.
#[test]
fn a_clip_shows_nothing_its_source_has_not() {
    let clock = clock(FILM);
    let (mut timeline, id, track) = one(clock);
    let media = timeline.add_media(Media::of_pictures("m", FILM, Some(10))).expect("media");
    let ramp = |keys: &[(i64, i32)]| {
        let keys: Vec<_> =
            keys.iter().map(|&(n, speed)| SpeedKey { at: clock.frames(n), speed, straight: true }).collect();
        Speed::Ramp(Ramp::new(&keys).expect("a ramp"))
    };
    let past = |first, last| TimelineError::PastSource { what: "frames", first, last, has: 10 };
    // From frame `first` for `length` at `speed`: whole, and then one longer or begun one earlier.
    for (first, length, speed, refusal) in [
        (0, 10, speed(1, 1), past(0, 10)),
        (10, 10, speed(-1, 1), past(-1, 9)),
        (0, 5, speed(2, 1), past(0, 10)),
        (0, 20, speed(1, 2), past(0, 10)),
        (4, 50, speed(0, 1), past(0, 0)),
        // Out to the last frame and back: 5 + 5, and a turn further out would pass it.
        (0, 20, ramp(&[(0, 1000), (9, 1000), (11, -1000)]), past(-1, 9)),
    ] {
        let clip = cut(clock, media, FILM, first, length).with_speed(speed.clone());
        timeline.lay(id, track, [clip.clone().into()]).expect("what it has");
        if speed != crate::speed(0, 1) {
            let longer = Clip { length: clock.frames(length + 1), ..clip };
            assert_eq!(refused(&timeline, id, track, vec![longer.into()]), refusal, "{speed:?}");
        }
    }
    // The furthest is in the middle: both ends are within the source, and the turn is not.
    let out = cut(clock, media, FILM, 5, 12).with_speed(ramp(&[(0, 2000), (6, 0), (12, -2000)]));
    assert_eq!(refused(&timeline, id, track, vec![out.into()]), past(5, 10));
    assert_eq!(
        past(5, 10).to_string(),
        "The clip would show frames 5 to 10 of its source, which has 10, counted from 0."
    );
}

/// Sound is held to its source by the tick, since where its samples fall in it depends on where it stands. Three ticks
/// into a source of one second, a clip of one second ends two ticks past it, though no sample it would be heard at from
/// its own start is past the last.
#[test]
fn sound_is_held_to_its_source_by_the_tick() {
    let clock = clock(NTSC);
    let (mut timeline, id, _) = one(clock);
    let track = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    let media = timeline.add_media(Media::of_sound("tone", 48_000, Some(48_000))).expect("media");
    let clip = |start, length| Clip::new(Source::Media(media), RationalTime::new(start, 240_000), length);
    let past = TimelineError::PastSource { what: "samples", first: 0, last: 48_000, has: 48_000 };
    let late = clip(3, 240_000);
    assert_eq!(late.place(clock, 239_995, FrameRate::integer(48_000)), Ok(47_999), "its last sample from its start");
    assert_eq!(refused(&timeline, id, track, vec![late.into()]), past);
    for fits in [clip(3, 239_997), clip(0, 240_000)] {
        timeline.lay(id, track, [fits.into()]).expect("to the source's last tick");
    }
}

/// How far a ramp reaches, against every frame of it looked at: a source that ends with the furthest frame holds the
/// clip, and one a frame shorter does not. Many of these turn about between two of their speeds.
#[test]
fn a_ramp_reaches_as_far_as_its_furthest_frame() {
    let mut noise = Noise(31);
    let clock = clock(NTSC);
    let (mut turned, mut tried) = (0, 0);
    while tried < 300 {
        let mut at = 0;
        let keys: Vec<_> = (0..2 + noise.below(4))
            .map(|_| {
                let key = SpeedKey { at, speed: noise.within(-4_000, 4_000) as i32, straight: noise.below(4) > 0 };
                at += noise.within(1, 400_000);
                key
            })
            .collect();
        let speed = Speed::Ramp(Ramp::new(&keys).expect("a ramp"));
        let length = noise.within(1, 120);
        let clip = cut(clock, MediaId(1), FILM, 200, length)
            .with_speed(speed)
            .trimmed(noise.within(-90_000, 90_000), clock.frames(length));
        let shown: Vec<i64> = (0..length).map(|n| clip.place(clock, clock.frames(n), FILM).expect("a place")).collect();
        let (first, last) = (shown.iter().min().expect("one"), shown.iter().max().expect("one"));
        if *first < 0 {
            continue;
        }
        tried += 1;
        turned += i32::from(*last > shown[0].max(shown[shown.len() - 1]));
        for (count, fits) in [(last + 1, true), (*last, false)] {
            if count == 0 {
                continue;
            }
            let (mut timeline, id, track) = one(clock);
            let media = timeline.add_media(Media::of_pictures("m", FILM, Some(count))).expect("media");
            assert_eq!(media, MediaId(3));
            let laid = timeline.lay(id, track, [Clip { source: Source::Media(media), ..clip.clone() }.into()]);
            let past = TimelineError::PastSource { what: "frames", first: *first, last: *last, has: count };
            assert_eq!(laid, if fits { Ok(()) } else { Err(past) }, "{keys:?}");
        }
    }
    assert!(turned > 50, "only {turned} of them turn about on the way");
}

#[test]
fn a_clip_has_a_source_of_its_tracks_kind() {
    let clock = clock(FILM);
    let (mut timeline, id, track) = one(clock);
    let sound = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    let silent = timeline.add_media(Media::of_pictures("silent", FILM, None)).expect("media");
    let tone = timeline.add_media(Media::of_sound("tone", 48_000, Some(48_000))).expect("media");
    let clip = |source, ticks| Item::from(Clip::new(source, RationalTime::ZERO, ticks));
    let nothing = |media, what| TimelineError::NothingOfKind { media, what };
    assert_eq!(
        refused(&timeline, id, track, vec![clip(Source::Media(tone), clock.frame())]),
        nothing(tone, "pictures")
    );
    assert_eq!(
        refused(&timeline, id, sound, vec![clip(Source::Media(silent), clock.frame())]),
        nothing(silent, "sound")
    );
    let unknown = MediaId(99);
    assert_eq!(
        refused(&timeline, id, track, vec![clip(Source::Media(unknown), clock.frame())]),
        TimelineError::NoSuchMedia(unknown)
    );
    let none = SequenceId(98);
    assert_eq!(
        refused(&timeline, id, track, vec![clip(Source::Sequence(none), clock.frame())]),
        TimelineError::NoSuchSequence(none)
    );
    assert_eq!(refused(&timeline, none, track, vec![]), TimelineError::NoSuchSequence(none));
    assert_eq!(refused(&timeline, id, TrackId(97), vec![]), TimelineError::NoSuchTrack(TrackId(97)));
    let samples = |n| vec![clip(Source::Media(tone), n * clock.sample())];
    let past = TimelineError::PastSource { what: "samples", first: 0, last: 48_000, has: 48_000 };
    assert_eq!(refused(&timeline, id, sound, samples(48_001)), past);
    timeline.lay(id, sound, samples(48_000)).expect("all of it");
}

/// Pictures are cut between frames, sound at any tick, and nothing has no length.
#[test]
fn pictures_are_cut_between_whole_frames() {
    let clock = clock(NTSC);
    let (mut timeline, id, track) = one(clock);
    let sound = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    let media = timeline.add_media(Media::of_pictures("m", NTSC, None).with_sound(48_000, None)).expect("media");
    let clip = |ticks| Item::from(Clip::new(Source::Media(media), RationalTime::ZERO, ticks));
    for item in [clip(8_009), Item::Gap(8_009)] {
        let refusal = refused(&timeline, id, track, vec![item]);
        assert_eq!(refusal, TimelineError::NotWhole { ticks: 8_009, each: 8_008 });
    }
    timeline.lay(id, sound, [clip(8_008), Item::Gap(1), clip(8_009)]).expect("between two samples");
    for ticks in [0, -8_008, i64::MIN, limits::TICKS + 1, i64::MAX] {
        assert_eq!(refused(&timeline, id, track, vec![clip(ticks)]), TimelineError::Length, "{ticks}");
        assert_eq!(refused(&timeline, id, track, vec![Item::Gap(ticks)]), TimelineError::Length, "{ticks}");
    }
    let most = limits::TICKS / 8_008 * 8_008;
    assert_eq!(
        refused(&timeline, id, track, vec![clip(most), clip(most)]),
        TimelineError::Length,
        "two that add past it"
    );
    for head in [i64::MIN, -limits::TICKS - 1, limits::TICKS, i64::MAX] {
        let clip = cut(clock, media, NTSC, 0, 1).trimmed(head, 8_008);
        assert_eq!(refused(&timeline, id, track, vec![clip.into()]), TimelineError::Length, "{head}");
    }
}

#[test]
fn every_clip_has_an_id_of_its_own() {
    let clock = clock(FILM);
    let (mut timeline, id, track) = one(clock);
    let other = timeline.add_track(id, Kind::Pictures, "V2").expect("a track");
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let clip = |id| Item::from(Clip { id: ClipId(id), ..cut(clock, media, FILM, 0, 1) });
    timeline.lay(id, track, [clip(0), clip(50), clip(0)]).expect("laid");
    let ids: Vec<u64> = clips(&timeline, id, track).iter().map(|it| it.id.0).collect();
    assert_eq!(ids[1], 50);
    assert!(ids[0] != 0 && ids[2] > 50, "{ids:?}: one given after 50 is past it");
    assert_eq!(refused(&timeline, id, other, vec![clip(50)]), TimelineError::ClipTwice(ClipId(50)));
    assert_eq!(refused(&timeline, id, track, vec![clip(7), clip(7)]), TimelineError::ClipTwice(ClipId(7)));
    timeline.lay(id, track, [clip(50)]).expect("a track laid again may keep its own");
    for high in [limits::ID, u64::MAX] {
        let refusal = refused(&timeline, id, other, vec![clip(high)]);
        assert_eq!(refusal, TimelineError::TooMany { what: "ids given", limit: limits::ID });
    }
    timeline.lay(id, other, [clip(limits::ID - 1)]).expect("the last id");
    assert!(timeline.add_media(Media::of_sound("m", 1, None)).is_err(), "and none is left to give");
}

/// A sequence may show another, and none may come round to itself, at once or through others.
#[test]
fn a_sequence_is_never_inside_itself() {
    let clock = clock(FILM);
    let mut timeline = Timeline::new();
    let sequences: Vec<_> = (0..4)
        .map(|_| {
            let id = timeline.add_sequence("s", clock).expect("a sequence");
            (id, timeline.add_track(id, Kind::Pictures, "V").expect("a track"))
        })
        .collect();
    let shows = |id| vec![Item::from(Clip::new(Source::Sequence(id), RationalTime::ZERO, clock.frames(5)))];
    let (first, track) = sequences[0];
    assert!(matches!(refused(&timeline, first, track, shows(first)), TimelineError::InsideItself(_)));
    for pair in sequences.windows(2) {
        timeline.lay(pair[0].0, pair[0].1, shows(pair[1].0)).expect("one in the next");
    }
    let (last, track) = sequences[3];
    for (id, _) in &sequences {
        assert!(matches!(refused(&timeline, last, track, shows(*id)), TimelineError::InsideItself(_)), "{id}");
    }
}

/// Ten tracks that each show a sequence of ten tracks: past the limit at the fourth level, where a lookup would come
/// to ten thousand layers, and refused as the one clip that would make it so is laid.
#[test]
fn nesting_that_would_multiply_is_refused() {
    let clock = clock(FILM);
    let mut timeline = Timeline::new();
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let mut source = Source::Media(media);
    for level in 1..=4 {
        let id = timeline.add_sequence("s", clock).expect("a sequence");
        for n in 0..10 {
            let track = timeline.add_track(id, Kind::Pictures, "V").expect("a track");
            let laid = timeline.lay(id, track, [Clip::new(source, RationalTime::ZERO, clock.frames(2)).into()]);
            // A level's layers are its tracks', each one and what is in it: 10, 110, 1110, and 1111 a track after.
            if level == 4 && n == 3 {
                assert_eq!(laid, Err(TimelineError::TooManyLayers(id)));
                return;
            }
            laid.expect("within the limit");
        }
        let count = |layers: &[rocketfactory_timeline::Layer<'_>]| {
            layers.iter().map(|it| crate::frames(it).len()).sum::<usize>()
        };
        assert_eq!(count(&timeline.shown(id, 1).expect("shown")), [10, 110, 1110][level - 1]);
        source = Source::Sequence(id);
    }
    panic!("four levels of ten were let in");
}

#[test]
fn nesting_past_its_depth_is_refused() {
    let clock = clock(FILM);
    let mut timeline = Timeline::new();
    let mut inner = None;
    for level in 1..=limits::DEPTH + 1 {
        let id = timeline.add_sequence("s", clock).expect("a sequence");
        let track = timeline.add_track(id, Kind::Pictures, "V").expect("a track");
        if let Some(inner) = inner {
            let clip = Clip::new(Source::Sequence(inner), RationalTime::ZERO, clock.frame());
            let laid = timeline.lay(id, track, [clip.into()]);
            assert_eq!(laid.is_err(), level > limits::DEPTH, "level {level}: {laid:?}");
        }
        inner = Some(id);
    }
}

/// What a document may hold of each thing, and how long a name may be.
#[test]
fn each_thing_has_a_most() {
    let clock = clock(FILM);
    let (mut timeline, id, track) = one(clock);
    let long = "n".repeat(limits::TEXT + 1);
    let text = Err(TimelineError::TooMany { what: "bytes in a name or a place", limit: limits::TEXT as u64 });
    assert_eq!(timeline.add_media(Media::of_sound(&long, 48_000, None)).map(|_| ()), text);
    assert_eq!(
        timeline.add_media(Media { target: long.as_str().into(), ..Media::of_sound("m", 1, None) }).map(|_| ()),
        text
    );
    assert_eq!(timeline.add_sequence(&long, clock).map(|_| ()), text);
    assert_eq!(timeline.add_track(id, Kind::Sound, &long).map(|_| ()), text);
    let media = timeline.add_media(Media::of_pictures("m", FILM, None)).expect("media");
    let named = cut(clock, media, FILM, 0, 1).named(&long);
    assert_eq!(timeline.lay(id, track, [named.into()]), text);
    for _ in 1..limits::TRACKS {
        timeline.add_track(id, Kind::Sound, "A").expect("a track");
    }
    let refusal = timeline.add_track(id, Kind::Sound, "A").unwrap_err();
    assert_eq!(refusal.to_string(), "There may be at most 1000 tracks in a sequence.");
    for media in [
        Media::of_sound("m", 0, None),
        Media::of_sound("m", limits::RATE + 1, None),
        Media::of_pictures("m", FrameRate::integer(limits::RATE + 1), None),
    ] {
        assert_eq!(timeline.add_media(media), Err(TimelineError::Rate));
    }
    for media in [
        Media::of_sound("m", 1, Some(0)),
        Media::of_sound("m", 1, Some(i64::MAX)),
        Media { first: i64::MIN, ..Media::of_sound("m", 1, None) },
    ] {
        assert_eq!(timeline.add_media(media), Err(TimelineError::Length));
    }
    let far = timeline.set_timecode(id, Timecode::of(FILM), i64::MIN);
    assert_eq!(far, Err(TimelineError::Length));
    timeline.set_timecode(id, Timecode::of(FILM), 86_400).expect("an hour in");
    assert_eq!(timeline.sequence(id).expect("it").label(1), "01:00:00:01");
}

/// A clip whose start or speed is past its limit is refused as it is laid, before anything is worked out from it.
#[test]
fn a_clip_past_the_arithmetics_limits_is_refused() {
    let clock = clock(FILM);
    let (mut timeline, id, track) = one(clock);
    let media = timeline.add_media(Media::of_pictures("m", FILM, Some(100))).expect("media");
    let clip = |start, speed| vec![Item::from(Clip::new(Source::Media(media), start, clock.frame()).with_speed(speed))];
    let start = RationalTime::new(1, limits::SOURCE_RATE + 1);
    assert_eq!(refused(&timeline, id, track, clip(start, speed(1, 1))), TimelineError::SourceInstant);
    assert_eq!(refused(&timeline, id, track, clip(at(1, FILM), speed(1001, 10))), TimelineError::Speed);
}
