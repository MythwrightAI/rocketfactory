//! The whole-number arithmetic a clip's place in its source is worked out with.
//!
//! A place is the floor of a sum of fractions. Added over one denominator, a ramp's would pass 128 bits, so the sum is
//! never formed: each fraction is split into its whole part and its rest, and whether two rests pass one is a
//! comparison of fractions, which Euclid's algorithm answers with no product.

use std::cmp::Ordering;

/// The greatest common divisor of two positive numbers.
pub(crate) const fn gcd(a: i64, b: i64) -> i64 {
    let (mut a, mut b) = (a, b);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `a / b` against `c / d`, for `a` and `c` not negative and `b` and `d` positive, with no product formed.
pub(crate) fn compare(a: i128, b: i128, c: i128, d: i128) -> Ordering {
    let (mut a, mut b, mut c, mut d) = (a, b, c, d);
    let mut turned = false;
    loop {
        let whole = (a / b).cmp(&(c / d));
        let (left, right) = (a % b, c % d);
        let order = if whole != Ordering::Equal {
            whole
        } else if left == 0 || right == 0 {
            // With equal whole parts, the one with nothing left over is the lesser, or they are equal.
            left.cmp(&right)
        } else {
            // left/b against right/d is d/right against b/left: the same question, turned over.
            (a, b, c, d) = (b, left, d, right);
            turned = !turned;
            continue;
        };
        return if turned { order.reverse() } else { order };
    }
}

/// A fraction with a positive denominator, as its whole part and its rest.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Split {
    pub(crate) whole: i128,
    pub(crate) rest: i128,
    pub(crate) of: i128,
}

impl Split {
    pub(crate) const fn new(numerator: i128, denominator: i128) -> Self {
        Self { whole: numerator.div_euclid(denominator), rest: numerator.rem_euclid(denominator), of: denominator }
    }

    /// The whole part of `self + other`, and whether the sum is whole.
    pub(crate) fn plus(self, other: Self) -> (i128, bool) {
        let whole = self.whole + other.whole;
        match compare(self.rest, self.of, other.of - other.rest, other.of) {
            Ordering::Less => (whole, self.rest == 0 && other.rest == 0),
            Ordering::Equal => (whole + 1, true),
            Ordering::Greater => (whole + 1, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractions_compare_as_their_products_do() {
        for a in 0..14i128 {
            for b in 1..12i128 {
                for c in 0..14i128 {
                    for d in 1..12i128 {
                        assert_eq!(compare(a, b, c, d), (a * d).cmp(&(c * b)), "{a}/{b} against {c}/{d}");
                    }
                }
            }
        }
    }

    /// Two fractions a hair apart whose products no integer here holds.
    #[test]
    fn fractions_past_any_product_compare() {
        let big = (1i128 << 120) - 1;
        assert_eq!(compare(big - 1, big, big, big + 1), Ordering::Less);
        assert_eq!(compare(big, big + 1, big - 1, big), Ordering::Greater);
        assert_eq!(compare(big - 1, big, big - 1, big), Ordering::Equal);
    }

    #[test]
    fn a_sum_of_two_is_split_as_one_is() {
        for a in -20..20i128 {
            for b in 1..8i128 {
                for c in -20..20i128 {
                    for d in 1..8i128 {
                        let one = a * d + c * b;
                        let want = (one.div_euclid(b * d), one.rem_euclid(b * d) == 0);
                        assert_eq!(Split::new(a, b).plus(Split::new(c, d)), want, "{a}/{b} + {c}/{d}");
                    }
                }
            }
        }
    }
}
