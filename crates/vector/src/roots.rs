//! Where a polynomial crosses zero between 0 and 1.
//!
//! The derivative's crossings cut the interval into stretches on which the polynomial only climbs or only falls, so
//! each holds at most one crossing, told by the signs at its ends and closed in on by Newton's step held inside a
//! bracket. No closed formula is used: those for degree 3 need a cube root or a cosine, and lose their digits where
//! roots are close.

/// The most crossings a polynomial here has: those of degree 5.
const MOST: usize = 5;

/// Crossings found, from the least.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Roots {
    at: [f64; MOST],
    count: usize,
}

impl Roots {
    fn push(&mut self, t: f64) {
        if self.count < MOST && self.as_slice().last().is_none_or(|&last| last < t) {
            self.at[self.count] = t;
            self.count += 1;
        }
    }

    pub(crate) fn as_slice(&self) -> &[f64] {
        &self.at[..self.count]
    }
}

/// Where the polynomial `c[0] + c[1] t + c[2] t² + …`, of degree 5 at most, changes sign between 0 and 1. Where it
/// only touches zero, or is zero at 0 or 1 itself, is not given: what asks here (an extreme of a curve, its nearest point)
/// looks at a curve's ends anyway, and a touch is neither.
pub(crate) fn crossings(c: &[f64]) -> Roots {
    debug_assert!(c.len() <= MOST + 1);
    let mut stretches = Roots::default();
    for degree in 1..c.len() {
        // The derivative of `c` that has this degree.
        let down = c.len() - 1 - degree;
        let mut d = [0.0; MOST + 1];
        for (i, out) in d.iter_mut().enumerate().take(degree + 1) {
            *out = c[i + down] * ((i + 1)..=(i + down)).map(|k| k as f64).product::<f64>();
        }
        let d = &d[..=degree];
        let mut found = Roots::default();
        // Where it is exactly 0 at the end of a stretch, neither stretch beside it tells its sign there: the last place it
        // was not 0 stands for both, and what is between is one crossing or a touch.
        let mut from = (0.0, value(d, 0.0));
        for &to in stretches.as_slice().iter().chain(&[1.0]) {
            let to = (to, value(d, to));
            if to.1 == 0.0 {
                continue;
            }
            if from.1 != 0.0 && (from.1 < 0.0) != (to.1 < 0.0) {
                found.push(closed_in(d, from.0, to.0, from.1 < 0.0));
            }
            from = to;
        }
        stretches = found;
    }
    stretches
}

/// The polynomial at `t`, by Horner's rule.
fn value(c: &[f64], t: f64) -> f64 {
    c.iter().rev().fold(0.0, |sum, &k| sum * t + k)
}

/// The crossing between `a` and `b`, where the polynomial only climbs (`climbs`) or only falls.
fn closed_in(c: &[f64], mut a: f64, mut b: f64, climbs: bool) -> f64 {
    let mut t = 0.5 * (a + b);
    for _ in 0..80 {
        let (mut f, mut slope) = (0.0, 0.0);
        for &k in c.iter().rev() {
            slope = slope * t + f;
            f = f * t + k;
        }
        if f == 0.0 {
            return t;
        }
        if (f < 0.0) == climbs {
            a = t;
        } else {
            b = t;
        }
        let newton = t - f / slope;
        let next = if newton > a && newton < b { newton } else { 0.5 * (a + b) };
        if next == t || b - a <= f64::EPSILON * b {
            return next;
        }
        t = next;
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The coefficients of the product of `(t - root)` for each of `roots`, times `by`.
    fn of(roots: &[f64], by: f64) -> Vec<f64> {
        roots.iter().fold(vec![by], |c, root| {
            let mut out = vec![0.0; c.len() + 1];
            for (i, k) in c.iter().enumerate() {
                out[i + 1] += k;
                out[i] -= k * root;
            }
            out
        })
    }

    #[test]
    fn crossings_that_fall_together_are_one_whichever_way_it_runs() {
        // Parts of powers of two, so every coefficient is exact. (That none is lost to rounding at the end of a stretch is
        // held by the nearest point's tests, where it happens.)
        for by in [1.0, -1.0, 8.0] {
            for at in [0.25, 0.5, 0.75] {
                for times in [1, 3, 5] {
                    let found = crossings(&of(&vec![at; times], by));
                    assert_eq!(found.as_slice().len(), 1, "{times} of {at}, by {by}");
                    assert!((found.as_slice()[0] - at).abs() < 1e-3);
                }
                // One it only touches is none; and past a touch, which rounding may make two, one is still found.
                assert_eq!(crossings(&of(&[at, at], by)).as_slice(), [] as [f64; 0]);
                let beyond = crossings(&of(&[at, at, 0.9], by));
                assert!(beyond.as_slice().last().is_some_and(|t| (t - 0.9).abs() < 1e-9));
            }
            let three = crossings(&of(&[0.125, 0.5, 0.875], by));
            assert_eq!(three.as_slice().len(), 3);
            // At the ends themselves none is given: what asks looks there anyway.
            assert_eq!(crossings(&of(&[0.0, 1.0], by)).as_slice(), [] as [f64; 0]);
        }
    }
}
