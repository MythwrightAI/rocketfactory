//! The interchange in OpenTimelineIO's shape: what the timeline crate writes is read back showing the same at every frame
//! and every sample, what it cannot carry is said as it is written, a file another tool wrote is read with its floats
//! taken back to exact rates, and what breaks a rule is refused in a sentence.

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_readers::ReadError;
use rocketfactory_readers::otio::{self, Unread};
use rocketfactory_timeline::{
    Clip, Clock, DISSOLVE, Edit, Effect, Item, Kind, Layer, Marker, Media, On, SequenceId, Shows, Source, Speed,
    Timecode, Timeline, TrackChange, Transition, Uncarried,
};

use crate::timeline::everything;

const NTSC: FrameRate = FrameRate::new(30_000, 1001);
const FILM: FrameRate = FrameRate::integer(24);

/// A timeline of all the interchange carries, some of it at an edge: rates of 1001, speeds forwards, backwards and
/// still, sound cut between frames, transitions and a fade, markers of a sequence and of a clip, a sequence shown in
/// another, and media whose first frame is labelled far in.
fn carried() -> (Timeline, SequenceId) {
    let clock = Clock::new(NTSC, 48_000).expect("a clock");
    let frames = |n| clock.frames(n);
    let mut it = Timeline::new();
    let film = Media::of_pictures("film", FILM, Some(10_000)).with_sound(48_000, Some(20_000_000));
    let film = it.add_media(Media { target: "reels/one".into(), first: 86_400, ..film }).expect("media");
    let tone = it.add_media(Media::of_sound("tone", 44_100, None)).expect("media");
    let inner = it.add_sequence("inner", Clock::new(FILM, 44_100).expect("a clock")).expect("a sequence");
    let track = it.add_track(inner, Kind::Pictures, "pictures").expect("a track");
    it.lay(inner, track, [Clip::new(Source::Media(film), RationalTime::new(3, 1), 1_764_000).into()]).expect("laid");
    let id = it.add_sequence("outer", clock).expect("a sequence");
    it.set_timecode(id, Timecode::dropping(NTSC).expect("drops"), 107_892).expect("labelled");
    let [v, w, a] = [(Kind::Pictures, "V1"), (Kind::Pictures, "V2"), (Kind::Sound, "A1")]
        .map(|(kind, name)| it.add_track(id, kind, name).expect("a track"));
    let at = |seconds: i64, rate: i64| RationalTime::new(seconds, rate);
    let marker = Marker { note: "see".into(), colour: "GREEN".into(), length: 4, ..Marker::new(2, "here") };
    let first =
        Clip { markers: [marker].into(), ..Clip::new(Source::Media(film), at(1001, 24_000), frames(20)) }.named("one");
    let dissolve = Transition::new(DISSOLVE, frames(2), frames(3));
    let second = Clip { opens: Some(dissolve), ..Clip::new(Source::Media(film), at(8, 1), frames(30)) };
    let back = Clip::new(Source::Media(film), at(20, 1), frames(9)).with_speed(Speed::Constant(Rate::new(-3, 7)));
    let fade = Transition::new("video.transition.wipe", frames(1), 0);
    let still = Clip {
        closes: Some(fade),
        ..Clip::new(Source::Media(film), at(30, 1), frames(6)).with_speed(Speed::Constant(Rate::new(0, 1)))
    };
    let gap = |n| Item::Gap(frames(n));
    it.lay(id, v, [first.into(), second.into(), gap(4), back.into(), still.into()]).expect("laid");
    let fast = Clip::new(Source::Media(film), at(40, 1), frames(10)).with_speed(Speed::Constant(Rate::new(2, 1)));
    let nested = Clip::new(Source::Sequence(inner), at(1, 2), frames(12));
    it.lay(id, w, [gap(3), fast.into(), nested.into()]).expect("laid");
    let heard = Clip::new(Source::Media(film), at(1001, 24_000), frames(20) - 5);
    let hum = Clip::new(Source::Media(tone), at(1, 4), 77_777);
    it.lay(id, a, [Item::Gap(5), heard.into(), hum.into()]).expect("laid");
    let edits = [
        Edit::SetTrack { sequence: id, track: w, to: TrackChange::Enabled(false) },
        Edit::SetMarker { on: On::Sequence(id), marker: Marker { length: frames(3), ..Marker::new(frames(7), "seq") } },
        Edit::SetMarker { on: On::Sequence(id), marker: Marker::new(5, "between") },
    ];
    (it.edited(&edits).expect("made").0, id)
}

/// What a sequence shows at every frame and plays at every hundredth sample, by name and frame and never by id.
fn seen(timeline: &Timeline, id: SequenceId) -> Vec<String> {
    fn layer(it: &Layer<'_>) -> String {
        let within =
            it.within.map(|it| format!(" {}/{} {}", it.done.num(), it.done.den(), it.leaves)).unwrap_or_default();
        let shows = match &it.shows {
            Shows::Media { media, frame, .. } => format!("{}:{frame}", media.name),
            Shows::Sequence { sequence, frame, layers } => {
                format!("{}:{frame}[{}]", sequence.name, layers.iter().map(layer).collect::<Vec<_>>().join(","))
            }
        };
        format!("{}{} {}", it.clip.name, within, shows)
    }
    let sequence = timeline.sequence(id).expect("the sequence");
    let samples = sequence.length() / sequence.clock.sample();
    let pictures = (0..sequence.frames()).map(|n| timeline.shown(id, n).expect("shown"));
    let sound = (0..samples).step_by(100).map(|n| timeline.heard(id, n).expect("heard"));
    let mut all: Vec<String> =
        pictures.chain(sound).map(|layers| layers.iter().map(layer).collect::<Vec<_>>().join(" | ")).collect();
    let marks =
        sequence.markers.iter().map(|it| format!("{} {} {} {} {}", it.at, it.length, it.name, it.note, it.colour));
    all.extend(marks);
    for track in &sequence.tracks {
        all.push(format!("{} {:?} {}", track.name, track.kind, track.enabled));
        for (_, item) in track.items.iter() {
            if let Some(clip) = item.clip() {
                let marks = clip
                    .markers
                    .iter()
                    .map(|it| format!("{} {} {} {} {}", it.at, it.length, it.name, it.note, it.colour));
                all.push(format!(
                    "{} {:?} {:?} {:?} {}",
                    clip.name,
                    clip.opens,
                    clip.closes,
                    clip.speed,
                    marks.collect::<Vec<_>>().join(";")
                ));
            }
        }
    }
    all.push(format!("{} {:?} {}", sequence.first, sequence.timecode, sequence.clock.samples()));
    all
}

/// That two lists are the same, the first line that differs said where not.
fn same(read: &[String], was: &[String]) {
    if let Some(n) = (0..read.len().max(was.len())).find(|&n| read.get(n) != was.get(n)) {
        panic!("line {n} of {}: read {:?}, was {:?}", was.len(), read.get(n), was.get(n));
    }
}

/// Written in the shape and read back, a sequence shows what it showed at every frame and plays what it played at every
/// hundredth sample, with its markers, its tracks and its labels; nothing is said to be lost, and nothing rounded.
#[test]
fn what_is_written_is_read_showing_the_same() {
    let (it, id) = carried();
    let (text, lost) = it.to_otio(id).expect("written");
    assert_eq!(lost, []);
    assert_eq!(text, include_str!("../../fuzz/corpus/otio/carried.otio"), "the fuzzer's seed is what is written");
    let (back, again, unread) = otio::read(text.as_bytes()).unwrap_or_else(|why| panic!("{why}\n{text}"));
    assert_eq!(unread, []);
    same(&seen(&back, again), &seen(&it, id));
    assert_eq!(back.to_otio(again).expect("written").0, text, "written again it is the same bytes");
}

/// A sequence shown twice is written twice, once for each clip that shows it; so sixteen sequences each shown twice by
/// the one above would be written 65,536 times over. Writing stops once it passes the bytes it may write, and is refused.
#[test]
fn what_would_be_written_too_often_is_refused() {
    let clock = Clock::new(FILM, 48_000).expect("a clock");
    let mut it = Timeline::new();
    let film = it.add_media(Media::of_pictures("film", FILM, None)).expect("media");
    let mut below = it.add_sequence("0", clock).expect("a sequence");
    let track = it.add_track(below, Kind::Pictures, "").expect("a track");
    let many: Vec<Item> =
        (0..256).map(|_| Clip::new(Source::Media(film), RationalTime::ZERO, clock.frames(1)).into()).collect();
    it.lay(below, track, many).expect("laid");
    for n in 1..16 {
        let id = it.add_sequence(&n.to_string(), clock).expect("a sequence");
        let track = it.add_track(id, Kind::Pictures, "").expect("a track");
        let twice = [0, 1].map(|_| Clip::new(Source::Sequence(below), RationalTime::ZERO, clock.frames(256)).into());
        it.lay(id, track, twice).expect("laid");
        below = id;
    }
    let refused = it.to_otio_within(below, 1 << 20).expect_err("too much");
    assert!(matches!(refused, rocketfactory_timeline::TimelineError::TooMany { limit: 1_048_576, .. }), "{refused}");
}

/// A rate near one of so many thousand over 1001, as 23.976 is near 24000/1001, means that one when another tool writes
/// it; written here from a rate that is exactly what it says, it comes back as it was, by the list of rates beside it.
#[test]
fn an_exact_rate_near_the_usual_ones_comes_back_as_it_was() {
    let rates = [(FrameRate::new(2997, 125), 8_000), (FrameRate::new(29_971, 1000), 29_971), (NTSC, 48_000)];
    for (rate, samples) in rates {
        let clock = Clock::new(rate, samples).expect("a clock");
        let mut it = Timeline::new();
        let media = it.add_media(Media::of_pictures("m", rate, Some(100))).expect("media");
        let id = it.add_sequence("s", clock).expect("a sequence");
        let track = it.add_track(id, Kind::Pictures, "").expect("a track");
        it.lay(id, track, [Clip::new(Source::Media(media), RationalTime::new(1, 1), clock.frames(10)).into()])
            .expect("laid");
        let text = it.to_otio(id).expect("written").0;
        let (back, again, unread) = otio::read(text.as_bytes()).expect("read");
        assert_eq!(unread, [], "{rate:?}");
        same(&seen(&back, again), &seen(&it, id));
        assert_eq!(back.sequence(again).expect("it").clock.rate(), rate);
        assert_eq!(back.every_media().next().expect("it").1.pictures.expect("pictures").rate, rate);
    }
}

/// What a file keeps is charged as the document's own reader charges it: a file of many clips is refused at a charge of
/// a few times its length, and read at one that is enough.
#[test]
fn a_file_of_many_things_is_refused_at_the_charge() {
    let (it, id) = carried();
    let text = it.to_otio(id).expect("written").0;
    let long = text.len() as u64;
    let at = |kept| {
        otio::read_within(text.as_bytes(), &rocketfactory_readers::timeline::TimelineLimits { bytes: long, kept })
    };
    let said = at(long).map(|_| ()).expect_err("too much").to_string();
    assert!(said.contains("bytes of what it says"), "{said}");
    at(64 << 20).unwrap_or_else(|why| panic!("{why}"));
}

/// What the shape cannot hold is said as it is written, each where it is, and the rest is read back.
#[test]
fn what_cannot_be_carried_is_said() {
    let it = everything();
    let outer = it.sequences().last().expect("the outer").id;
    let (text, lost) = it.to_otio(outer).expect("written");
    assert_eq!(text, include_str!("../../fuzz/corpus/otio/everything.otio"), "the fuzzer's seed is what is written");
    let kinds: Vec<&str> = lost
        .iter()
        .map(|it| match it {
            Uncarried::Ramp(_) => "ramp",
            Uncarried::Settings(_) => "settings",
            Uncarried::TransitionSettings(_) => "transition settings",
            Uncarried::Link(_) => "link",
            Uncarried::ClipMarkers(_) => "clip markers",
            Uncarried::Locked(_) => "locked",
            Uncarried::OutOfStep(_) => "out of step",
            Uncarried::Copied(_) => "copied",
            Uncarried::Instant(_) | Uncarried::MarkerInstant(_) => "instant",
        })
        .collect();
    for kind in ["ramp", "settings", "transition settings", "link", "locked", "out of step"] {
        assert!(kinds.contains(&kind), "{kind}: {kinds:?}");
    }
    assert!(lost.iter().all(|it| it.to_string().ends_with('.')));
    otio::read(text.as_bytes()).unwrap_or_else(|why| panic!("{why}"));
}

/// A file as another tool writes one: spaced, its rates floats, a clip of the older schema, speeds as effects, other
/// tools' metadata, and things of schemas nothing here reads. Its rates come back exact, and what was passed over is said.
#[test]
fn another_tools_file_is_read_and_says_what_it_passed_over() {
    let text = include_str!("../../fuzz/corpus/otio/another-tool.otio");
    let (it, id, unread) = otio::read(text.as_bytes()).unwrap_or_else(|why| panic!("{why}"));
    let sequence = it.sequence(id).expect("it");
    assert_eq!((sequence.clock.rate(), sequence.clock.samples()), (FrameRate::new(24_000, 1001), 48_000));
    assert_eq!(sequence.first, 86_400);
    let clips: Vec<Clip> =
        sequence.tracks[0].items.iter().filter_map(|(_, it)| it.clip().map(|it| Clip::clone(it))).collect();
    let speeds: Vec<Speed> = clips.iter().map(|it| it.speed.clone()).collect();
    let still = Speed::Constant(Rate::new(0, 1));
    assert_eq!(
        speeds,
        [Speed::Constant(Rate::ONE), Speed::Constant(Rate::new(2, 1)), still, Speed::Constant(Rate::ONE)]
    );
    // Two references to one target, counted from different frames: each clip's start is counted from its own.
    assert_eq!(clips[3].start.reduced(), clips[0].start.reduced());
    assert_eq!(clips[1].opens, Some(Transition::new(DISSOLVE, sequence.clock.frames(6), sequence.clock.frames(6))));
    assert_eq!(clips[0].start.reduced(), RationalTime::new(1001 * 12, 24_000).reduced());
    assert_eq!(clips[2].effects.iter().map(|it| it.handle.to_string()).collect::<Vec<_>>(), ["Blur"]);
    let lengths: Vec<i64> =
        sequence.tracks[0].items.iter().map(|(_, it)| it.length() / sequence.clock.frame()).collect();
    // The two things not read stand as one gap, and a gap at the end is none.
    assert_eq!(lengths, [48, 24, 12, 6]);
    assert_eq!(sequence.markers.len(), 1);
    let said: Vec<String> = unread.iter().map(ToString::to_string).collect();
    assert!(said.iter().any(|it| it.contains("\"Foo.1\"")), "{said:?}");
    assert!(said.iter().any(|it| it.contains("\"a generated thing\"")), "{said:?}");
    assert!(said.iter().all(|it| it.ends_with('.')));
    let _ = Effect::new("unused");
}

/// Each rule broken, refused in a sentence; and every prefix refused, never read.
#[test]
fn what_breaks_a_rule_is_refused() {
    let (it, id) = carried();
    let text = it.to_otio(id).expect("written").0;
    let with = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        text.replacen(from, to, 1)
    };
    for (bad, what) in [
        (with("\"rate\":29.97002997002997", "\"rate\":0.0"), "a rate is not above 0"),
        (with("\"rate\":29.97002997002997", "\"rate\":3.14159"), "a rate is no fraction that can be held"),
        (with("\"value\":107892.0", "\"value\":1e300"), "a time is no fraction that can be held"),
        (with("\"time_scalar\":2.0", "\"time_scalar\":0.123456789"), "a speed is no fraction that can be held"),
        (with("\"labels\":30", "\"labels\":0"), "timecode labels are no rate there may be"),
    ] {
        match otio::read(bad.as_bytes()) {
            Err(ReadError::Corrupt { what: why, .. }) => assert_eq!(why, what),
            other => panic!("{what}: {other:?}"),
        }
    }
    let nested = (0..80).fold(String::from("{\"OTIO_SCHEMA\":\"Gap.1\"}"), |inner, _| {
        format!("{{\"OTIO_SCHEMA\":\"Stack.1\",\"children\":[{inner}]}}")
    });
    let deep = format!("{{\"OTIO_SCHEMA\":\"Timeline.1\",\"tracks\":{nested}}}");
    assert!(matches!(
        otio::read(deep.as_bytes()),
        Err(ReadError::Text { what: "things are within each other deeper than there may be", .. })
    ));
    let unclosed = with("\"tracks\":", "\"other\":{\"x\":[1,{\"y\":2]}},\"tracks\":");
    assert!(matches!(otio::read(unclosed.as_bytes()), Err(ReadError::Text { .. })));
    let whole = text.trim_end();
    for n in (0..whole.len()).step_by(7) {
        let error = otio::read(&whole.as_bytes()[..n]).map(|_| ()).expect_err("a part of one was read");
        assert!(error.to_string().ends_with('.'), "{error}");
    }
    assert!(matches!(otio::read(it.to_json().as_bytes()), Err(ReadError::NotOfKind { .. })));
    for head in [
        "{\"OTIO_SCHEMA\":\"Timeline.1\"}",
        "{\"OTIO_SCHEMA\": \"Timeline.1\"}",
        "{\n    \"OTIO_SCHEMA\": \"Timeline.1\"\n}",
    ] {
        assert!(
            matches!(otio::read(head.as_bytes()), Err(ReadError::Corrupt { what: "a timeline has no tracks", .. })),
            "{head}"
        );
    }
    let _: Vec<Unread> = Vec::new();
}

/// Hand-written pieces of a file in the shape, as another tool writes one: a time, a range, a clip of one reference, a
/// track and the whole.
pub(crate) mod shape {
    pub(crate) fn t(value: &str, rate: &str) -> String {
        format!("{{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":{rate},\"value\":{value}}}")
    }

    pub(crate) fn r(start: &str, length: &str, rate: &str) -> String {
        format!(
            "{{\"OTIO_SCHEMA\":\"TimeRange.1\",\"start_time\":{},\"duration\":{}}}",
            t(start, rate),
            t(length, rate)
        )
    }

    /// A clip named `name` of the file `name.mov`, its range and its media's range given whole, `null` or not at all.
    pub(crate) fn clip(name: &str, range: &str, whole: &str, more: &str) -> String {
        format!(
            "{{\"OTIO_SCHEMA\":\"Clip.2\",\"name\":\"{name}\",\"source_range\":{range}{more},\"media_references\":\
             {{\"DEFAULT_MEDIA\":{{\"OTIO_SCHEMA\":\"ExternalReference.1\",\"name\":\"{name}\",\"available_range\":{whole},\
             \"target_url\":\"{name}.mov\"}}}},\"active_media_reference_key\":\"DEFAULT_MEDIA\"}}"
        )
    }

    pub(crate) fn track(kind: &str, more: &str, items: &[String]) -> String {
        format!(
            "{{\"OTIO_SCHEMA\":\"Track.1\",\"name\":\"T\",\"kind\":\"{kind}\"{more},\"children\":[{}]}}",
            items.join(",")
        )
    }

    /// A timeline at `rate` of these tracks, its stack saying `more` of itself.
    pub(crate) fn file(rate: &str, more: &str, tracks: &[String]) -> String {
        format!(
            "{{\"OTIO_SCHEMA\":\"Timeline.1\",\"name\":\"x\",\"metadata\":{{\"rocketfactory\":{{\"samples\":48000}}}},\
             \"global_start_time\":{},\"tracks\":{{\"OTIO_SCHEMA\":\"Stack.1\",\"name\":\"tracks\"{more},\"children\":[{}]}}}}",
            t("0.0", rate),
            tracks.join(",")
        )
    }
}

/// A file read, each track as what is on it by frames, a gap as its length and a clip as its name, length and first
/// frame shown with its media's first; with what was not read.
fn laid(text: &str) -> (Vec<String>, Vec<String>) {
    let (it, id, unread) = otio::read(text.as_bytes()).unwrap_or_else(|why| panic!("{why}\n{text}"));
    let sequence = it.sequence(id).expect("it");
    let frame = sequence.clock.frame();
    let mut all = Vec::new();
    for track in &sequence.tracks {
        let items = track.items.iter().map(|(at, item)| match item.clip() {
            Some(clip) => {
                let shown = it.shown(id, at / frame).expect("shown");
                let first = shown.first().map(|it| match &it.shows {
                    Shows::Media { media, frame, .. } => format!("{}@{}+{}", media.name, frame, media.first),
                    Shows::Sequence { sequence, frame, .. } => format!("{}@{frame}", sequence.name),
                });
                let turn = clip.opens.as_ref().map(|it| format!(" after {}", it.handle)).unwrap_or_default();
                format!("{} {} {}{turn}", clip.name, item.length() / frame, first.unwrap_or_default())
            }
            None => format!("gap {}", item.length() / frame),
        });
        all.push(items.collect::<Vec<_>>().join(", "));
    }
    (all, unread.iter().map(ToString::to_string).collect())
}

/// Numbers past any a timeline holds, at rates that hold them only by a list a file wrote itself: each is refused in a
/// sentence, and none wraps, in a build that checks or in one that does not. Each is kept as a crash of the fuzzer.
#[test]
fn numbers_past_any_there_may_be_are_refused_and_none_wraps() {
    for (file, what) in [
        (
            &include_bytes!("../../fuzz/crashes/otio/a-start-of-two-to-the-61-at-a-rate-of-two-to-the-minus-62.otio")[..],
            "a rate is no fraction that can be held",
        ),
        (
            include_bytes!("../../fuzz/crashes/otio/a-length-of-two-to-the-56-at-a-rate-of-two-to-the-minus-55.otio"),
            "a rate is no fraction that can be held",
        ),
        (
            include_bytes!("../../fuzz/crashes/otio/a-media-of-two-to-the-61-at-a-rate-of-two-to-the-minus-62.otio"),
            "a rate is no fraction that can be held",
        ),
        (
            include_bytes!("../../fuzz/crashes/otio/a-first-frame-of-minus-two-to-the-60-at-three-a-second.otio"),
            "a time is past any there may be",
        ),
    ] {
        match otio::read(file) {
            Err(ReadError::Corrupt { what: why, .. }) => assert_eq!(why, what),
            other => panic!("{what}: {other:?}"),
        }
    }
}

/// Two media of one name and place, of other rates and lengths, are two media; and so are the parts of one file that two
/// references each say only of themselves: each clip shows the frames of its own.
#[test]
fn media_of_one_name_are_told_apart_by_what_their_references_say() {
    use shape::{clip, file, r, track};
    let two = file(
        "24.0",
        "",
        &[track(
            "Video",
            "",
            &[
                clip("a", &r("0.0", "24.0", "24.0"), &r("0.0", "100.0", "24.0"), ""),
                clip("a", &r("500.0", "25.0", "25.0"), &r("0.0", "1000.0", "25.0"), ""),
            ],
        )],
    );
    let (it, id, unread) = otio::read(two.as_bytes()).expect("read");
    assert_eq!(unread, []);
    let media: Vec<String> = it
        .every_media()
        .map(|(_, it)| format!("{} {:?}", it.name, it.pictures.map(|it| (it.rate, it.count))))
        .collect();
    assert_eq!(
        media,
        [format!("a {:?}", Some((FILM, Some(100)))), format!("a {:?}", Some((FrameRate::integer(25), Some(1000))))]
    );
    let frames: Vec<String> = [0, 23, 24]
        .map(|n| match &it.shown(id, n).expect("shown")[0].shows {
            Shows::Media { media, frame, .. } => {
                format!("{}/{:?} {frame}", media.name, media.pictures.map(|it| it.rate))
            }
            Shows::Sequence { .. } => String::new(),
        })
        .into();
    assert_eq!(
        frames,
        [
            "a/Some(FrameRate { num: 24, den: 1 }) 0",
            "a/Some(FrameRate { num: 24, den: 1 }) 23",
            "a/Some(FrameRate { num: 25, den: 1 }) 500"
        ]
    );
    let parts = file(
        "24.0",
        "",
        &[track(
            "Video",
            "",
            &[
                clip("a", &r("0.0", "24.0", "24.0"), &r("0.0", "30.0", "24.0"), ""),
                clip("a", &r("500.0", "24.0", "24.0"), &r("500.0", "30.0", "24.0"), ""),
            ],
        )],
    );
    assert_eq!(laid(&parts), (vec!["a 24 a@0+0, a 24 a@0+500".to_owned()], vec![]));
}

/// A clip whose range is `null` shows the whole of its media, and a stack whose range is `null` the whole of what it
/// holds; one that says neither is not read, and leaves no gap, which is said.
#[test]
fn a_range_left_null_is_the_whole_of_what_is_shown() {
    use shape::{clip, file, r, track};
    let whole = r("0.0", "100.0", "24.0");
    let cut = r("10.0", "24.0", "24.0");
    let nested = format!(
        "{{\"OTIO_SCHEMA\":\"Stack.1\",\"name\":\"n\",\"source_range\":null,\"children\":[{}]}}",
        track("Video", "", &[clip("a", &cut, &whole, "")])
    );
    let text =
        file("24.0", "", &[track("Video", "", &[clip("a", "null", &whole, ""), nested, clip("b", &cut, &whole, "")])]);
    let (tracks, unread) = laid(&text);
    assert_eq!(tracks, ["a 100 a@0+0, n 24 n@0, b 24 b@10+0"]);
    assert_eq!(unread, ["The file does not say a nested sequence's frame rate, and the usual one is taken."]);
    let none = file("24.0", "", &[track("Video", "", &[clip("a", "null", "null", ""), clip("b", &cut, &whole, "")])]);
    let (tracks, unread) = laid(&none);
    assert_eq!(tracks, ["b 24 b@10+0"]);
    assert_eq!(unread.len(), 1);
    assert!(unread[0].contains("\"a\" shows nothing that is read") && unread[0].contains("no length"), "{unread:?}");
}

/// A transition into a clip that is not read goes with it, said; it never moves on to the clip after.
#[test]
fn a_transition_into_a_clip_not_read_goes_with_it() {
    use shape::{clip, file, r, t, track};
    let whole = r("0.0", "100.0", "24.0");
    let cut = r("10.0", "24.0", "24.0");
    let turn = format!(
        "{{\"OTIO_SCHEMA\":\"Transition.1\",\"name\":\"\",\"transition_type\":\"SMPTE_Dissolve\",\"in_offset\":{},\
         \"out_offset\":{}}}",
        t("0.0", "24.0"),
        t("2.0", "24.0")
    );
    let bars = format!(
        "{{\"OTIO_SCHEMA\":\"Clip.2\",\"name\":\"bars\",\"source_range\":{cut},\"media_references\":{{\"D\":\
         {{\"OTIO_SCHEMA\":\"GeneratorReference.1\"}}}},\"active_media_reference_key\":\"D\"}}"
    );
    let text = file(
        "24.0",
        "",
        &[track("Video", "", &[clip("a", &cut, &whole, ""), turn, bars, clip("b", &cut, &whole, "")])],
    );
    let (tracks, unread) = laid(&text);
    assert_eq!(tracks, ["a 24 a@10+0, gap 24, b 24 b@10+0"]);
    assert!(unread.iter().any(|it| it.contains("transition into the clip \"bars\" is left out")), "{unread:?}");
}

/// What a track or the stack says of itself, its own range, effects and markers, is not read, and is said; so is the
/// metadata of other tools, once, wherever it is.
#[test]
fn what_a_track_or_the_stack_says_of_itself_is_said() {
    use shape::{clip, file, r, track};
    let whole = r("0.0", "100.0", "24.0");
    let cut = r("10.0", "24.0", "24.0");
    let mark = format!("{{\"OTIO_SCHEMA\":\"Marker.2\",\"name\":\"m\",\"marked_range\":{}}}", r("1.0", "0.0", "24.0"));
    let own = format!(
        ",\"source_range\":{},\"markers\":[{mark}],\"effects\":[{{\"OTIO_SCHEMA\":\"LinearTimeWarp.1\",\"time_scalar\":2.0}}],\
         \"metadata\":{{\"another tool\":{{}}}}",
        r("2.0", "5.0", "24.0")
    );
    let stack = format!(
        ",\"source_range\":{},\"effects\":[{{\"OTIO_SCHEMA\":\"Effect.1\",\"effect_name\":\"Blur\"}}]",
        r("0.0", "5.0", "24.0")
    );
    let text =
        file("24.0", &stack, &[track("Video", &own, &[clip("a", &cut, &whole, ",\"metadata\":{\"another tool\":1}")])]);
    let (tracks, unread) = laid(&text);
    assert_eq!(tracks, ["a 24 a@10+0"]);
    assert_eq!(
        unread,
        [
            "Metadata of other tools is passed over.",
            "The range of \"tracks\" is not read.",
            "The effects of \"tracks\" are not read.",
            "The range of \"T\" is not read.",
            "The effects of \"T\" are not read.",
            "The markers of \"T\" are not read.",
        ]
    );
}

/// Sound counted in frames, not samples, is not read as sound: a gap stands for it, and it is said. A name or a colour
/// written `null` is read as none.
#[test]
fn sound_in_frames_is_said_and_a_null_name_is_none() {
    use shape::{clip, file, r, track};
    let whole = r("0.0", "100.0", "24.0");
    let cut = r("10.0", "24.0", "24.0");
    for rate in ["24.0", "23.976"] {
        let heard = r("10.0", "24.0", rate);
        let text = file("24.0", "", &[track("Audio", "", &[clip("a", &heard, &r("0.0", "100.0", rate), "")])]);
        let (tracks, unread) = laid(&text);
        assert_eq!(tracks, [""], "{rate}");
        assert!(unread.iter().any(|it| it.contains("\"a\"") && it.contains("frames")), "{rate}: {unread:?}");
    }
    let null = clip("a", &cut, &whole, ",\"color\":null").replace("\"name\":\"a\",\"source", "\"name\":null,\"source");
    let (tracks, unread) = laid(&file("24.0", "", &[track("Video", "", &[null])]));
    assert_eq!((tracks, unread), (vec![" 24 a@10+0".to_owned()], vec![]));
}

/// A marker of a clip whose place in its source no float holds exactly, at any rate a source instant may have, is
/// written to the nearest, and said.
#[test]
fn a_clip_marker_written_to_the_nearest_is_said() {
    let clock = Clock::new(NTSC, 48_000).expect("a clock");
    let mut it = Timeline::new();
    // Its first frame so far in that a place a few ticks past it, in lowest terms, is past what a float holds whole:
    // 3 ticks past it is (3 + 2^41 × 8008) / 240,000 seconds, whose top shares no factor with 240,000.
    let media = it.add_media(Media { first: 1 << 41, ..Media::of_pictures("m", NTSC, Some(1000)) }).expect("media");
    let id = it.add_sequence("s", clock).expect("a sequence");
    let track = it.add_track(id, Kind::Pictures, "").expect("a track");
    let marked = |at| Clip {
        markers: [Marker::new(at, "m")].into(),
        ..Clip::new(Source::Media(media), RationalTime::ZERO, clock.frames(10))
    };
    it.lay(id, track, [marked(clock.frame()).into()]).expect("laid");
    assert_eq!(it.to_otio(id).expect("written").1, []);
    it.lay(id, track, [marked(3).into()]).expect("laid");
    let lost = it.to_otio(id).expect("written").1;
    assert!(matches!(lost[..], [Uncarried::MarkerInstant(_)]), "{lost:?}");
}

/// The writer stops at the bytes it may write: what comes to exactly that many is written, and one byte fewer refused.
#[test]
fn the_writer_is_held_to_the_bytes_it_may_write() {
    let (it, id) = carried();
    let text = it.to_otio(id).expect("written").0;
    let long = text.len() as u64;
    assert_eq!(it.to_otio_within(id, long).expect("written").0, text);
    let refused = it.to_otio_within(id, long - 1).expect_err("too long");
    assert!(matches!(refused, rocketfactory_timeline::TimelineError::TooMany { limit, .. } if limit == long - 1));
    assert_eq!(rocketfactory_timeline::limits::WRITTEN, rocketfactory_readers::timeline::TimelineLimits::DEFAULT.bytes);
}

/// Media of one name and no place, at other rates or of other lengths, and more fractional rates than any list of a few:
/// written and read back, each clip shows what it showed, with nothing said.
#[test]
fn our_own_media_of_one_name_and_many_rates_come_back_as_they_were() {
    let clock = Clock::new(FILM, 48_000).expect("a clock");
    for (first, second) in [(1000, 1000), (100, 1000), (100, 100)] {
        let mut it = Timeline::new();
        let a = it.add_media(Media::of_pictures("shot", FILM, Some(first))).expect("media");
        let b = it.add_media(Media::of_pictures("shot", FrameRate::integer(25), Some(second))).expect("media");
        let c = it.add_media(Media::of_pictures("shot", FILM, Some(first))).expect("media");
        let id = it.add_sequence("s", clock).expect("a sequence");
        let v = it.add_track(id, Kind::Pictures, "").expect("a track");
        let clips = [(a, 0), (b, 10), (c, 20)]
            .map(|(media, at)| Clip::new(Source::Media(media), RationalTime::new(at, 24), clock.frames(24)).into());
        it.lay(id, v, clips).expect("laid");
        let (text, lost) = it.to_otio(id).expect("written");
        assert_eq!(lost, []);
        let (back, again, unread) = otio::read(text.as_bytes()).expect("read");
        assert_eq!(unread, []);
        same(&seen(&back, again), &seen(&it, id));
        assert_eq!(back.every_media().count(), 3);
    }
    let mut it = Timeline::new();
    let id = it.add_sequence("s", clock).expect("a sequence");
    let v = it.add_track(id, Kind::Pictures, "").expect("a track");
    let clips: Vec<Item> = (0..300)
        .map(|n| {
            let rate = FrameRate::new(24_001 + 2 * n, 1000);
            let media = it.add_media(Media::of_pictures(&format!("m{n}"), rate, None)).expect("media");
            Clip::new(Source::Media(media), RationalTime::ZERO, clock.frames(1)).into()
        })
        .collect();
    it.lay(id, v, clips).expect("laid");
    let (text, lost) = it.to_otio(id).expect("written");
    assert_eq!(lost, []);
    let (back, again, unread) = otio::read(text.as_bytes()).expect("read");
    assert_eq!(unread, []);
    same(&seen(&back, again), &seen(&it, id));
}

/// Every prefix of every seed is refused in a sentence, or read as the whole file is: one property, no exceptions
/// listed. A document's prefix ends within its object, so only the whole, and the whole less its last line's end, are read.
#[test]
fn every_prefix_of_a_seed_is_refused_or_read_as_the_whole() {
    for (name, text) in [
        ("another-tool", &include_bytes!("../../fuzz/corpus/otio/another-tool.otio")[..]),
        ("carried", include_bytes!("../../fuzz/corpus/otio/carried.otio")),
        ("everything", include_bytes!("../../fuzz/corpus/otio/everything.otio")),
    ] {
        let whole = otio::read(text).expect("the whole");
        let whole = (seen(&whole.0, whole.1), whole.2);
        let mut read = 0;
        for n in 0..text.len() {
            match otio::read(&text[..n]) {
                Ok((it, id, unread)) => {
                    assert!((seen(&it, id), unread) == whole, "{name}: the first {n} bytes read otherwise");
                    read += 1;
                }
                Err(why) => assert!(why.to_string().ends_with('.'), "{name} {n}: {why}"),
            }
        }
        assert_eq!(read, 1, "{name}: only the whole less its last newline");
    }
}
