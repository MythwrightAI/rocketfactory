//! A path as polylines, no further from its curves than a tolerance.
//!
//! A curve is cut at equal steps of `t`, as many as Wang's bound asks (Wang 1984, as quoted by Sederberg's course
//! notes): the furthest a chord over a step of `1/n` strays is at most the greatest second derivative over `8 n²`. It
//! is a bound that holds for every curve, so nothing is tested and divided again, and the count is known before a point
//! is made.
//!
//! A curve and the same curve run backwards give the same points, bit for bit: the points are always worked out from
//! the end that comes first by x, then y.

use crate::{Contour, Curve, Path, PathError, Point};

/// The tolerance to use where nothing else is known: 1/64 of a unit, which on a canvas of pixels no eye can tell.
pub const DEFAULT_TOLERANCE: f64 = 1.0 / 64.0;

/// The most lines a path is flattened to.
pub const MOST_LINES: u64 = 1 << 22;

/// A run of points joined by lines, no point the same as the one before it. A closed one is joined from its last point
/// to its first, which is not written twice.
#[derive(Clone, Debug, PartialEq)]
pub struct Polyline {
    /// Its points, in order: one at least.
    pub points: Vec<Point>,
    /// Whether its last point is joined to its first.
    pub closed: bool,
}

impl Path {
    /// Each contour as a polyline, no line further than `tolerance` from the curve it stands for.
    ///
    /// # Errors
    ///
    /// [`PathError::Tolerance`] for one that is not a finite number above 0, and [`PathError::TooManyLines`], before
    /// anything is made, past [`MOST_LINES`].
    pub fn flatten(&self, tolerance: f64) -> Result<Vec<Polyline>, PathError> {
        self.lines(tolerance)?;
        Ok(self.contours().iter().map(|contour| contour.polyline(tolerance)).collect())
    }

    /// How many lines the path flattens to within `tolerance`, or a refusal past [`MOST_LINES`].
    pub(crate) fn lines(&self, tolerance: f64) -> Result<u64, PathError> {
        checked(tolerance)?;
        let each = |contour: &Contour| contour.outline().map(|c| c.pieces(tolerance)).fold(0, u64::saturating_add);
        let asked = self.contours().iter().map(each).fold(0, u64::saturating_add);
        if asked > MOST_LINES { Err(PathError::TooManyLines { asked, most: MOST_LINES }) } else { Ok(asked) }
    }
}

/// `tolerance`, or a refusal where it is not a finite number above 0.
pub(crate) fn checked(tolerance: f64) -> Result<f64, PathError> {
    if tolerance.is_finite() && tolerance > 0.0 {
        Ok(tolerance)
    } else {
        Err(PathError::Tolerance { value: tolerance })
    }
}

impl Contour {
    fn polyline(&self, tolerance: f64) -> Polyline {
        let mut points = vec![self.start()];
        for curve in self.curves() {
            curve.walk(curve.pieces(tolerance), |_, point| {
                if points.last() != Some(&point) {
                    points.push(point);
                }
            });
        }
        if self.closed() && points.len() > 1 && points.last() == points.first() {
            points.pop();
        }
        Polyline { points, closed: self.closed() }
    }
}

impl Curve {
    /// How many equal steps of `t` keep every chord within `tolerance` of the curve.
    pub(crate) fn pieces(&self, tolerance: f64) -> u64 {
        // The greatest second derivative of a Bézier curve of degree n is at most n (n - 1) times its points' greatest
        // second difference.
        let bend = |a: Point, b: Point, c: Point| ((c - b) - (b - a)).length();
        let most = match *self {
            Self::Line(_) => return 1,
            Self::Quadratic([a, b, c]) => 2.0 * bend(a, b, c),
            Self::Cubic([a, b, c, d]) => 6.0 * bend(a, b, c).max(bend(b, c, d)),
        };
        // A cast of an f64 to u64 saturates.
        ((most / (8.0 * tolerance)).sqrt().ceil() as u64).max(1)
    }

    /// Gives `each` the `t` and the point at the end of each of `count` equal steps, the curve's own end last.
    pub(crate) fn walk(&self, count: u64, mut each: impl FnMut(f64, Point)) {
        let backwards = self.runs_backwards();
        let from = if backwards == Some(true) { self.reversed() } else { *self };
        let n = count as f64;
        for i in 1..count {
            let read = match backwards {
                Some(true) => count - i,
                Some(false) => i,
                // Out and back along the same points: each half is read as the first.
                None => i.min(count - i),
            };
            each(i as f64 / n, from.at(read as f64 / n));
        }
        each(1.0, self.end());
    }

    /// Whether the curve's end comes before its start, by x and then y; for a curve that ends where it starts, its
    /// control points say. `None` where its points are the same from either end.
    fn runs_backwards(&self) -> Option<bool> {
        let points = self.points();
        let count = points.len();
        (0..count / 2)
            .map(|i| (points[i], points[count - 1 - i]))
            .find(|(near, far)| near != far)
            .map(|(near, far)| far.before(near))
    }
}
