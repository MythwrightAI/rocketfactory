//! The sine and cosine of an angle in degrees, from arithmetic alone, so the same on every machine.
//!
//! The angle is taken into the quarter turn nearest it, where right angles are exact, and the rest (at most 45 degrees)
//! through its Taylor series, whose first term left out is below 1e-19.

use crate::{Affine, Point};

/// `(sin, cos)` of `degrees`, a finite number.
pub(crate) fn sin_cos(degrees: f64) -> (f64, f64) {
    // The remainder of f64s is exact, and so is the subtraction of a near multiple of 90.
    let turned = degrees % 360.0;
    let quarter = (turned / 90.0).round();
    let x = (turned - quarter * 90.0) * (std::f64::consts::PI / 180.0);
    let z = x * x;
    let mut sin = 0.0;
    for n in [19.0, 17.0, 15.0, 13.0, 11.0, 9.0, 7.0, 5.0, 3.0] {
        sin = -(1.0 + sin) * z / (n * (n - 1.0));
    }
    let sin = x + x * sin;
    let mut cos = 0.0;
    for n in [20.0, 18.0, 16.0, 14.0, 12.0, 10.0, 8.0, 6.0, 4.0, 2.0] {
        cos = -(1.0 + cos) * z / (n * (n - 1.0));
    }
    let cos = 1.0 + cos;
    match (quarter as i32).rem_euclid(4) {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    }
}

/// A turn by `degrees`, `about` staying where it is: clockwise on the canvas, where y runs down. Right angles are exact,
/// and every angle is the same numbers on every machine.
#[must_use]
pub fn turn(degrees: f64, about: Point) -> Affine {
    let (sin, cos) = sin_cos(degrees);
    let (x, y) = (about.x, about.y);
    Affine { xx: cos, xy: -sin, yx: sin, yy: cos, x0: x - cos * x + sin * y, y0: y - sin * x - cos * y }
}
