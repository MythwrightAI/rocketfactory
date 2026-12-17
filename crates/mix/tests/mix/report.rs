//! Nothing dropped without a word: each reason a clip is not heard, or heard without something, is an entry of its
//! own; the revision checks each clip once however often it is nested; and every factor at its bound at once keeps the
//! mix finite.

use std::sync::Arc;

use rocketfactory_audio::Sound;
use rocketfactory_mix::{GAIN, PAN, Revision, Unheard, What};
use rocketfactory_timeline::{Clip, ClipId, Effect, Item, Kind, Media, Source, Timeline};

use crate::{FINAL, Steady, balanced, clip, clock, effect, media, media_sources, mix, revision, sequence, sides};

fn with(clip: Clip, effects: Vec<Effect>) -> Clip {
    Clip { effects: effects.into(), ..clip }
}

/// Holds samples given as they are: not finite, or past 256.
struct Given(Vec<f32>);

impl Sound for Given {
    fn rate(&self) -> u32 {
        48_000
    }

    fn channels(&self) -> usize {
        1
    }

    fn frames(&self) -> Option<u64> {
        None
    }

    fn read(&self, _: usize, from: i64, into: &mut [f32]) {
        for (i, x) in into.iter_mut().enumerate() {
            *x = self.0[(from + i as i64).rem_euclid(self.0.len() as i64) as usize];
        }
    }
}

/// The ids of the clips of `sequence`'s first track, in order.
fn ids(timeline: &Timeline, sequence: rocketfactory_timeline::SequenceId) -> Vec<ClipId> {
    let track = &timeline.sequence(sequence).expect("a sequence").tracks[0];
    track.items.iter().filter_map(|(_, item)| item.clip().map(|clip| clip.id)).collect()
}

#[test]
fn each_reason_a_clip_is_not_heard_or_heard_without_something_is_said_once() {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let m = media(&mut timeline, 48_000);
    let (none, other, wide, bad) = (
        media(&mut timeline, 48_000),
        media(&mut timeline, 44_100),
        media(&mut timeline, 48_000),
        media(&mut timeline, 48_000),
    );
    let piece = |m| clip(Source::Media(m), (0, 48_000), k, 32);
    let unknown =
        with(piece(m), vec![Effect::new("audio.clip.reverb"), effect(PAN, "pan", 0.0), effect(PAN, "pan", 1.0)]);
    let odd = with(
        piece(m),
        vec![
            effect(GAIN, "gain", 0.0)
                .with("width", rocketfactory_timeline::Param::Fixed(rocketfactory_timeline::Setting::Number(1.0))),
        ],
    );
    let kind = with(
        piece(m),
        vec![
            Effect::new(GAIN)
                .with("gain", rocketfactory_timeline::Param::Fixed(rocketfactory_timeline::Setting::Flag(true))),
        ],
    );
    let items: Vec<Item> = vec![
        unknown.into(),
        odd.into(),
        kind.into(),
        piece(none).into(),
        piece(other).into(),
        piece(wide).into(),
        piece(bad).into(),
    ];
    let top = sequence(&mut timeline, k, items);
    let clips = ids(&timeline, top);
    let mut sources = media_sources(vec![
        (m, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: None }) as Box<dyn Sound>),
        (other, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: None })),
        (wide, Box::new(Steady { rate: 48_000, values: vec![0.5; 3], frames: None })),
    ]);
    sources.insert(bad, Box::new(Given(vec![0.5, f32::NAN, 0.5, 300.0, 0.5, 0.5, 0.5, 0.5])));
    let revision = revision(timeline);
    let (_, report) = mix(&revision, &sources, (top, 0, 7 * 32), FINAL).expect("mixed");
    balanced(&report);
    let of = |i: usize| report.of(clips[i]).cloned().collect::<Vec<What>>();
    assert_eq!(of(0), [What::NotRun { handle: "audio.clip.reverb".into() }, What::NotRun { handle: PAN.into() }]);
    assert_eq!(of(1), [What::UnknownSetting { handle: GAIN.into(), setting: "width".into() }]);
    assert_eq!(of(2), [What::Unheard(Unheard::Kind { handle: GAIN.into(), setting: "gain".into() })]);
    assert_eq!(of(3), [What::Unheard(Unheard::NoSource)]);
    assert_eq!(of(4), [What::Unheard(Unheard::Rate { media: Some(44_100), source: 48_000 })]);
    assert_eq!(of(5), [What::Unheard(Unheard::Channels(3))]);
    let bad = of(6);
    assert!(
        matches!(bad[..], [What::NotFinite { samples: a }, What::OutOfRange { samples: b }] if a == 4 && b == 4),
        "{bad:?}"
    );
    // Two of the bad source's reservations used, and the rest of every voice's left.
    assert_eq!(report.unspent, 7 * 3 * 64 - 2 * 64);
}

/// A sequence nested four times is checked once, as the revision is handed over: each clip of the timeline once,
/// and each value of a known setting once.
#[test]
fn the_revision_checks_each_clip_once_however_often_it_is_nested() {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let m = media(&mut timeline, 48_000);
    let inner = sequence(
        &mut timeline,
        k,
        (0..5)
            .map(|_| with(clip(Source::Media(m), (0, 48_000), k, 10), vec![effect(GAIN, "gain", -3.0)]).into())
            .collect(),
    );
    let top = timeline.add_sequence("top", k).expect("a sequence");
    for i in 0..4 {
        let track = timeline.add_track(top, Kind::Sound, &format!("A{i}")).expect("a track");
        timeline.lay(top, track, vec![clip(Source::Sequence(inner), (0, 48_000), k, 50).into()]).expect("laid");
    }
    let revision = Revision::new(Arc::new(timeline));
    assert_eq!(revision.checked(), (5 + 4, 5));
    let _ = (top, Media::of_sound("unused", 48_000, None));
}

/// Every factor at its bound at once: 4,032 voices (63 tracks of a sequence of 64), near the most a frame may come to, each a source at 256 under a path gain of +24 dB, through a
/// crossfade's full weight. The mix is finite, each sample what the bound says.
#[test]
fn every_factor_at_its_bound_at_once_keeps_the_mix_finite() {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let m = media(&mut timeline, 48_000);
    let inner = timeline.add_sequence("inner", k).expect("a sequence");
    for i in 0..64 {
        let track = timeline.add_track(inner, Kind::Sound, &format!("A{i}")).expect("a track");
        let loud = with(clip(Source::Media(m), (0, 48_000), k, 64), vec![effect(GAIN, "gain", 24.0)]);
        timeline.lay(inner, track, vec![loud.into()]).expect("laid");
    }
    let top = timeline.add_sequence("top", k).expect("a sequence");
    for i in 0..63 {
        let track = timeline.add_track(top, Kind::Sound, &format!("A{i}")).expect("a track");
        timeline.lay(top, track, vec![clip(Source::Sequence(inner), (0, 48_000), k, 64).into()]).expect("laid");
    }
    let sources =
        media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![256.0, -256.0], frames: None }))]);
    let revision = revision(timeline);
    let (block, report) = mix(&revision, &sources, (top, 0, 32), FINAL).expect("mixed");
    balanced(&report);
    assert!(report.entries.is_empty(), "{:?}", report.entries);
    let each = f64::from((256.0 * rocketfactory_audio::laws::gain(24.0).expect("a gain")) as f32);
    let (left, right) = sides(&block);
    for (l, r) in left.iter().zip(&right) {
        let near = |x: f32, want: f64| x.is_finite() && (f64::from(x) - want).abs() < want.abs() * 1e-5;
        assert!(near(*l, 4_032.0 * each) && near(*r, -4_032.0 * each), "{l} {r}");
    }
    assert_eq!(report.over, 2 * 32);
}

/// A call from `i64::MIN`, of one frame or more, is refused as starting past where a place may stand, never let through
/// by a magnitude that wraps.
#[test]
fn a_call_from_the_least_i64_is_refused_by_its_first_frame() {
    let mut timeline = Timeline::new();
    let k = clock(48_000);
    let m = media(&mut timeline, 48_000);
    let top = sequence(&mut timeline, k, vec![clip(Source::Media(m), (0, 48_000), k, 64).into()]);
    let sources = media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: None }))]);
    let revision = revision(timeline);
    for (from, frames) in [(i64::MIN, 1), (i64::MIN, 64), (i64::MIN + 1, 1), (i64::MAX, 1)] {
        let refused = mix(&revision, &sources, (top, from, frames), FINAL);
        assert!(matches!(refused, Err(rocketfactory_mix::MixError::From(at)) if at == from), "{from}");
    }
}

/// A leaf run at a hundred times, backwards and forwards, under clips at ten and a hundred times on clocks of a sample a
/// second, reaches places past 64 bits, which the timeline says as the least or the most `i64`: the voice is unheard
/// there for its place, never read as too fast, and nothing overflows.
#[test]
fn a_place_past_64_bits_either_way_is_unheard_for_its_place() {
    for sign in [1i64, -1] {
        let mut timeline = Timeline::new();
        let m = timeline.add_media(Media::of_sound("m", 1 << 20, None)).expect("media");
        let of = |samples| {
            rocketfactory_timeline::Clock::new(rocketfactory_core::time::FrameRate::integer(1), samples)
                .expect("a clock")
        };
        let (one, ten, low) = (of(1), of(10), of(8_000));
        let at = |source, speed| {
            Clip::new(source, rocketfactory_core::RationalTime::new(0, 1), 1 << 41).with_speed(crate::speed(speed, 1))
        };
        let a = sequence(&mut timeline, one, vec![at(Source::Media(m), 100 * sign).into()]);
        let b = sequence(&mut timeline, ten, vec![at(Source::Sequence(a), 10).into()]);
        let c = sequence(&mut timeline, low, vec![at(Source::Sequence(b), 100).into()]);
        let sources = media_sources(vec![(m, Box::new(Steady { rate: 1 << 20, values: vec![0.5], frames: None }))]);
        let revision = revision(timeline);
        let mut placed = 0;
        for from in [1i64 << 30, 1 << 36, 1 << 38, 1 << 40, (1 << 41) - 100] {
            let (_, report) = mix(&revision, &sources, (c, from, 32), FINAL).expect("mixed");
            balanced(&report);
            for entry in &report.entries {
                assert!(matches!(entry.what, What::Unheard(Unheard::Place(_))), "{sign} from {from}: {:?}", entry.what);
                placed += 1;
            }
        }
        assert!(placed > 0, "{sign}: no place past what a leaf can reach");
    }
}
