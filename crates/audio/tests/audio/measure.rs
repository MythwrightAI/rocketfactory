//! What the resampling tests measure with: positions walked at a ratio, a sine fitted by least squares, and a level in
//! decibels. It uses the crate alone, so the same figures can be printed outside the tests.

use rocketfactory_audio::math::{cos_pi, log10, sin_pi};
use rocketfactory_audio::{Block, Reach, Resampler, Sound};

/// `count` positions from `start`, a step of `step` source samples apart, each read at `ratio`.
pub(crate) fn walk(start: f64, step: f64, ratio: f64, count: usize) -> Vec<Reach> {
    (0..count).map(|n| at(start + step * n as f64, ratio)).collect()
}

/// Output sample `n` of a conversion from `from` to `to` samples a second, from source sample `first`, worked out
/// exactly: `first + n × from / to`.
pub(crate) fn converted(first: i64, from: u32, to: u32, count: usize) -> Vec<Reach> {
    let ratio = f64::from(from) / f64::from(to);
    (0..count as u64)
        .map(|n| {
            let whole = n * u64::from(from);
            let index = first + (whole / u64::from(to)) as i64;
            let fraction = (whole % u64::from(to)) as f64 / f64::from(to);
            Reach::new(index, fraction, ratio).expect("a position")
        })
        .collect()
}

/// The position `p`, read at `ratio`.
pub(crate) fn at(p: f64, ratio: f64) -> Reach {
    let index = p.floor();
    Reach::new(index as i64, p - index, ratio).expect("a position")
}

/// The first channel of `sound` read at `at`.
pub(crate) fn read(resampler: &mut Resampler, sound: &dyn Sound, at: &[Reach]) -> Vec<f32> {
    let mut out = Block::silent(48_000, sound.channels(), at.len()).expect("a block");
    resampler.resample(sound, at, &mut out).expect("read");
    out.channel(0).to_vec()
}

/// A sine of `cycles` a sample fitted to `samples` by least squares: its amplitude, and what is left of the samples
/// once it is taken away, as a root mean square.
pub(crate) fn fit(samples: &[f32], cycles: f64) -> (f64, f64) {
    let (mut ss, mut sc, mut cc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let basis: Vec<(f64, f64)> =
        (0..samples.len()).map(|n| (sin_pi(2.0 * cycles * n as f64), cos_pi(2.0 * cycles * n as f64))).collect();
    for (&(s, c), &y) in basis.iter().zip(samples) {
        let y = f64::from(y);
        (ss, sc, cc, ys, yc) = (ss + s * s, sc + s * c, cc + c * c, ys + y * s, yc + y * c);
    }
    let det = ss * cc - sc * sc;
    let (a, b) = ((ys * cc - yc * sc) / det, (yc * ss - ys * sc) / det);
    let left: f64 = basis
        .iter()
        .zip(samples)
        .map(|(&(s, c), &y)| {
            let e = f64::from(y) - a * s - b * c;
            e * e
        })
        .sum();
    ((a * a + b * b).sqrt(), (left / samples.len() as f64).sqrt())
}

/// The root mean square of `samples`.
pub(crate) fn rms(samples: &[f32]) -> f64 {
    (samples.iter().map(|it| f64::from(*it) * f64::from(*it)).sum::<f64>() / samples.len() as f64).sqrt()
}

/// A ratio of levels in decibels.
pub(crate) fn db(ratio: f64) -> f64 {
    20.0 * log10(ratio)
}
