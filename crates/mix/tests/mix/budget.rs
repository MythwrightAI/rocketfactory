//! The budget: a call charged before it is mixed, its work and what it left unspent coming to its charge; what a call
//! of `k` frames is charged is what a longer one has charged after `k`; a call past it refused with the frames that
//! fit, which mix to the same bits; and every step of the timeline's questions paid, the tracks in gaps among them.

use rocketfactory_audio::Block;
use rocketfactory_mix::{Ask, MixError, Mixer, Report, Revision, What};
use rocketfactory_timeline::{Effect, Item, Kind, SequenceId, Source, Timeline, Transition};

use crate::{
    FINAL, INTERACTIVE, Line, Sources, Steady, balanced, clip, clock, effect, media, media_sources, ramp, revision,
    same_bits, sequence, speed,
};

/// A sequence that changes often: clips of every speed, cuts and crossfades, nested once, over a line.
pub(crate) fn busy() -> (Revision, Sources, SequenceId) {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let leaf = |first, length, speed| clip(Source::Media(m), (first, 48_000), k, length).with_speed(speed);
    let inner = sequence(
        &mut timeline,
        k,
        vec![
            leaf(1_000, 7, speed(1, 1)).into(),
            leaf(1_100, 9, speed(-3, 2)).into(),
            Item::Gap(5 * k.sample()),
            leaf(1_200, 30, ramp(&[(0, 500, true), (20, 2_500, false)])).into(),
        ],
    );
    let crossed = rocketfactory_timeline::Clip {
        opens: Some(Transition::new(rocketfactory_mix::CROSSFADE, 4, 6)),
        ..leaf(900, 60, speed(3, 4))
    };
    let top = sequence(
        &mut timeline,
        k,
        vec![
            clip(Source::Sequence(inner), (0, 48_000), k, 32).with_speed(speed(5, 4)).into(),
            crossed.into(),
            leaf(1_500, 20, speed(1, 1)).into(),
        ],
    );
    let sources = media_sources(vec![(m, Box::new(Line { rate: 48_000, c: 1_200.0 }))]);
    (revision(timeline), sources, top)
}

fn call(revision: &Revision, sources: &Sources, ask: Ask) -> Result<(Block, Report), MixError> {
    Mixer::new(INTERACTIVE).mix(revision, sources, &ask)
}

#[test]
fn work_and_what_was_left_unspent_come_to_the_charge_to_the_unit() {
    let (revision, sources, top) = busy();
    for (from, frames) in [(0, 120), (-7, 30), (13, 50), (60, 61)] {
        let (_, report) = call(&revision, &sources, Ask::new(top, from, frames)).expect("mixed");
        balanced(&report);
        // Every voice reserved three entries it could make from its samples: the line never ends, so none was used.
        assert!(report.unspent > 0 && report.unspent % (3 * 64) == 0, "{report:?}");
    }
    // A source that ends short spends one of its reservations.
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let top = sequence(&mut timeline, k, vec![clip(Source::Media(m), (0, 48_000), k, 100).into()]);
    let short: Sources =
        media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: Some(60) }))]);
    let (_, report) = call(&revision_of(timeline), &short, Ask::new(top, 0, 100)).expect("mixed");
    balanced(&report);
    assert_eq!(report.unspent, 2 * 64);
    assert!(matches!(report.entries[..], [ref entry] if entry.what == What::Short { samples: 40 }), "{report:?}");
}

fn revision_of(timeline: Timeline) -> Revision {
    revision(timeline)
}

/// For every `k` of a call of 100 frames, the call of its first `k` is charged `c(k)`; the whole call under a budget
/// of `c(k)` is refused with the frames that fit, the most `j` with `c(j) ≤ c(k)`, and a call of those mixes to the
/// same bits as the whole call's first frames. A budget one unit under the whole call's charge refuses it; its charge
/// itself does not.
#[test]
fn what_a_call_has_charged_after_k_frames_is_what_a_call_of_k_frames_is_charged() {
    let (revision, sources, top) = busy();
    let whole = |budget| call(&revision, &sources, Ask::new(top, 0, 100).budget(budget));
    let (all, report) = whole(rocketfactory_mix::units::BUDGET).expect("mixed");
    let charges: Vec<u64> =
        (1..=100).map(|k| call(&revision, &sources, Ask::new(top, 0, k)).expect("mixed").1.charge).collect();
    assert_eq!(charges[99], report.charge);
    assert!(charges.windows(2).all(|pair| pair[0] <= pair[1]));
    for (i, &charge) in charges.iter().enumerate() {
        let fits = charges.iter().rposition(|&c| c <= charge).expect("itself") + 1;
        assert!(fits > i);
        match whole(charge) {
            Ok(_) => assert_eq!(fits, 100),
            Err(MixError::PastBudget { fits: said, .. }) => {
                assert_eq!(said, fits, "under the charge of {} frames", i + 1);
                let (prefix, _) = call(&revision, &sources, Ask::new(top, 0, fits).budget(charge)).expect("it fits");
                let head =
                    Block::from_channels(48_000, &[&all.channel(0)[..fits], &all.channel(1)[..fits]]).expect("a block");
                same_bits(&prefix, &head);
            }
            Err(other) => panic!("{other}"),
        }
    }
    assert!(matches!(whole(report.charge - 1), Err(MixError::PastBudget { .. })));
    assert!(whole(report.charge).is_ok());
}

/// A call refused goes on piece by piece under the same budget: each asks for the frames its own refusal says fit,
/// from where the last ended, and the pieces are the whole call's bits.
#[test]
fn a_refused_call_retried_piece_by_piece_under_its_budget_gives_the_whole_calls_bits() {
    let (revision, sources, top) = busy();
    let (all, report) = call(&revision, &sources, Ask::new(top, 0, 100)).expect("mixed");
    let budget = report.charge / 3;
    let (mut from, mut left, mut right) = (0, Vec::new(), Vec::new());
    while from < 100 {
        let frames = 100 - from as usize;
        let piece = match call(&revision, &sources, Ask::new(top, from, frames).budget(budget)) {
            Ok((piece, _)) => piece,
            Err(MixError::PastBudget { fits, .. }) => {
                call(&revision, &sources, Ask::new(top, from, fits).budget(budget)).expect("the prefix fits").0
            }
            Err(other) => panic!("{other}"),
        };
        left.extend_from_slice(piece.channel(0));
        right.extend_from_slice(piece.channel(1));
        from += piece.frames() as i64;
    }
    same_bits(&Block::from_channels(48_000, &[&left, &right]).expect("a block"), &all);
}

/// One track of one-sample clips beside 999 tracks in gaps, inside a nested sequence: every change is a question that
/// steps over all thousand tracks, twice (what is heard, and until when), and the second pass's again; charged per
/// track, a call of 4,096 frames is past the budget, and the frames that fit are mixed.
#[test]
fn tracks_in_gaps_through_nesting_are_charged_each_time_they_are_stepped_over() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let inner = timeline.add_sequence("inner", k).expect("a sequence");
    let ticks: Vec<Item> = (0..5_000).map(|i| clip(Source::Media(m), (i, 48_000), k, 1).into()).collect();
    let busy = timeline.add_track(inner, Kind::Sound, "A1").expect("a track");
    timeline.lay(inner, busy, ticks).expect("laid");
    for i in 0..999 {
        let track = timeline.add_track(inner, Kind::Sound, &format!("G{i}")).expect("a track");
        timeline
            .lay(inner, track, vec![Item::Gap(1 << 20), clip(Source::Media(m), (0, 48_000), k, 1).into()])
            .expect("laid");
    }
    let top = sequence(&mut timeline, k, vec![clip(Source::Sequence(inner), (0, 48_000), k, 5_000).into()]);
    let sources = media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: None }))]);
    let revision = revision(timeline);
    let Err(MixError::PastBudget { fits, .. }) = call(&revision, &sources, Ask::new(top, 0, 4_096)) else {
        panic!("not refused")
    };
    let (_, report) = call(&revision, &sources, Ask::new(top, 0, fits)).expect("the prefix fits");
    balanced(&report);
    // A question a frame, each stepping over 1,001 tracks in each of its two walks, asked in both passes.
    assert!(report.counts.tracks >= 2 * 2 * 1_001 * fits as u64, "{} tracks for {fits} frames", report.counts.tracks);
    assert!(fits > 100 && fits < 4_096);
}

/// Not one frame fits where what must be asked before the first passes the budget alone: 256 effects visited at
/// each end of the first interval, and their settings read, are past a budget of 10,000 units.
#[test]
fn nothing_fitting_is_a_refusal_of_its_own() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let effects: Vec<Effect> = (0..256).map(|_| effect(rocketfactory_mix::GAIN, "gain", -0.5)).collect();
    let heavy = rocketfactory_timeline::Clip { effects: effects.into(), ..clip(Source::Media(m), (0, 48_000), k, 100) };
    let top = sequence(&mut timeline, k, vec![heavy.into()]);
    let sources = media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: None }))]);
    let revision = revision(timeline);
    let refused = Mixer::new(FINAL).mix(&revision, &sources, &Ask::new(top, 0, 100).budget(10_000));
    assert!(matches!(refused, Err(MixError::NothingFits { most: 10_000 })));
    let (_, report) = Mixer::new(FINAL).mix(&revision, &sources, &Ask::new(top, 0, 100)).expect("mixed");
    balanced(&report);
    // Each end of each interval visits the 256 effects and reads their 256 gains, in both passes.
    assert_eq!((report.counts.effects, report.counts.settings), (2 * 2 * 256 * 4, 2 * 2 * 256 * 4));
}

/// A voice is paid for each time a piece opens it, a level at a time, before anything of it is looked up, silent or
/// not: a voice three deep with no source, beside a track of one-sample clips that opens a piece at every sample, is
/// opened 64 times in each pass.
#[test]
fn each_opening_of_a_voice_is_paid_a_level_at_a_time_silent_or_not() {
    let mut timeline = Timeline::new();
    let (m, none) = (media(&mut timeline, 48_000), media(&mut timeline, 48_000));
    let k = clock(48_000);
    let deepest = sequence(&mut timeline, k, vec![clip(Source::Media(none), (0, 48_000), k, 100).into()]);
    let middle = sequence(&mut timeline, k, vec![clip(Source::Sequence(deepest), (0, 48_000), k, 100).into()]);
    let top = timeline.add_sequence("top", k).expect("a sequence");
    let ticks = timeline.add_track(top, Kind::Sound, "A1").expect("a track");
    timeline
        .lay(top, ticks, (0..64).map(|i| Item::from(clip(Source::Media(m), (i, 48_000), k, 1))).collect::<Vec<_>>())
        .expect("laid");
    let silent = timeline.add_track(top, Kind::Sound, "A2").expect("a track");
    timeline.lay(top, silent, vec![clip(Source::Sequence(middle), (0, 48_000), k, 100).into()]).expect("laid");
    let sources = media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: None }))]);
    let (_, report) = call(&revision(timeline), &sources, Ask::new(top, 0, 64)).expect("mixed");
    balanced(&report);
    // 64 pieces, each opening a voice of one level and one of three, in both passes.
    assert_eq!(report.counts.opened, 2 * 64 * (1 + 3));
    assert!(
        matches!(report.entries[..], [ref entry] if entry.what == What::Unheard(rocketfactory_mix::Unheard::NoSource))
    );
}

/// Settings a known effect does not have are found as the revision is handed over and said once a call: 256 gains,
/// each with the same three settings unknown, add three entries to a call's charge, and nothing more, however long the
/// call; no setting is read for them.
#[test]
fn unknown_settings_cost_a_call_their_entries_alone_however_long_it_is() {
    let charge = |unknown: bool, frames: usize| {
        let mut timeline = Timeline::new();
        let m = media(&mut timeline, 48_000);
        let k = clock(48_000);
        let gain = || {
            let gain = effect(rocketfactory_mix::GAIN, "gain", -0.25);
            if unknown {
                ["width", "colour", "x".repeat(4_000).as_str()].iter().fold(gain, |it, name| {
                    it.with(name, rocketfactory_timeline::Param::Fixed(rocketfactory_timeline::Setting::Number(1.0)))
                })
            } else {
                gain
            }
        };
        let effects: Vec<Effect> = (0..256).map(|_| gain()).collect();
        let heavy =
            rocketfactory_timeline::Clip { effects: effects.into(), ..clip(Source::Media(m), (0, 48_000), k, 1_000) };
        let top = sequence(&mut timeline, k, vec![heavy.into()]);
        let sources = media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5], frames: None }))]);
        let (_, report) = call(&revision(timeline), &sources, Ask::new(top, 0, frames)).expect("mixed");
        balanced(&report);
        report
    };
    for frames in [64, 640] {
        let (plain, odd) = (charge(false, frames), charge(true, frames));
        assert_eq!(odd.charge - plain.charge, 3 * 64, "{frames} frames");
        assert_eq!((odd.counts.settings, odd.counts.entries), (plain.counts.settings, 3));
        assert_eq!(odd.entries.iter().filter(|it| matches!(it.what, What::UnknownSetting { .. })).count(), 3);
    }
}
