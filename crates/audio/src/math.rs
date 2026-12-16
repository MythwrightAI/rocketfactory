//! Arithmetic that gives the same bits natively and in WebAssembly.
//!
//! The standard library's `sin`, `exp` and `log10` call the platform's mathematics library, which may differ in the
//! last bit between a native build and a WebAssembly one. A meter whose reading differs by a bit between the two is
//! not a thing a test can hold to one figure. So the functions here are made from `+`, `-`, `*`, `/` and exact steps
//! on a number's bits alone, each of which IEEE 754 defines to the bit, and no fused multiply-add. Each is held to the
//! standard library's within two units in the last place by the crate's tests, on grids of inputs.
//!
//! They are for the engine's own use (filter coefficients, levels in decibels, loudness), on finite inputs; a NaN
//! gives a NaN, and each says what it does with an infinity.

use std::f64::consts::{LN_2, LOG2_10, LOG2_E, LOG10_2, LOG10_E, PI};

/// What `π` leaves out of the nearest double: `π = PI + PI_LO` to about 107 bits.
const PI_LO: f64 = 1.224_646_799_147_353_2e-16;
/// What `log2(10)` leaves out of the nearest double.
const LOG2_10_LO: f64 = 1.661_617_516_973_592e-16;
/// What `ln 2` leaves out of the nearest double.
const LN_2_LO: f64 = 2.319_046_813_846_299_6e-17;

/// `x` split into a high half of 26 bits and the rest (Veltkamp), so that a product of two highs is exact.
fn split(x: f64) -> (f64, f64) {
    const SPLITTER: f64 = 134_217_729.0; // 2^27 + 1
    let t = SPLITTER * x;
    let hi = t - (t - x);
    (hi, x - hi)
}

/// `a × b` as two numbers whose sum it is exactly, the second the product's rounding error (Dekker), with no fused
/// multiply-add. For `|a × b|` below 2^996, where the split cannot overflow.
pub(crate) fn two_product(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let (ah, al) = split(a);
    let (bh, bl) = split(b);
    let e = ((ah * bh - p) + ah * bl + al * bh) + al * bl;
    (p, e)
}

/// `2^n` for a whole `n` from -1022 to 1023, made from its bits.
fn power_of_two(n: i64) -> f64 {
    f64::from_bits(((n + 1023) as u64) << 52)
}

/// `(e^y - 1) / y` for `|y|` at most 0.35, by the series of `e^y` to the 15th power: what is left out is below 2^-62.
fn expm1_over(y: f64) -> f64 {
    let mut sum = 0.0;
    let mut k = 15.0;
    // Σ y^(k-1)/k!, by Horner: each step divides by one more k.
    while k >= 1.0 {
        sum = 1.0 + sum * y / (k + 1.0);
        k -= 1.0;
    }
    sum
}

/// `2^(hi + lo)`, where `lo` is far below one unit of `hi`'s last place.
fn exp2_parts(hi: f64, lo: f64) -> f64 {
    if hi.is_nan() || lo.is_nan() {
        return f64::NAN;
    }
    if hi >= 1024.0 {
        return f64::INFINITY;
    }
    if hi < -1080.0 {
        return 0.0;
    }
    let n = hi.round_ties_even();
    // Exact: `hi` and `n` are within a half of each other.
    let f = (hi - n) + lo;
    // y = f × ln 2, as y + e; |y| ≤ 0.35.
    let (y, e) = two_product(f, LN_2);
    let e = e + f * LN_2_LO;
    // e^(y + e) = 1 + (y + e) + ...: the 1 added last, so its rounding is the only large one.
    let m = 1.0 + (y * expm1_over(y) + e * (1.0 + y));
    let n = n as i64;
    if n > 1023 {
        m * power_of_two(1023) * 2.0
    } else if n >= -1022 {
        m * power_of_two(n)
    } else {
        // Below the normal numbers: two steps, the second rounding into the subnormals.
        m * power_of_two(n + 600) * power_of_two(-600)
    }
}

/// `2^x`. Infinity from 2^1024, nothing below the least subnormal.
#[must_use]
pub fn exp2(x: f64) -> f64 {
    exp2_parts(x, 0.0)
}

/// `10^x`, with `x × log2(10)` kept to about a hundred bits, so that the answer keeps its last place for any `x` a
/// level in decibels can be. Infinity past 10^308, nothing below 10^-324.
#[must_use]
pub fn pow10(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x.abs() > 400.0 {
        return if x > 0.0 { f64::INFINITY } else { 0.0 };
    }
    let (p, e) = two_product(x, LOG2_10);
    exp2_parts(p, e + x * LOG2_10_LO)
}

/// A gain in decibels as a factor: `10^(db/20)`.
#[must_use]
pub fn db_to_gain(db: f64) -> f64 {
    pow10(db / 20.0)
}

/// What `log2(e)`, `log10(e)` and `log10(2)` leave out of their nearest doubles.
const LOG2_E_LO: f64 = 2.035_527_374_093_103_3e-17;
const LOG10_E_LO: f64 = 1.098_319_650_216_765e-17;
const LOG10_2_LO: f64 = -2.803_728_127_785_170_4e-18;

/// `a + b` as two numbers whose sum it is exactly (Knuth's two-sum).
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    (s, (a - (s - bb)) + (b - bb))
}

/// `ln(x)` as its exponent `e` and `ln` of a mantissa `m` in (0.707, 1.414] as two numbers, so that
/// `ln(x) = e × ln 2 + hi + lo` to about a hundred bits. `None` for a number that is not positive and finite.
fn log_parts(x: f64) -> Option<(f64, f64, f64)> {
    if x.is_nan() || x <= 0.0 || x.is_infinite() {
        return None;
    }
    let (x, shift) = if x < f64::MIN_POSITIVE { (x * power_of_two(54), 54) } else { (x, 0) };
    let bits = x.to_bits();
    let mut e = ((bits >> 52) & 0x7ff) as i64 - 1023 - shift;
    let mut m = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | (1023 << 52));
    if m > std::f64::consts::SQRT_2 {
        // Exact: halving a normal number.
        m *= 0.5;
        e += 1;
    }
    // ln m = 2 atanh(s), s = f/(2 + f), f = m - 1, which is exact. s is kept as s + s_lo: the denominator's rounding
    // and the quotient's are each taken back.
    let f = m - 1.0;
    let d = 2.0 + f;
    let d_lo = (2.0 - d) + f;
    let s = f / d;
    let (p, p_lo) = two_product(s, d);
    let s_lo = (((f - p) - p_lo) - s * d_lo) / d;
    // |s| ≤ 0.172; the series to s^25 leaves out less than 2^-62 of it.
    let s2 = s * s;
    let mut sum = 0.0;
    let mut k = 12.0;
    while k >= 1.0 {
        sum = sum * s2 + 1.0 / (2.0 * k + 1.0);
        k -= 1.0;
    }
    Some((e as f64, 2.0 * s, 2.0 * s_lo + 2.0 * s * (s2 * sum)))
}

/// `log2(x)`. Minus infinity for zero, NaN below it, infinity for infinity.
#[must_use]
pub fn log2(x: f64) -> f64 {
    let Some((e, hi, lo)) = log_parts(x) else { return edge_of_log(x) };
    let (p, p_lo) = two_product(hi, LOG2_E);
    let low = p_lo + lo * LOG2_E + hi * LOG2_E_LO;
    let (sum, sum_lo) = two_sum(e, p);
    sum + (sum_lo + low)
}

/// `log10(x)`, the same at the edges as [`log2`].
#[must_use]
pub fn log10(x: f64) -> f64 {
    let Some((e, hi, lo)) = log_parts(x) else { return edge_of_log(x) };
    let (a, a_lo) = two_product(e, LOG10_2);
    let (b, b_lo) = two_product(hi, LOG10_E);
    let low = a_lo + e * LOG10_2_LO + b_lo + lo * LOG10_E + hi * LOG10_E_LO;
    let (sum, sum_lo) = two_sum(a, b);
    sum + (sum_lo + low)
}

fn edge_of_log(x: f64) -> f64 {
    if x == 0.0 {
        f64::NEG_INFINITY
    } else if x == f64::INFINITY {
        f64::INFINITY
    } else {
        f64::NAN
    }
}

/// `x^y` for a positive `x`, as `2^(y × log2 x)`: for the exponents of filter design, which need no last place.
#[must_use]
pub fn powf(x: f64, y: f64) -> f64 {
    exp2(y * log2(x))
}

/// `π × r` as two numbers whose sum it is to about a hundred bits.
fn times_pi(r: f64) -> (f64, f64) {
    let (p, e) = two_product(r, PI);
    let lo = e + r * PI_LO;
    let y = p + lo;
    (y, lo - (y - p))
}

/// `sin(y + t)` for `|y|` at most π/4 and `t` far below `y`'s last place.
fn sin_kernel(y: f64, t: f64) -> f64 {
    let y2 = y * y;
    // sin y = y (1 - y²/(2·3) (1 - y²/(4·5) (...))) = y + y × rest, to y^27: what is left out is below 2^-62.
    let rest = -y2 / 6.0 * sum_after_first(y2);
    y + (y * rest + t * (1.0 - 0.5 * y2))
}

/// `1 - y²/(4·5) (1 - y²/(6·7) (...))`, the series of `sin y / y` past its first two terms over `-y²/6`.
fn sum_after_first(y2: f64) -> f64 {
    let mut sum = 1.0;
    let mut k = 13.0;
    while k >= 2.0 {
        sum = 1.0 - sum * y2 / ((2.0 * k) * (2.0 * k + 1.0));
        k -= 1.0;
    }
    sum
}

/// `cos(y + t)` for `|y|` at most π/4 and `t` far below `y`'s last place.
fn cos_kernel(y: f64, t: f64) -> f64 {
    let y2 = y * y;
    // cos y = 1 - y²/2 (1 - y²/(3·4) (1 - y²/(5·6) (...))), to y^28.
    let mut sum = 1.0;
    let mut k = 14.0;
    while k >= 2.0 {
        sum = 1.0 - sum * y2 / ((2.0 * k - 1.0) * (2.0 * k));
        k -= 1.0;
    }
    let w = 0.5 * y2;
    let one_less = 1.0 - w;
    // What `1 - w` lost, the rest of the series (-w × (sum - 1)), and -t sin y, added after.
    one_less + (((1.0 - one_less) - w) + (w * (1.0 - sum) - y * t))
}

/// `x` taken to `r` in [-1, 1] with `x = r + 2k`, exactly; `None` from 2^52, where every number is whole.
fn reduce_two(x: f64) -> Option<f64> {
    if x.abs() >= 4_503_599_627_370_496.0 {
        return None;
    }
    // Each step is exact: a half, a whole number, twice it, and the difference of two numbers within one of each other.
    Some(x - 2.0 * (x * 0.5).round_ties_even())
}

/// `sin(π r)` for `r` in [0, 1/2].
fn sin_pi_half(r: f64) -> f64 {
    if r <= 0.25 {
        let (y, t) = times_pi(r);
        sin_kernel(y, t)
    } else {
        // Exact: `0.5 - r` for `r` in [1/4, 1/2].
        let (y, t) = times_pi(0.5 - r);
        cos_kernel(y, t)
    }
}

/// `cos(π r)` for `r` in [0, 1/2].
fn cos_pi_half(r: f64) -> f64 {
    if r <= 0.25 {
        let (y, t) = times_pi(r);
        cos_kernel(y, t)
    } else {
        let (y, t) = times_pi(0.5 - r);
        sin_kernel(y, t)
    }
}

/// `sin(π x)`, exact at every whole and half `x`. NaN for an infinity.
#[must_use]
pub fn sin_pi(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let Some(r) = reduce_two(x) else { return 0.0 * x.signum() };
    let (sign, a) = if r < 0.0 { (-1.0, -r) } else { (1.0, r) };
    // sin(π a) = sin(π (1 - a)); `1 - a` is exact for `a` in [1/2, 1].
    let a = if a > 0.5 { 1.0 - a } else { a };
    sign * sin_pi_half(a)
}

/// `cos(π x)`, exact at every whole and half `x`. NaN for an infinity.
#[must_use]
pub fn cos_pi(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let Some(r) = reduce_two(x) else {
        let half = x * 0.5;
        return if half == half.round_ties_even() { 1.0 } else { -1.0 };
    };
    let a = r.abs();
    if a > 0.5 { -cos_pi_half(1.0 - a) } else { cos_pi_half(a) }
}

/// `tan(π x)`.
#[must_use]
pub fn tan_pi(x: f64) -> f64 {
    sin_pi(x) / cos_pi(x)
}

/// `sin(π x) / (π x)`, one at zero.
#[must_use]
pub fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let (y, t) = times_pi(x);
    sin_pi(x) / (y + t)
}

/// The modified Bessel function of the first kind and order zero, `I0(x)`, by its series, for a Kaiser window. Every
/// term is positive, so nothing cancels; it stops when a term no longer changes the sum.
#[must_use]
pub fn bessel_i0(x: f64) -> f64 {
    let q = 0.25 * x * x;
    let (mut term, mut sum, mut k) = (1.0, 1.0, 1.0);
    while k < 500.0 {
        term *= q / (k * k);
        let next = sum + term;
        if next == sum {
            break;
        }
        sum = next;
        k += 1.0;
    }
    sum
}
