//! How long a contour is, and where along it a distance falls.
//!
//! A curve's length is the integral of its speed, by Gauss and Legendre's rule of 8 points over the whole and over each
//! half. Where the two differ by more than the share of the tolerance, each half is measured the same way: a smooth
//! curve takes one or two steps, and one with a cusp is cut only around it.
//!
//! The work is bounded twice. No stretch is measured finer than f64 tells a length of the curve's size apart
//! ([`FINEST`]): below that the halves never agree, however often they are halved. And a curve is cut into no more than
//! [`MOST_PIECES`] pieces, past which its length is refused.

use crate::flatten::checked;
use crate::{Contour, Curve, PathError, Point};

/// The rule's points and weights for -1 to 1, half of them: the rest are their mirror.
const RULE: [(f64, f64); 4] = [
    (0.183_434_642_495_649_8, 0.362_683_783_378_362),
    (0.525_532_409_916_329, 0.313_706_645_877_887_3),
    (0.796_666_477_413_626_7, 0.222_381_034_453_374_48),
    (0.960_289_856_497_536_3, 0.101_228_536_290_376_26),
];

/// How many times a stretch is halved at most: past it what is left is far below a rounding of the whole.
const DEEPEST: u32 = 40;

/// The finest a length is measured, in lengths of the curve's control points joined: some forty roundings of it.
const FINEST: f64 = 1e-14;

/// The most pieces one curve is cut into: those tried, one nearly a cusp among them, take some thirty at the finest.
const MOST_PIECES: u32 = 1 << 12;

/// A contour with its length worked out, to ask for places along it.
#[derive(Clone, Debug)]
pub struct Measured {
    curves: Vec<Curve>,
    /// The length from the contour's start to the end of each curve.
    ends: Vec<f64>,
    start: Point,
    /// What each curve's length may be out by.
    share: f64,
}

/// A place on a contour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Which of the contour's curves ([`Contour::curves`]): its segment of the same number, or the line that closes it.
    pub segment: usize,
    /// Where on that curve, 0 to 1.
    pub t: f64,
    /// The point there.
    pub point: Point,
    /// The way the contour runs there, a step of length 1, or `None` on a contour that is one point.
    pub direction: Option<Point>,
}

impl Contour {
    /// The contour measured, the line that closes it counted where it is closed: its length within `tolerance`, or
    /// within 1e-14 of its curves' sizes where that is more, which is as fine as f64 tells them.
    ///
    /// # Errors
    ///
    /// [`PathError::Tolerance`] for one that is not a finite number above 0, and [`PathError::TooManyPieces`] for a curve
    /// that takes more than 4,096 pieces to measure so finely.
    pub fn measure(&self, tolerance: f64) -> Result<Measured, PathError> {
        let tolerance = checked(tolerance)?;
        let curves: Vec<Curve> = self.curves().collect();
        let share = tolerance / curves.len().max(1) as f64;
        let mut length = 0.0;
        let mut ends = Vec::with_capacity(curves.len());
        for curve in &curves {
            let mut pieces = MOST_PIECES;
            length += curve.length(0.0, 1.0, share, &mut pieces);
            if pieces == 0 {
                return Err(PathError::TooManyPieces { most: MOST_PIECES });
            }
            ends.push(length);
        }
        Ok(Measured { curves, ends, start: self.start(), share })
    }
}

impl Measured {
    /// The contour's length.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.ends.last().copied().unwrap_or(0.0)
    }

    /// The place `distance` along the contour from its start, held to its ends: less than 0 is its start, more than
    /// its length its end. It is found within the tolerance the contour was measured with, or as near as that many
    /// pieces tell.
    #[must_use]
    pub fn at(&self, distance: f64) -> Place {
        // The first curve that reaches as far; one of no length is passed over. A distance that is no number is 0.
        let distance = if distance > 0.0 { distance.min(self.length()) } else { 0.0 };
        let next = self.ends.partition_point(|&end| end <= distance);
        // At the end itself it is the curve that came there, not one of no length after it, which has no direction.
        let segment = if next < self.ends.len() { next } else { self.ends.partition_point(|&end| end < distance) };
        let Some(curve) = self.curves.get(segment) else {
            return Place { segment: 0, t: 0.0, point: self.start, direction: None };
        };
        let before = if segment == 0 { 0.0 } else { self.ends[segment - 1] };
        let t = curve.at_length(distance - before, self.ends[segment] - before, self.share);
        Place { segment, t, point: curve.at(t), direction: curve.direction(t) }
    }
}

impl Curve {
    /// The length of its part from `t0` to `t1`, within `tolerance` or [`FINEST`] of its size, cut into as many `pieces`
    /// as are to spare: where none are left after it, it is the length as near as they told.
    pub(crate) fn length(&self, t0: f64, t1: f64, tolerance: f64, pieces: &mut u32) -> f64 {
        match self {
            Self::Line([a, b]) => a.distance(*b) * (t1 - t0),
            _ => self.halved(t0, t1, self.rule(t0, t1), tolerance.max(self.finest()), 0, pieces),
        }
    }

    /// As fine as its length is told.
    fn finest(&self) -> f64 {
        self.points().windows(2).map(|pair| pair[0].distance(pair[1])).sum::<f64>() * FINEST
    }

    fn halved(&self, t0: f64, t1: f64, whole: f64, tolerance: f64, deep: u32, pieces: &mut u32) -> f64 {
        *pieces = pieces.saturating_sub(1);
        let middle = 0.5 * (t0 + t1);
        let (a, b) = (self.rule(t0, middle), self.rule(middle, t1));
        let off = (a + b - whole).abs();
        if off <= tolerance || deep == DEEPEST || *pieces == 0 {
            return a + b;
        }
        let half = tolerance / 2.0;
        self.halved(t0, middle, a, half, deep + 1, pieces) + self.halved(middle, t1, b, half, deep + 1, pieces)
    }

    /// The speed summed by the rule over `t0` to `t1`.
    fn rule(&self, t0: f64, t1: f64) -> f64 {
        let (middle, half) = (0.5 * (t0 + t1), 0.5 * (t1 - t0));
        let pair = |&(x, weight): &(f64, f64)| {
            let near = self.velocity(middle - half * x).length();
            weight * (near + self.velocity(middle + half * x).length())
        };
        half * RULE.iter().map(pair).sum::<f64>()
    }

    /// The `t` where the curve, `length` long, has run `distance`: Newton's step, whose slope is the speed, held inside
    /// a bracket.
    fn at_length(&self, distance: f64, length: f64, tolerance: f64) -> f64 {
        if distance <= 0.0 {
            return 0.0;
        }
        if distance >= length {
            return 1.0;
        }
        if let Self::Line(_) = self {
            return distance / length;
        }
        // The bracket's ends, and the length run at the nearer one.
        let (mut low, mut high, mut run) = (0.0, 1.0, 0.0);
        let mut t = distance / length;
        for _ in 0..60 {
            let here = run + self.length(low, t, tolerance / 4.0, &mut { MOST_PIECES });
            let off = here - distance;
            if off.abs() <= tolerance / 4.0 {
                break;
            }
            if off < 0.0 {
                (low, run) = (t, here);
            } else {
                high = t;
            }
            let newton = t - off / self.velocity(t).length();
            let next = if newton > low && newton < high { newton } else { 0.5 * (low + high) };
            if next == t {
                break;
            }
            t = next;
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_stops_at_the_pieces_it_may_take() {
        let p = Point::new;
        // Nearly a cusp. It takes 27 pieces: given fewer it stops, saying that none are left, and is near all the same.
        let curve = Curve::Cubic([p(0.0, 0.0), p(103.0, 100.0), p(-7.0, 99.0), p(100.0, 0.3)]);
        let length = |mut pieces: u32| (curve.length(0.0, 1.0, 1e-300, &mut pieces), pieces);
        let (whole, left) = length(MOST_PIECES);
        assert!((10..100).contains(&(MOST_PIECES - left)), "{} pieces", MOST_PIECES - left);
        let (cut, left) = length(10);
        assert_eq!(left, 0);
        assert!((cut - whole).abs() < 1.0, "{cut} for {whole}");
    }
}
