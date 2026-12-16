//! Arcs of circles and ellipses as cubics, shaped from square roots alone, and as many of them as keep to a tolerance.

use crate::Point;

/// How far the cubic for a quarter of a circle strays from it, in radii: outward, at two places of the arc. For an arc
/// of half the turn it is a 64th of that.
const QUARTER_STRAYS: f64 = 2.73e-4;

/// How many times an arc is halved at most: a quarter cut so is 256 arcs.
const DEEPEST: u32 = 8;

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
