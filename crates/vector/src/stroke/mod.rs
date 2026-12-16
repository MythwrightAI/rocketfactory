//! A stroke as a path to fill: what a pen of a width covers as it runs along a path, its corners joined, its ends capped,
//! whole or in dashes.
//!
//! What a pen covers is every point within half its width of the path along the line square to it. Its outline is the
//! path moved half the width to each side, one forward and one back, and the outline is filled by the nonzero rule. Two
//! things keep that right where the two sides fold over:
//!
//! - **Inside a corner** each side goes to the corner itself and out again, so each piece of the path has an outline of
//!   its own there, running the way all do, and where two overlap the winding is 2 and never 0.
//! - **Where the path turns tighter than half the width** the side within the turn runs backward, and what it sweeps
//!   there is taken off instead of put on, which would leave holes in a thick stroke of a tight bend. That part, between
//!   the side and the centres the path turns about (its evolute), is put back as contours of its own (Levien and
//!   Uguray, *GPU-friendly stroke expansion*, 2024, say why; the sums here are this crate's own).
//!
//! A moved curve is not a Bézier curve. Each stretch of it is stood for by the cubic with the same ends and the same
//! velocity there, and halved until it is within the tolerance. An arc of a join or a cap is cut and shaped from square
//! roots alone, so the same stroke is the same numbers everywhere.

mod dash;
mod side;

use std::cell::Cell;

use crate::arc::right;
use crate::flatten::checked;
use crate::{
    BooleanError, Combined, Contour, Curve, FillRule, Operation, Path, PathError, Place, Point, Precision, Segment,
    combine,
};
use side::{Sides, round};

/// How two pieces of a stroke meet at a corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
    /// The outer sides run on until they meet, unless the point they make is further from the corner than `limit` times
    /// half the width: then as [`Join::Bevel`].
    Miter {
        /// The most the point's distance may be, in half widths: 1 at least. SVG's default is 4.
        limit: f64,
    },
    /// A part of a circle about the corner.
    Round,
    /// Cut straight across.
    Bevel,
}

/// How an open stroke, or a dash, ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cap {
    /// Cut square at the end itself.
    #[default]
    Butt,
    /// Half a circle about the end.
    Round,
    /// Cut square half a width past the end.
    Square,
}

/// How a path is stroked.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    /// The pen's width, above 0.
    pub width: f64,
    /// How corners are joined.
    pub join: Join,
    /// How ends are capped.
    pub cap: Cap,
    /// The lengths of the dashes and the gaps between them in turn, along each contour from its start; an odd number are
    /// taken twice over. None, or all 0, is a stroke without dashes. Their sum is a finite number.
    pub dashes: Vec<f64>,
    /// How far into the dashes a contour starts.
    pub dash_offset: f64,
}

impl Stroke {
    /// A stroke of `width` with mitered joins (of limit 4) and butt caps, undashed.
    #[must_use]
    pub const fn new(width: f64) -> Self {
        Self { width, join: Join::Miter { limit: 4.0 }, cap: Cap::Butt, dashes: Vec::new(), dash_offset: 0.0 }
    }

    /// Refuses numbers no stroke can have, as [`Path::stroked`] does before it begins: a writer of files refuses the same,
    /// since a reader takes each as something else.
    ///
    /// # Errors
    ///
    /// [`PathError::NotFinite`] for a number not finite, and [`PathError::Shape`] for a width not above 0, a miter limit
    /// below 1, a dash below 0, or dashes whose sum is past what a number holds.
    pub fn check(&self) -> Result<(), PathError> {
        let finite = [self.width, self.dash_offset].iter().chain(&self.dashes).all(|v| v.is_finite());
        let limit = if let Join::Miter { limit } = self.join { limit } else { 1.0 };
        if !finite || !limit.is_finite() {
            return Err(PathError::NotFinite { what: "a number of the stroke" });
        }
        if self.width <= 0.0 {
            return Err(PathError::Shape { why: "a stroke's width has to be above 0" });
        }
        if limit < 1.0 {
            return Err(PathError::Shape { why: "a miter limit is 1 at least" });
        }
        if self.dashes.iter().any(|&d| d < 0.0) {
            return Err(PathError::Shape { why: "a dash or a gap is never shorter than 0" });
        }
        // The very sum `dashed` makes, an odd number twice over, one length after another.
        if !dash::period(&self.dashes).is_finite() {
            return Err(PathError::Shape { why: "the dashes and gaps add up to more than a number holds" });
        }
        Ok(())
    }
}

/// The most segments a stroke's outline may have.
pub(crate) const MOST_SEGMENTS: usize = 1 << 22;

/// Why an outline was not made: the room it was given ran out while it was made, or anything else, too many dashes
/// among it. Told apart by where each comes from, not by its numbers.
#[derive(Debug)]
pub(crate) enum Unmade {
    Room(PathError),
    Path(PathError),
}

impl From<Unmade> for PathError {
    fn from(unmade: Unmade) -> Self {
        match unmade {
            Unmade::Room(error) | Unmade::Path(error) => error,
        }
    }
}

/// The most bytes making `path`'s outline by `stroke` holds at once beside the outline itself, so that a caller can charge
/// them before it begins. Each contour's lists are let go before the next, so it is those of the largest, of `n` curves:
/// a list collected may have room for twice what it holds, and `smooth` cuts a curve into four pieces at most.
///
/// Dashed, the curves as `measure` keeps them, with their ends, and the curves again; a round of dashes, an odd number
/// twice; and the dash in hand, two parts at most of `n + 1` curves each, as `between` lists them and as pieces. A closed
/// contour's first dash is kept only as its two distances, and its pieces are made at the end as one of those two parts.
/// Undashed, the contour's pieces.
pub(crate) fn working(path: &Path, stroke: &Stroke) -> u64 {
    let curve = size_of::<Curve>() as u64;
    let n = path.contours().iter().map(|contour| contour.segments().len() as u64 + 1).max().unwrap_or(0);
    // Four pieces a curve, and room for twice as many.
    let pieces = |curves: u64| curves.saturating_mul(2 * 4 * curve);
    if stroke.dashes.iter().sum::<f64>() > 0.0 {
        let measured = n.saturating_mul(2 * curve + size_of::<f64>() as u64);
        let curves = n.saturating_mul(2 * curve);
        let round = (stroke.dashes.len() as u64).saturating_mul(2 * size_of::<f64>() as u64);
        let parts = 2 * (n + 1);
        let in_hand = parts.saturating_mul(2 * curve).saturating_add(pieces(parts)).saturating_add(4 * curve);
        let places = 2 * 2 * size_of::<(Place, Place)>() as u64;
        [measured, curves, round, in_hand, places].into_iter().fold(0, u64::saturating_add)
    } else {
        pieces(n).saturating_add(4 * curve)
    }
}

/// What the pen runs along without lifting: pieces each of which has a direction everywhere, end to end. With no piece it
/// is a point, which has a direction where a dash of no length left it one.
#[derive(Clone, Debug)]
struct Run {
    pieces: Vec<Curve>,
    at: Point,
    direction: Option<Point>,
    closed: bool,
}

impl Path {
    /// The outline of this path stroked, to be filled by [`FillRule::NonZero`](crate::FillRule::NonZero), no further
    /// than `tolerance` from what the pen covers. Its contours may cross; [`Path::resolved`] makes them one shape.
    ///
    /// A contour that is one point is a dot where the caps are round, a square where they are square, and nothing where
    /// they are butt.
    ///
    /// # Errors
    ///
    /// [`PathError::Shape`] and [`PathError::NotFinite`] for numbers no stroke can have, [`PathError::Tolerance`],
    /// [`PathError::OutOfRange`] where the outline would leave the plane, and [`PathError::TooManyLines`] where it would
    /// take too many segments or dashes.
    pub fn stroked(&self, stroke: &Stroke, tolerance: f64) -> Result<Self, PathError> {
        self.stroked_within(stroke, tolerance, [true, true], MOST_SEGMENTS).map_err(PathError::from)
    }
}

/// The outline being made.
struct Outline<'a> {
    stroke: &'a Stroke,
    half: f64,
    tolerance: f64,
    contours: Vec<Contour>,
    segments: usize,
    /// Which sides are joined as the stroke says: the left, the right. A stroke's both; an offset's the side it grows to.
    joined: [bool; 2],
    /// The most segments it may have.
    most: usize,
    /// Whether that room ran out, so that the refusal is known for what it is.
    ran_out: Cell<bool>,
}

impl Outline<'_> {
    fn run(&mut self, run: &Run) -> Result<(), PathError> {
        let (Some(first), Some(last)) = (run.pieces.first(), run.pieces.last()) else {
            return self.dot(run);
        };
        // Every piece has a direction everywhere: `smooth` leaves none that is a point.
        let way = |curve: &Curve, t: f64| curve.direction(t).unwrap_or(Point::new(1.0, 0.0));
        let (out, home) = (way(first, 0.0), way(last, 1.0));
        let left = self.most - self.segments;
        let mut sides = Sides::new(first.start(), out, self.half, self.tolerance, left, self.joined);
        for (i, piece) in run.pieces.iter().enumerate() {
            // Each side is counted as it is made, the folds too, and the joins once a piece is whole.
            sides.along(piece).map_err(|_| {
                self.ran_out.set(true);
                PathError::TooManyLines { asked: self.most as u64 + 1, most: self.most as u64 }
            })?;
            self.room_for(sides.segments())?;
            let next = match run.pieces.get(i + 1) {
                Some(next) => way(next, 0.0),
                None if run.closed => out,
                None => break,
            };
            sides.join(piece.end(), way(piece, 1.0), next, self.stroke.join);
        }
        let Sides { forward, back, folds, .. } = sides;
        if run.closed {
            self.put(forward)?;
            self.put(reversed(&back))?;
        } else {
            let (start, end) = (first.start(), last.end());
            let mut all = forward;
            self.cap(&mut all, end, home);
            all.extend(reversed(&back));
            self.cap(&mut all, start, -out);
            self.put(all)?;
        }
        // Each is put on twice: once for what was taken off there, and once to fill it.
        for fold in folds {
            self.put(fold.clone())?;
            self.put(fold)?;
        }
        Ok(())
    }

    /// Refuses `more` segments beside those put down where they would be too many.
    fn room_for(&self, more: usize) -> Result<(), PathError> {
        let asked = self.segments + more;
        if asked > self.most {
            self.ran_out.set(true);
            return Err(PathError::TooManyLines { asked: asked as u64, most: self.most as u64 });
        }
        Ok(())
    }

    /// The end of a stroke at `at`, its path running `way` out of it: from the side on the left of that (toward less y
    /// for a path that runs along x) round to the other.
    fn cap(&self, to: &mut Vec<Curve>, at: Point, way: Point) {
        let (ahead, aside) = (way * self.half, right(way) * self.half);
        let (from, till) = (at - aside, at + aside);
        match self.stroke.cap {
            Cap::Butt => to.push(Curve::Line([from, till])),
            Cap::Round => {
                to.extend(round(at, self.half, -right(way), way, self.tolerance));
                to.extend(round(at, self.half, way, right(way), self.tolerance));
            }
            Cap::Square => {
                let corners = [from, from + ahead, till + ahead, till];
                to.extend(corners.windows(2).map(|pair| Curve::Line([pair[0], pair[1]])));
            }
        }
    }

    /// A path that is one point: what its two caps make, back to back.
    fn dot(&mut self, run: &Run) -> Result<(), PathError> {
        if self.stroke.cap == Cap::Butt {
            return Ok(());
        }
        let way = run.direction.unwrap_or(Point::new(1.0, 0.0));
        let mut all = Vec::new();
        self.cap(&mut all, run.at, way);
        self.cap(&mut all, run.at, -way);
        self.put(all)
    }

    /// Puts down a closed contour of these curves, each starting where the one before it ends but for rounding.
    fn put(&mut self, curves: Vec<Curve>) -> Result<(), PathError> {
        let Some(first) = curves.first() else { return Ok(()) };
        let start = first.start();
        let mut at = start;
        let mut segments = Vec::with_capacity(curves.len());
        for curve in &curves {
            // A line of no length draws nothing.
            if let Curve::Line([_, to]) = curve
                && *to == at
            {
                continue;
            }
            at = curve.end();
            segments.push(Segment::from(*curve));
        }
        self.room_for(segments.len())?;
        self.segments += segments.len();
        self.contours.push(Contour::new(start, segments, true)?);
        Ok(())
    }
}

/// The curves in the other order, each run the other way.
fn reversed(curves: &[Curve]) -> Vec<Curve> {
    curves.iter().rev().map(Curve::reversed).collect()
}

impl Path {
    /// The same, with a miter made only on the side `joined` says, the left or the right, and beveled on the other; a
    /// round join and a bevel are as asked on both sides. Of no more than `most` segments.
    pub(crate) fn stroked_within(
        &self,
        stroke: &Stroke,
        tolerance: f64,
        joined: [bool; 2],
        most: usize,
    ) -> Result<Self, Unmade> {
        checked(tolerance).map_err(Unmade::Path)?;
        stroke.check().map_err(Unmade::Path)?;
        let half = stroke.width / 2.0;
        let most = most.min(MOST_SEGMENTS);
        let ran_out = Cell::new(false);
        let mut outline = Outline { stroke, half, tolerance, contours: Vec::new(), segments: 0, joined, most, ran_out };
        let mut made = || {
            for contour in self.contours() {
                if stroke.dashes.iter().sum::<f64>() > 0.0 {
                    dash::dashed(contour, stroke, tolerance, |run| outline.run(run))?;
                } else {
                    let pieces = contour.curves().flat_map(side::smooth).collect();
                    outline.run(&Run { pieces, at: contour.start(), direction: None, closed: contour.closed() })?;
                }
            }
            Ok(())
        };
        match made() {
            Ok(()) => Ok(Self::new(outline.contours)),
            Err(error) if outline.ran_out.get() => Err(Unmade::Room(error)),
            Err(error) => Err(Unmade::Path(error)),
        }
    }

    /// What the path fills by `rule`, grown by `distance` on every side, or shrunk by as much where it is below 0: every
    /// point nearer the outline than that is put on, or taken off. Corners are joined by `join`, as a stroke's
    /// are. A miter is made only where the corner points the way it is moved: at convex corners when grown, and reflex ones
    /// when shrunk; the others are beveled, which there is exact, since what a bevel leaves out is already filled or empty.
    /// A round join is round at every corner, which is exact everywhere. A part thinner than twice the distance is gone
    /// when shrunk, and a neck parts it; parts nearer each other than that meet when grown, and a narrow hole closes.
    ///
    /// It is the path and a stroke of twice the distance, united or the one taken from the other, so it is right where
    /// moving the outline alone would cross itself. Open contours are filled as if closed, as everywhere.
    ///
    /// # Errors
    ///
    /// [`BooleanError::Path`] for a distance that is not finite and as for [`Path::stroked`], and as for
    /// [`combine`](crate::combine).
    pub fn offset(
        &self,
        distance: f64,
        join: Join,
        rule: FillRule,
        precision: &Precision,
    ) -> Result<Combined, BooleanError> {
        if !distance.is_finite() {
            return Err(BooleanError::Path(PathError::NotFinite { what: "the distance" }));
        }
        let outline = self.resolved(rule, precision)?;
        if distance == 0.0 {
            return Ok(outline);
        }
        let pen = Stroke { join, ..Stroke::new(2.0 * distance.abs()) };
        // What is filled is on the right of the resolved outline, so it grows to the left of it.
        let joined = [distance > 0.0, distance < 0.0];
        let edge = outline
            .path
            .stroked_within(&pen, precision.tolerance, joined, MOST_SEGMENTS)
            .map_err(|unmade| BooleanError::Path(unmade.into()))?;
        let operation = if distance > 0.0 { Operation::Union } else { Operation::Subtract };
        let answer = combine(&outline.path, &edge, FillRule::NonZero, operation, precision)?;
        Ok(Combined { flattened: outline.flattened + answer.flattened, ..answer })
    }
}
