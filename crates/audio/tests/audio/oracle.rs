//! The bins against a measure that keeps every block, on random programmes of steps, tones and noise.

use rocketfactory_audio::math::{db_to_gain, log10, sin_pi};
use rocketfactory_audio::{Channel, KWeighting};

use crate::{Noise, measured, steps};

/// A programme of random parts: a level from -80 to 0 dBFS for 0.05 to 2 s, a tone or noise, `seconds` long.
fn programme(rate: u32, seed: u64, seconds: f64) -> Vec<f32> {
    let mut noise = Noise(seed);
    let frames = (seconds * f64::from(rate)) as usize;
    let mut out = Vec::with_capacity(frames);
    while out.len() < frames {
        let level = db_to_gain(-80.0 + 80.0 * (noise.below(1_000) as f64 / 1_000.0));
        let length = (0.05 + 1.95 * (noise.below(1_000) as f64 / 1_000.0)) * f64::from(rate);
        let hz = 50.0 + noise.below(8_000) as f64;
        let tone = noise.below(2) == 0;
        for n in 0..(length as usize).min(frames - out.len()) {
            let value = if tone { sin_pi(2.0 * hz * n as f64 / f64::from(rate)) } else { noise.unit() };
            out.push((level * value) as f32);
        }
    }
    out
}

/// What the definition gives, every block kept: the gating blocks' loudness and power, and the short-term values'.
struct Kept {
    blocks: Vec<(f64, f64)>,
    shorts: Vec<(f64, f64)>,
}

fn kept(rate: u32, samples: &[f32]) -> Kept {
    let weighting = KWeighting::at(rate).unwrap();
    // The same two stages, written again here.
    let mut stages = [[0.0f64; 4]; 2];
    let squares: Vec<f64> = samples
        .iter()
        .map(|&x| {
            let mut value = f64::from(x);
            for (stage, filter) in stages.iter_mut().zip([&weighting.shelf, &weighting.high_pass]) {
                let [x1, x2, y1, y2] = *stage;
                let y = filter.b[0] * value + filter.b[1] * x1 + filter.b[2] * x2 - filter.a[0] * y1 - filter.a[1] * y2;
                *stage = [value, x1, y, y1];
                value = y;
            }
            value * value
        })
        .collect();
    let edge = |k: u64| (k * u64::from(rate) / 10) as usize;
    let window = |start: u64, tenths: u64| -> Option<(f64, f64)> {
        let (from, to) = (edge(start), edge(start + tenths));
        (to <= squares.len()).then(|| {
            // Two channels, the same: a weight of one each.
            let power = 2.0 * squares[from..to].iter().sum::<f64>() / (to - from) as f64;
            (-0.691 + 10.0 * log10(power), power)
        })
    };
    let blocks = (0..).map_while(|j| window(j, 4)).collect();
    let shorts = (0..).map_while(|j| window(j, 30)).collect();
    Kept { blocks, shorts }
}

/// The values above both gates, strictly, as BS.1770-4 is recalled to count them.
fn gated(values: &[(f64, f64)], below: f64) -> Vec<(f64, f64)> {
    gated_by(values, below, |l, gate| l > gate)
}

/// The same, with `kept` deciding a value against each gate: so that a value at a gate can be counted either way.
fn gated_by(values: &[(f64, f64)], below: f64, kept: impl Fn(f64, f64) -> bool) -> Vec<(f64, f64)> {
    let above: Vec<_> = values.iter().copied().filter(|(l, _)| kept(*l, -70.0)).collect();
    let mean = above.iter().map(|(_, p)| p).sum::<f64>() / above.len() as f64;
    let gate = -0.691 + 10.0 * log10(mean) - below;
    above.into_iter().filter(|(l, _)| kept(*l, gate)).collect()
}

fn mean_loudness(values: &[(f64, f64)]) -> f64 {
    -0.691 + 10.0 * log10(values.iter().map(|(_, p)| p).sum::<f64>() / values.len() as f64)
}

#[test]
fn integrated_loudness_from_bins_brackets_the_figure_from_every_block() {
    for (seed, rate) in (1..=12).zip([48_000, 44_100, 32_000].into_iter().cycle()) {
        let samples = programme(rate, seed, 20.0);
        let meter = measured(rate, &[Channel::Left, Channel::Right], &[&samples, &samples], 4_096, false);
        let oracle = kept(rate, &samples);
        let got = meter.integrated().unwrap();
        let without = got.without.unwrap_or(got.lufs);
        let (low, high) = (got.lufs.min(without) - 1e-9, got.lufs.max(without) + 1e-9);
        // Whether a block at a gate counts or not, the figure is inside the bracket.
        for want in [
            mean_loudness(&gated(&oracle.blocks, 10.0)),
            mean_loudness(&gated_by(&oracle.blocks, 10.0, |l, gate| l >= gate)),
        ] {
            assert!((low..=high).contains(&want), "seed {seed} at {rate}: {want} outside {got:?}");
        }
        // The two figures differ by the blocks of one bin of 0.01 LU, which cannot move it far.
        assert!(high - low <= 0.05, "seed {seed}: {got:?}");
    }
}

#[test]
fn the_loudness_range_from_bins_brackets_the_range_from_every_value() {
    for (seed, rate) in (21..=26).zip([48_000, 44_100].into_iter().cycle()) {
        let samples = programme(rate, seed, 40.0);
        let meter = measured(rate, &[Channel::Left, Channel::Right], &[&samples, &samples], 4_096, false);
        let oracle = kept(rate, &samples);
        let mut values: Vec<f64> = gated(&oracle.shorts, 20.0).into_iter().map(|(l, _)| l).collect();
        values.sort_by(f64::total_cmp);
        let at = |share: f64| values[((values.len() - 1) as f64 * share + 0.5).floor() as usize];
        let want = at(0.95) - at(0.10);
        let got = meter.range().unwrap();
        assert!(got.low - 0.02 <= want && want <= got.high + 0.02, "seed {seed} at {rate}: {want} outside {got:?}");
    }
}

#[test]
fn many_blocks_at_the_relative_gate_widen_the_bracket_and_it_still_holds() {
    let rate = 48_000;
    // Loud for 4 s, then quiet for 6 s at a level found to sit in the gate's bin.
    let mut quiet = -30.0;
    for _ in 0..4 {
        let samples = steps(rate, &[(-20.0, 4.0), (quiet, 6.0)]);
        let oracle = kept(rate, &samples);
        let above: Vec<_> = oracle.blocks.iter().filter(|(l, _)| *l > -70.0).collect();
        let mean = above.iter().map(|(_, p)| p).sum::<f64>() / above.len() as f64;
        let gate = -0.691 + 10.0 * log10(mean) - 10.0;
        let quiet_block = oracle.blocks[oracle.blocks.len() - 2].0;
        // The middle of the bin of 0.01 LU the gate falls in.
        let middle = ((gate + 70.0) * 100.0).floor() / 100.0 - 70.0 + 0.005;
        quiet += middle - quiet_block;
    }
    let samples = steps(rate, &[(-20.0, 4.0), (quiet, 6.0)]);
    let meter = measured(rate, &[Channel::Left, Channel::Right], &[&samples, &samples], 4_096, false);
    let got = meter.integrated().unwrap();
    let without = got.without.unwrap();
    assert!(got.lufs - without < -0.5, "the quiet blocks sit in the gate's bin: {got:?}");
    let want = mean_loudness(&gated(&kept(rate, &samples).blocks, 10.0));
    let (low, high) = (got.lufs.min(without) - 1e-9, got.lufs.max(without) + 1e-9);
    assert!((low..=high).contains(&want), "{want} outside {got:?}");
}

/// A quiet stretch just below the range's gate, inside its bin: one figure from the bins would be 20 LU out, so the
/// range is the two figures it lies between (as 445b9e4 gave one, 20.591 LU, where the true range is nothing).
#[test]
fn a_quiet_stretch_in_the_gates_bin_is_bracketed_not_guessed() {
    let rate = 48_000;
    let short_gate = |samples: &[f32]| {
        let shorts = kept(rate, samples).shorts;
        let above: Vec<_> = shorts.iter().filter(|(l, _)| *l > -70.0).collect();
        -0.691 + 10.0 * log10(above.iter().map(|(_, p)| p).sum::<f64>() / above.len() as f64) - 20.0
    };
    // Loud for 60 s, then quiet for 10 s at a level found to sit just below the gate, inside its bin.
    let mut quiet = -45.0;
    for _ in 0..4 {
        let samples = steps(rate, &[(-20.0, 60.0), (quiet, 10.0)]);
        let gate = short_gate(&samples);
        let level = kept(rate, &samples).shorts.last().unwrap().0;
        let edge = ((gate + 70.0) * 100.0).floor() / 100.0 - 70.0;
        quiet += (edge + gate) / 2.0 - level;
    }
    let samples = steps(rate, &[(-20.0, 60.0), (quiet, 10.0)]);
    let meter = measured(rate, &[Channel::Left, Channel::Right], &[&samples, &samples], 4_096, false);
    let mut values: Vec<f64> = gated(&kept(rate, &samples).shorts, 20.0).into_iter().map(|(l, _)| l).collect();
    values.sort_by(f64::total_cmp);
    let at = |share: f64| values[((values.len() - 1) as f64 * share + 0.5).floor() as usize];
    let want = at(0.95) - at(0.10);
    let got = meter.range().unwrap();
    assert!(got.low - 0.02 <= want && want <= got.high + 0.02, "{want} outside {got:?}");
    // The bracket is honest about how much the gate's bin decides.
    assert!(got.high - got.low > 15.0, "{got:?}");
}
