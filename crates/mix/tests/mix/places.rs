//! Where a voice is read, through nesting: the steep line read at the place the exact oracle gives, within 1/64 of a
//! sample and the oracle's tolerance summed over the path, with the source checks on.

use rocketfactory_core::Quality;
use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::{Clip, Clock, Source, Timeline};

use crate::{
    Exact, FINAL, INTERACTIVE, Line, Step, balanced, clip, clock, exact, media, media_sources, mix, ramp, revision,
    sequence, sides, speed, tolerance,
};

/// A sound clock at 30000/1001 frames and 48,000 samples: five ticks a sample.
fn ntsc() -> Clock {
    Clock::new(FrameRate::new(30_000, 1001), 48_000).expect("a clock")
}

/// Holds each frame from `from` of `sequence` to the line read where `path` puts it, `c` being the line's middle.
fn held_to_the_line(
    timeline: Timeline,
    line: (rocketfactory_timeline::MediaId, f64),
    (sequence, from, frames): (rocketfactory_timeline::SequenceId, i64, usize),
    path: &dyn Fn(i64) -> Vec<Step>,
    ratios: &[f64],
    quality: Quality,
) {
    let (media, c) = line;
    let sources = media_sources(vec![(media, Box::new(Line { rate: 48_000, c }))]);
    let revision = revision(timeline);
    let (block, report) = mix(&revision, &sources, (sequence, from, frames), quality).expect("mixed");
    balanced(&report);
    assert!(report.entries.is_empty(), "{:?}", report.entries);
    let (left, right) = sides(&block);
    let mut worst: f64 = 0.0;
    for (i, (l, r)) in left.iter().zip(&right).enumerate() {
        let n = from + i as i64;
        let steps = path(n);
        let mut places = Vec::new();
        for k in 1..=steps.len() {
            places.push(exact(&steps[..k], n).f64());
        }
        let want = places[places.len() - 1];
        let allowed = 1.0 / 64.0 + tolerance(&places, ratios);
        for got in [l, r] {
            let off = (f64::from(*got) * 16.0 + c - want).abs();
            worst = worst.max(off);
            assert!(off <= allowed, "frame {n}: read at {} for {want}, {off} off", f64::from(*got) * 16.0 + c);
        }
    }
    assert!(worst < 1.0 / 64.0, "{worst}");
}

/// Three levels: a constant speed of three quarters, a straight ramp from half to one and a half at five ticks a
/// sample, and backwards at one, from 44,100 to 48,000.
#[test]
fn a_voice_three_deep_is_read_where_the_exact_oracle_puts_it() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let (a, b, c) = (clock(48_000), ntsc(), clock(44_100));
    let third = clip(Source::Media(m), (3_000, 48_000), c, 4_000).with_speed(speed(-1, 1));
    let inner = sequence(&mut timeline, c, vec![third.clone().into()]);
    let second = clip(Source::Sequence(inner), (200, 44_100), b, 2_000)
        .with_speed(ramp(&[(0, 500, true), (2_000 * b.sample(), 1_500, false)]));
    let middle = sequence(&mut timeline, b, vec![second.clone().into()]);
    let first = clip(Source::Sequence(middle), (100, 48_000), a, 400).with_speed(speed(3, 4));
    let top = sequence(&mut timeline, a, vec![first.clone().into()]);
    let path = |_: i64| {
        vec![
            Step { clip: first.clone(), clock: a, starts: 0, asked: FrameRate::integer(48_000) },
            Step { clip: second.clone(), clock: b, starts: 0, asked: FrameRate::integer(44_100) },
            Step { clip: third.clone(), clock: c, starts: 0, asked: FrameRate::integer(48_000) },
        ]
    };
    let ratios = [0.75, 1.5, 48_000.0 / 44_100.0];
    for quality in [FINAL, INTERACTIVE] {
        held_to_the_line(timeline.clone(), (m, 2_500.0), (top, 0, 300), &path, &ratios, quality);
    }
}

/// Codex's case: half speed above a ramp from nothing to four over one nested sample, above eight. At the middle of
/// that sample the ramp has run half a sample, where a chord between its ends says one: four samples at the leaf.
#[test]
fn a_ramp_inside_one_nested_sample_is_integrated_not_drawn_as_a_chord() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let leaf = clip(Source::Media(m), (1_000, 48_000), k, 1_000).with_speed(speed(8, 1));
    let inner = sequence(&mut timeline, k, vec![leaf.clone().into()]);
    let ramped =
        clip(Source::Sequence(inner), (0, 48_000), k, 200).with_speed(ramp(&[(0, 0, true), (1, 4_000, false)]));
    let middle = sequence(&mut timeline, k, vec![ramped.clone().into()]);
    let half = clip(Source::Sequence(middle), (0, 48_000), k, 100).with_speed(speed(1, 2));
    let top = sequence(&mut timeline, k, vec![half.clone().into()]);
    let path = |_: i64| {
        let asked = FrameRate::integer(48_000);
        vec![
            Step { clip: half.clone(), clock: k, starts: 0, asked },
            Step { clip: ramped.clone(), clock: k, starts: 0, asked },
            Step { clip: leaf.clone(), clock: k, starts: 0, asked },
        ]
    };
    // The middle of the ramp: output sample 1 is half a sample into the middle sequence, a half sample run, four at
    // the leaf.
    assert_eq!(exact(&path(1), 1), Exact::whole(1_004));
    held_to_the_line(timeline, (m, 1_500.0), (top, 0, 60), &path, &[0.5, 4.0, 8.0], FINAL);
}

/// A speed key inside one nested sample, and a jump in speed at it: held at one, then held at three from the third
/// tick of a sample five ticks long, read at a third of a sample a frame.
#[test]
fn a_key_inside_a_nested_sample_and_a_jump_at_a_held_key_are_stepped_exactly() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let (k, five) = (clock(48_000), ntsc());
    let leaf = clip(Source::Media(m), (500, 48_000), k, 2_000);
    let inner = sequence(&mut timeline, k, vec![leaf.clone().into()]);
    let jumped = clip(Source::Sequence(inner), (0, 48_000), five, 300).with_speed(ramp(&[
        (0, 1_000, false),
        (7, 3_000, false),
        (61, 500, true),
        (400, 2_000, false),
    ]));
    let middle = sequence(&mut timeline, five, vec![jumped.clone().into()]);
    let third = clip(Source::Sequence(middle), (0, 48_000), k, 300).with_speed(speed(1, 3));
    let top = sequence(&mut timeline, k, vec![third.clone().into()]);
    let path = |_: i64| {
        let asked = FrameRate::integer(48_000);
        vec![
            Step { clip: third.clone(), clock: k, starts: 0, asked },
            Step { clip: jumped.clone(), clock: five, starts: 0, asked },
            Step { clip: leaf.clone(), clock: k, starts: 0, asked },
        ]
    };
    held_to_the_line(timeline, (m, 700.0), (top, 0, 200), &path, &[1.0 / 3.0, 3.0, 1.0], FINAL);
}

/// Clips one sample long, forwards and backwards in turn, read a quarter of a sample a frame: the fraction carried
/// down into each, at its last sample too, asked of that same clip.
#[test]
fn clips_one_sample_long_either_way_are_read_with_the_fraction_carried_down() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let one = |i: i64| {
        let forwards = i % 2 == 0;
        let first = if forwards { 1_000 + 3 * i } else { 1_000 + 3 * i + 2 };
        clip(Source::Media(m), (first, 48_000), k, 1).with_speed(speed(if forwards { 1 } else { -1 }, 1))
    };
    let inner = sequence(&mut timeline, k, (0..40).map(|i| one(i).into()).collect());
    let quarter = clip(Source::Sequence(inner), (0, 48_000), k, 150).with_speed(speed(1, 4));
    let top = sequence(&mut timeline, k, vec![quarter.clone().into()]);
    let path = |n: i64| {
        let asked = FrameRate::integer(48_000);
        // The clip of the inner sequence the outer sample is heard in.
        let i = n.div_euclid(4);
        vec![
            Step { clip: quarter.clone(), clock: k, starts: 0, asked },
            Step { clip: one(i), clock: k, starts: i, asked },
        ]
    };
    held_to_the_line(timeline, (m, 1_100.0), (top, 0, 150), &path, &[0.25, 1.0], FINAL);
}

/// A clip in another sequence at the output's rate and a speed of exactly one, wherever between two samples it starts,
/// is its source's samples, bit for bit, through two levels.
#[test]
fn a_path_of_speeds_of_one_at_one_rate_copies_bit_for_bit() {
    let mut timeline = Timeline::new();
    let m = media(&mut timeline, 48_000);
    let k = clock(48_000);
    let leaf = Clip::new(Source::Media(m), rocketfactory_core::RationalTime::new(12_345, 96_000), 5_000);
    let inner = sequence(&mut timeline, k, vec![leaf.into()]);
    let outer = clip(Source::Sequence(inner), (700, 48_000), k, 2_000);
    let top = sequence(&mut timeline, k, vec![outer.into()]);
    let sources = media_sources(vec![(m, Box::new(crate::Hashed { rate: 48_000 }))]);
    let revision = revision(timeline);
    let (block, report) = mix(&revision, &sources, (top, 3, 1_500), FINAL).expect("mixed");
    balanced(&report);
    // Copied: a unit a sample and channel, and places asked only as each piece opens, a level each, in both passes.
    assert_eq!(report.counts.taps, 2 * 1_500);
    assert_eq!(report.counts.positions, 2 * 2 * (1_503_u64).div_ceil(32));
    let mut want = [vec![0.0; 1_500], vec![0.0; 1_500]];
    for (channel, samples) in want.iter_mut().enumerate() {
        // The leaf starts at 12,345/96,000 s, sample 6,172 and a half; the outer clip from the inner's sample 700.
        rocketfactory_audio::Sound::read(&crate::Hashed { rate: 48_000 }, channel, 6_172 + 700 + 3, samples);
    }
    let (left, right) = sides(&block);
    assert!(left.iter().zip(&want[0]).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(right.iter().zip(&want[1]).all(|(a, b)| a.to_bits() == b.to_bits()));
}
