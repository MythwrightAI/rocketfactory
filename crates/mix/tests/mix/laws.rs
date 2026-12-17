//! Gains, pans and crossfades: gains add in decibels down a path and are held, and said, past +24; a mono leaf is
//! panned at its clip and balanced above; a curve that overshoots between keys is held, never dropped; a crossfade
//! weighs at every sample by its law, a nested one with the fraction carried down; an unknown transition is its cut.

use std::sync::Arc;

use rocketfactory_audio::laws;
use rocketfactory_mix::{CROSSFADE, GAIN, PAN, What};
use rocketfactory_timeline::{Clip, Effect, Key, Keys, Leaves, Param, Setting, Source, Timeline, Transition};

use crate::{
    FINAL, Steady, balanced, clip, clock, effect, media, media_sources, mix, revision, sequence, sides, speed,
};

fn with(clip: Clip, effects: Vec<Effect>) -> Clip {
    Clip { effects: effects.into(), ..clip }
}

/// +6 dB on a nested clip and −6 dB on the leaf come to nothing; 256 gains of +24 dB stacked on one clip come to
/// +6,144, held to +24 and said; the leaf mono, panned hard left at its clip and balanced half right above.
#[test]
fn gains_add_down_a_path_and_are_held_and_said_past_their_range_and_pans_are_balanced_above_the_leaf() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let leaf =
        with(clip(Source::Media(m), (0, 48_000), k, 64), vec![effect(GAIN, "gain", -6.0), effect(PAN, "pan", -1.0)]);
    let leaf_id =
        |t: &Timeline, s| t.sequence(s).expect("s").tracks[0].items.iter().find_map(|(_, it)| it.clip().map(|c| c.id));
    let inner = sequence(&mut timeline, k, vec![leaf.into()]);
    let nested = with(
        clip(Source::Sequence(inner), (0, 48_000), k, 64),
        vec![effect(GAIN, "gain", 6.0), effect(PAN, "pan", 0.5)],
    );
    let top = sequence(&mut timeline, k, vec![nested.into()]);
    let stacked =
        with(clip(Source::Media(m), (0, 48_000), k, 64), (0..256).map(|_| effect(GAIN, "gain", 24.0)).collect());
    let loud = sequence(&mut timeline, k, vec![stacked.into()]);
    let loud_leaf = leaf_id(&timeline, loud).expect("a clip");
    let sources = media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: None }))]);
    let revision = revision(timeline);
    let (block, report) = mix(&revision, &sources, (top, 0, 64), FINAL).expect("mixed");
    balanced(&report);
    assert!(report.entries.is_empty(), "{:?}", report.entries);
    // Hard left at the leaf: all of it on the left. Balanced half right above: the left turned down by √(1 − ½).
    let (left, right) = sides(&block);
    let want = 0.5 * laws::gain(0.0).expect("a gain") * laws::balance(0.5).expect("a pan").0;
    assert!(left.iter().all(|x| (f64::from(*x) - want).abs() < 1e-6), "{} for {want}", left[0]);
    assert!(right.iter().all(|x| *x == 0.0));
    let (block, report) = mix(&revision, &sources, (loud, 0, 64), FINAL).expect("mixed");
    balanced(&report);
    assert!(
        matches!(report.entries[..], [ref entry] if entry.clip == loud_leaf
            && matches!(entry.what, What::Held { setting: "gain down the path", value } if value == 6_144.0)),
        "{:?}",
        report.entries
    );
    let want = 0.5 * laws::gain(24.0).expect("a gain") * laws::pan(0.0).expect("a pan").0;
    assert!(sides(&block).0.iter().all(|x| (f64::from(*x) - want).abs() < 1e-5));
}

/// A pan eased from nothing to one along a curve that overshoots passes one between its keys: held there, and said,
/// and the clip heard throughout. A key of +30 dB, far from any sample mixed, makes its clip unheard: keys are checked
/// as the revision is handed over, never only near what a call mixes.
#[test]
fn a_curve_overshooting_between_keys_is_held_and_a_key_out_of_range_anywhere_makes_its_clip_unheard() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let over = Leaves::Curve([0.3, 1.6, 0.7, 1.6]);
    let eased = Keys::new(&[
        Key { at: 0, value: Setting::Number(0.0), leaves: over },
        Key { at: 64, value: Setting::Number(1.0), leaves: Leaves::Held },
    ])
    .expect("keys");
    let panned =
        with(clip(Source::Media(m), (0, 48_000), k, 64), vec![Effect::new(PAN).with("pan", Param::Keyed(eased))]);
    let far = Keys::new(&[
        Key { at: 0, value: Setting::Number(0.0), leaves: Leaves::Straight },
        Key { at: 1_000_000, value: Setting::Number(30.0), leaves: Leaves::Held },
    ])
    .expect("keys");
    let gained =
        with(clip(Source::Media(m), (0, 48_000), k, 64), vec![Effect::new(GAIN).with("gain", Param::Keyed(far))]);
    let top = sequence(&mut timeline, k, vec![panned.into(), gained.into()]);
    let sources = media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: None }))]);
    let revision = revision(timeline);
    let (block, report) = mix(&revision, &sources, (top, 0, 128), FINAL).expect("mixed");
    balanced(&report);
    let kinds: Vec<_> = report.entries.iter().map(|entry| &entry.what).collect();
    assert!(matches!(kinds[..], [What::Held { setting: "pan", value }, What::Unheard(_)] if *value > 1.0), "{kinds:?}");
    let (left, right) = sides(&block);
    assert!(right[..64].iter().all(|x| *x > 0.0), "heard throughout");
    assert!(left[64..].iter().chain(&right[64..]).all(|x| *x == 0.0), "the far key's clip is not heard");
}

/// A crossfade of twelve samples at the cut between two steady clips, each law against its formula at every sample's
/// middle; an unknown transition is the cut, named.
#[test]
fn a_crossfade_weighs_each_sample_by_its_law_and_an_unknown_transition_is_its_cut() {
    for (handle, curve) in [(CROSSFADE, None), (CROSSFADE, Some("linear")), ("audio.transition.swirl", None)] {
        let mut timeline = Timeline::new();
        let (a, b) = (media(&mut timeline, 48_000), media(&mut timeline, 48_000));
        let k = clock(48_000);
        let mut cross = Transition::new(handle, 5, 7);
        if let Some(curve) = curve {
            cross.settings.insert("curve".into(), Setting::Text(curve.into()));
        }
        let arrives = Clip { opens: Some(cross), ..clip(Source::Media(b), (100, 48_000), k, 40) };
        let top = sequence(&mut timeline, k, vec![clip(Source::Media(a), (100, 48_000), k, 40).into(), arrives.into()]);
        let steady = |value: f32| Box::new(Steady { rate: 48_000, values: vec![value, value], frames: None });
        let sources = media_sources(vec![(a, steady(0.25) as Box<dyn rocketfactory_audio::Sound>), (b, steady(0.5))]);
        let revision = revision(timeline);
        let (block, report) = mix(&revision, &sources, (top, 30, 20), FINAL).expect("mixed");
        balanced(&report);
        let (left, _) = sides(&block);
        for (i, got) in left.iter().enumerate() {
            let n = 30 + i as i64;
            let done = ((2 * (n - 35) + 1) as f64 / 24.0).clamp(0.0, 1.0);
            let (leaving, arriving) = match (handle, curve) {
                (CROSSFADE, None) => ((1.0 - done).sqrt(), done.sqrt()),
                (CROSSFADE, Some(_)) => (1.0 - done, done),
                _ => (f64::from(u8::from(n < 40)), f64::from(u8::from(n >= 40))),
            };
            let want = 0.25 * leaving + 0.5 * arriving;
            assert!((f64::from(*got) - want).abs() < 1e-6, "{handle} {curve:?} at {n}: {got} for {want}");
        }
        let named =
            report.entries.iter().any(|entry| matches!(&entry.what, What::NotRun { handle: h } if **h == *handle));
        assert_eq!(named, handle != CROSSFADE, "{:?}", report.entries);
        let _ = Arc::<str>::from(handle);
    }
}

/// A crossfade inside a sequence heard at a hundredth of its speed: each output sample stands a hundredth of a sample
/// further into it, so its weight moves at every sample, as the fraction carried down says, and never holds for a
/// hundred samples and jumps.
#[test]
fn a_nested_crossfade_moves_at_every_sample_with_the_fraction_carried_down() {
    let mut timeline = Timeline::new();
    let (a, b) = (media(&mut timeline, 48_000), media(&mut timeline, 48_000));
    let k = clock(48_000);
    let arrives =
        Clip { opens: Some(Transition::new(CROSSFADE, 2, 2)), ..clip(Source::Media(b), (100, 48_000), k, 10) };
    let inner = sequence(&mut timeline, k, vec![clip(Source::Media(a), (100, 48_000), k, 10).into(), arrives.into()]);
    let slow = clip(Source::Sequence(inner), (0, 48_000), k, 2_000).with_speed(speed(1, 100));
    let top = sequence(&mut timeline, k, vec![slow.into()]);
    let steady = |value: f32| Box::new(Steady { rate: 48_000, values: vec![value, value], frames: None });
    let sources = media_sources(vec![(a, steady(0.0) as Box<dyn rocketfactory_audio::Sound>), (b, steady(1.0))]);
    let revision = revision(timeline);
    // Inner samples 8 to 12 are the crossfade, outer samples 800 to 1,200.
    let (block, report) = mix(&revision, &sources, (top, 800, 400), FINAL).expect("mixed");
    balanced(&report);
    let (left, _) = sides(&block);
    for (i, got) in left.iter().enumerate() {
        let inner = (800.0 + i as f64) / 100.0;
        let done = ((2.0 * (inner - 8.0) + 1.0) / 8.0).clamp(0.0, 1.0);
        assert!((f64::from(*got) - done.sqrt()).abs() < 1e-6, "at {}: {got} for {}", 800 + i, done.sqrt());
    }
    let steps = left.windows(2).filter(|pair| pair[0] != pair[1]).count();
    // It moves from inner sample 8 to 11.5, where it is whole: 350 output samples.
    assert!(steps >= 349, "it moves at {steps} samples of 400");
}
