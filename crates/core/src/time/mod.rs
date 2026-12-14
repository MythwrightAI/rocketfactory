//! Time, exactly.
//!
//! Ported from Argo's `argo-core` (`time.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.
//!
//! Floats accumulate error across long sequences, and integer frames cannot hold 23.976 or mixed-rate sources
//! without lying, so every instant here is an integer ratio, after OpenTimelineIO's model:
//!
//! - [`RationalTime`]: an instant, `value` ticks at `rate` ticks a second, equal to every other spelling of the
//!   same moment.
//! - [`FrameRate`]: a picture rate as an exact fraction (24000/1001, never 23.976).
//! - [`Span`]: a half-open interval, `[start, end)`, everywhere and without exception.
//! - [`Rate`] and [`TimeMap`]: one mapping from a timeline's clock to a source's, stated once, so picture and
//!   sound cannot drift apart; [`integrate`] for a rate that varies.
//! - [`TIME_MAP_ORACLE`]: the published answers the mapping must give, as data every engine can run.
//! - [`Quality`] and [`TemporalSamplingOptions`]: how much effort an evaluation spends, and the instants a
//!   motion-blurred frame is sampled at.
//!
//! No float decides *when* anything is. `f64` appears only at the edges: [`Rate::from_scalar`] turns a slider's
//! value into an exact ratio once, refusing a value that is not finite, and `seconds` and `fps` are for labels.

mod instant;
mod map;
mod oracle;
mod sampling;

pub use instant::{FrameRate, RationalTime, Span};
pub use map::{INTEGRATION_LIMIT, Rate, TimeMap, integrate};
pub use oracle::{TIME_MAP_ORACLE, TimeMapCase};
pub use sampling::{Quality, TemporalSample, TemporalSamplingError, TemporalSamplingOptions};

/// `⌊a ÷ b⌋` for a positive `b`, which is not what `/` does for a negative `a`.
const fn div_floor_i128(a: i128, b: i128) -> i128 {
    let quotient = a / b;
    if a % b != 0 && (a < 0) != (b < 0) { quotient - 1 } else { quotient }
}

/// The greatest common divisor; `gcd(0, 0)` is 0.
const fn gcd_u128(a: u128, b: u128) -> u128 {
    let (mut a, mut b) = (a, b);
    while b != 0 {
        let next = a % b;
        a = b;
        b = next;
    }
    a
}

/// `value` held to `i64`, saturating at either end.
const fn clamp_i64(value: i128) -> i64 {
    if value > i64::MAX as i128 {
        i64::MAX
    } else if value < i64::MIN as i128 {
        i64::MIN
    } else {
        value as i64
    }
}

/// `numerator / denominator` rounded to the nearest integer, half away from zero, in integers so that no float
/// touches it. `None` for a zero denominator.
const fn div_round_i128(numerator: i128, denominator: i128) -> Option<i128> {
    if denominator == 0 {
        return None;
    }
    let (numerator, denominator) = if denominator < 0 { (-numerator, -denominator) } else { (numerator, denominator) };
    let half = denominator / 2;
    Some(if numerator >= 0 { (numerator + half) / denominator } else { (numerator - half) / denominator })
}

/// `num / den` in lowest terms with a positive denominator, each saturated into `i64`; a zero denominator is taken
/// as one.
///
/// Reduced *before* the saturation, so the clamp only bites on a number no `i64` could hold anyway rather than on an
/// unreduced intermediate that would have fitted. Negation happens in `i128`, so `i64::MIN` is never negated in
/// place.
const fn reduce(num: i128, den: i128) -> (i64, i64) {
    let den = if den == 0 { 1 } else { den };
    let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
    let divisor = gcd_u128(num.unsigned_abs(), den.unsigned_abs());
    let divisor = if divisor == 0 { 1 } else { divisor as i128 };
    let den = clamp_i64(den / divisor);
    (clamp_i64(num / divisor), if den < 1 { 1 } else { den })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_division_rounds_towards_negative_infinity() {
        assert_eq!(div_floor_i128(7, 2), 3);
        assert_eq!(div_floor_i128(-7, 2), -4);
        assert_eq!(div_floor_i128(-8, 2), -4);
        assert_eq!(div_floor_i128(0, 5), 0);
    }

    #[test]
    fn rounding_is_half_away_from_zero() {
        assert_eq!(div_round_i128(5, 2), Some(3));
        assert_eq!(div_round_i128(-5, 2), Some(-3));
        assert_eq!(div_round_i128(5, -2), Some(-3));
        assert_eq!(div_round_i128(4, 3), Some(1));
        assert_eq!(div_round_i128(1, 0), None);
    }

    /// The extremes an `i64` holds reduce without overflowing: `i64::MIN` over a negative denominator would be
    /// `2^63`, which no `i64` holds, so it saturates rather than wrapping or panicking.
    #[test]
    fn reduction_survives_the_extremes() {
        assert_eq!(reduce(i64::MIN as i128, -1), (i64::MAX, 1));
        assert_eq!(reduce(i64::MIN as i128, 1), (i64::MIN, 1));
        assert_eq!(reduce(6, -4), (-3, 2));
        assert_eq!(reduce(0, -7), (0, 1));
        assert_eq!(reduce(5, 0), (5, 1));
        assert_eq!(reduce(0, 0), (0, 1));
    }
}
