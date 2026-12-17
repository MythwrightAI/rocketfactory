//! The order of the sums: each top track's voices summed alone, then added to the mix in the order of the tracks, so
//! a mix's bits do not depend on how its voices are grouped or how a call is cut.

use rocketfactory_mix::{Ask, Mixer};
use rocketfactory_timeline::{Kind, Source, Timeline};

use crate::{FINAL, Steady, balanced, clip, clock, media, media_sources, revision, same_bits};

/// Codex's case: one strip of 1, the next of −1 and 2⁻²⁵. Summed flat, 1 − 1 + 2⁻²⁵ is 2⁻²⁵; the second strip alone is
/// −1 + 2⁻²⁵, which rounds to −1 in single precision, so the mix is nothing, at every sample and however the call is
/// cut.
#[test]
fn each_strip_is_summed_alone_and_then_added_in_the_order_of_the_tracks() {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let (one, minus, tiny) = (media(&mut timeline, 48_000), media(&mut timeline, 48_000), media(&mut timeline, 48_000));
    let inner = timeline.add_sequence("inner", k).expect("a sequence");
    for (name, m) in [("A1", minus), ("A2", tiny)] {
        let track = timeline.add_track(inner, Kind::Sound, name).expect("a track");
        timeline.lay(inner, track, vec![clip(Source::Media(m), (0, 48_000), k, 400).into()]).expect("laid");
    }
    let top = timeline.add_sequence("top", k).expect("a sequence");
    let first = timeline.add_track(top, Kind::Sound, "A1").expect("a track");
    timeline.lay(top, first, vec![clip(Source::Media(one), (0, 48_000), k, 400).into()]).expect("laid");
    let second = timeline.add_track(top, Kind::Sound, "A2").expect("a track");
    timeline.lay(top, second, vec![clip(Source::Sequence(inner), (0, 48_000), k, 400).into()]).expect("laid");
    let steady = |value: f32| Box::new(Steady { rate: 48_000, values: vec![value, value], frames: None });
    let sources = media_sources(vec![
        (one, steady(1.0) as Box<dyn rocketfactory_audio::Sound>),
        (minus, steady(-1.0)),
        (tiny, steady(1.0 / (1u32 << 25) as f32)),
    ]);
    assert_ne!(1.0f32 + -1.0 + 1.0 / (1u32 << 25) as f32, 0.0, "flat, it would not be nothing");
    let revision = revision(timeline);
    let (whole, report) = Mixer::new(FINAL).mix(&revision, &sources, &Ask::new(top, 0, 400)).expect("mixed");
    balanced(&report);
    for channel in 0..2 {
        assert!(whole.channel(channel).iter().all(|x| x.to_bits() == 0), "channel {channel}");
    }
    for cut in [1, 7, 31, 32, 33, 200, 399] {
        let (a, _) = Mixer::new(FINAL).mix(&revision, &sources, &Ask::new(top, 0, cut)).expect("mixed");
        let (b, _) = Mixer::new(FINAL).mix(&revision, &sources, &Ask::new(top, cut as i64, 400 - cut)).expect("mixed");
        let joined = |c: usize| [a.channel(c), b.channel(c)].concat();
        let joined = rocketfactory_audio::Block::from_channels(48_000, &[&joined(0), &joined(1)]).expect("a block");
        same_bits(&joined, &whole);
    }
}

/// A call cut anywhere gives the same bits as the whole: a voice on a ramp, resampled at its bound over each interval of
/// the absolute grid, and a gain keyed along it, worked out at that grid's ends, among them. Cut away from the grid, a
/// call still judges each interval whole.
#[test]
fn a_call_cut_anywhere_gives_the_bits_of_the_whole_its_intervals_judged_on_the_absolute_grid() {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let m = media(&mut timeline, 48_000);
    let keys = rocketfactory_timeline::Keys::new(&[
        rocketfactory_timeline::Key {
            at: 0,
            value: rocketfactory_timeline::Setting::Number(-20.0),
            leaves: rocketfactory_timeline::Leaves::Straight,
        },
        rocketfactory_timeline::Key {
            at: 300,
            value: rocketfactory_timeline::Setting::Number(3.0),
            leaves: rocketfactory_timeline::Leaves::Held,
        },
    ])
    .expect("keys");
    let gain = rocketfactory_timeline::Effect::new(rocketfactory_mix::GAIN)
        .with("gain", rocketfactory_timeline::Param::Keyed(keys));
    let ramped =
        clip(Source::Media(m), (5_000, 48_000), k, 300).with_speed(crate::ramp(&[(0, 500, true), (300, 4_000, false)]));
    let ramped = rocketfactory_timeline::Clip { effects: vec![gain].into(), ..ramped };
    let top = timeline.add_sequence("top", k).expect("a sequence");
    let track = timeline.add_track(top, Kind::Sound, "A1").expect("a track");
    timeline.lay(top, track, vec![ramped.into()]).expect("laid");
    let sources = media_sources(vec![(m, Box::new(crate::Hashed { rate: 48_000 }))]);
    let revision = revision(timeline);
    let (whole, report) = Mixer::new(FINAL).mix(&revision, &sources, &Ask::new(top, 0, 300)).expect("mixed");
    balanced(&report);
    for cut in [1, 13, 45, 77, 150, 299] {
        let (a, _) = Mixer::new(FINAL).mix(&revision, &sources, &Ask::new(top, 0, cut)).expect("mixed");
        let (b, _) = Mixer::new(FINAL).mix(&revision, &sources, &Ask::new(top, cut as i64, 300 - cut)).expect("mixed");
        let joined = |c: usize| [a.channel(c), b.channel(c)].concat();
        let joined = rocketfactory_audio::Block::from_channels(48_000, &[&joined(0), &joined(1)]).expect("a block");
        same_bits(&joined, &whole);
    }
}
