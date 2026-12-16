//! Arcs of circles and ellipses as cubics, shaped from square roots alone, and as many of them as keep to a tolerance.

use crate::trig::sin_cos;
use crate::{DEFAULT_TOLERANCE, PathBuilder, Point};

/// How far the cubic for a quarter of a circle strays from it, in radii: outward, at two places of the arc. For an arc
/// of half the turn it is a 64th of that.
const QUARTER_STRAYS: f64 = 2.73e-4;

/// How many times an arc is halved at most: a quarter cut so is 256 arcs.
const DEEPEST: u32 = 8;

/// How many cubics a quarter of a circle of `radius` is drawn in, as many as keep to [`DEFAULT_TOLERANCE`]: the most any
/// arc of a quarter of it or less is, for whoever charges what a path keeps before it is made. A radius that is no
/// number is drawn in the most.
#[must_use]
pub fn quarter_cubics(radius: f64) -> usize {
    let mut strays = radius * QUARTER_STRAYS;
    let mut cubics = 1;
    for _ in 0..DEEPEST {
        if strays <= DEFAULT_TOLERANCE {
            break;
        }
        strays /= 64.0;
        cubics *= 2;
    }
    cubics
}

/// The step of length 1 to the right of `way`, on a screen: turned from x toward y by a quarter.
pub(crate) const fn right(way: Point) -> Point {
    Point::new(-way.y, way.x)
}

/// The arc of the circle of radius 1 about the origin from the way `from` to the way `to`, the shorter way round and a
/// quarter of it at most, as cubics, none further from it than `tolerance` once the circle has `radius`.
pub(crate) fn arc(from: Point, to: Point, radius: f64, tolerance: f64) -> impl Iterator<Item = [Point; 4]> {
    // For an arc of less than a quarter the share falls as the sixth power of the turn, and so does this.
    let mut strays = radius * QUARTER_STRAYS * (1.0 - from.dot(to).clamp(0.0, 1.0)).powi(3);
    let mut ways = vec![from, to];
    for _ in 0..DEEPEST {
        if strays <= tolerance {
            break;
        }
        strays /= 64.0;
        ways = ways
            .windows(2)
            .flat_map(|pair| [pair[0], (pair[0] + pair[1]).unit().unwrap_or(pair[0])])
            .chain([to])
            .collect();
    }
    (1..ways.len()).map(move |i| cubic(ways[i - 1], ways[i]))
}

/// The cubic for the arc from `u` to `v`: its control points stand along the tangents at 4/3 of the tangent of a quarter
/// of the turn, which puts its middle on the circle.
fn cubic(u: Point, v: Point) -> [Point; 4] {
    // The quarter's tangent by halving the angle twice.
    let on = u.dot(v).clamp(-1.0, 1.0);
    let (sin, cos) = (((1.0 - on) / 2.0).sqrt(), ((1.0 + on) / 2.0).sqrt());
    let reach = 4.0 / 3.0 * sin / (1.0 + cos) * if u.cross(v) < 0.0 { -1.0 } else { 1.0 };
    [u, u + right(u) * reach, v - right(v) * reach, v]
}

impl PathBuilder {
    /// An arc of an ellipse to `end`, as path data's `A` draws it: the ellipse reaches `radii` along its axes, turned by
    /// `degrees` clockwise; of the four arcs there are, `large` picks one of more than half a turn and `clockwise` (on a
    /// screen) one that runs so. It is as many cubics as keep to [`DEFAULT_TOLERANCE`]. Radii too small to reach the end
    /// are grown until they do, and a radius of 0 is a line.
    #[must_use]
    pub fn arc_to(self, radii: (f64, f64), degrees: f64, large: bool, clockwise: bool, end: (f64, f64)) -> Self {
        let end = Point::from(end);
        let Some(start) = self.at() else { return self.line_to(end.x, end.y) };
        let (rx, ry) = (radii.0.abs(), radii.1.abs());
        if start == end {
            return self;
        }
        let numbers = [rx, ry, degrees, end.x, end.y];
        // What is not finite is refused as any point is, by the line to it.
        if rx == 0.0 || ry == 0.0 || numbers.iter().any(|v| !v.is_finite()) {
            let end = if numbers.iter().all(|v| v.is_finite()) { end } else { Point::new(f64::NAN, f64::NAN) };
            return self.line_to(end.x, end.y);
        }
        // Measured along the ellipse's axes in its radii, it is a circle of radius 1, and the ends lie opposite each
        // other about the middle of the line between them.
        let (sin, cos) = sin_cos(degrees);
        let middle = start.lerp(end, 0.5);
        let half = (start - end) * 0.5;
        let near = Point::new((cos * half.x + sin * half.y) / rx, (cos * half.y - sin * half.x) / ry);
        let squared = near.dot(near);
        let grown = if squared > 1.0 { squared.sqrt() } else { 1.0 };
        let near = near * (1.0 / grown);
        let squared = near.dot(near);
        if squared == 0.0 {
            return self.line_to(end.x, end.y);
        }
        let off = ((1.0 - squared).max(0.0) / squared).sqrt() * if large == clockwise { -1.0 } else { 1.0 };
        let centre = Point::new(near.y * off, -near.x * off);
        let (from, to) = ((near - centre).unit(), (-near - centre).unit());
        let (Some(from), Some(to)) = (from, to) else { return self.line_to(end.x, end.y) };
        let on = |way: Point| {
            let (x, y) = ((way.x + centre.x) * rx * grown, (way.y + centre.y) * ry * grown);
            middle + Point::new(cos * x - sin * y, sin * x + cos * y)
        };
        let way = if clockwise { 1.0 } else { -1.0 };
        let mut builder = self;
        let mut at = from;
        for quarters in 0..5 {
            let ahead = at.cross(to) * way;
            // The end is within the next quarter; or it is where the arc starts, but for rounding, and the arc is short.
            let last = at.dot(to) >= 0.0 && (ahead >= 0.0 || (quarters == 0 && !large)) || quarters == 4;
            let next = if last { to } else { right(at) * way };
            let reach = (rx * grown).max(ry * grown);
            let mut cubics = arc(at, next, reach, DEFAULT_TOLERANCE).peekable();
            while let Some([_, c, d, to]) = cubics.next() {
                // Its last point is the end asked for, to the bit.
                let to = if last && cubics.peek().is_none() { end } else { on(to) };
                let (c, d) = (on(c), on(d));
                builder = builder.cubic_to((c.x, c.y), (d.x, d.y), (to.x, to.y));
            }
            if last {
                break;
            }
            at = next;
        }
        builder
    }
}
