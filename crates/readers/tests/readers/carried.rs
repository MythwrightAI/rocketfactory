//! What the interchange carries is compared with what the file or the timeline said, case by case, where a round trip
//! with itself could not see it: each is carried, or named where it is not (`Uncarried` writing, `Unread` reading).

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::{FrameRate, Rate};
use rocketfactory_readers::otio::{self, Unread};
use rocketfactory_timeline::{
    Clip, Clock, Item, Kind, Marker, Media, Ramp, SequenceId, Shows, Source, Speed, SpeedKey, Timecode, Timeline,
    TimelineError, Uncarried,
};

use crate::otio::shape::{clip, file, r, t, track};

const NTSC: FrameRate = FrameRate::new(30_000, 1001);
const FILM: FrameRate = FrameRate::integer(24);

/// A timeline of one clip of a media of a million frames at 24, on a sequence of `clock`.
fn one(clock: Clock, clip: impl FnOnce(Source) -> Clip) -> (Timeline, SequenceId) {
    let mut it = Timeline::new();
    let media = it.add_media(Media::of_pictures("m", FILM, Some(1_000_000))).expect("media");
    let id = it.add_sequence("s", clock).expect("a sequence");
    let v = it.add_track(id, Kind::Pictures, "").expect("a track");
    it.lay(id, v, [Item::from(clip(Source::Media(media)))]).expect("laid");
    (it, id)
}

/// The frame of its source the first clip shows at the sequence's frame 0.
fn first_frame(it: &Timeline, id: SequenceId) -> i64 {
    match &it.shown(id, 0).expect("shown")[0].shows {
        Shows::Media { frame, .. } => *frame,
        Shows::Sequence { frame, .. } => *frame,
    }
}

/// A nested sequence's labels, from which frame, how many a second and whether some are dropped, are written and
/// read back as the timeline had them: an inner sequence labelled from 01:00:00;00 is labelled so again.
#[test]
fn a_nested_sequences_labels_come_back_as_they_were() {
    let mut it = Timeline::new();
    let film = it.add_media(Media::of_pictures("film", NTSC, Some(10_000))).expect("media");
    let inner = it.add_sequence("inner", Clock::new(NTSC, 48_000).expect("a clock")).expect("a sequence");
    let v = it.add_track(inner, Kind::Pictures, "").expect("a track");
    let clock = Clock::new(NTSC, 48_000).expect("a clock");
    it.lay(inner, v, [Clip::new(Source::Media(film), RationalTime::ZERO, clock.frames(30)).into()]).expect("laid");
    it.set_timecode(inner, Timecode::dropping(NTSC).expect("drops"), 107_892).expect("labelled");
    let outer = it.add_sequence("outer", clock).expect("a sequence");
    let w = it.add_track(outer, Kind::Pictures, "").expect("a track");
    it.lay(outer, w, [Clip::new(Source::Sequence(inner), RationalTime::ZERO, clock.frames(30)).into()]).expect("laid");
    let (text, lost) = it.to_otio(outer).expect("written");
    assert_eq!(lost, []);
    assert!(text.contains("\"first\":107892,\"labels\":30,\"drop\":true"), "{text}");
    let (back, _, unread) = otio::read(text.as_bytes()).expect("read");
    assert_eq!(unread, []);
    let was = it.sequence(inner).expect("inner");
    let now = back.sequences().find(|it| &*it.name == "inner").expect("inner again");
    assert_eq!((now.first, now.timecode, now.label(0)), (was.first, was.timecode, was.label(0)));
    assert_eq!(now.label(0), "01:00:00;00");
}

/// The frame nearest the first clip's head at sequence frame 0, counted at `rate`: its place at twice the rate, halved,
/// since ⌊(⌊2x⌋ + 1) / 2⌋ = ⌊x + ½⌋.
fn nearest(it: &Timeline, id: SequenceId, rate: i64) -> i64 {
    let twice = it.shown(id, 0).expect("shown")[0].place(FrameRate::integer(2 * rate)).expect("its place");
    (twice + 1).div_euclid(2)
}

/// A head whose instant no rate within the limits holds (a start at a rate near 2^36, sped and trimmed) is written at
/// its nearest frame exactly and said; one a rate holds is written exactly, as it was.
#[test]
fn a_head_no_instant_holds_is_written_to_the_nearest_and_said() {
    let film = Clock::new(FILM, 48_000).expect("a clock");
    for (rate, exact) in [((1i64 << 36) - 5, false), (90_000, true)] {
        let (it, id) = one(film, |media| {
            Clip::new(media, RationalTime::new(rate * 10 + 1, rate), film.frames(24))
                .with_speed(Speed::Constant(Rate::new(200_001, 100_000)))
                .trimmed(film.frames(48), film.frames(24))
        });
        let (text, lost) = it.to_otio(id).expect("written");
        assert_eq!(lost.iter().any(|it| matches!(it, Uncarried::Instant(_))), !exact, "{rate}: {lost:?}");
        let (back, again, _) = otio::read(text.as_bytes()).expect("read");
        let (was, now) = (first_frame(&it, id), first_frame(&back, again));
        assert_eq!(now, if exact { was } else { nearest(&it, id, 24) }, "{rate}");
    }
}

/// A clip on a ramp whose head no instant holds is written at its nearest frame exactly, a half rounded up, with no
/// value put in its place: over a grid of starts, media rates and ramps where 693a0a5's sum of fractions overflowed, as
/// the place at twice the rate gives it. Three are held to frames worked out apart from the crate, in exact fractions:
/// one that panicked in a debug build at 693a0a5, one it wrote as 0, and one whose nearest is past the frame shown.
#[test]
fn a_head_on_a_ramp_is_written_at_its_nearest_frame_exactly() {
    let clock = Clock::new(NTSC, 48_000).expect("a clock");
    let ramped = |per: i64, seconds: i64, rate: i64, ticks: i64| {
        let mut it = Timeline::new();
        let media = it.add_media(Media::of_pictures("m", FrameRate::integer(rate), None)).expect("media");
        let id = it.add_sequence("s", clock).expect("a sequence");
        let v = it.add_track(id, Kind::Pictures, "").expect("a track");
        let keys =
            [SpeedKey { at: 0, speed: 1000, straight: true }, SpeedKey { at: ticks, speed: 1001, straight: true }];
        let clip = Clip::new(Source::Media(media), RationalTime::new(per * seconds + 1, per), clock.frames(24))
            .with_speed(Speed::Ramp(Ramp::new(&keys).expect("a ramp")))
            .trimmed(clock.frames(48), clock.frames(24));
        it.lay(id, v, [Item::from(clip)]).expect("laid");
        let (text, lost) = it.to_otio(id).expect("written");
        assert!(lost.iter().any(|it| matches!(it, Uncarried::Instant(_))), "{per} {seconds} {rate} {ticks}: {lost:?}");
        let (back, again, _) = otio::read(text.as_bytes()).expect("read");
        (first_frame(&it, id), first_frame(&back, again), nearest(&it, id, rate))
    };
    for per in [1_000_003, (1 << 30) - 35, (1 << 36) - 5] {
        for seconds in [100, 100_000, 4_000_000] {
            for rate in [24, 24_000, 1 << 20] {
                for ticks in [1_000_003, (1 << 36) - 5] {
                    let (shown, written, nearest) = ramped(per, seconds, rate, ticks);
                    assert_eq!(written, nearest, "{per} {seconds} {rate} {ticks}");
                    assert!((0..=1).contains(&(nearest - shown)), "{per} {seconds} {rate} {ticks}");
                }
            }
        }
    }
    // (start's rate, seconds, media's rate, ramp's ticks): the frame shown and the nearest, as exact fractions give them.
    let worked = [
        ((1_000_003, 4_000_000, 1 << 20, (1 << 36) - 5), 4_194_305_679_400, 4_194_305_679_400),
        (((1 << 36) - 5, 100_000, 24_000, (1 << 36) - 5), 2_400_038_438, 2_400_038_438),
        ((1_000_003, 100, 24_000, 1_000_003), 2_438_445, 2_438_446),
    ];
    for ((per, seconds, rate, ticks), shown, nearest) in worked {
        assert_eq!(ramped(per, seconds, rate, ticks), (shown, nearest, nearest), "{per} {seconds} {rate} {ticks}");
    }
}

/// Where a clip starts in its source is refused, never written as another frame, where it is far past the source's
/// seconds: a clock of a tick a second, a hundred times as fast, at a rate of 2^20, whose frame would pass 64 bits.
#[test]
fn a_head_far_past_its_source_is_refused_not_written() {
    let slow = Clock::new(FrameRate::integer(1), 1).expect("a clock");
    let mut it = Timeline::new();
    let media = it.add_media(Media::of_pictures("m", FrameRate::integer(1 << 20), None)).expect("media");
    let id = it.add_sequence("s", slow).expect("a sequence");
    let v = it.add_track(id, Kind::Pictures, "").expect("a track");
    let clip = Clip::new(Source::Media(media), RationalTime::new(1, 3), slow.frames(2))
        .with_speed(Speed::Constant(Rate::new(100, 1)))
        .trimmed(slow.frames(1 << 40), slow.frames(2));
    it.lay(id, v, [Item::from(clip)]).expect("laid");
    let laid = it.sequence(id).expect("it").tracks[0].items.iter().find_map(|(_, it)| it.clip().map(|it| it.id));
    assert_eq!(it.to_otio(id).map(|_| ()), Err(TimelineError::Unwritable(laid.expect("the clip"))));
}

/// A dissolve is one by its type, whatever it is named: a named one is read as a dissolve, comes back as one, and its
/// name is said; our own, named by its handle, says nothing.
#[test]
fn a_named_dissolve_is_read_as_a_dissolve_and_its_name_said() {
    let whole = r("0.0", "100.0", "24.0");
    let cut = r("10.0", "24.0", "24.0");
    let turn = |name: &str| {
        format!(
            "{{\"OTIO_SCHEMA\":\"Transition.1\",\"name\":\"{name}\",\"transition_type\":\"SMPTE_Dissolve\",\
             \"in_offset\":{},\"out_offset\":{}}}",
            t("2.0", "24.0"),
            t("2.0", "24.0")
        )
    };
    for (name, said) in [("Cross Dissolve", true), ("", false), (rocketfactory_timeline::DISSOLVE, false)] {
        let items = [clip("a", &cut, &whole, ""), turn(name), clip("b", &cut, &whole, "")];
        let (it, id, unread) = otio::read(file("24.0", "", &[track("Video", "", &items)]).as_bytes()).expect("read");
        let turns: Vec<String> = it.sequence(id).expect("it").tracks[0]
            .items
            .iter()
            .filter_map(|(_, it)| it.clip())
            .flat_map(|it| [&it.opens, &it.closes].into_iter().flatten().map(|it| it.handle.to_string()))
            .collect();
        assert_eq!(turns, [rocketfactory_timeline::DISSOLVE], "{name}: the file's type");
        let named = unread.contains(&Unread::DissolveName(name.to_owned()));
        assert_eq!((named, unread.len()), (said, usize::from(said)), "{name}: {unread:?}");
        let (again, _) = it.to_otio(id).expect("written");
        assert!(again.contains("SMPTE_Dissolve") && !again.contains("Custom_Transition"), "{name}: {again}");
    }
}

/// A time warp or a freeze switched off is left out, and said: the clip shows its frames at its own speed, as the file
/// says it plays; one switched on, or that does not say, is a change of speed.
#[test]
fn a_time_warp_switched_off_is_left_out_and_said() {
    let whole = r("0.0", "1000.0", "24.0");
    let cut = r("10.0", "24.0", "24.0");
    for (schema, enabled, frame) in [
        ("LinearTimeWarp.1", ",\"enabled\":false", 33),
        ("FreezeFrame.1", ",\"enabled\":false", 33),
        ("LinearTimeWarp.1", ",\"enabled\":true", 56),
        ("LinearTimeWarp.1", "", 56),
        ("FreezeFrame.1", "", 10),
    ] {
        let scalar = if schema.starts_with("Freeze") { "0.0" } else { "2.0" };
        let warp = format!(
            ",\"effects\":[{{\"OTIO_SCHEMA\":\"{schema}\",\"effect_name\":\"w\",\"time_scalar\":{scalar}{enabled}}}]"
        );
        let text = file("24.0", "", &[track("Video", "", &[clip("a", &cut, &whole, &warp)])]);
        let (it, id, unread) = otio::read(text.as_bytes()).expect("read");
        let shown = match &it.shown(id, 23).expect("shown")[0].shows {
            Shows::Media { frame, .. } | Shows::Sequence { frame, .. } => *frame,
        };
        assert_eq!(shown, frame, "{schema}{enabled}: frame 23 shows source frame {shown}");
        let off = enabled.contains("false");
        assert_eq!(unread, if off { vec![Unread::WarpOff("a".to_owned())] } else { vec![] }, "{schema}{enabled}");
    }
}

/// The stack of the whole switched off is said, since the timeline plays it as on; on, or not saying, says nothing.
#[test]
fn a_top_stack_switched_off_is_said() {
    let items = [clip("a", &r("10.0", "24.0", "24.0"), &r("0.0", "100.0", "24.0"), "")];
    for (more, said) in [(",\"enabled\":false", true), (",\"enabled\":true", false), ("", false)] {
        let (_, _, unread) = otio::read(file("24.0", more, &[track("Video", "", &items)]).as_bytes()).expect("read");
        assert_eq!(unread, if said { vec![Unread::StackOff("tracks".to_owned())] } else { vec![] }, "{more}");
    }
}

/// A clip's marker whose instant needs a rate past what a float holds is written at the nearest frame and said; one a
/// float holds comes back where it was; and the file is ours to read again either way, never refused.
#[test]
fn a_clip_marker_at_a_rate_past_a_float_is_written_to_the_nearest() {
    let clock = Clock::new(NTSC, 44_100).expect("a clock");
    for rate in [(1i64 << 36) - 5, (1 << 30) - 35, 1_000_003] {
        for seconds in [0, 10, 30_000] {
            let (it, id) = one(clock, |media| Clip {
                markers: [Marker::new(1, "m")].into(),
                ..Clip::new(media, RationalTime::new(rate * seconds + 1, rate), clock.frames(24))
            });
            let (text, lost) = it.to_otio(id).expect("written");
            let (back, again, _) =
                otio::read(text.as_bytes()).unwrap_or_else(|why| panic!("our own file, {rate} {seconds}: {why}"));
            let near = lost.iter().any(|it| matches!(it, Uncarried::MarkerInstant(_)));
            // Where it is not said, the marker is where the timeline had it.
            assert!(near || marker(&back, again) == marker(&it, id), "{rate} {seconds}: moved with no word");
            assert!(near || rate < 1 << 36, "{rate} {seconds}: a rate near 2^36 holds no tick of 29.97 at 44.1k");
        }
    }
}

/// Where the first clip's first marker is.
fn marker(it: &Timeline, id: SequenceId) -> i64 {
    let track = &it.sequence(id).expect("it").tracks[0];
    track.items.iter().find_map(|(_, it)| it.clip().map(|it| it.markers[0].at)).expect("a marker")
}

/// A gap's markers and effects are not read, and are said; the gap stands for the length the file gave it.
#[test]
fn a_gaps_markers_and_effects_are_said() {
    let mark = format!("{{\"OTIO_SCHEMA\":\"Marker.2\",\"name\":\"m\",\"marked_range\":{}}}", r("1.0", "0.0", "24.0"));
    let gap = format!(
        "{{\"OTIO_SCHEMA\":\"Gap.1\",\"name\":\"g\",\"source_range\":{},\"markers\":[{mark}],\
         \"effects\":[{{\"OTIO_SCHEMA\":\"Effect.1\",\"effect_name\":\"Blur\"}}]}}",
        r("0.0", "12.0", "24.0")
    );
    let cut = r("10.0", "24.0", "24.0");
    let text = file("24.0", "", &[track("Video", "", &[gap, clip("a", &cut, &r("0.0", "100.0", "24.0"), "")])]);
    let (it, id, unread) = otio::read(text.as_bytes()).expect("read");
    let said: Vec<String> = unread.iter().map(ToString::to_string).collect();
    assert_eq!(said, ["The effects of \"g\" are not read.", "The markers of \"g\" are not read."]);
    let sequence = it.sequence(id).expect("it");
    let frame = sequence.clock.frame();
    let items: Vec<i64> = sequence.tracks[0].items.iter().map(|(_, it)| it.length() / frame).collect();
    assert_eq!(items, [12, 24], "the gap's length as the file said it");
}

/// A transition is a clip's own only where it comes right after that clip, which closes nothing yet, or right before
/// one it opens: after a clip not read, or after another transition, it is left out and said.
#[test]
fn a_transition_after_no_clip_it_can_close_is_said() {
    let whole = r("0.0", "100.0", "24.0");
    let cut = r("10.0", "24.0", "24.0");
    let turn = |name: &str| {
        format!(
            "{{\"OTIO_SCHEMA\":\"Transition.1\",\"name\":\"{name}\",\"transition_type\":\"Custom_Transition\",\
             \"in_offset\":{},\"out_offset\":{}}}",
            t("2.0", "24.0"),
            t("0.0", "24.0")
        )
    };
    let unread = "{\"OTIO_SCHEMA\":\"Clip.2\",\"name\":\"bars\",\"source_range\":null,\"media_references\":{\"D\":\
                  {\"OTIO_SCHEMA\":\"GeneratorReference.1\"}},\"active_media_reference_key\":\"D\"}"
        .to_owned();
    let gap = format!("{{\"OTIO_SCHEMA\":\"Gap.1\",\"source_range\":{}}}", r("0.0", "12.0", "24.0"));
    let read = |items: &[String]| {
        let (it, id, unread) = otio::read(file("24.0", "", &[track("Video", "", items)]).as_bytes()).expect("read");
        let closes: Vec<Option<String>> = it.sequence(id).expect("it").tracks[0]
            .items
            .iter()
            .filter_map(|(_, it)| it.clip().map(|it| it.closes.as_ref().map(|it| it.handle.to_string())))
            .collect();
        (closes, unread.iter().map(ToString::to_string).collect::<Vec<_>>())
    };
    let (closes, said) = read(&[clip("a", &cut, &whole, ""), unread, turn("fade")]);
    assert_eq!(closes, [None]);
    assert!(said.iter().any(|it| it.contains("\"fade\" closes no clip")), "{said:?}");
    let (closes, said) = read(&[clip("a", &cut, &whole, ""), turn("one"), turn("two"), gap]);
    assert_eq!(closes, [Some("one".to_owned())]);
    assert!(said.iter().any(|it| it.contains("\"two\" closes no clip")), "{said:?}");
}

/// A clip shows one reference, its active one; the others it has are said, and so is an active key it has no
/// reference of, its first shown in its place.
#[test]
fn a_clips_other_references_are_said() {
    let reference = |key: &str, target: &str| {
        format!(
            "\"{key}\":{{\"OTIO_SCHEMA\":\"ExternalReference.1\",\"name\":\"{key}\",\"available_range\":{},\
             \"target_url\":\"{target}\"}}",
            r("0.0", "100.0", "24.0")
        )
    };
    let with = |active: &str| {
        let clip = format!(
            "{{\"OTIO_SCHEMA\":\"Clip.2\",\"name\":\"a\",\"source_range\":{},\"media_references\":{{{},{}}},\
             \"active_media_reference_key\":\"{active}\"}}",
            r("10.0", "24.0", "24.0"),
            reference("full", "full.mov"),
            reference("proxy", "proxy.mov")
        );
        let (it, id, unread) = otio::read(file("24.0", "", &[track("Video", "", &[clip])]).as_bytes()).expect("read");
        let shown = match &it.shown(id, 0).expect("shown")[0].shows {
            Shows::Media { media, .. } => media.target.to_string(),
            Shows::Sequence { .. } => String::new(),
        };
        (shown, unread.iter().map(ToString::to_string).collect::<Vec<_>>())
    };
    let (shown, said) = with("proxy");
    assert_eq!(shown, "proxy.mov", "the active one, as the file said");
    assert_eq!(said, ["The clip \"a\" has 1 media references beside the one it shows, which are passed over."]);
    let (shown, said) = with("lost");
    assert_eq!(shown, "full.mov");
    assert!(said.iter().any(|it| it.contains("shows the reference \"lost\", which it does not have")), "{said:?}");
    let _ = Unread::Metadata;
}

/// One clip of a media at `rate` whose frames are numbered from `first`, starting at `start` in it and trimmed by
/// `head` frames of a sequence at `sequence` frames a second, with `markers`: the file written, or why not, and what
/// was said lost.
fn written(
    (rate, first): (FrameRate, i64),
    sequence: i64,
    (start, head): (RationalTime, i64),
    markers: &[Marker],
) -> Result<(String, Vec<Uncarried>), TimelineError> {
    let clock = Clock::new(FrameRate::integer(sequence), 48_000).expect("a clock");
    let mut it = Timeline::new();
    let media = it.add_media(Media { first, ..Media::of_pictures("m", rate, None) }).expect("media");
    let id = it.add_sequence("s", clock).expect("a sequence");
    let v = it.add_track(id, Kind::Pictures, "").expect("a track");
    let clip = Clip { markers: markers.into(), ..Clip::new(Source::Media(media), start, clock.frames(24)) }
        .trimmed(clock.frames(head), clock.frames(24));
    it.lay(id, v, [Item::from(clip)]).expect("laid");
    it.to_otio(id)
}

/// The first clip's start in its source, as a timeline read back has it.
fn start(it: &Timeline, id: SequenceId) -> RationalTime {
    let track = &it.sequence(id).expect("it").tracks[0];
    track.items.iter().find_map(|(_, it)| it.clip().map(|it| it.start.reduced())).expect("a clip")
}

/// A head, and on its own a clip's marker, on media whose first frame is not whole at the instant's own rate are
/// written exactly, the first frame and all, never at a place cut short: at 25 a second from frame 24, half a second
/// in is 73 fiftieths of a second from frame 0, written so and said nowhere (at 693a0a5 and 36c8fb6 it was 2 at a
/// rate of 2, which is frame 25, twelve early).
#[test]
fn a_head_and_a_marker_on_media_of_another_first_are_written_exactly() {
    let media = (FrameRate::integer(25), 24);
    let at = "\"rate\":50.0,\"value\":73.0}";
    let (text, lost) = written(media, 24, (RationalTime::new(1, 2), 0), &[]).expect("written");
    assert!(text.contains(at), "{text}");
    assert_eq!(lost, []);
    let (back, again, unread) = otio::read(text.as_bytes()).expect("read again");
    assert_eq!((start(&back, again), unread.len()), (RationalTime::new(1, 2), 0));
    let half = Clock::new(FrameRate::integer(24), 48_000).expect("a clock").frames(12);
    let (text, lost) = written(media, 24, (RationalTime::ZERO, 0), &[Marker::new(half, "m")]).expect("written");
    assert!(text.contains("\"rate\":25.0,\"value\":24.0}") && text.contains(at), "{text}");
    assert_eq!(lost, []);
    let (back, again, _) = otio::read(text.as_bytes()).expect("read again");
    assert_eq!(marker(&back, again), half);
}

/// A head is written only where its nearest frame, as rounded and before the media's first is added, is within the
/// 2^22 seconds of its source a reader takes; past them it is refused, on both paths a head is rounded on. At 30,000
/// over 1,001 a second, 2^22 seconds is 584/1,001 past a frame, and rounds up past the limit. A head written exactly
/// is never rounded, and at 2^22 seconds is written.
#[test]
fn a_head_rounded_past_the_source_seconds_is_refused() {
    let ntsc = (FrameRate::new(30_000, 1001), 1);
    let (edge, fine) = (1i64 << 22, (1i64 << 36) - 5);
    let unwritable =
        |result: Result<(String, Vec<Uncarried>), TimelineError>| matches!(result, Err(TimelineError::Unwritable(_)));
    let read = |result: Result<(String, Vec<Uncarried>), TimelineError>| {
        let (text, _) = result.expect("written");
        otio::read(text.as_bytes()).map(|_| ()).expect("read again");
    };
    read(written(ntsc, 24, (RationalTime::new(edge, 1), 0), &[]));
    // An instant held whole at a rate near 2^36, its first frame 1: no rate a source instant may have holds the place,
    // so it is rounded in the writer. A step of that rate short of 2^22 seconds rounds up past it; a second sooner
    // does not.
    assert!(unwritable(written(ntsc, 24, (RationalTime::new(edge * fine - 1, fine), 0), &[])));
    read(written(ntsc, 24, (RationalTime::new((edge - 1) * fine - 1, fine), 0), &[]));
    // Just past 2^22 seconds, no instant is held, and the frame is found from the clip's speed: a hundredth of a
    // second past rounds up at 30,000 over 1,001, and down to the limit exactly at 25.
    assert!(unwritable(written(ntsc, 100, (RationalTime::new(edge, 1), 1), &[])));
    read(written((FrameRate::integer(25), 1), 100, (RationalTime::new(edge, 1), 1), &[]));
}

/// Another tool may write a clip's start at a whole rate past any frame rate, up to what a float holds whole (2^53):
/// it is read where the instant reduces to one a source may have. Ten seconds and 2^4 ticks of 2^40 a second is ten
/// seconds and one tick of 2^36. Our own writer never writes a rate past 2^36, so this is held here.
#[test]
fn a_start_at_a_whole_rate_past_any_frame_rate_is_read() {
    let fine = (1i64 << 40) as f64;
    let range = format!(
        "{{\"OTIO_SCHEMA\":\"TimeRange.1\",\"start_time\":{},\"duration\":{}}}",
        t(&format!("{:?}", 10.0 * fine + 16.0), &format!("{fine:?}")),
        t("24.0", "24.0")
    );
    let text = file("24.0", "", &[track("Video", "", &[clip("a", &range, &r("0.0", "100000.0", "24.0"), "")])]);
    let (it, id, unread) = otio::read(text.as_bytes()).expect("read");
    assert_eq!((start(&it, id), unread), (RationalTime::new(10 * (1 << 36) + 1, 1 << 36), vec![]));
}
