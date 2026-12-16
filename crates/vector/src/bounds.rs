//! The smallest upright box holding something.

use rocketfactory_core::Rect;

use crate::Point;

/// An upright box, its edges included: one point's box has no width and is not nothing. Nothing at all has no bounds,
/// so what may be empty gives an `Option`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// Its corner of least x and y.
    pub least: Point,
    /// Its corner of most x and y.
    pub most: Point,
}

impl Bounds {
    /// The box of one point.
    #[must_use]
    pub const fn of(point: Point) -> Self {
        Self { least: point, most: point }
    }

    /// The smallest box holding this and `point`.
    #[must_use]
    pub fn with(self, point: Point) -> Self {
        Self {
            least: Point::new(self.least.x.min(point.x), self.least.y.min(point.y)),
            most: Point::new(self.most.x.max(point.x), self.most.y.max(point.y)),
        }
    }

    /// The smallest box holding both.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        self.with(other.least).with(other.most)
    }

    /// How wide it is.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.most.x - self.least.x
    }

    /// How tall it is.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.most.y - self.least.y
    }

    /// Whether `point` is inside or on its edge.
    #[must_use]
    pub fn contains(&self, point: Point) -> bool {
        (self.least.x..=self.most.x).contains(&point.x) && (self.least.y..=self.most.y).contains(&point.y)
    }

    /// The distance from `point` to the box, 0 inside it.
    #[must_use]
    pub fn distance(&self, point: Point) -> f64 {
        let across = (self.least.x - point.x).max(point.x - self.most.x).max(0.0);
        let down = (self.least.y - point.y).max(point.y - self.most.y).max(0.0);
        Point::new(across, down).length()
    }

    /// The pixels it reaches, held to the canvas of 32-bit coordinates.
    #[must_use]
    pub fn pixels(&self) -> Rect {
        // A cast of an f64 to i32 saturates.
        Rect::new(
            self.least.x.floor() as i32,
            self.least.y.floor() as i32,
            self.most.x.ceil() as i32,
            self.most.y.ceil() as i32,
        )
    }
}
