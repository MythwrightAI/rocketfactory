//! The gates at their edges, sub-blocks at rates that do not divide, and any cut into blocks.

use rocketfactory_audio::math::{db_to_gain, log10};
use rocketfactory_audio::{Block, Channel, Edge, KWeighting, Loudness};

use crate::{Noise, measured, sine, steps, stereo};

/// The peak level, in dBFS, at which a stereo 1 kHz sine reads `lufs`.
fn level_for(rate: u32, lufs: f64) -> f64 {
    let gain = KWeighting::at(rate).unwrap().power_gain(1_000.0, f64::from(rate));
    lufs + 0.691 - 10.0 * log10(gain)
}

#[test]
fn silence_has_no_integrated_loudness_and_reads_minus_infinity() {
    let meter = stereo(48_000, &vec![0.0; 48_000 * 4], 4_800);
    assert_eq!(meter.momentary(), Some(f64::NEG_INFINITY));
    assert_eq!(meter.short_term(), Some(f64::NEG_INFINITY));
    assert_eq!(meter.integrated(), None);
    assert_eq!(meter.range(), None);
}

#[test]
fn the_absolute_gate_counts_a_block_just_above_minus_70_and_not_one_just_below() {
    let rate = 48_000;
    let above = stereo(rate, &steps(rate, &[(level_for(rate, -69.999), 3.0)]), 4_800);
    let below = stereo(rate, &steps(rate, &[(level_for(rate, -70.001), 3.0)]), 4_800);
    let integrated = above.integrated().expect("blocks above the gate").lufs;
    assert!((integrated + 69.999).abs() <= 0.0005, "{integrated}");
    assert_eq!(below.integrated(), None);
}

#[test]
fn the_first_gating_block_ends_at_400_ms_and_not_a_sample_before() {
    let rate = 48_000;
    let tone = steps(rate, &[(-20.0, 0.4)]);
    let whole = stereo(rate, &tone, 4_800);
    assert!(whole.momentary().is_some() && whole.integrated().is_some());
    let short = stereo(rate, &tone[..tone.len() - 1], 4_800);
    assert_eq!((short.momentary(), short.integrated()), (None, None));
}

#[test]
fn sub_blocks_end_at_whole_samples_at_rates_that_do_not_divide() {
    for rate in [11_025, 44_101, 8_000, 384_000] {
        let mut meter = Loudness::without_true_peak(rate, &[Channel::Mono]).unwrap();
        let mut edges = Vec::new();
        let frames = (rate as usize * 6) / 5;
        let block = Block::from_channels(rate, &[&vec![0.25; frames.min(65_536)]]).unwrap();
        let mut given = 0;
        while given < frames {
            meter.push_with(&block, |edge| edges.push(edge.sample)).unwrap();
            given += block.frames();
        }
        let want: Vec<u64> = (0..edges.len() as u64).map(|k| (k + 1) * u64::from(rate) / 100).collect();
        assert_eq!(edges, want, "at {rate}");
        // Every edge at or before the samples given: k ends before ⌊k·r/100⌋ ≤ given, so k < (given + 1)·100/r.
        let ends = ((meter.given() + 1) * 100).div_ceil(u64::from(rate)) - 1;
        assert_eq!(edges.len() as u64, ends, "at {rate}");
    }
}

/// Every reading of a meter, for comparing two to the bit.
fn readings(meter: &Loudness, edges: &[Edge]) -> String {
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        meter.momentary(),
        meter.short_term(),
        meter.momentary_max(),
        meter.short_term_max(),
        meter.integrated(),
        meter.range(),
        meter.sample_peak(),
        meter.true_peak(),
        meter.true_peak_ended(),
        edges
    )
}

fn cut(rate: u32, left: &[f32], right: &[f32], sizes: &[usize]) -> String {
    let mut meter = Loudness::new(rate, &[Channel::Left, Channel::Right]).unwrap();
    let mut edges = Vec::new();
    let (mut at, mut turn) = (0, 0);
    while at < left.len() {
        let end = (at + sizes[turn % sizes.len()]).min(left.len());
        let block = Block::from_channels(rate, &[&left[at..end], &right[at..end]]).unwrap();
        meter.push_with(&block, |edge| edges.push(edge)).unwrap();
        (at, turn) = (end, turn + 1);
    }
    readings(&meter, &edges)
}

/// A programme of noise and a tone falling into silence on both channels, so that the filters' states pass below
/// 1e-30 and are settled: where that happens is held to the absolute grid of 4,096 samples, whatever the cut.
fn programme(rate: u32) -> (Vec<f32>, Vec<f32>) {
    let mut noise = Noise(7);
    let mut left: Vec<f32> = (0..rate as usize).map(|_| (0.3 * noise.unit()) as f32).collect();
    left.extend(sine(rate, 997.0, -12.0, 1.5, 0.0));
    left.extend(vec![0.0; rate as usize * 2]);
    let right: Vec<f32> = left.iter().map(|x| x * db_to_gain(-3.0) as f32).collect();
    (left, right)
}

#[test]
fn any_cut_into_blocks_gives_the_same_bits() {
    let rate = 44_100;
    let (left, right) = programme(rate);
    let whole = cut(rate, &left, &right, &[65_536]);
    for sizes in [&[1usize, 2, 3][..], &[7], &[441], &[4_096], &[4_095, 1, 10_000, 17]] {
        assert_eq!(cut(rate, &left, &right, sizes), whole, "cut {sizes:?}");
    }
}

/// The readings of one programme, folded into one number: the same here and in WebAssembly, bit for bit.
#[test]
fn the_readings_are_the_same_bits_on_every_target() {
    let rate = 48_000;
    let (left, right) = programme(rate);
    let text = cut(rate, &left, &right, &[4_800]);
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    assert_eq!(hash, HASH, "{hash:#x}");
}

const HASH: u64 = 0x012a_68c1_53ba_0d86;

#[test]
fn a_block_above_plus_10_lufs_is_counted_in_the_open_bin() {
    let rate = 48_000;
    // 1 kHz with a peak of +20 dBFS on two channels reads about +20 LUFS: seven gating blocks in a second.
    let tone = steps(rate, &[(20.0, 1.0)]);
    let loud = measured(rate, &[Channel::Left, Channel::Right], &[&tone, &tone], 4_800, false);
    assert_eq!(loud.above_bins(), 7);
    let integrated = loud.integrated().unwrap().lufs;
    assert!((integrated - 20.0).abs() < 0.1, "{integrated}");
}

/// Past a mean of +20 LUFS the relative gate falls in the open bin, and no block is known to stand above it: the
/// figure without the gate's bin is then `None`, not a bracket.
#[test]
fn past_plus_20_lufs_the_integrated_loudness_has_no_figure_without_the_gates_bin() {
    let rate = 48_000;
    // 1 kHz with a peak of +30 dBFS, 31.6 in magnitude, inside the samples' limit of 256.
    let tone = steps(rate, &[(30.0, 2.0)]);
    let meter = measured(rate, &[Channel::Left, Channel::Right], &[&tone, &tone], 4_800, false);
    let integrated = meter.integrated().unwrap();
    assert!((integrated.lufs - 30.0).abs() < 0.1, "{integrated:?}");
    assert_eq!(integrated.without, None);
}
