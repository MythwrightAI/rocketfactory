//! The grid a boolean is solved on, and the questions asked of it, each answered exactly.
//!
//! The decision on vector's shape says why. The numbers: grid numbers are at most 2^40 each way, so a difference of two
//! takes 41 bits, a product of two differences 82 and the difference of two products 83. No product is made in 64 bits.
//! A sign is taken in f64, which holds the differences themselves exactly, where the answer is further from 0 than the
//! rounding can have moved it, and in i128 elsewhere.

use crate::{Bounds, Point};

/// The furthest a drawing reaches on the grid from its origin. What is made of it may be a few steps past that: the
/// products below have the room.
pub(crate) const MOST: f64 = 1_099_511_627_776.0;

/// How many grid steps the tolerance is, at least.
const STEPS: f64 = 256.0;

/// The grid: its step, a power of two, and its origin, a whole number of steps from the plane's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    pub(crate) step: f64,
    origin: Point,
}

/// A point of the grid, in steps from its origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Spot {
    pub(crate) x: i64,
    pub(crate) y: i64,
}

impl Grid {
    /// The grid for a drawing that reaches `bounds`, followed within `tolerance`: the power of two at or below 1/256 of
    /// it, doubled until the drawing's numbers fit.
    pub(crate) fn new(bounds: Bounds, tolerance: f64) -> Self {
        // The power of two at or below a number above 0 is its exponent alone. Below the least normal number it is that.
        let floor = f64::from_bits((tolerance / STEPS).max(f64::MIN_POSITIVE).to_bits() & 0x7ff0_0000_0000_0000);
        // Half the drawing must fit; and the numbers must be those f64 tells apart, which a step below 2^-52 of the furthest coordinate would not be.
        let half = 0.5 * bounds.width().max(bounds.height());
        let far = [bounds.least.x, bounds.least.y, bounds.most.x, bounds.most.y].map(f64::abs);
        let far = far.into_iter().fold(0.0, f64::max);
        let mut step = floor;
        while half / step > MOST || far / step > 4_503_599_627_370_496.0 {
            step *= 2.0;
        }
        let middle = bounds.least.lerp(bounds.most, 0.5);
        Self { step, origin: Point::new((middle.x / step).round(), (middle.y / step).round()) }
    }

    /// The spot nearest `point`. Dividing by a power of two is exact, so the only rounding is to the spot.
    pub(crate) fn spot(&self, point: Point) -> Spot {
        Spot {
            x: ((point.x / self.step).round() - self.origin.x) as i64,
            y: ((point.y / self.step).round() - self.origin.y) as i64,
        }
    }

    /// The point a spot stands for.
    pub(crate) fn point(&self, spot: Spot) -> Point {
        Point::new((spot.x as f64 + self.origin.x) * self.step, (spot.y as f64 + self.origin.y) * self.step)
    }
}

impl Spot {
    fn from(self, other: Self) -> (i64, i64) {
        (self.x - other.x, self.y - other.y)
    }

    /// The spot as a point in steps: exact, since every grid number is one f64 holds.
    pub(crate) const fn in_steps(self) -> Point {
        Point::new(self.x as f64, self.y as f64)
    }
}

/// The sign of `a.x b.y - a.y b.x`: 1 where `b` turns from `a` from x toward y, -1 the other way, 0 in line.
fn turn(a: (i64, i64), b: (i64, i64)) -> i32 {
    let (p, q) = (a.0 as f64 * b.1 as f64, a.1 as f64 * b.0 as f64);
    // Each product is within 2^-53 of itself, and their difference of itself: 4 times that of the two together holds all.
    let off = (p.abs() + q.abs()) * (4.0 * f64::EPSILON);
    let cross = p - q;
    if cross > off {
        1
    } else if cross < -off {
        -1
    } else {
        (i128::from(a.0) * i128::from(b.1)).cmp(&(i128::from(a.1) * i128::from(b.0))) as i32
    }
}

/// On which side of the line from `a` to `b` the spot `c` is: 1 where the line turns toward it from x toward y.
pub(crate) fn side(a: Spot, b: Spot, c: Spot) -> i32 {
    turn(b.from(a), c.from(a))
}

/// The spot nearest where the line from `a` to `b` crosses that from `c` to `d`, where each passes from one side of the
/// other to the other side; `None` where they do not, though an end of one may lie on the other.
pub(crate) fn crossing(a: Spot, b: Spot, c: Spot, d: Spot) -> Option<Spot> {
    if side(a, b, c) * side(a, b, d) >= 0 || side(c, d, a) * side(c, d, b) >= 0 {
        return None;
    }
    let cross = |u: (i64, i64), v: (i64, i64)| i128::from(u.0) * i128::from(v.1) - i128::from(u.1) * i128::from(v.0);
    let (along, other) = (b.from(a), d.from(c));
    let (mut part, mut whole) = (cross(c.from(a), other), cross(along, other));
    if whole < 0 {
        (part, whole) = (-part, -whole);
    }
    // a + along · part / whole, to the nearest whole number, a half upward. `part` is under `whole`, 83 bits, and `along`
    // 41, so twice their product and `whole` again take 126.
    let nearest = |from: i64, by: i64| from + (2 * i128::from(by) * part + whole).div_euclid(2 * whole) as i64;
    Some(Spot { x: nearest(a.x, along.0), y: nearest(a.y, along.1) })
}

/// An end of a stretch of a line, as a fraction of it, and whether the stretch holds it.
#[derive(Clone, Copy)]
struct End {
    part: i128,
    /// Above 0.
    whole: i128,
    held: bool,
}

/// Whether the line from `a` to `b` passes through the square of `spot`: from half a step before it each way, held, to
/// half a step past it, not held, so every point of the plane is in one spot's square. What is nearest a spot by
/// [`crossing`]'s rounding is in its square.
pub(crate) fn passes(a: Spot, b: Spot, spot: Spot) -> bool {
    if spot == a || spot == b {
        return true;
    }
    let (along, to) = (b.from(a), spot.from(a));
    let (dx, dy) = (along.0 as f64, along.1 as f64);
    // Most spots asked about are further off than the square's corner: no exact question is asked of them.
    let (p, q) = (dx * to.1 as f64, dy * to.0 as f64);
    let reach = 0.5 * (dx.abs() + dy.abs());
    if (p - q).abs() > reach + (p.abs() + q.abs() + reach) * (4.0 * f64::EPSILON) {
        return false;
    }
    let mut from = End { part: 0, whole: 1, held: true };
    let mut till = End { part: 1, whole: 1, held: true };
    for (by, to) in [(along.0, to.0), (along.1, to.1)] {
        // Where the line is at from `to` - 1/2, held, to `to` + 1/2, not held: both doubled.
        let (near, far) = (2 * i128::from(to) - 1, 2 * i128::from(to) + 1);
        if by == 0 {
            if to != 0 {
                return false;
            }
            continue;
        }
        let whole = 2 * i128::from(by.abs());
        let (enters, leaves) = if by > 0 {
            (End { part: near, whole, held: true }, End { part: far, whole, held: false })
        } else {
            (End { part: -far, whole, held: false }, End { part: -near, whole, held: true })
        };
        if later(&enters, &from) {
            from = enters;
        }
        if later(&till, &leaves) {
            till = leaves;
        }
    }
    let (first, last) = (from.part * till.whole, till.part * from.whole);
    first < last || (first == last && from.held && till.held)
}

/// Whether `a` is further along than `b`; where they are one place, whether `a` is the one not held: the stretch two of
/// them leave holds a place only where both do.
fn later(a: &End, b: &End) -> bool {
    let (x, y) = (a.part * b.whole, b.part * a.whole);
    x > y || (x == y && !a.held && b.held)
}

/// Whether the lines from `a` to `b` and from `c` to `d` lie along one another, for more than a spot.
pub(crate) fn lie_together(a: Spot, b: Spot, c: Spot, d: Spot) -> bool {
    if side(a, b, c) != 0 || side(a, b, d) != 0 {
        return false;
    }
    let (whole, c, d) = (along(a, b, b), along(a, b, c), along(a, b, d));
    c.min(d).max(0) < c.max(d).min(whole)
}

/// How far along the line from `a` to `b` a spot it passes stands, as a whole number that grows along it.
pub(crate) fn along(a: Spot, b: Spot, spot: Spot) -> i128 {
    let (d, to) = (b.from(a), spot.from(a));
    i128::from(d.0) * i128::from(to.0) + i128::from(d.1) * i128::from(to.1)
}

/// The order of two ways out of `from`, to `a` and to `b`, by angle from the way to the left, held, round through y up
/// (toward less y), right, and down.
pub(crate) fn by_angle(from: Spot, a: Spot, b: Spot) -> std::cmp::Ordering {
    let (a, b) = (a.from(from), b.from(from));
    // The first half: straight left, and everything above.
    let late = |d: (i64, i64)| d.1 > 0 || (d.1 == 0 && d.0 > 0);
    late(a).cmp(&late(b)).then_with(|| 0.cmp(&turn(a, b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn s(x: i64, y: i64) -> Spot {
        Spot { x, y }
    }

    /// Whole numbers at random, up to `most` each way.
    fn spots(seed: u64, most: i64) -> impl FnMut() -> Spot {
        let mut state = seed;
        let mut next = move || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 20) as i64 % (2 * most + 1) - most
        };
        move || Spot { x: next(), y: next() }
    }

    #[test]
    fn the_step_is_a_power_of_two_that_fits() {
        let drawing = |reach: f64| Bounds { least: Point::new(-reach, 0.0), most: Point::new(reach, 1.0) };
        let step = |reach: f64, tolerance: f64| Grid::new(drawing(reach), tolerance).step;
        assert_eq!(step(100.0, 1.0 / 64.0), 2f64.powi(-14));
        assert_eq!(step(100.0, 0.02), 2f64.powi(-14), "the power below 1/256 of it");
        // At that step a drawing may reach 2^26 from its middle, and one past it gets a coarser step, never a number that
        // wraps.
        assert_eq!(step(2f64.powi(26), 1.0 / 64.0), 2f64.powi(-14));
        assert_eq!(step(2f64.powi(26) + 1.0, 1.0 / 64.0), 2f64.powi(-13));
        assert_eq!(step(crate::MOST_COORDINATE, 1.0 / 64.0), 2f64.powi(-8));
        assert!(step(1.0, 1e-300) > 0.0, "however fine it is asked");
        let grid = Grid::new(drawing(crate::MOST_COORDINATE), 1e-300);
        for x in [-crate::MOST_COORDINATE, crate::MOST_COORDINATE] {
            assert!((grid.spot(Point::new(x, 0.0)).x as f64).abs() <= MOST + 1.0);
        }
    }

    #[test]
    fn a_spot_and_its_point_are_one() {
        let grid = Grid::new(Bounds { least: Point::new(1e6, -3e6), most: Point::new(1e6 + 900.0, -3e6 + 40.0) }, 0.01);
        let mut next = spots(1, 10_000_000);
        for _ in 0..1_000 {
            let spot = next();
            assert_eq!(grid.spot(grid.point(spot)), spot);
        }
        let point = Point::new(1e6 + 123.456_789, -3e6 + 7.654_321);
        assert!(grid.point(grid.spot(point)).distance(point) <= grid.step, "and the nearest is near");
    }

    #[test]
    fn sides_are_exact_where_f64_is_not() {
        // Three spots a hair from one line, 2^41 apart: in f64 the products agree to their last bit and more.
        let m = 1i64 << 40;
        assert_eq!(side(s(-m, -m + 1), s(m, m - 1), s(0, 0)), 0);
        assert_eq!(side(s(-m, -m + 1), s(m, m), s(0, 0)), -1);
        assert_eq!(side(s(-m, -m), s(m, m - 1), s(0, 0)), 1);
        let exact = |a: Spot, b: Spot, c: Spot| {
            let (u, v) = ((b.x - a.x, b.y - a.y), (c.x - a.x, c.y - a.y));
            (i128::from(u.0) * i128::from(v.1) - i128::from(u.1) * i128::from(v.0)).signum() as i32
        };
        for most in [3, 1_000, m] {
            let mut next = spots(2, most);
            for _ in 0..20_000 {
                let (a, b, c) = (next(), next(), next());
                assert_eq!(side(a, b, c), exact(a, b, c));
                // And c moved by the least there is from the line's middle.
                let middle = s((a.x + b.x) / 2 + c.x.signum(), (a.y + b.y) / 2);
                assert_eq!(side(a, b, middle), exact(a, b, middle));
            }
        }
    }

    #[test]
    fn a_crossing_is_the_spot_nearest_it() {
        assert_eq!(crossing(s(0, 0), s(4, 4), s(0, 4), s(4, 0)), Some(s(2, 2)));
        assert_eq!(crossing(s(0, 0), s(3, 3), s(0, 3), s(3, 0)), Some(s(2, 2)), "a half goes up");
        assert_eq!(crossing(s(0, 0), s(4, 4), s(2, 2), s(4, 0)), None, "an end on the other does not cross it");
        assert_eq!(crossing(s(0, 0), s(4, 0), s(1, 0), s(9, 0)), None, "nor does a line along it");
        for most in [40, 1 << 40] {
            let (mut next, mut met) = (spots(3, most), 0);
            for _ in 0..5_000 {
                let (a, b, c, d) = (next(), next(), next(), next());
                let Some(at) = crossing(a, b, c, d) else { continue };
                met += 1;
                assert!(passes(a, b, at) && passes(c, d, at), "its square is on both lines");
                assert_eq!(crossing(c, d, b, a), Some(at), "whichever is asked first, and either way round");
            }
            assert!(met > 500, "{met}");
        }
    }

    #[test]
    fn lines_lie_together_where_they_share_more_than_a_spot() {
        let (a, b) = (s(0, 0), s(6, 3));
        for (c, d, together) in [
            (s(2, 1), s(4, 2), true),
            (s(4, 2), s(-2, -1), true),
            (s(6, 3), s(0, 0), true),
            (s(-2, -1), s(8, 4), true),
            (s(6, 3), s(8, 4), false),
            (s(-4, -2), s(-2, -1), false),
            (s(2, 1), s(4, 3), false),
            (s(0, 1), s(6, 4), false),
        ] {
            assert_eq!(lie_together(a, b, c, d), together, "{c:?} to {d:?}");
            assert_eq!(lie_together(c, d, b, a), together, "whichever is asked first");
        }
    }

    #[test]
    fn every_place_a_line_passes_is_in_one_square() {
        // Against walking the line in small steps, each place's square told by rounding.
        let mut next = spots(4, 9);
        for _ in 0..400 {
            let (a, b) = (next(), next());
            let mut walked = std::collections::BTreeSet::new();
            for i in 0..=2_520i64 {
                // Places at 2,520ths are whole fractions, so rounding a half upward is exact.
                let at = |p: i64, q: i64| (2 * (p * 2_520 + (q - p) * i) + 2_520).div_euclid(2 * 2_520);
                walked.insert(s(at(a.x, b.x), at(a.y, b.y)));
            }
            for x in -10..=10 {
                for y in -10..=10 {
                    let spot = s(x, y);
                    if walked.contains(&spot) {
                        assert!(passes(a, b, spot), "{a:?} to {b:?} walks through {spot:?}");
                    } else if passes(a, b, spot) {
                        // The walk may step over a corner it cuts: then the line comes within a step of the walk of it.
                        let (d, to) = (b.from(a), spot.from(a));
                        let cross = (d.0 * to.1 - d.1 * to.0).abs() * 2;
                        assert!(cross >= d.0.abs() + d.1.abs() - 1, "{a:?} to {b:?} does not reach {spot:?}");
                    }
                }
            }
        }
        // A line through the corner four squares share, at a half each way, is in the one past it alone.
        assert!(passes(s(0, 1), s(1, 0), s(1, 1)) && !passes(s(0, 1), s(1, 0), s(0, 0)));
    }

    #[test]
    fn ways_out_are_in_order_round_a_spot() {
        let around = [s(-1, 0), s(-2, -1), s(-1, -5), s(0, -1), s(3, -3), s(1, 0), s(1, 1), s(0, 2), s(-4, 1)];
        for (i, &a) in around.iter().enumerate() {
            for (j, &b) in around.iter().enumerate() {
                assert_eq!(by_angle(s(0, 0), a, b), i.cmp(&j), "{a:?} and {b:?}");
            }
        }
        assert_eq!(by_angle(s(1, 1), s(3, 3), s(5, 5)), std::cmp::Ordering::Equal);
    }
}
