//! The numbers of a file in OpenTimelineIO's shape, as exact fractions, every step of them checked: no number a file
//! holds can make one wrap, in a build that checks or in one that does not.

use rocketfactory_core::time::FrameRate;
use rocketfactory_timeline::limits;

/// A fraction, its denominator above 0 and in lowest terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Q {
    pub(super) num: i128,
    pub(super) den: i128,
}

impl Q {
    pub(super) const ZERO: Self = Self { num: 0, den: 1 };

    pub(super) fn new(num: i128, den: i128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        let (num, den) = if den < 0 { (num.checked_neg()?, den.checked_neg()?) } else { (num, den) };
        let gcd = gcd(num, den).max(1);
        Some(Self { num: num / gcd, den: den / gcd })
    }

    /// Frames a second.
    pub(super) fn rate(rate: FrameRate) -> Self {
        Self::new(rate.num().into(), rate.den().into()).unwrap_or(Self::ZERO)
    }

    pub(super) fn plus(self, other: Self) -> Option<Self> {
        let num = self.num.checked_mul(other.den)?.checked_add(other.num.checked_mul(self.den)?)?;
        Self::new(num, self.den.checked_mul(other.den)?)
    }

    pub(super) fn minus(self, other: Self) -> Option<Self> {
        self.plus(Self { num: other.num.checked_neg()?, den: other.den })
    }

    pub(super) fn times(self, other: Self) -> Option<Self> {
        Self::new(self.num.checked_mul(other.num)?, self.den.checked_mul(other.den)?)
    }

    pub(super) fn over(self, other: Self) -> Option<Self> {
        if other.num == 0 {
            return None;
        }
        Self::new(self.num.checked_mul(other.den)?, self.den.checked_mul(other.num)?)
    }

    /// The nearest whole number of `step`s, and whether it is exactly that.
    pub(super) fn steps(self, step: Self) -> Option<(i128, bool)> {
        let it = self.over(step)?;
        let (whole, rest) = (it.num.div_euclid(it.den), it.num.rem_euclid(it.den));
        let up = rest.checked_mul(2)? >= it.den;
        Some((whole.checked_add(i128::from(up))?, rest == 0))
    }
}

/// `p/q` as the timeline crate writes a rate, held to the most a frame rate may be.
pub(super) fn fraction(text: &str) -> Option<FrameRate> {
    let (num, den) = text.split_once('/')?;
    let (num, den) = (num.parse::<i64>().ok()?, den.parse::<i64>().ok()?);
    ((1..=limits::RATE).contains(&num) && (1..=limits::RATE_DENOMINATOR).contains(&den))
        .then(|| FrameRate::new(num, den))
}

/// The fraction nearest `value` of a denominator at most `most`, by its continued fraction.
pub(super) fn nearest(value: f64, most: i128) -> Option<(i128, i128)> {
    if !value.is_finite() || value.abs() >= 2f64.powi(62) {
        return None;
    }
    let (mut x, mut h, mut k, mut h0, mut k0) = (value, 1i128, 0i128, 0i128, 1i128);
    for _ in 0..64 {
        let whole = x.floor();
        let a = whole as i128;
        let (h1, k1) = (a.checked_mul(h)?.checked_add(h0)?, a.checked_mul(k)?.checked_add(k0)?);
        if k1 > most {
            break;
        }
        (h0, k0, h, k) = (h, k, h1, k1);
        let rest = x - whole;
        if rest.abs() < 1e-12 {
            break;
        }
        x = 1.0 / rest;
    }
    (k > 0).then_some((h, k))
}

/// Whether the fraction is the float, as near as a float of it can be. A float written from a fraction is that one
/// within a step or two of its last digit; any number at all is within a millionth of a millionth of some fraction of
/// a denominator this large, so nothing looser can tell one that was a fraction from one that was not.
pub(super) fn is(value: f64, (num, den): (i128, i128)) -> bool {
    (num as f64 / den as f64 - value).abs() <= 4.0 * f64::EPSILON * value.abs()
}

/// A float as an exact fraction: itself where it is whole, else the fraction of a denominator up to a million it is.
pub(super) fn exact(value: f64) -> Option<Q> {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 2f64.powi(62) {
        return Q::new(value as i128, 1);
    }
    nearest(value, 1_000_000).filter(|&it| is(value, it)).and_then(|(num, den)| Q::new(num, den))
}

pub(super) fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    i128::try_from(a).unwrap_or(1)
}
