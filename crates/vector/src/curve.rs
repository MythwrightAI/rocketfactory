//! One piece of a path with both its ends: a line, a quadratic or a cubic Bézier curve.

use crate::roots::{Roots, crossings};
use crate::{Bounds, Point};

/// A line or a Bézier curve, its points in order from its start to its end. `t` runs from 0 at the start to 1 at the
/// end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// From one point straight to another.
    Line([Point; 2]),
    /// A quadratic: its start, its control point, its end.
    Quadratic([Point; 3]),
    /// A cubic: its start, its two control points, its end.
    Cubic([Point; 4]),
}

impl Curve {
    /// Its points, start to end.
    #[must_use]
    pub const fn points(&self) -> &[Point] {
        match self {
            Self::Line(p) => p,
            Self::Quadratic(p) => p,
            Self::Cubic(p) => p,
        }
    }

    /// Where it starts.
    #[must_use]
    pub const fn start(&self) -> Point {
        match self {
            Self::Line([p, ..]) | Self::Quadratic([p, ..]) | Self::Cubic([p, ..]) => *p,
        }
    }

    /// Where it ends.
    #[must_use]
    pub const fn end(&self) -> Point {
        match self {
            Self::Line([.., p]) | Self::Quadratic([.., p]) | Self::Cubic([.., p]) => *p,
        }
    }

    /// The same, run from its end to its start.
    #[must_use]
    pub const fn reversed(&self) -> Self {
        match *self {
            Self::Line([a, b]) => Self::Line([b, a]),
            Self::Quadratic([a, b, c]) => Self::Quadratic([c, b, a]),
            Self::Cubic([a, b, c, d]) => Self::Cubic([d, c, b, a]),
        }
    }

    /// Each point taken through `to`.
    #[must_use]
    pub fn map(&self, to: impl Fn(Point) -> Point) -> Self {
        match *self {
            Self::Line(p) => Self::Line(p.map(to)),
            Self::Quadratic(p) => Self::Quadratic(p.map(to)),
            Self::Cubic(p) => Self::Cubic(p.map(to)),
        }
    }

    /// The point at `t`: exactly the ends at 0 and 1.
    #[must_use]
    pub fn at(&self, t: f64) -> Point {
        let s = 1.0 - t;
        match *self {
            Self::Line([a, b]) => a.lerp(b, t),
            Self::Quadratic([a, b, c]) => a * (s * s) + b * (2.0 * s * t) + c * (t * t),
            Self::Cubic([a, b, c, d]) => {
                a * (s * s * s) + b * (3.0 * s * s * t) + c * (3.0 * s * t * t) + d * (t * t * t)
            }
        }
    }

    /// How fast, and which way, the point moves at `t`, for each step of `t`.
    #[must_use]
    pub fn velocity(&self, t: f64) -> Point {
        let s = 1.0 - t;
        match *self {
            Self::Line([a, b]) => b - a,
            Self::Quadratic([a, b, c]) => (b - a) * (2.0 * s) + (c - b) * (2.0 * t),
            Self::Cubic([a, b, c, d]) => (b - a) * (3.0 * s * s) + (c - b) * (6.0 * s * t) + (d - c) * (3.0 * t * t),
        }
    }

    /// How the velocity changes at `t`.
    #[must_use]
    pub fn acceleration(&self, t: f64) -> Point {
        match *self {
            Self::Line(_) => Point::default(),
            Self::Quadratic([a, b, c]) => ((c - b) - (b - a)) * 2.0,
            Self::Cubic([a, b, c, d]) => ((c - b) - (b - a)) * (6.0 * (1.0 - t)) + ((d - c) - (c - b)) * (6.0 * t),
        }
    }

    /// The way it runs at `t`, a step of length 1; `None` for a curve that is one point. Where the point stands still
    /// (a control point on its end, or a cusp) it is the way it sets off from there; at the end, the way it arrives.
    #[must_use]
    pub fn direction(&self, t: f64) -> Option<Point> {
        let points = self.points();
        let reach = points[1..].iter().map(|p| (*p - points[0]).length()).fold(0.0, f64::max);
        let velocity = self.velocity(t);
        if velocity.length() > reach * 1e-9 {
            return velocity.unit();
        }
        if t >= 1.0 {
            let end = self.end();
            return points.iter().rev().find(|p| p.distance(end) > reach * 1e-9).and_then(|p| (end - *p).unit());
        }
        let later = self.acceleration(t);
        if later.length() > reach * 1e-9 {
            return later.unit();
        }
        // Both stand still: a cubic whose first three points are one, at its start, or a curve of one point.
        (self.end() - self.at(t)).unit()
    }

    /// The part of it from `t0` to `t1`, a curve of the same kind. From 1 to 0 it is the curve run backwards.
    #[must_use]
    pub fn between(&self, t0: f64, t1: f64) -> Self {
        match *self {
            Self::Line([a, b]) => Self::Line([a.lerp(b, t0), a.lerp(b, t1)]),
            Self::Quadratic([a, b, c]) => {
                let at = |t: f64, u: f64| a.lerp(b, t).lerp(b.lerp(c, t), u);
                Self::Quadratic([at(t0, t0), at(t0, t1), at(t1, t1)])
            }
            Self::Cubic([a, b, c, d]) => {
                let at = |t: f64, u: f64, v: f64| {
                    let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
                    ab.lerp(bc, u).lerp(bc.lerp(cd, u), v)
                };
                Self::Cubic([at(t0, t0, t0), at(t0, t0, t1), at(t0, t1, t1), at(t1, t1, t1)])
            }
        }
    }

    /// The two parts of it either side of `t`.
    #[must_use]
    pub fn split(&self, t: f64) -> (Self, Self) {
        (self.between(0.0, t), self.between(t, 1.0))
    }

    /// The same curve as a cubic: exactly, but for rounding.
    #[must_use]
    pub fn to_cubic(&self) -> [Point; 4] {
        match *self {
            Self::Line([a, b]) => [a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b],
            Self::Quadratic([a, b, c]) => [a, a.lerp(b, 2.0 / 3.0), c.lerp(b, 2.0 / 3.0), c],
            Self::Cubic(p) => p,
        }
    }

    /// The smallest box holding its points: it holds the curve, and may reach past it.
    #[must_use]
    pub fn hull(&self) -> Bounds {
        self.points().iter().fold(Bounds::of(self.start()), |bounds, &p| bounds.with(p))
    }

    /// The smallest box holding the curve itself.
    #[must_use]
    pub fn bounds(&self) -> Bounds {
        let mut bounds = Bounds::of(self.start()).with(self.end());
        // A control point inside the box of the ends cannot take the curve outside it.
        if self.points().iter().all(|&p| bounds.contains(p)) {
            return bounds;
        }
        for axis in [|p: Point| p.x, |p: Point| p.y] {
            for &t in self.turns(axis).as_slice() {
                bounds = bounds.with(self.at(t));
            }
        }
        bounds
    }

    /// Where the curve turns back along `axis`: the `t`, from the least, between which it only climbs or only falls.
    pub(crate) fn turns(&self, axis: impl Fn(Point) -> f64) -> Roots {
        match self.map(|p| Point::new(axis(p), 0.0)) {
            Self::Line(_) => Roots::default(),
            Self::Quadratic([a, b, c]) => {
                let (u, v) = (b.x - a.x, c.x - b.x);
                crossings(&[u, v - u])
            }
            Self::Cubic([a, b, c, d]) => {
                let (u, v, w) = (b.x - a.x, c.x - b.x, d.x - c.x);
                crossings(&[u, 2.0 * (v - u), (w - v) - (v - u)])
            }
        }
    }

    /// Twice the area swept by a line from `about` to the curve's point, positive clockwise on a screen: summed round
    /// a closed contour it is twice the area inside, whatever `about` is; near the contour it rounds least.
    pub(crate) fn swept(&self, about: Point) -> f64 {
        match self.map(|p| p - about) {
            Self::Line([a, b]) => a.cross(b),
            Self::Quadratic([a, b, c]) => (2.0 * a.cross(b) + a.cross(c) + 2.0 * b.cross(c)) / 3.0,
            Self::Cubic([a, b, c, d]) => {
                (6.0 * a.cross(b)
                    + 3.0 * a.cross(c)
                    + a.cross(d)
                    + 3.0 * b.cross(c)
                    + 3.0 * b.cross(d)
                    + 6.0 * c.cross(d))
                    / 10.0
            }
        }
    }
}
