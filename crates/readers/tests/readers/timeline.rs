//! A timeline's document: written, read and written again it is the same bytes; an edit undone gives the same bytes;
//! every way to spell it wrong is refused with its line; and nothing is let in that an edit could not have made.

use std::sync::Arc;

use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_core::{Curve, RationalTime, Rgba};
use rocketfactory_readers::timeline::{TimelineLimits, read_within};
use rocketfactory_readers::{ReadError, ReadOptions, read, timeline};
use rocketfactory_timeline::{
    Clip, ClipId, Clock, Edge, Edit, Effect, History, Key, Keys, Kind, Leaves, LinkId, Marker, Media, On, Param, Parts,
    Ramp, SequenceId, Setting, Source, Speed, SpeedKey, Timecode, Timeline, TimelineError, TrackChange, TrackId,
    Transition, limits,
};

const FILM: FrameRate = FrameRate::integer(24);

/// A timeline with one of everything a document can say, some of it at an edge of what may be said.
pub(crate) fn everything() -> Timeline {
    let clock = Clock::new(FrameRate::new(30_000, 1001), 48_000).expect("a clock");
    let frames = |n| clock.frames(n);
    let mut it = Timeline::new();
    let film =
        Media::of_pictures("A \"film\" of\nтри \\ 🎞\u{1}", FILM, Some(1_000)).with_sound(48_000, Some(2_000_000));
    let film = it.add_media(Media { target: "reels/one".into(), first: 86_400, ..film }).expect("media");
    let still = it.add_media(Media::of_pictures("", FrameRate::new(1, 3), None)).expect("media");
    let inner = it.add_sequence("inner", Clock::new(FILM, 44_100).expect("a clock")).expect("a sequence");
    let track = it.add_track(inner, Kind::Pictures, "").expect("a track");
    it.lay(inner, track, [Clip::new(Source::Media(still), RationalTime::ZERO, 1_470_000).into()]).expect("laid");
    let id = it.add_sequence("outer", clock).expect("a sequence");
    it.set_timecode(id, Timecode::dropping(clock.rate()).expect("drops"), 107_892).expect("labelled");
    let [v, w, a] = [(Kind::Pictures, "V1"), (Kind::Pictures, "V2"), (Kind::Sound, "A1")]
        .map(|(kind, name)| it.add_track(id, kind, name).expect("a track"));

    let keys = [(0, 1000, true), (frames(5), -500, false), (frames(9), 0, true)]
        .map(|(at, speed, straight)| SpeedKey { at, speed, straight });
    let ramped = Speed::Ramp(Ramp::new(&keys).expect("a ramp"));
    let key = |at, value, leaves| Key { at, value, leaves };
    let numbers = [
        key(-3, Setting::Number(0.1), Leaves::Curve([0.42, 0.0, 1.0 / 3.0, -2.5])),
        key(0, Setting::Number(1e-300), Leaves::Held),
        key(70_000, Setting::Number(-1.7976931348623157e308), Leaves::Straight),
    ];
    let colour = Setting::Colour(Rgba::new(0.1, 1.5, 1e-40, 1.0));
    let curve = Setting::Curve(Curve::new(&[(0.0, 0.0), (0.3, 0.7), (1.0, 1.0)]).expect("a curve"));
    let effects: Arc<[Effect]> = [
        Effect::new("raster.adjust.curves")
            .with("points", Param::Fixed(curve))
            .with("channel", Param::Fixed(Setting::Text("rgb".into())))
            .with("amount \"of\" it", Param::Keyed(Keys::new(&numbers).expect("keys"))),
        Effect { enabled: false, ..Effect::new("x") }
            .with("tint", Param::Keyed(Keys::new(&[key(5, colour, Leaves::EASE)]).expect("a key")))
            .with("on", Param::Fixed(Setting::Flag(false)))
            .with("at", Param::Fixed(Setting::Time(RationalTime::new(1001, 24_000)))),
    ]
    .into();
    let cross = Transition {
        settings: [("angle".into(), Setting::Number(45.0))].into(),
        ..Transition::new("video.transition.wipe", frames(2), frames(3))
    };
    let marker = |at, name: &str| Marker { note: "to see".into(), colour: "red".into(), ..Marker::new(at, name) };
    let first = Clip {
        effects,
        markers: [marker(-9, "before"), Marker { length: 12, ..marker(4, "") }].into(),
        link: Some(LinkId(90)),
        closes: None,
        ..Clip::new(Source::Media(film), RationalTime::new(1001 * 300, 24_000), frames(20)).named("the first")
    };
    let second = Clip { opens: Some(cross), ..Clip::new(Source::Media(film), RationalTime::new(8, 1), frames(30)) };
    let faded = Transition::new("video.transition.fade", frames(1), 0);
    let nested = Clip { closes: Some(faded), ..Clip::new(Source::Sequence(inner), RationalTime::new(1, 2), frames(9)) };
    let gap = |n| rocketfactory_timeline::Item::Gap(frames(n));
    let items = [first.into(), second.into(), gap(4), nested.into()];
    it.lay(id, v, items).expect("laid");
    let back = Clip::new(Source::Media(film), RationalTime::new(20, 1), frames(8))
        .with_speed(Speed::Constant(Rate::new(-3, 7)))
        .trimmed(frames(2), frames(8));
    let slow = Clip::new(Source::Media(film), RationalTime::new(30, 1), frames(12)).with_speed(ramped);
    it.lay(id, w, [gap(2), Clip { enabled: false, ..back }.into(), slow.into()]).expect("laid");
    let sound = Clip::new(Source::Media(film), RationalTime::new(1001 * 300, 24_000), frames(20) - 5);
    it.lay(id, a, [rocketfactory_timeline::Item::Gap(5), Clip { link: Some(LinkId(90)), ..sound }.into()])
        .expect("laid");
    let set = |track, to| Edit::SetTrack { sequence: id, track, to };
    let edits = [
        set(w, TrackChange::Enabled(false)),
        set(w, TrackChange::InStep(false)),
        set(a, TrackChange::Locked(true)),
        Edit::SetMarker { on: On::Sequence(id), marker: Marker { length: frames(3), ..marker(frames(7), "here") } },
        Edit::SetMarker { on: On::Sequence(id), marker: Marker::new(limits::TICKS, "far") },
    ];
    it.edited(&edits).expect("made").0
}

fn reads(text: &str) -> Timeline {
    timeline::read(text.as_bytes()).unwrap_or_else(|error| panic!("{error}\n{text}"))
}

#[test]
fn a_document_is_read_as_the_timeline_it_was() {
    for it in [Timeline::new(), everything()] {
        let text = it.to_json();
        let back = reads(&text);
        assert_eq!(back, it);
        assert_eq!(back.to_json(), text, "written again it is the same bytes");
        // What is given next is past everything there is, so it goes on as the first would.
        let edit = [Edit::AddSequence { name: "more".into(), clock: Clock::new(FILM, 48_000).expect("a clock") }];
        assert_eq!(back.edited(&edit).expect("added"), it.edited(&edit).expect("added"));
    }
    assert_eq!(
        Timeline::new().to_json(),
        "{\"rocketfactory-timeline\":1,\"next\":1,\n\"media\":[],\n\"sequences\":[]}\n"
    );
}

/// Every step undone gives the bytes there were, and made again the bytes there are; and each is read back.
#[test]
fn an_edit_and_its_undo_give_the_same_bytes() {
    let it = everything();
    let sequence = it.sequences().last().expect("the outer");
    let (id, v) = (sequence.id, sequence.tracks[0].id);
    let by = sequence.clock.frames(1);
    let on: Vec<ClipId> = sequence.tracks[0].items.iter().filter_map(|(_, item)| Some(item.clip()?.id)).collect();
    let [first, second, nested] = on[..] else { panic!("three clips") };
    let alone = true;
    // The marker at the last tick there may be stands in the way of whatever makes the sequence longer.
    let far = sequence.markers.last().expect("the far one").id;
    let mut history = History::new(it.clone());
    let mut texts = vec![it.to_json()];
    for edit in [
        Edit::RemoveMarker { on: On::Sequence(id), marker: far },
        Edit::Ripple { clip: first, edge: Edge::End, by: -by, alone },
        Edit::Roll { clip: second, edge: Edge::Start, by, alone },
        Edit::Split { clip: second, at: 30 * by, alone },
        Edit::SetSpeed { clip: nested, speed: Speed::Constant(Rate::new(1, 2)), stretch: true, alone },
        Edit::Move { clip: nested, to: None, by: 3 * by, alone },
        Edit::Lift { sequence: id, from: by, to: 4 * by, tracks: vec![v] },
        Edit::SetTrack { sequence: id, track: sequence.tracks[2].id, to: TrackChange::Locked(false) },
        Edit::Extract { sequence: id, from: 6 * by, to: 9 * by },
        Edit::SetClock { sequence: id, clock: Clock::new(FrameRate::integer(25), 44_100).expect("a clock") },
    ] {
        history.edit("step", std::slice::from_ref(&edit)).unwrap_or_else(|error| panic!("{edit:?}: {error}"));
        texts.push(history.now().to_json());
        assert_eq!(&reads(&texts[texts.len() - 1]), history.now(), "{edit:?}");
    }
    assert!(texts.windows(2).all(|pair| pair[0] != pair[1]));
    for text in texts.iter().rev().skip(1) {
        history.undo().expect("a step");
        assert_eq!(&history.now().to_json(), text);
    }
    for text in &texts[1..] {
        history.redo().expect("a step");
        assert_eq!(&history.now().to_json(), text);
    }
}

/// The lines of a document, so that what an edit changed is the lines that differ.
#[test]
fn an_edit_changes_the_lines_it_changed() {
    let it = everything();
    let clip =
        it.sequences().last().expect("it").tracks[0].items.iter().last().and_then(|(_, item)| Some(item.clip()?.id));
    let edit = Edit::Name { clip: clip.expect("the last"), name: "other".into() };
    let after = it.edited(&[edit]).expect("named").0.to_json();
    let before = it.to_json();
    assert_eq!(before.lines().count(), after.lines().count());
    assert_eq!(before.lines().zip(after.lines()).filter(|(a, b)| a != b).count(), 1);
}

/// The document with `from`, which is in it once, put as `to`.
fn with(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from:?} is not there once");
    text.replace(from, to)
}

fn refused(text: &str) -> ReadError {
    let error = timeline::read(text.as_bytes()).map(|_| ()).expect_err(text);
    let sentence = error.to_string();
    assert!(sentence.ends_with('.') && sentence.starts_with("The file was not read"), "{sentence}");
    error
}

/// A small one, as it was written once: three things on a track.
const SMALL: &str = include_str!("../../fuzz/corpus/timeline/three-clips.json");

/// What a document says is written down, a timeline with one of everything, so that a change of what is written is seen.
#[test]
fn the_document_is_the_one_written_down() {
    assert_eq!(everything().to_json(), include_str!("../../fuzz/corpus/timeline/everything.json"));
}

/// What a file may make the reader do is held before it is done: every list to the most there may be in it, as it is
/// read and not after, and all that is kept to a most of its own, for a thing of nine letters may take a hundred bytes.
#[test]
fn a_file_of_too_much_is_refused_as_it_is_read() {
    let many = |what: &str, each: &str, most: usize| {
        let of = |n: usize| {
            with(SMALL, "\"length\":2000}]", &format!("\"length\":2000,\"{what}\":[{}]}}]", vec![each; n].join(",")))
        };
        // One too many is refused before what is wrong with any of them all together is looked for.
        match refused(&of(most + 1)) {
            ReadError::Text { what, line, .. } => {
                assert_eq!((what, line), ("there are more things in a list than there may be", 9));
            }
            other => panic!("{what}: {other}"),
        }
        assert!(matches!(refused(&of(most)), ReadError::Timeline(_)), "{what}");
    };
    many("markers", "{\"id\":6}", limits::MARKERS);
    many("effects", "{\"id\":6,\"handle\":\"x\"}", limits::EFFECTS);
    let text = everything().to_json();
    let held = |bytes: u64, kept: u64| read_within(text.as_bytes(), &TimelineLimits { bytes, kept });
    let long = text.len() as u64;
    // It keeps some thousands of bytes, and not some hundred thousand.
    assert!(held(long, 100_000).is_ok());
    let refused =
        [held(long - 1, 100_000), held(long, 2_000)].map(|it| it.map(|_| ()).expect_err("too much").to_string());
    assert!(refused[0].contains("bytes") && refused[1].contains("bytes of what it says"), "{refused:?}");
    // Each charge seen alone, a file at a time: a list's things, a clip's own, and a name's letters. Each file is well
    // within the count of what is kept but for the one charge.
    let kept = |text: &str, kept: u64| read_within(text.as_bytes(), &TimelineLimits { bytes: 1 << 30, kept });
    let items = |n: usize, item: &dyn Fn(usize) -> String| {
        let all: Vec<String> = (0..n).map(item).collect();
        let text = with(SMALL, "{\"gap\":4000},\n", &format!("{},\n", all.join(",")));
        with(&text, "\"next\":9", "\"next\":20000")
    };
    let gaps = items(100_000, &|_| "{\"gap\":2000}".to_owned());
    let clips = items(10_000, &|n| format!("{{\"id\":{},\"media\":1,\"start\":\"0/1\",\"length\":2000}}", 100 + n));
    let named = |n| {
        format!(
            "{{\"id\":{},\"media\":1,\"start\":\"0/1\",\"length\":2000,\"name\":\"{}\"}}",
            100 + n,
            "n".repeat(4_000)
        )
    };
    let names = items(100, &named);
    for (text, room) in [(&gaps, 1 << 20), (&clips, 1 << 20), (&names, 300_000)] {
        let said = kept(text, room).map(|_| ()).expect_err("too much").to_string();
        assert!(said.contains("bytes of what it says"), "{said}");
        assert!(kept(text, 64 << 20).is_ok());
    }
}

/// Clips of many effects of one setting each, or of transitions of one setting each, hold far more than they say: a
/// sorted map for every setting, which has room for eleven. Each map is charged its node as it is opened, so such a file
/// is refused at a charge of many times its length, where it would be read were only its entries charged.
#[test]
fn a_file_of_many_small_maps_is_refused_at_the_charge() {
    let clips = |n: usize, each: &dyn Fn(usize) -> String| {
        let all: Vec<String> = (0..n).map(each).collect();
        let text = with(SMALL, "{\"gap\":4000},\n", &format!("{},\n", all.join(",\n")));
        with(&text, "\"next\":9", "\"next\":9000000")
    };
    let effects = clips(20, &|n| {
        let one = |e: usize| {
            format!("{{\"id\":{},\"handle\":\"\",\"params\":{{\"a\":{{\"flag\":true}}}}}}", 100_000 + n * 1000 + e)
        };
        let all: Vec<String> = (0..limits::EFFECTS).map(one).collect();
        format!("{{\"id\":{},\"media\":1,\"start\":\"0/1\",\"length\":2000,\"effects\":[{}]}}", 100 + n, all.join(","))
    });
    let turns = clips(2_000, &|n| {
        let turn = "\"opens\":{\"handle\":\"x\",\"after\":2000,\"settings\":{\"a\":{\"flag\":true}}}";
        let turn = if n == 0 { "\"name\":\"\"" } else { turn };
        format!("{{\"id\":{},\"media\":1,\"start\":\"0/1\",\"length\":4000,{turn}}}", 100 + n)
    });
    // The charge for one map holds both below these on either target; with no node charged, both are read at them.
    for (text, times) in [(&effects, 6), (&turns, 4)] {
        let long = text.len() as u64;
        let at = |kept| read_within(text.as_bytes(), &TimelineLimits { bytes: long, kept });
        let said = at(times * long).map(|_| ()).expect_err("too much").to_string();
        assert!(said.contains("bytes of what it says"), "{said}");
        at(64 << 20).unwrap_or_else(|why| panic!("{why}"));
    }
}

/// Parts already in their one spelling, as a reader gives them, are taken as they are: each track is the very one given,
/// with nothing copied to spell it. A track with a setting spelled another way is made again, and only that one.
#[test]
fn parts_already_spelled_are_taken_and_not_copied() {
    let it = everything();
    let parts = |it: &Timeline| Parts {
        next: 200,
        media: it.every_media().map(|(id, media)| (id, media.clone())).collect(),
        sequences: it.sequences().cloned().collect(),
    };
    let given = parts(&it);
    let tracks: Vec<_> = given.sequences.iter().flat_map(|it| it.tracks.clone()).collect();
    let made = Timeline::from_parts(given).expect("made");
    let now: Vec<_> = made.sequences().flat_map(|it| it.tracks.clone()).collect();
    assert!(tracks.iter().zip(&now).all(|(a, b)| Arc::ptr_eq(a, b)));
    // A setting of nothing below zero, on the outer sequence's first track.
    let mut other = parts(&it);
    let track = std::sync::Arc::make_mut(&mut other.sequences[1].tracks[0]);
    let items: Vec<_> = track.items.iter().map(|(_, item)| item.clone()).collect();
    let mut first = items[0].clip().expect("a clip").as_ref().clone();
    let set = Effect::new("x").with("a", Param::Fixed(Setting::Number(-0.0)));
    first.effects =
        first.effects.iter().cloned().chain([Effect { id: rocketfactory_timeline::EffectId(150), ..set }]).collect();
    track.items =
        rocketfactory_timeline::Items::new([vec![first.into()], items[1..].to_vec()].concat()).expect("items");
    let tracks: Vec<_> = other.sequences.iter().flat_map(|it| it.tracks.clone()).collect();
    let made = Timeline::from_parts(other).expect("made");
    let now: Vec<_> = made.sequences().flat_map(|it| it.tracks.clone()).collect();
    let same: Vec<bool> = tracks.iter().zip(&now).map(|(a, b)| Arc::ptr_eq(a, b)).collect();
    assert_eq!(same.iter().filter(|it| !**it).count(), 1, "{same:?}");
    // Of the track made again, the clips spelled already are the very ones given.
    let at = same.iter().position(|it| !*it).expect("the one made again");
    let (before, after) = (&tracks[at].items, &now[at].items);
    let clips = |items: &rocketfactory_timeline::Items| {
        items.iter().filter_map(|(_, it)| it.clip().cloned()).collect::<Vec<_>>()
    };
    let shared = clips(before).iter().zip(clips(after)).filter(|(a, b)| Arc::ptr_eq(a, b)).count();
    assert_eq!(shared, clips(before).len() - 1);
    assert!(made.to_json().contains("\"a\":{\"number\":0.0}"));
}

/// A track with nothing on it still holds itself, a name and a list of runs, and has a place in the checks: charged as
/// it is read, so a file of many empty tracks is refused at a charge of a few times its length.
#[test]
fn a_file_of_many_empty_tracks_is_refused_at_the_charge() {
    let tracks = |s: usize| {
        (0..limits::TRACKS).map(move |t| format!("{{\"id\":{},\"kind\":\"pictures\"}}", 100_000 + s * 10_000 + t))
    };
    let sequence = |s: usize| {
        let all: Vec<String> = tracks(s).collect();
        format!(
            "{{\"id\":{},\"rate\":\"24/1\",\"samples\":48000,\"labels\":24,\"tracks\":[{}]}}",
            10 + s,
            all.join(",")
        )
    };
    let all: Vec<String> = (0..20).map(sequence).collect();
    let text =
        format!("{{\"rocketfactory-timeline\":1,\"next\":9000000,\"media\":[],\"sequences\":[{}]}}", all.join(",\n"));
    let long = text.len() as u64;
    let at = |kept| read_within(text.as_bytes(), &TimelineLimits { bytes: long, kept });
    let said = at(4 * long).map(|_| ()).expect_err("too much").to_string();
    assert!(said.contains("bytes of what it says"), "{said}");
    at(64 << 20).unwrap_or_else(|why| panic!("{why}"));
}

/// Labels a second are held to the most a rate may be wherever a timeline is made, so what is written is read back; and
/// a document that says more is refused for it, not as saying none.
#[test]
fn labels_a_second_are_held_to_their_most_on_both_sides() {
    let mut it = reads(SMALL);
    let id = it.sequences().next().expect("one").id;
    it.set_timecode(id, Timecode::of(FrameRate::integer(limits::RATE)), 9).expect("the most");
    assert_eq!(reads(&it.to_json()), it);
    let more = Timecode::of(FrameRate::integer(limits::RATE + 1));
    assert_eq!(it.clone().set_timecode(id, more, 0), Err(TimelineError::Rate));
    let mut parts = Parts { next: 9, media: Vec::new(), sequences: it.sequences().cloned().collect() };
    parts.sequences[0].timecode = more;
    parts.media = it.every_media().map(|(id, media)| (id, media.clone())).collect();
    assert_eq!(Timeline::from_parts(parts), Err(TimelineError::Rate));
    let text = with(SMALL, "\"labels\":24", &format!("\"labels\":{}", limits::RATE + 1));
    assert!(matches!(
        refused(&text),
        ReadError::Text { what: "a sequence has more labels a second than there may be", .. }
    ));
}

/// A document somebody else spelled: in another order, with spaces, with what is usual said, and with numbers and
/// characters written in the other ways there are. It is the same timeline, and is written again in the one way.
#[test]
fn another_spelling_is_the_same_timeline() {
    let it = reads(SMALL);
    assert_eq!(it.to_json(), SMALL);
    for (from, to) in [
        (
            "\"length\":20000",
            "\"length\" :\t20000 , \"head\":0, \"speed\":\"3/3\",\"enabled\":true,\"markers\":[],\"effects\":[]",
        ),
        ("{\"id\":1,\"name\":\"m\",", "{\"name\":\"\\u006d\",\"first\":0,\"target\":\"\",\r\n \"id\":1,"),
        ("\"start\":\"5/12\"", "\"start\":\"10/24\""),
        // Gaps beside each other are one, and one at the end is none.
        ("{\"gap\":4000}", "{\"gap\":2000},{\"gap\":2000}"),
        ("\"length\":2000}]", "\"length\":2000},{\"gap\":6000}]"),
    ] {
        assert_eq!(reads(&with(SMALL, from, to)), it, "{to}");
    }
    let pair = with(SMALL, "\"name\":\"m\"", "\"name\":\"\\ud83c\\udf9e\\/\\b\\f\\n\\r\\t\\\"\\\\\"");
    let name = reads(&pair).every_media().next().expect("it").1.name.clone();
    assert_eq!(name.as_ref(), "🎞/\u{8}\u{c}\n\r\t\"\\");
}

/// Each rule of the text broken, and the line it is on.
#[test]
fn a_text_that_is_no_document_is_refused_with_its_line() {
    for (from, to, line, what) in [
        ("{\"gap\":4000}", "{\"gap\":2000,\"gap\":2000}", 8, "a key is said twice"),
        ("{\"gap\":4000}", "{\"gap\":2000,\"more\":1}", 8, "there is a key that nothing here knows"),
        ("{\"gap\":4000}", "{\"gap\":2000,\"head\":1}", 8, "a gap says more than how long it is"),
        ("{\"gap\":4000}", "{\"gap\":2000,}", 8, "a comma has nothing after it"),
        ("{\"gap\":4000}", "{\"gap\" 2000}", 8, "a key has no value"),
        ("{\"gap\":4000}", "{\"gap\":02000}", 8, "a whole number should be, or there is one past 64 bits"),
        ("{\"gap\":4000}", "{\"gap\":2000.0}", 8, "a whole number should be, or there is one past 64 bits"),
        (
            "{\"gap\":4000}",
            "{\"gap\":99999999999999999999}",
            8,
            "a whole number should be, or there is one past 64 bits",
        ),
        ("{\"gap\":4000}", "{\"gap\":+2000}", 8, "a whole number should be, or there is one past 64 bits"),
        ("{\"gap\":4000}", "[]", 8, "an object should begin"),
        ("{\"gap\":4000}", "", 8, "a whole number"),
        ("{\"id\":5,", "{", 9, "a clip has no id"),
        ("\"id\":5,\"media\":1", "\"id\":5", 9, "a clip shows nothing"),
        ("\"id\":5,\"media\":1", "\"id\":5,\"media\":1,\"sequence\":2", 9, "a clip shows two things"),
        ("\"start\":\"5/12\",", "", 9, "a clip does not say where it starts in its source"),
        ("\"5/12\"", "\"10\"", 9, "a fraction should be, as 1001/30000"),
        ("\"5/12\"", "\"10/0\"", 9, "a fraction should be, as 1001/30000"),
        ("\"5/12\"", "\"10/-24\"", 9, "a fraction should be, as 1001/30000"),
        ("\"5/12\"", "\"1e1/24\"", 9, "a fraction should be, as 1001/30000"),
        ("\"5/12\"", "10", 9, "a text should begin"),
        ("\"id\":5,", "\"id\":0,", 9, "an id should be above 0"),
        ("\"id\":5,", "\"id\":-5,", 9, "an id should be above 0"),
        ("\"name\":\"m\"", "\"name\":\"\u{7}\"", 3, "a text has a character that must be escaped"),
        ("\"name\":\"m\"", "\"name\":\"\\x\"", 3, "a text has an escape that is none"),
        ("\"name\":\"m\"", "\"name\":\"\\u12g4\"", 3, "a text has an escape that is none"),
        ("\"name\":\"m\"", "\"name\":\"\\ud83c\"", 3, "a text has an escape that is none"),
        ("\"name\":\"m\"", "\"name\":\"\\udf9e\\ud83c\"", 3, "a text has an escape that is none"),
        ("\"name\":\"m\"", "\"name\":\"\\ud83c\\u0041\"", 3, "a text has an escape that is none"),
        ("\"count\":100", "\"count\":0", 3, "a count should be above 0"),
        ("\"rate\":\"24/1\",\"count\"", "\"count\"", 3, "pictures have no rate"),
        ("\"rate\":\"24/1\",\"samples\"", "\"rate\":\"-24/1\",\"samples\"", 5, "a rate should be above 0"),
        ("\"labels\":24", "\"labels\":24,\"drop\":true", 9, "drop-frame labels are 30 a second, or a multiple of it"),
        ("\"kind\":\"pictures\"", "\"kind\":\"words\"", 6, "a track is of pictures or of sound"),
        ("timeline\":1,", "timeline\":2,", 1, "the document is of a version nothing here reads"),
    ] {
        match refused(&with(SMALL, from, to)) {
            ReadError::Text { line: on, what: why, .. } if to.is_empty() || why == what => {
                assert!(to.is_empty() || on == line, "{to:?} is refused on line {on}, not {line}");
            }
            other => panic!("{to:?}: {other}"),
        }
    }
    let more = format!("{SMALL}{{}}");
    assert_eq!(
        refused(&more).to_string(),
        "The file was not read: in a timeline, on line 10, there is more after its end."
    );
    let long = with(SMALL, "\"name\":\"m\"", &format!("\"name\":\"{}\"", "n".repeat(limits::TEXT + 1)));
    assert!(matches!(refused(&long), ReadError::Text { what: "a text is too long", line: 3, .. }));
}

/// Settings, their kinds and their keys, each wrong in a way of its own.
#[test]
fn a_setting_that_is_none_is_refused() {
    let clip = |params: &str| {
        let to =
            format!("\"length\":2000,\"effects\":[{{\"id\":6,\"handle\":\"x\",\"params\":{{\"a\":{params}}}}}]}}]");
        with(SMALL, "\"length\":2000}]", &to)
    };
    for good in [
        "{\"number\":-1.5E+2}",
        "{\"curve\":[[0,0],[1,1.0]]}",
        "{\"keys\":[{\"at\":1,\"value\":{\"flag\":true},\"leaves\":\"held\"}]}",
    ] {
        let it = reads(&clip(good));
        assert_eq!(reads(&it.to_json()), it, "{good}");
    }
    // What is one setting is written one way, however it was: nothing below zero is nothing, an instant in its lowest terms.
    for (said, one) in [("{\"number\":-0.0}", "{\"number\":0.0}"), ("{\"time\":\"2/4\"}", "{\"time\":\"1/2\"}")] {
        let (it, written) = (reads(&clip(said)), reads(&clip(one)));
        assert_eq!((&it, it.to_json()), (&written, written.to_json()), "{said}");
    }
    // A curve's points are held to their most as they are read.
    let long = format!("{{\"curve\":[{}]}}", vec!["[0,0]"; 257].join(","));
    assert!(matches!(
        refused(&clip(&long)),
        ReadError::Text { what: "there are more things in a list than there may be", .. }
    ));
    for (bad, what) in [
        ("{}", "a setting says nothing"),
        ("{\"number\":1,\"flag\":true}", "a setting is of two kinds"),
        ("{\"number\":1.}", "a number should be"),
        ("{\"number\":.5}", "a number should be"),
        ("{\"number\":1e}", "a number should be"),
        ("{\"number\":NaN}", "a number should be"),
        ("{\"number\":\"1\"}", "a number should be"),
        ("{\"flag\":1}", "a true or a false should be"),
        ("{\"colour\":[0,0,0]}", "a colour has four numbers"),
        ("{\"curve\":[[0,0]]}", "a curve has from 2 to 256 points, each further on than the one before"),
        ("{\"curve\":[[0]]}", "a point of a curve has two numbers"),
        ("{\"curve\":[[0,0,1]]}", "there are more things in a list than there may be"),
        ("{\"words\":1}", "there is a key that nothing here knows"),
        ("{\"keys\":[{\"at\":1,\"value\":{\"flag\":true}}]}", "a key does not say how it is left"),
        ("{\"keys\":[{\"at\":1,\"leaves\":\"held\"}]}", "a key has no value"),
        ("{\"keys\":[{\"value\":{\"flag\":true},\"leaves\":\"held\"}]}", "a key has no place"),
        (
            "{\"keys\":[{\"at\":1,\"value\":{\"flag\":true},\"leaves\":[0,0,1]}]}",
            "a curve has two handles, of two numbers each",
        ),
        (
            "{\"keys\":[{\"at\":1,\"value\":{\"flag\":true},\"leaves\":\"soon\"}]}",
            "a key is left held, straight or along a curve",
        ),
    ] {
        match refused(&clip(bad)) {
            ReadError::Text { what: why, .. } => assert_eq!(why, what, "{bad}"),
            other => panic!("{bad}: {other}"),
        }
    }
    for (bad, why) in [
        ("{\"number\":1e999}", TimelineError::NotANumber),
        ("{\"colour\":[0,0,1e39,1]}", TimelineError::NotANumber),
        ("{\"keys\":[]}", TimelineError::Keys("A setting has from 1 to 10,000 keys.")),
    ] {
        assert_eq!(refused(&clip(bad)), ReadError::Timeline(why), "{bad}");
    }
}

/// A document whose every word is right and which says what no timeline may be: refused by the timeline's own checks.
#[test]
fn what_no_edit_could_make_is_refused() {
    let timeline_says = |from: &str, to: &str| match refused(&with(SMALL, from, to)) {
        ReadError::Timeline(why) => why,
        other => panic!("{to}: {other}"),
    };
    let outside = timeline_says("\"length\":2000}]", "\"length\":2000000}]");
    assert!(matches!(outside, TimelineError::PastSource { .. }), "{outside}");
    assert_eq!(timeline_says("{\"id\":5,", "{\"id\":4,"), TimelineError::ClipTwice(ClipId(4)));
    assert!(matches!(timeline_says("\"next\":9", "\"next\":5"), TimelineError::TooMany { what: "ids given", .. }));
    assert!(matches!(timeline_says("\"next\":9", "\"next\":9007199254740993"), TimelineError::TooMany { .. }));
    assert!(matches!(timeline_says("{\"gap\":4000}", "{\"gap\":2001}"), TimelineError::NotWhole { .. }));
    assert_eq!(timeline_says("{\"gap\":4000}", "{\"gap\":0}"), TimelineError::Length);
    let itself = timeline_says("\"id\":5,\"media\":1", "\"id\":5,\"sequence\":2");
    assert_eq!(itself, TimelineError::InsideItself(SequenceId(2)));
    let linked = with(SMALL, "\"length\":20000", "\"length\":20000,\"link\":7");
    let linked = with(&linked, "\"length\":2000}]", "\"length\":2000,\"link\":7}]");
    assert_eq!(refused(&linked), ReadError::Timeline(TimelineError::LinkedOnOneTrack(TrackId(3))));
    let turn = "\"length\":2000,\"opens\":{\"handle\":\"x\",\"before\":2000,\"after\":2000}}]";
    let turn = timeline_says("\"length\":2000}]", turn);
    assert!(matches!(turn, TimelineError::TransitionRoom { .. }), "{turn}");
    let twice = with(SMALL, "\"media\":[\n", "\"media\":[\n{\"id\":1},");
    assert_eq!(refused(&twice), ReadError::Timeline(TimelineError::IdTwice));
}

/// Every prefix is refused, and said to end early or to be no timeline; none is read and none panics.
#[test]
fn every_prefix_is_refused() {
    for text in [SMALL.to_owned(), everything().to_json()] {
        let whole = text.trim_end();
        for n in 0..whole.len() {
            let error = timeline::read(&whole.as_bytes()[..n]).expect_err("a part of one was read");
            assert!(error.to_string().ends_with('.'), "{error}");
        }
    }
}

/// A timeline is no picture and a picture no timeline, each told by its first bytes.
#[test]
fn a_file_is_read_as_what_it_is() {
    let error = read(SMALL.as_bytes(), &ReadOptions::default()).expect_err("no picture");
    assert_eq!(error.to_string(), "The file was not read: it is not a picture.");
    let error = timeline::read(b"8BPS").expect_err("no timeline");
    assert_eq!(error.to_string(), "The file was not read: it is not a timeline.");
    assert!(matches!(timeline::read(b" {\"rocketfactory-timeline\":1}"), Err(ReadError::NotAllowed(_))));
}
