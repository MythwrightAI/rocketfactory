//! The bins given values directly: the range's bracket in the cases that showed one figure could not be right, the
//! open bin, and what is refused.

use rocketfactory_audio::math::{log10, pow10};
use rocketfactory_audio::{AudioError, Bins, Channel, KWeighting, Range, limits};

use crate::measured;

/// The power whose loudness is `lufs`.
fn power(lufs: f64) -> f64 {
    pow10((lufs + 0.691) / 10.0)
}

fn bins(values: &[(u64, f64)]) -> Bins {
    let mut bins = Bins::new();
    for &(count, lufs) in values {
        for _ in 0..count {
            bins.add(power(lufs)).unwrap();
        }
    }
    bins
}

/// The range by its definition: of the values strictly above -70 LUFS, those strictly above the gate 20 LU under
/// their mean, the 95th less the 10th percentile.
fn exact(values: &[(u64, f64)]) -> f64 {
    let all: Vec<f64> =
        values.iter().flat_map(|&(count, lufs)| (0..count).map(move |_| lufs)).filter(|&l| l > -70.0).collect();
    let mean = all.iter().map(|&l| power(l)).sum::<f64>() / all.len() as f64;
    let gate = -0.691 + 10.0 * log10(mean) - 20.0;
    let mut kept: Vec<f64> = all.into_iter().filter(|&l| l > gate).collect();
    kept.sort_by(f64::total_cmp);
    let at = |share: f64| kept[((kept.len() - 1) as f64 * share + 0.5).floor() as usize];
    at(0.95) - at(0.10)
}

fn holds(range: Range, value: f64) -> bool {
    range.low - 0.02 <= value && value <= range.high + 0.02
}

/// Codex's case: counting the gate's bin, or leaving it out, gives 19.095 or 10.02 LU, and the true range is 0.
#[test]
fn the_range_is_bracketed_where_counting_the_gates_bin_either_way_is_wrong() {
    let values = [(85, -20.0), (5, -9.98), (10, -39.096), (10, -39.094)];
    let range = bins(&values).range(20.0).unwrap();
    assert!(exact(&values).abs() < 1e-9, "{}", exact(&values));
    assert!(holds(range, exact(&values)), "{range:?}");
    assert_eq!(range.low, 0.0);
    assert!((range.high - 29.115).abs() <= 0.02, "{range:?}");
    assert!(!range.open);
}

/// Claude's case: the 95th percentile with all of the gate's bin taken in is far below the 10th with none of it, so
/// the least is held at nothing.
#[test]
fn the_least_range_is_never_below_nothing() {
    // Four values at 0 LUFS and 96 placed in the bin of the gate they make, 20 LU under their mean.
    let mut quiet = -33.9;
    for _ in 0..6 {
        let mean = (4.0 * power(0.0) + 96.0 * power(quiet)) / 100.0;
        let gate = -0.691 + 10.0 * log10(mean) - 20.0;
        quiet = ((gate + 70.0) * 100.0).floor() / 100.0 - 70.0 + 0.005;
    }
    let values = [(4, 0.0), (96, quiet)];
    let range = bins(&values).range(20.0).unwrap();
    assert_eq!(range.low, 0.0, "{range:?}");
    assert!((range.high + quiet).abs() <= 0.02, "{range:?} against {quiet}");
    assert!(holds(range, exact(&values)), "{range:?}");
}

/// The bracket against the definition, on random sets of values, some in the gate's bin.
#[test]
fn random_values_are_bracketed() {
    let mut state = 11u64;
    let mut next = |n: u64| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % n
    };
    for _ in 0..300 {
        let mut values: Vec<(u64, f64)> =
            (0..1 + next(6)).map(|_| (1 + next(40), -60.0 + next(5_000) as f64 / 100.0)).collect();
        // Some values at the gate the others make, either side of it.
        let all_mean = values.iter().map(|&(c, l)| c as f64 * power(l)).sum::<f64>()
            / values.iter().map(|&(c, _)| c as f64).sum::<f64>();
        let gate = -0.691 + 10.0 * log10(all_mean) - 20.0;
        values.push((next(30), gate + (next(9) as f64 - 4.0) / 1_000.0));
        let range = bins(&values).range(20.0).unwrap();
        assert!(holds(range, exact(&values)), "{values:?}: {range:?} against {}", exact(&values));
        assert!(range.low >= 0.0 && range.low <= range.high);
    }
}

#[test]
fn a_percentile_in_the_open_bin_is_said() {
    let range = bins(&[(50, 15.0), (50, 12.0)]).range(20.0).unwrap();
    assert!(range.open, "{range:?}");
    // With the gate itself above +10 LUFS, no value is known to stand above it.
    assert_eq!(bins(&[(100, 45.0)]).range(20.0), None);
    assert_eq!(Bins::new().range(20.0), None);
}

#[test]
fn a_power_that_is_not_a_loudness_or_is_past_the_cap_is_refused_and_counts_nothing() {
    let mut bins = Bins::new();
    for value in [f64::NAN, f64::INFINITY, -1.0, f64::MAX, 1e308, Bins::cap() * (1.0 + 1e-15)] {
        let refused = matches!(bins.add(value), Err(AudioError::BinPower(it)) if it.to_bits() == value.to_bits());
        assert!(refused, "{value}");
    }
    assert_eq!(bins, Bins::new());
    // Two values of 1e308 would have summed past f64's range, and given an infinite loudness with no word.
    assert_eq!(bins.add(1e308), Err(AudioError::BinPower(1e308)));
    assert_eq!(bins.integrated(10.0), None);
    // Silence is below the absolute gate, not refused, and counts nothing.
    assert!(bins.add(0.0).is_ok());
    assert_eq!(bins, Bins::new());
    // A value at the cap, +100 LUFS, is counted, in the open bin.
    bins.add(Bins::cap()).unwrap();
    assert_eq!(bins.above(), 1);
    let integrated = bins.integrated(10.0).unwrap();
    assert!((integrated.lufs - limits::LOUDNESS).abs() < 1e-9, "{integrated:?}");
}

/// The loudest a meter can read, samples held to 256: each channel's K-weighted output is at most 256 times the sum of
/// the magnitudes of the filter's impulse response, and eight channels at the surrounds' weight sum their squares.
/// It stays well under the bins' cap of +100 LUFS, so the meter's own counting never meets the cap.
#[test]
fn the_loudest_a_meter_can_read_is_under_the_bins_cap() {
    let mut loudest = f64::NEG_INFINITY;
    for rate in [8_000, 11_025, 22_050, 32_000, 44_100, 48_000, 96_000, 192_000, 384_000] {
        let weighting = KWeighting::at(rate).unwrap();
        let mut stages = [[0.0f64; 4]; 2];
        let mut sum = 0.0;
        // A second of the impulse response: the slowest pole, the high-pass's at 384,000, falls below 1e-16 of its
        // start in about 60,000 samples.
        for n in 0..rate as usize {
            let mut value = if n == 0 { 1.0 } else { 0.0 };
            for (stage, filter) in stages.iter_mut().zip([&weighting.shelf, &weighting.high_pass]) {
                let [x1, x2, y1, y2] = *stage;
                let y = filter.b[0] * value + filter.b[1] * x1 + filter.b[2] * x2 - filter.a[0] * y1 - filter.a[1] * y2;
                *stage = [value, x1, y, y1];
                value = y;
            }
            sum += value.abs();
        }
        let most = f64::from(limits::SAMPLE) * sum;
        loudest = loudest.max(-0.691 + 10.0 * log10(8.0 * 1.41 * most * most));
    }
    assert!(loudest < limits::LOUDNESS - 25.0, "{loudest} LUFS");
}

/// A ±256 square wave reads about +49 LUFS: the range's gate, 20 LU under, falls in the open bin, and there is no
/// range, as `Loudness::range` says.
#[test]
fn a_meter_whose_range_gate_is_in_the_open_bin_has_no_range() {
    let rate = 48_000;
    let square: Vec<f32> =
        (0..rate as usize * 4).map(|n| if (n / 24) % 2 == 0 { limits::SAMPLE } else { -limits::SAMPLE }).collect();
    let meter = measured(rate, &[Channel::Left, Channel::Right], &[&square, &square], 4_800, false);
    assert!(meter.short_term().unwrap() > 40.0, "{:?}", meter.short_term());
    assert_eq!(meter.range(), None);
}
