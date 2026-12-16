//! The shapes a drawing starts from. Each runs clockwise on a screen, so its area is positive.

use crate::arc::arc;
use crate::flatten::checked;
use crate::trig::sin_cos;
use crate::{Contour, DEFAULT_TOLERANCE, Path, PathError, Point, Segment};

impl Path {
    /// The rectangle `width` by `height` with its top left at `(x, y)`.
    ///
    /// # Errors
    ///
    /// [`PathError::Shape`] for a size not above 0, [`PathError::NotFinite`] and [`PathError::OutOfRange`] for a point
    /// no path may have.
    pub fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Result<Self, PathError> {
        sized(&[width, height])?;
        let corners = [(x, y), (x + width, y), (x + width, y + height), (x, y + height)];
        polygon(&corners.map(Point::from))
    }

    /// The same with its corners rounded by quarters of a circle of `radius`, held to half its shorter side.
    ///
    /// # Errors
    ///
    /// As for [`Path::rectangle`]; a radius of 0 is a rectangle, and one below it is refused.
    pub fn rounded_rectangle(x: f64, y: f64, width: f64, height: f64, radius: f64) -> Result<Self, PathError> {
        if radius == 0.0 {
            return Self::rectangle(x, y, width, height);
        }
        sized(&[width, height, radius])?;
        let r = radius.min(width / 2.0).min(height / 2.0);
        let (left, top, right, bottom) = (x, y, x + width, y + height);
        let start = Point::new(left + r, top);
        let mut segments = vec![Segment::Line(Point::new(right - r, top))];
        // Each corner's circle, from the first way out of its centre to the next, and the side that follows it.
        for (i, (centre, end)) in [
            (Point::new(right - r, top + r), Point::new(right, bottom - r)),
            (Point::new(right - r, bottom - r), Point::new(left + r, bottom)),
            (Point::new(left + r, bottom - r), Point::new(left, top + r)),
            (Point::new(left + r, top + r), start),
        ]
        .into_iter()
        .enumerate()
        {
            let (from, to) = (WAYS[(i + 3) % 4], WAYS[i]);
            for [_, c, d, to] in arc(from, to, r, DEFAULT_TOLERANCE) {
                segments.push(Segment::Cubic(centre + c * r, centre + d * r, centre + to * r));
            }
            segments.push(Segment::Line(end));
        }
        // Where the radius is half the side there is no straight part between two corners.
        let mut at = start;
        segments.retain(|segment| {
            let from = std::mem::replace(&mut at, segment.end());
            !matches!(segment, Segment::Line(to) if from.distance(*to) <= r * 1e-12)
        });
        if let Some(Segment::Cubic(.., end)) = segments.last_mut() {
            *end = start;
        }
        Ok(Self::new(vec![Contour::new(start, segments, true)?]))
    }

    /// The ellipse about `centre` reaching `rx` across and `ry` down, as cubics no further from it than
    /// [`DEFAULT_TOLERANCE`]: four where neither radius passes 57, and twice as many each time one passes another 64 times
    /// that.
    ///
    /// # Errors
    ///
    /// As for [`Path::rectangle`].
    pub fn ellipse(centre: Point, rx: f64, ry: f64) -> Result<Self, PathError> {
        Self::ellipse_within(centre, rx, ry, DEFAULT_TOLERANCE)
    }

    /// The same, as cubics no further from it than `tolerance`: for one to be drawn much larger than it is measured.
    ///
    /// # Errors
    ///
    /// As for [`Path::rectangle`], and [`PathError::Tolerance`].
    pub fn ellipse_within(centre: Point, rx: f64, ry: f64, tolerance: f64) -> Result<Self, PathError> {
        sized(&[rx, ry])?;
        checked(tolerance)?;
        let at = |way: Point| Point::new(centre.x + way.x * rx, centre.y + way.y * ry);
        let segments = (0..4)
            .flat_map(|i| arc(WAYS[i], WAYS[(i + 1) % 4], rx.max(ry), tolerance))
            .map(|[_, c, d, to]| Segment::Cubic(at(c), at(d), at(to)))
            .collect();
        Ok(Self::new(vec![Contour::new(at(WAYS[0]), segments, true)?]))
    }

    /// A polygon of `sides` equal sides, its corners `radius` from `centre`, the first straight up and the whole then
    /// turned by `degrees` clockwise.
    ///
    /// # Errors
    ///
    /// As for [`Path::rectangle`], and for fewer than 3 sides.
    pub fn polygon(centre: Point, radius: f64, sides: u32, degrees: f64) -> Result<Self, PathError> {
        if sides < 3 {
            return Err(PathError::Shape { why: "a polygon has at least 3 sides" });
        }
        around(centre, &[radius], sides, degrees)
    }

    /// A star of `points`, their tips `outer` from `centre` and the corners between them `inner`, the first tip straight
    /// up and the whole then turned by `degrees` clockwise.
    ///
    /// # Errors
    ///
    /// As for [`Path::rectangle`], and for fewer than 2 points.
    pub fn star(centre: Point, outer: f64, inner: f64, points: u32, degrees: f64) -> Result<Self, PathError> {
        if points < 2 {
            return Err(PathError::Shape { why: "a star has at least 2 points" });
        }
        around(centre, &[outer, inner], points, degrees)
    }
}

/// The four quarters of a turn, clockwise on a screen from x.
const WAYS: [Point; 4] = [Point::new(1.0, 0.0), Point::new(0.0, 1.0), Point::new(-1.0, 0.0), Point::new(0.0, -1.0)];

/// The most corners a shape here is made with.
const MOST_CORNERS: u32 = 1 << 16;

/// Corners evenly around `centre`, `times` as many as the `radii`, taken in turn.
fn around(centre: Point, radii: &[f64], times: u32, degrees: f64) -> Result<Path, PathError> {
    sized(radii)?;
    if !degrees.is_finite() {
        return Err(PathError::NotFinite { what: "the angle it is turned by" });
    }
    if times > MOST_CORNERS {
        return Err(PathError::Shape { why: "it has more than 65536 sides or points" });
    }
    let count = times as usize * radii.len();
    let corners: Vec<Point> = (0..count)
        .map(|i| {
            let (sin, cos) = sin_cos(degrees + 360.0 * i as f64 / count as f64);
            centre + Point::new(sin, -cos) * radii[i % radii.len()]
        })
        .collect();
    polygon(&corners)
}

/// The closed polygon of these corners, one at least.
fn polygon(corners: &[Point]) -> Result<Path, PathError> {
    let segments = corners[1..].iter().map(|&p| Segment::Line(p)).collect();
    Ok(Path::new(vec![Contour::new(corners[0], segments, true)?]))
}

/// Refuses a size that is not above 0.
fn sized(sizes: &[f64]) -> Result<(), PathError> {
    if sizes.iter().any(|size| !size.is_finite()) {
        return Err(PathError::NotFinite { what: "a size of the shape" });
    }
    if sizes.iter().any(|&size| size <= 0.0) {
        return Err(PathError::Shape { why: "each of its sizes has to be above 0" });
    }
    Ok(())
}
