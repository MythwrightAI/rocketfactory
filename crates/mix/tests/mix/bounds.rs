//! The bound of a voice's read ratio over a 32-sample interval: a level that turns between the interval's ends hands
//! down the range it reaches; fifteen levels hand down a range far under a tick exactly, never rounded out; the product
//! below a level held to 2³²; and a thousand speeds inside one sample cost a voice's places nothing more.

use rocketfactory_core::time::FrameRate;
use rocketfactory_mix::What;
use rocketfactory_timeline::{Clip, Source, Timeline};

use crate::{FINAL, Steady, balanced, clip, clock, media, media_sources, mix, ramp, revision, sequence, sides, speed};

/// Codex's case: the outer clip runs from +2 straight to −2 over the 32 samples of the interval, so it reaches 16 and
/// comes back to nothing; inside, the leaf runs at one but at a hundred over sample 12. The interval's ends both read
/// inside sample 1, so only the range handed down, its turn among it, finds the hundred.
#[test]
fn a_level_that_turns_between_the_intervals_ends_hands_down_the_range_it_reaches() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let spiked = ramp(&[(0, 1_000, false), (12, 100_000, false), (13, 1_000, false)]);
    let leaf = clip(Source::Media(m), (5_000, 48_000), k, 64).with_speed(spiked);
    let inner = sequence(&mut timeline, k, vec![leaf.clone().into()]);
    let turned =
        clip(Source::Sequence(inner), (0, 48_000), k, 32).with_speed(ramp(&[(0, 2_000, true), (32, -2_000, false)]));
    let top = sequence(&mut timeline, k, vec![turned.into()]);
    let sources = media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5, 0.5], frames: None }))]);
    let revision = revision(timeline);
    let (block, report) = mix(&revision, &sources, (top, 0, 32), FINAL).expect("mixed");
    balanced(&report);
    let ids: Vec<_> = report.entries.iter().map(|entry| (entry.clip, entry.first)).collect();
    assert!(
        report.entries.iter().any(|entry| matches!(entry.what, What::TooFast { bound } if bound >= 199.0)),
        "{:?}",
        report.entries
    );
    assert_eq!(ids.len(), 1);
    assert!(sides(&block).0.iter().all(|x| *x == 0.0), "silent over the interval");
}

/// Claude's case, within the depth a timeline holds: seven levels at 1/16, then eight at 16, the leaf
/// held at 16 with a speed of 32 two million ticks into it. Through the slow levels the interval shrinks to far under
/// a tick; rounded out there, the fast levels would stretch it by 2³² and find the 32. Handed down exactly, the leaf is
/// heard. The product below the first fast level is 16⁸ = 2³², just inside; one level at 16.016, with one slow one at
/// 1/16.016 so the read ratio stays 16, puts it just past, and the leaf is silent for that alone.
#[test]
fn fifteen_levels_hand_down_a_range_far_under_a_tick_exactly_and_the_product_below_a_level_is_held_to_two_to_the_32() {
    for past in [false, true] {
        let mut timeline = Timeline::new();
        let m = media(&mut timeline, 48_000);
        let k = clock(48_000);
        let far = ramp(&[(0, 16_000, false), (1 << 21, 32_000, false)]);
        let mut below = sequence(
            &mut timeline,
            k,
            vec![clip(Source::Media(m), (100_000, 48_000), k, 1 << 31).with_speed(far).into()],
        );
        // From the leaf up: seven fast levels above it, then seven slow above those.
        let mut lengths = vec![1i64 << 26, 1 << 22, 1 << 18, 1 << 14, 1 << 10, 64, 4];
        lengths.extend([4, 4, 4, 4, 4, 4, 64]);
        for (level, length) in lengths.into_iter().enumerate() {
            let rate = match (level < 7, past && level == 0, past && level == 13) {
                (true, true, _) => speed(2_002, 125),
                (true, false, _) => speed(16, 1),
                (false, _, true) => speed(125, 2_002),
                (false, _, false) => speed(1, 16),
            };
            let nested =
                Clip::new(Source::Sequence(below), rocketfactory_core::RationalTime::new(0, 1), length * k.sample());
            below = sequence(&mut timeline, k, vec![nested.with_speed(rate).into()]);
        }
        let sources = media_sources(vec![(m, Box::new(Steady { rate: 48_000, values: vec![0.5, 0.5], frames: None }))]);
        let revision = revision(timeline);
        let (block, report) = mix(&revision, &sources, (below, 0, 64), FINAL).expect("mixed");
        balanced(&report);
        let (left, _) = sides(&block);
        if past {
            assert!(
                matches!(report.entries[..], [ref entry] if matches!(entry.what, What::TooDeep { bound } if bound > 4.29e9)),
                "{:?}",
                report.entries
            );
            assert!(left.iter().all(|x| *x == 0.0));
        } else {
            assert!(report.entries.is_empty(), "{:?}", report.entries);
            assert!(left.iter().all(|x| (*x - 0.5).abs() < 1e-6), "{:?}", &left[..4]);
        }
    }
}

/// A leaf whose ramp holds a thousand speeds inside one sample of a clock of 1,001 ticks a sample: each sample of it
/// asks the same places as a leaf of one constant speed, and the bound's search reads each speed in its range once,
/// counted, at 16 units each.
#[test]
fn a_thousand_speeds_inside_one_sample_cost_a_voices_places_nothing_more() {
    let fine = rocketfactory_timeline::Clock::new(FrameRate::new(4_004, 167), 8_000).expect("a clock");
    assert_eq!(fine.sample(), 1_001);
    let run = |keys: bool| {
        let mut timeline = Timeline::new();
        let m = media(&mut timeline, 8_000);
        let mut speeds = vec![(0, 1_000, false)];
        if keys {
            speeds.extend((1..1_000).map(|i| (1_001 * 40 + i, 1_000 + (i % 7) as i32, i % 2 == 0)));
        }
        let leaf = clip(Source::Media(m), (100, 8_000), fine, 200).with_speed(ramp(&speeds));
        let top = sequence(&mut timeline, fine, vec![leaf.into()]);
        let sources = media_sources(vec![(m, Box::new(Steady { rate: 8_000, values: vec![0.25], frames: None }))]);
        let (_, report) = mix(&revision(timeline), &sources, (top, 0, 96), FINAL).expect("mixed");
        balanced(&report);
        report
    };
    let (plain, keyed) = (run(false), run(true));
    assert_eq!(plain.counts.positions, keyed.counts.positions);
    // The interval holding sample 40 reads its thousand speeds twice a pass, for its fastest and for its turns.
    assert!(keyed.counts.keys >= plain.counts.keys + 2 * 2 * 999, "{:?} {:?}", plain.counts, keyed.counts);
    let more = keyed.counts.units() - plain.counts.units();
    let explained = (keyed.counts.keys - plain.counts.keys) * 16
        + (keyed.counts.searches - plain.counts.searches) * 160
        + (keyed.counts.places - plain.counts.places) * 64
        + (keyed.counts.taps - plain.counts.taps);
    assert_eq!(more, explained);
}
