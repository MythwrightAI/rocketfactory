//! A contour: one run of a path, without lifting the pen.

use crate::point::MOST_COORDINATE;
use crate::{Curve, PathError, Point};

/// One piece of a contour, from where the piece before it ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    /// Straight to a point.
    Line(Point),
    /// A quadratic: its control point and its end.
    Quadratic(Point, Point),
    /// A cubic: its two control points and its end.
    Cubic(Point, Point, Point),
}

impl Segment {
    /// Where it ends.
    #[must_use]
    pub const fn end(&self) -> Point {
        match *self {
            Self::Line(p) | Self::Quadratic(_, p) | Self::Cubic(_, _, p) => p,
        }
    }

    /// The curve it is from `start`.
    #[must_use]
    pub const fn after(&self, start: Point) -> Curve {
        match *self {
            Self::Line(p) => Curve::Line([start, p]),
            Self::Quadratic(c, p) => Curve::Quadratic([start, c, p]),
            Self::Cubic(c, d, p) => Curve::Cubic([start, c, d, p]),
        }
    }

    /// Its points, its end last.
    fn points(&self) -> ([Point; 3], usize) {
        match *self {
            Self::Line(p) => ([p; 3], 1),
            Self::Quadratic(c, p) => ([c, p, p], 2),
            Self::Cubic(c, d, p) => ([c, d, p], 3),
        }
    }
}

impl From<Curve> for Segment {
    fn from(curve: Curve) -> Self {
        match curve {
            Curve::Line([_, p]) => Self::Line(p),
            Curve::Quadratic([_, c, p]) => Self::Quadratic(c, p),
            Curve::Cubic([_, c, d, p]) => Self::Cubic(c, d, p),
        }
    }
}

/// One run of a path: where it starts, its segments one after another, and whether it is closed. A closed contour
/// whose last segment ends elsewhere than its start is closed by a line between them. Every number in one is finite and
/// within [`MOST_COORDINATE`](crate::MOST_COORDINATE) of the origin.
#[derive(Clone, Debug, PartialEq)]
pub struct Contour {
    start: Point,
    segments: Vec<Segment>,
    closed: bool,
}

impl Contour {
    /// The contour of these parts.
    ///
    /// # Errors
    ///
    /// [`PathError::NotFinite`] or [`PathError::OutOfRange`] for the first point that is not one a path may have.
    pub fn new(start: Point, segments: Vec<Segment>, closed: bool) -> Result<Self, PathError> {
        check(start)?;
        for segment in &segments {
            let (points, count) = segment.points();
            points[..count].iter().try_for_each(|&p| check(p))?;
        }
        Ok(Self { start, segments, closed })
    }

    /// Where it starts.
    #[must_use]
    pub const fn start(&self) -> Point {
        self.start
    }

    /// Where its last segment ends: its start, where it has none.
    #[must_use]
    pub fn end(&self) -> Point {
        self.segments.last().map_or(self.start, Segment::end)
    }

    /// Its segments, in order.
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Whether it is closed.
    #[must_use]
    pub const fn closed(&self) -> bool {
        self.closed
    }

    /// Its curves in order, each with both its ends; for a closed contour that does not end at its start, the line
    /// that closes it last.
    pub fn curves(&self) -> impl Iterator<Item = Curve> + '_ {
        self.joined(self.closed)
    }

    /// The curves that bound what it fills: an open contour is filled as if it were closed.
    pub fn outline(&self) -> impl Iterator<Item = Curve> + '_ {
        self.joined(true)
    }

    fn joined(&self, closed: bool) -> impl Iterator<Item = Curve> + '_ {
        let (start, end) = (self.start, self.end());
        let mut from = start;
        let close = (closed && end != start).then_some(Curve::Line([end, start]));
        self.segments
            .iter()
            .map(move |segment| {
                let curve = segment.after(from);
                from = segment.end();
                curve
            })
            .chain(close)
    }

    /// The same contour run the other way, over the same points. A closed one starts where it did.
    #[must_use]
    pub fn reversed(&self) -> Self {
        let start = if self.closed { self.start } else { self.end() };
        let mut segments: Vec<Segment> = self.curves().map(|curve| curve.reversed().into()).collect();
        segments.reverse();
        // The line that closed it is drawn first now; where the last is a line too, it is left out to close it in turn.
        if self.closed && self.end() != self.start && matches!(segments.last(), Some(Segment::Line(_))) {
            segments.pop();
        }
        Self { start, segments, closed: self.closed }
    }

    /// The area it encloses, filled as if closed: positive where it runs clockwise on a screen (from x toward y),
    /// negative the other way; a part wound twice counts twice.
    #[must_use]
    pub fn area(&self) -> f64 {
        self.outline().map(|curve| curve.swept(self.start)).sum::<f64>() / 2.0
    }
}

/// Refuses a point no path may have.
fn check(p: Point) -> Result<(), PathError> {
    if !p.is_finite() {
        return Err(PathError::NotFinite { what: "a coordinate" });
    }
    match [p.x, p.y].into_iter().find(|v| v.abs() > MOST_COORDINATE) {
        Some(value) => Err(PathError::OutOfRange { value }),
        None => Ok(()),
    }
}
