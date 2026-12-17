//! The resampler's contracts: the copy is the source bit for bit; `Draft` at a ratio of one or less is Argo's linear
//! rule; any split into calls gives the same bits; a source read backwards is the same samples in the other order; its
//! work is its units to the unit, and it never reads more than it runs; what is not a sample is heard as silence and
//! counted; and the same bits on both targets.

use rocketfactory_audio::{AudioError, Block, Heard, Held, Noise, Pcm, Reach, Sound, Tone, copy, limits, taps, units};
use rocketfactory_core::Quality;

use crate::measure::{at, converted, walk};
use crate::{Noise as Numbers, QUALITIES, resampler};

/// A bounded source of `frames` samples a channel, every bit pattern of a sample in range among them.
fn recording(frames: usize, channels: usize, seed: u64) -> Pcm {
    let mut numbers = Numbers(seed);
    let samples: Vec<Vec<f32>> = (0..channels)
        .map(|_| {
            (0..frames)
                .map(|_| {
                    loop {
                        let x = f32::from_bits(numbers.next() as u32);
                        if x.is_finite() && x.abs() <= 1.0 {
                            break x;
                        }
                    }
                })
                .collect()
        })
        .collect();
    let channels: Vec<&[f32]> = samples.iter().map(Vec::as_slice).collect();
    Pcm::new(44_100, &channels, &Held::default()).unwrap()
}

/// `sound` read at `at` by a resampler of `quality`, every channel, and what it heard.
fn listen(quality: Quality, sound: &dyn Sound, at: &[Reach]) -> (Vec<Vec<u32>>, Heard) {
    let mut out = Block::silent(48_000, sound.channels(), at.len()).unwrap();
    let heard = resampler(quality).resample(sound, at, &mut out).unwrap();
    ((0..sound.channels()).map(|c| out.channel(c).iter().map(|it| it.to_bits()).collect()).collect(), heard)
}

/// Positions whose ratio ramps from a crawl through one to the limit and back, forwards and then backwards.
fn ramp(start: f64, count: usize) -> Vec<Reach> {
    let mut p = start;
    (0..count)
        .map(|n| {
            let phase = n as f64 / count as f64;
            let speed = if phase < 0.5 { 0.05 + 15.9 * phase * 2.0 } else { -(0.05 + 15.9 * (1.0 - phase) * 2.0) };
            let here = at(p, speed.abs());
            p += speed;
            here
        })
        .collect()
}

#[test]
fn the_copy_is_the_source_bit_for_bit_from_any_start() {
    let pcm = recording(300, 2, 3);
    let mut whole = [vec![0.0f32; 300], vec![0.0f32; 300]];
    for (channel, samples) in whole.iter_mut().enumerate() {
        pcm.read(channel, 0, samples);
    }
    for from in [-7i64, 0, 1, 150, 299, 300, 305] {
        let mut out = Block::silent(48_000, 2, 40).unwrap();
        let heard = copy(&pcm, from, &mut out).unwrap();
        for (channel, samples) in whole.iter().enumerate() {
            for (frame, y) in out.channel(channel).iter().enumerate() {
                let index = from + frame as i64;
                let x = if (0..300).contains(&index) { samples[index as usize] } else { 0.0 };
                assert_eq!(y.to_bits(), x.to_bits(), "from {from}, frame {frame}");
            }
        }
        let before = (-from).clamp(0, 40) as u64;
        let short = (from + 40 - 300).clamp(0, 40) as u64;
        assert_eq!(heard, Heard { work: 80, read: 80, before, short, ..Heard::default() }, "from {from}");
    }
}

/// `fraction` of the way from `a` to `b`, worked out as the rule does, in `f64`.
fn line(a: f32, b: f32, fraction: f64) -> f32 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * fraction) as f32
}

#[test]
fn draft_at_a_ratio_of_one_or_less_is_argos_linear_rule() {
    let pcm = Pcm::new(48_000, &[&[0.1, 0.7, -0.3, 0.9]], &Held::default()).unwrap();
    let cases = [
        // A fraction of nothing is the sample untouched; between two, a straight line.
        (at(1.0, 1.0), 0.7f32),
        (at(1.25, 1.0), line(0.7, -0.3, 0.25)),
        (at(2.5, 0.5), line(-0.3, 0.9, 0.5)),
        // Nothing before the first sample, however near it.
        (at(-0.1, 1.0), 0.0),
        // The last sample held up to the end, not faded; and nothing from the end on.
        (at(3.0, 1.0), 0.9),
        (at(3.75, 1.0), 0.9),
        (at(4.0, 1.0), 0.0),
    ];
    let reaches: Vec<Reach> = cases.iter().map(|it| it.0).collect();
    let (out, heard) = listen(Quality::Draft, &pcm, &reaches);
    for ((reach, expected), y) in cases.iter().zip(&out[0]) {
        assert_eq!(f32::from_bits(*y), *expected, "{reach:?}");
    }
    assert_eq!((heard.before, heard.short, heard.work), (1, 1, 14));
    // The tone, unbounded, has a sample before 0: nothing is held or silenced there.
    let tone = Tone::new(48_000, 1, 1_000.0, 0.5, 0.0).unwrap();
    let (out, heard) = listen(Quality::Draft, &tone, &[at(-1.0, 1.0)]);
    assert_eq!(f32::from_bits(out[0][0]), Tone::at(&tone, -1) as f32);
    assert_eq!((heard.before, heard.short), (0, 0));
}

#[test]
fn any_split_into_calls_gives_the_same_bits() {
    let noise = Noise::new(48_000, 2, 0.5, 11).unwrap();
    let positions = ramp(5_000.5, 900);
    for quality in QUALITIES {
        let (whole, all) = listen(quality, &noise, &positions);
        for cuts in [&[1usize, 2, 3][..], &[450], &[17, 18, 640, 899], &[100, 200, 300, 400, 500, 600, 700, 800]] {
            let mut parts = vec![Vec::new(), Vec::new()];
            let mut sum = Heard::default();
            let mut from = 0;
            for &to in cuts.iter().chain([&900]) {
                let (out, heard) = listen(quality, &noise, &positions[from..to]);
                parts.iter_mut().zip(out).for_each(|(part, it)| part.extend(it));
                sum = sum.and(heard);
                from = to;
            }
            assert_eq!(parts, whole, "{} cut at {cuts:?}", quality.name());
            // What is read depends on the windows; the rest does not.
            assert_eq!(Heard { read: all.read, ..sum }, all, "{} cut at {cuts:?}", quality.name());
        }
    }
}

#[test]
fn a_source_read_backwards_is_the_same_samples_in_the_other_order() {
    let pcm = recording(4_000, 1, 5);
    for quality in QUALITIES {
        for ratio in [0.5, 1.0, 1.075, 2.5, 16.0] {
            let forwards = walk(-30.25, ratio, ratio, 240);
            let backwards: Vec<Reach> = forwards.iter().rev().copied().collect();
            let (ahead, _) = listen(quality, &pcm, &forwards);
            let (mut behind, _) = listen(quality, &pcm, &backwards);
            behind[0].reverse();
            assert_eq!(ahead, behind, "{} at {ratio}", quality.name());
        }
    }
}

#[test]
fn the_work_counted_is_the_units_of_each_sample_to_the_unit() {
    // A unit a tap and channel, and above a ratio of one a unit a tap for the sum, shared by the channels.
    let pinned = [
        (Quality::Final, 1.0, 156, 312),
        (Quality::Final, 2.5, 390, 1_170),
        (Quality::Final, 16.0, 2_496, 7_488),
        (Quality::Interactive, 1.0, 76, 152),
        (Quality::Interactive, 1.075, 82, 246),
        (Quality::Interactive, 16.0, 1_216, 3_648),
        (Quality::Draft, 0.5, 2, 4),
        (Quality::Draft, 2.5, 6, 18),
        (Quality::Draft, 16.0, 32, 96),
    ];
    let noise = Noise::new(48_000, 2, 0.5, 1).unwrap();
    for (quality, ratio, count, cost) in pinned {
        assert_eq!(taps(quality, ratio), Ok(count), "{} at {ratio}", quality.name());
        assert_eq!(units(quality, ratio, 2), Ok(cost), "{} at {ratio}", quality.name());
        let (_, heard) = listen(quality, &noise, &walk(10.3, ratio, ratio, 300));
        assert_eq!(heard.work, 300 * cost, "{} at {ratio}", quality.name());
        assert!(heard.read <= heard.work, "{} at {ratio}: {heard:?}", quality.name());
    }
    // A ramp's work is the sum of each sample's units.
    let positions = ramp(0.0, 500);
    for quality in QUALITIES {
        let (_, heard) = listen(quality, &noise, &positions);
        let sum: u64 = positions.iter().map(|it| units(quality, it.ratio(), 2).unwrap()).sum();
        assert_eq!(heard.work, sum, "{}", quality.name());
    }
    assert_eq!(units(Quality::Final, 16.000_001, 1), Err(AudioError::Ratio(16.000_001)));
}

#[test]
fn it_never_reads_more_samples_than_it_runs_taps_however_the_positions_jump() {
    let noise = Noise::new(48_000, 2, 0.5, 2).unwrap();
    let mut numbers = Numbers(9);
    let jumping: Vec<Reach> = (0..2_000)
        .map(|n| {
            let far = if n % 2 == 0 { 1.0e9 } else { -1.0e9 };
            at(far + numbers.unit() * 1.0e6, numbers.below(1_601) as f64 / 100.0)
        })
        .collect();
    let back_and_forth: Vec<Reach> = (0..2_000).map(|n| at(((n * 7_919) % 20_011) as f64 + 0.5, 1.0)).collect();
    for quality in QUALITIES {
        for positions in [&jumping, &back_and_forth, &ramp(3.0, 2_000)] {
            let (_, heard) = listen(quality, &noise, positions);
            assert!(heard.read <= heard.work, "{}: {heard:?}", quality.name());
        }
    }
}

#[test]
fn what_is_not_a_sample_is_heard_as_silence_and_each_output_reading_it_counted() {
    let mut samples = vec![0.25f32; 1_200];
    let mut cleaned = samples.clone();
    samples[500] = f32::NAN;
    samples[800] = 300.0;
    samples[801] = f32::NEG_INFINITY;
    cleaned[500] = 0.0;
    cleaned[800] = 0.0;
    cleaned[801] = 0.0;
    let held = Held::default();
    let bad = Pcm::new(48_000, &[&samples], &held).unwrap();
    let clean = Pcm::new(48_000, &[&cleaned], &held).unwrap();
    let positions = walk(0.5, 1.0, 1.0, 1_200);
    for quality in QUALITIES {
        let (out, heard) = listen(quality, &bad, &positions);
        assert_eq!(out, listen(quality, &clean, &positions).0, "{}", quality.name());
        let half = taps(quality, 1.0).unwrap() as u64 / 2;
        // The outputs whose taps, from their sample less half plus one to their sample plus half, reach a bad one.
        let reading =
            |bad: &[u64]| (0..1_200u64).filter(|&k| bad.iter().any(|&b| k + half >= b && k < b + half)).count();
        assert_eq!(heard.not_finite, reading(&[500, 801]) as u64, "{}", quality.name());
        assert_eq!(heard.out_of_range, reading(&[800]) as u64, "{}", quality.name());
    }
    let mut out = Block::silent(48_000, 1, 1_200).unwrap();
    let copied = copy(&bad, 0, &mut out).unwrap();
    assert_eq!((copied.not_finite, copied.out_of_range), (2, 1));
    assert!(out.channel(0)[500] == 0.0 && out.channel(0)[800] == 0.0 && out.channel(0)[801] == 0.0);
}

#[test]
fn outputs_standing_outside_a_bounded_source_are_counted_and_an_unbounded_one_never() {
    let pcm = recording(100, 1, 4);
    let positions = walk(-20.5, 1.0, 1.0, 140);
    let noise = Noise::new(44_100, 1, 0.5, 4).unwrap();
    for quality in QUALITIES {
        let (_, heard) = listen(quality, &pcm, &positions);
        assert_eq!((heard.before, heard.short), (21, 19), "{}", quality.name());
        let (_, heard) = listen(quality, &noise, &positions);
        assert_eq!((heard.before, heard.short), (0, 0), "{}", quality.name());
    }
}

#[test]
fn the_resampler_holds_the_same_memory_whatever_it_is_asked() {
    let noise = Noise::new(48_000, limits::CHANNELS, 0.5, 6).unwrap();
    let at_the_limit = walk(1.0e12, limits::RATIO, limits::RATIO, 1_100);
    for quality in QUALITIES {
        let mut resampler = resampler(quality);
        let before = resampler.capacity();
        let mut out = Block::silent(48_000, limits::CHANNELS, at_the_limit.len()).unwrap();
        resampler.resample(&noise, &at_the_limit, &mut out).unwrap();
        resampler.resample(&noise, &ramp(-5.0e11, 1_100), &mut out).unwrap();
        assert_eq!(resampler.capacity(), before, "{}", quality.name());
    }
}

#[test]
fn positions_and_outputs_out_of_range_are_refused_before_anything_is_read() {
    assert_eq!(Reach::new(limits::REACH + 1, 0.0, 1.0), Err(AudioError::Position(limits::REACH + 1)));
    assert_eq!(Reach::new(-limits::REACH - 1, 0.0, 1.0), Err(AudioError::Position(-limits::REACH - 1)));
    assert!(Reach::new(limits::REACH, 0.0, limits::RATIO).is_ok() && Reach::new(-limits::REACH, 0.0, 0.0).is_ok());
    for fraction in [1.0, -0.0001, f64::NAN, f64::INFINITY] {
        assert_eq!(
            Reach::new(0, fraction, 1.0).map_err(|it| it.to_string()),
            Err(AudioError::Fraction(fraction).to_string())
        );
    }
    for ratio in [16.000_001, -0.5, f64::NAN, f64::NEG_INFINITY] {
        assert_eq!(Reach::new(0, 0.0, ratio).map_err(|it| it.to_string()), Err(AudioError::Ratio(ratio).to_string()));
    }
    let noise = Noise::new(48_000, 2, 0.5, 1).unwrap();
    let mut resampler = resampler(Quality::Interactive);
    let mut mono = Block::silent(48_000, 1, 3).unwrap();
    assert_eq!(
        resampler.resample(&noise, &converted(0, 48_000, 44_100, 3), &mut mono),
        Err(AudioError::OutputChannels { block: 1, sound: 2 })
    );
    let mut long = Block::silent(48_000, 2, 4).unwrap();
    assert_eq!(
        resampler.resample(&noise, &converted(0, 48_000, 44_100, 3), &mut long),
        Err(AudioError::OutputFrames { block: 4, asked: 3 })
    );
    assert_eq!(copy(&noise, limits::REACH - 2, &mut long), Err(AudioError::Position(limits::REACH + 1)));
    assert_eq!(copy(&noise, 0, &mut mono), Err(AudioError::OutputChannels { block: 1, sound: 2 }));
}

#[test]
fn the_same_bits_natively_and_in_webassembly() {
    let noise = Noise::new(48_000, 2, 0.5, 13).unwrap();
    let tone = Tone::new(44_100, 1, 3_001.0, 0.25, 0.1).unwrap();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for quality in QUALITIES {
        for positions in [ramp(-77.5, 400), converted(3, 44_100, 48_000, 300), converted(-9, 96_000, 44_100, 300)] {
            for sound in [&noise as &dyn Sound, &tone] {
                for channel in listen(quality, sound, &positions).0 {
                    for bits in channel {
                        hash = (hash ^ u64::from(bits)).wrapping_mul(0x0100_0000_01b3);
                    }
                }
            }
        }
    }
    assert_eq!(hash, 0xff8c_ab2f_eb9e_0de9, "the outputs' hash is {hash:#018x}");
}
