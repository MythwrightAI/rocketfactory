//! What a question about sound is paid, a step at a time before the step (the council's conditions on card 93's
//! commit 4): every track stepped over in both walks, heard or not; every place asked, the heard walk's and the one a
//! nested clip is entered at among them; a search of a ramp's speeds at its price even where the range holds none; and
//! the question stopped at the step that would pass its budget, never past it, at the timeline's limits too.

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::{
    Clip, Clock, Edit, Item, Kind, Media, Meter, Prices, Ramp, SequenceId, Source, Speed, SpeedKey, Timeline,
    TimelineError, TrackChange,
};

fn sound() -> Clock {
    Clock::new(FrameRate::integer(25), 48_000).expect("a clock")
}

fn ramp(keys: impl IntoIterator<Item = (i64, i32, bool)>) -> Speed {
    let keys: Vec<SpeedKey> = keys.into_iter().map(|(at, speed, straight)| SpeedKey { at, speed, straight }).collect();
    Speed::Ramp(Ramp::new(&keys).expect("a ramp"))
}

/// Asks `heard_until` of `sequence` at `sample` under every budget in `budgets`, at a unit a step: under the steps it
/// takes it stops having spent exactly its budget, and from them on it answers having spent them.
fn stops_at_its_budget(timeline: &Timeline, sequence: SequenceId, sample: i64) -> u64 {
    let mut counted = Meter::counting();
    let until = timeline.heard_until_paid(sequence, sample, &mut counted).expect("heard");
    let total = counted.spent();
    let steps = counted.steps();
    assert_eq!(total, steps.tracks + steps.places + steps.keys + steps.searches);
    assert_eq!((until.visits, until.asked), (steps.tracks, steps.places));
    for most in [0, 1, total / 3, total / 2, total - 1, total, total + 1] {
        let mut meter = Meter::new(Prices::STEPS, most);
        match timeline.heard_until_paid(sequence, sample, &mut meter) {
            Ok(again) => {
                assert!(most >= total);
                assert_eq!((again.next, meter.spent()), (until.next, total));
            }
            Err(TimelineError::PastBudget { most: said, spent }) => {
                assert!(most < total, "{most} of {total}");
                assert_eq!((said, spent, meter.spent()), (most, most, most));
            }
            Err(other) => panic!("{other}"),
        }
    }
    total
}

/// A sequence of a track of sound, a track of pictures and a track of sound turned off: each is stepped over in both
/// walks, and the one clip heard has its place asked once.
#[test]
fn every_track_is_paid_for_in_both_walks_heard_or_not() {
    let mut timeline = Timeline::new();
    let m = timeline
        .add_media(Media::of_pictures("m", FrameRate::integer(25), None).with_sound(48_000, None))
        .expect("media");
    let k = sound();
    let id = timeline.add_sequence("a", k).expect("a sequence");
    let heard = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
    timeline.add_track(id, Kind::Pictures, "V1").expect("a track");
    let off = timeline.add_track(id, Kind::Sound, "A2").expect("a track");
    let clip = || Clip::new(Source::Media(m), RationalTime::new(0, 1), 480 * k.sample());
    timeline.lay(id, heard, vec![clip().into()]).expect("laid");
    timeline.lay(id, off, vec![clip().into()]).expect("laid");
    let off = Edit::SetTrack { sequence: id, track: off, to: TrackChange::Enabled(false) };
    let (timeline, _) = timeline.edited(&[off]).expect("turned off");
    let until = timeline.heard_until(id, 10).expect("heard");
    assert_eq!((until.visits, until.asked, until.next), (6, 1, 480));
    stops_at_its_budget(&timeline, id, 10);
}

/// A nested clip: the place it is entered at is paid, and its ramp's search, at its price, even over a range of no
/// speeds; a constant speed has no search.
#[test]
fn the_place_a_nested_clip_is_entered_at_and_a_search_over_no_speeds_are_paid() {
    let mut timeline = Timeline::new();
    let m = timeline.add_media(Media::of_sound("m", 48_000, None)).expect("media");
    let k = sound();
    let inner = timeline.add_sequence("inner", k).expect("a sequence");
    let track = timeline.add_track(inner, Kind::Sound, "A1").expect("a track");
    timeline.lay(inner, track, vec![Clip::new(Source::Media(m), RationalTime::new(0, 1), 4_000).into()]).expect("laid");
    let outer = timeline.add_sequence("outer", k).expect("a sequence");
    let track = timeline.add_track(outer, Kind::Sound, "A1").expect("a track");
    let ramped = Clip::new(Source::Sequence(inner), RationalTime::new(0, 1), 1_000)
        .with_speed(ramp([(0, 1_000, false), (900, 2_000, false)]));
    timeline.lay(outer, track, vec![ramped.clone().into()]).expect("laid");
    // At a constant speed: the heard walk's two places, the place entered at, and the first and last of the one
    // stretch to the clip's end.
    let plain = timeline.add_sequence("plain", k).expect("a sequence");
    let track = timeline.add_track(plain, Kind::Sound, "A1").expect("a track");
    timeline
        .lay(plain, track, vec![Clip::new(Source::Sequence(inner), RationalTime::new(0, 1), 1_000).into()])
        .expect("laid");
    let until = timeline.heard_until(plain, 10).expect("heard");
    assert_eq!((until.visits, until.asked, until.next), (4, 5, 1_000));
    let mut meter = Meter::counting();
    timeline.heard_until_paid(outer, 10, &mut meter).expect("heard");
    let steps = meter.steps();
    // Two walks of each sequence's one track; the heard walk's two places, the place entered at, and the asks.
    assert_eq!(steps.tracks, 4);
    assert!(steps.places >= 3 && steps.searches == 1, "{steps:?}");
    stops_at_its_budget(&timeline, outer, 10);
    // Between the ramp's two speeds: a search, and the speed of the segment that holds the range's start read, which
    // turns nowhere in it.
    let mut meter = Meter::counting();
    assert_eq!(ramped.turns((10, 500), &mut meter).expect("turns"), Vec::<i64>::new());
    assert_eq!((meter.steps().searches, meter.steps().keys), (1, 1));
    let mut meter = Meter::counting();
    ramped.fastest(k, (10, 500), FrameRate::integer(48_000), &mut meter).expect("fastest");
    assert_eq!((meter.steps().searches, meter.steps().keys), (1, 0));
    let constant = Clip::new(Source::Media(m), RationalTime::new(0, 1), 1_000);
    let mut meter = Meter::counting();
    assert_eq!(constant.turns((10, 500), &mut meter).expect("turns"), Vec::<i64>::new());
    assert_eq!(meter.spent(), 0);
}

/// At the timeline's limits: a thousand tracks, and sequences nested sixteen deep, each clip a ramp of a thousand
/// speeds. Each question's count is the steps it took, and under any budget short of them it stops having spent
/// exactly that budget.
#[test]
fn questions_at_the_timelines_limits_are_counted_and_stopped_at_their_budget() {
    let k = sound();
    let mut timeline = Timeline::new();
    let m = timeline.add_media(Media::of_sound("m", 48_000, None)).expect("media");
    let wide = timeline.add_sequence("wide", k).expect("a sequence");
    for i in 0..1_000 {
        let track = timeline.add_track(wide, Kind::Sound, &format!("A{i}")).expect("a track");
        timeline
            .lay(wide, track, vec![Clip::new(Source::Media(m), RationalTime::new(0, 1), 20_000).into()])
            .expect("laid");
    }
    let until = timeline.heard_until(wide, 100).expect("heard");
    assert_eq!((until.visits, until.asked), (2_000, 1_000));
    stops_at_its_budget(&timeline, wide, 100);
    let speeds = || ramp((0..1_000).map(|i| (20 * i, if i % 2 == 0 { 600 } else { 900 }, true)));
    let mut below = timeline.add_sequence("deepest", k).expect("a sequence");
    let track = timeline.add_track(below, Kind::Sound, "A1").expect("a track");
    timeline
        .lay(
            below,
            track,
            vec![Clip::new(Source::Media(m), RationalTime::new(0, 1), 20_000).with_speed(speeds()).into()],
        )
        .expect("laid");
    for level in 1..16 {
        let id = timeline.add_sequence(&format!("level {level}"), k).expect("a sequence");
        let track = timeline.add_track(id, Kind::Sound, "A1").expect("a track");
        let nested = Clip::new(Source::Sequence(below), RationalTime::new(0, 1), 20_000).with_speed(speeds());
        timeline.lay(id, track, vec![Item::from(nested)]).expect("laid");
        below = id;
    }
    let mut meter = Meter::counting();
    timeline.heard_until_paid(below, 10_000, &mut meter).expect("heard");
    let steps = meter.steps();
    assert_eq!((steps.tracks, steps.searches), (32, 15));
    assert!(steps.keys <= 15 * 1_000, "{steps:?}");
    stops_at_its_budget(&timeline, below, 10_000);
}
