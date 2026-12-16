//! A point of the plane, which is also a step between two.

use std::ops::{Add, Mul, Neg, Sub};

/// How far from the origin a path's points may be, each way: 2^32. Far past any drawing, and near enough that f64
/// still tells points a 2^-20 apart there, and that no product of a few coordinates overflows or loses its sign.
pub const MOST_COORDINATE: f64 = 4_294_967_296.0;

/// A point, or the step from one point to another. x runs right and y down, as on the canvas, a pixel's edges on whole
/// numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// Across.
    pub x: f64,
    /// Down.
    pub y: f64,
}

impl Point {
    /// The point at `(x, y)`.
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// The point `t` of the way to `other`: this one exactly at 0, the other exactly at 1.
    #[must_use]
    pub fn lerp(self, other: Self, t: f64) -> Self {
        let s = 1.0 - t;
        Self { x: self.x * s + other.x * t, y: self.y * s + other.y * t }
    }

    /// The dot product of two steps.
    #[must_use]
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y
    }

    /// The cross product of two steps: positive where `other` turns from x toward y, clockwise on a screen.
    #[must_use]
    pub fn cross(self, other: Self) -> f64 {
        self.x * other.y - self.y * other.x
    }

    /// The step's length.
    #[must_use]
    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// The distance to `other`.
    #[must_use]
    pub fn distance(self, other: Self) -> f64 {
        (other - self).length()
    }

    /// The step of length 1 the same way, or `None` where it has no length to speak of.
    #[must_use]
    pub fn unit(self) -> Option<Self> {
        // Scaled first, so a step of 1e-200 does not square to nothing.
        let most = self.x.abs().max(self.y.abs());
        if most == 0.0 || !most.is_finite() {
            return None;
        }
        let scaled = Self { x: self.x / most, y: self.y / most };
        let length = scaled.length();
        Some(Self { x: scaled.x / length, y: scaled.y / length })
    }

    /// Both numbers finite.
    pub(crate) const fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    /// Whether this comes before `other` by x, then y: an order to tell a curve's two ends apart by.
    pub(crate) fn before(self, other: Self) -> bool {
        self.x < other.x || (self.x == other.x && self.y < other.y)
    }
}

impl Add for Point {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self { x: self.x + other.x, y: self.y + other.y }
    }
}

impl Sub for Point {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self { x: self.x - other.x, y: self.y - other.y }
    }
}

impl Mul<f64> for Point {
    type Output = Self;
    fn mul(self, by: f64) -> Self {
        Self { x: self.x * by, y: self.y * by }
    }
}

impl Neg for Point {
    type Output = Self;
    fn neg(self) -> Self {
        Self { x: -self.x, y: -self.y }
    }
}

impl From<(f64, f64)> for Point {
    fn from((x, y): (f64, f64)) -> Self {
        Self { x, y }
    }
}
