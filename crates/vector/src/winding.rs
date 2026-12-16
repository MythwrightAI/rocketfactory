//! How many times a path winds around a point, and whether a rule fills it.
//!
//! Counted on the curves themselves, along a ray from the point to the left. Each curve is cut where it turns back in y;
//! each part then crosses the ray once or not at all, told by the heights of its two ends, and parts that meet share
//! that height to the bit, so a ray through a corner counts it once.

use crate::{Curve, Path, Point};

/// Which windings a path fills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// Every part the path winds around, either way, any number of times.
    #[default]
    NonZero,
    /// Every part the path winds around an odd number of times.
    EvenOdd,
}

impl FillRule {
    /// Whether a part wound around `winding` times is filled.
    #[must_use]
    pub const fn fills(self, winding: i32) -> bool {
        match self {
            Self::NonZero => winding != 0,
            Self::EvenOdd => winding % 2 != 0,
        }
    }
}

impl Path {
    /// How many times the path winds around `point`, clockwise on a screen counted up and the other way down, its open
    /// contours filled as if closed. On the path itself it is the count of one side or the other.
    #[must_use]
    pub fn winding(&self, point: Point) -> i32 {
        self.contours().iter().flat_map(crate::Contour::outline).map(|curve| curve.crossed(point)).sum()
    }

    /// Whether `point` is in what the path fills under `rule`.
    #[must_use]
    pub fn contains(&self, point: Point, rule: FillRule) -> bool {
        rule.fills(self.winding(point))
    }
}

impl Curve {
    /// How many times it crosses the ray from `point` to the left, upward less downward.
    fn crossed(&self, point: Point) -> i32 {
        let hull = self.hull();
        if hull.least.y > point.y || hull.most.y <= point.y || hull.least.x >= point.x {
            return 0;
        }
        if hull.most.x < point.x {
            // All of it is left of the point: its parts up and down cancel but for where its ends are.
            return crossing(self.start().y, self.end().y, point.y);
        }
        let mut count = 0;
        let mut from = (0.0, self.start().y);
        for &t in self.turns(|p| p.y).as_slice().iter().chain(&[1.0]) {
            let to = (t, if t == 1.0 { self.end().y } else { self.at(t).y });
            let way = crossing(from.1, to.1, point.y);
            if way != 0 && self.x_where(point.y, from.0, to.0, way < 0) < point.x {
                count += way;
            }
            from = to;
        }
        count
    }

    /// Its x where its part from `t0` to `t1`, which only climbs in y (`down`) or only falls, is at height `y`.
    fn x_where(&self, y: f64, t0: f64, t1: f64, down: bool) -> f64 {
        let at = |p: Point| p.y - y;
        let t = match *self {
            Self::Line([a, b]) => -at(a) / (b.y - a.y),
            _ => {
                let (mut low, mut high) = (t0, t1);
                // Halving alone: 60 halvings leave nothing of the interval, and each asks one height.
                for _ in 0..60 {
                    let middle = 0.5 * (low + high);
                    if (at(self.at(middle)) <= 0.0) == down {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                low
            }
        };
        self.at(t).x
    }
}

/// Whether a part running from height `from` to `to` crosses height `y`: 1 upward (y falling, on a canvas whose y runs
/// down), -1 downward, 0 not at all. An end at `y` itself counts as below it, for the part before and the part after.
fn crossing(from: f64, to: f64, y: f64) -> i32 {
    match (from <= y, to <= y) {
        (false, true) => 1,
        (true, false) => -1,
        _ => 0,
    }
}
