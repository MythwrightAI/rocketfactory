//! A path, and building one.

use rocketfactory_core::{ContentHasher, HashContent};

use crate::{Affine, Bounds, Contour, PathError, Point, Segment};

/// A path: contours of lines and curves. A plain value, and a checked one: every number in it is finite and within
/// [`MOST_COORDINATE`](crate::MOST_COORDINATE) of the origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    contours: Vec<Contour>,
}

impl Path {
    /// The path of these contours.
    #[must_use]
    pub const fn new(contours: Vec<Contour>) -> Self {
        Self { contours }
    }

    /// A path to be drawn a segment at a time.
    #[must_use]
    pub const fn build() -> PathBuilder {
        PathBuilder { contours: Vec::new(), open: None, refused: None }
    }

    /// Its contours, in order.
    #[must_use]
    pub fn contours(&self) -> &[Contour] {
        &self.contours
    }

    /// Whether it draws nothing at all: no contour has a segment.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.contours.iter().all(|contour| contour.segments().is_empty())
    }

    /// The smallest box holding it, its curves as they run and not their control points; `None` where it has no
    /// contour.
    #[must_use]
    pub fn bounds(&self) -> Option<Bounds> {
        self.contours
            .iter()
            .map(|contour| contour.curves().fold(Bounds::of(contour.start()), |b, curve| b.union(curve.bounds())))
            .reduce(Bounds::union)
    }

    /// The sum of its contours' areas ([`Contour::area`]): a contour run the other way is taken off, which for a
    /// hole drawn so is the area filled.
    #[must_use]
    pub fn area(&self) -> f64 {
        self.contours.iter().map(Contour::area).sum()
    }

    /// The same, every contour run the other way.
    #[must_use]
    pub fn reversed(&self) -> Self {
        Self { contours: self.contours.iter().map(Contour::reversed).collect() }
    }

    /// The path taken through `affine`: its points are, and a curve's points taken so make the curve taken so.
    ///
    /// # Errors
    ///
    /// [`PathError::NotFinite`] or [`PathError::OutOfRange`] where a point would land where no path may be.
    pub fn transformed(&self, affine: &Affine) -> Result<Self, PathError> {
        let to = |p: Point| Point::from(affine.apply((p.x, p.y)));
        let contours = self.contours.iter().map(|contour| {
            let segments = contour.segments().iter().map(|segment| match *segment {
                Segment::Line(p) => Segment::Line(to(p)),
                Segment::Quadratic(c, p) => Segment::Quadratic(to(c), to(p)),
                Segment::Cubic(c, d, p) => Segment::Cubic(to(c), to(d), to(p)),
            });
            Contour::new(to(contour.start()), segments.collect(), contour.closed())
        });
        Ok(Self { contours: contours.collect::<Result<_, _>>()? })
    }
}

impl FromIterator<Contour> for Path {
    fn from_iter<I: IntoIterator<Item = Contour>>(contours: I) -> Self {
        Self { contours: contours.into_iter().collect() }
    }
}

impl HashContent for Path {
    fn hash_content(&self, hasher: &mut ContentHasher) {
        hasher.tag("vector.path").u64(self.contours.len() as u64);
        for contour in &self.contours {
            hasher.f64(contour.start().x).f64(contour.start().y).bool(contour.closed());
            hasher.u64(contour.segments().len() as u64);
            for segment in contour.segments() {
                let curve = segment.after(contour.start());
                let points = &curve.points()[1..];
                hasher.u8(points.len() as u8);
                for p in points {
                    hasher.f64(p.x).f64(p.y);
                }
            }
        }
    }
}

/// Draws a path a segment at a time. What is wrong is kept and said once, by [`PathBuilder::finish`], so a path reads
/// as one sentence.
#[derive(Clone, Debug)]
pub struct PathBuilder {
    contours: Vec<Contour>,
    /// The contour being drawn: where it starts, its segments, and whether a move started it (and not a close).
    open: Option<(Point, Vec<Segment>, bool)>,
    refused: Option<PathError>,
}

impl PathBuilder {
    /// Lifts the pen and starts a contour at `(x, y)`, the one before left open.
    #[must_use]
    pub fn move_to(mut self, x: f64, y: f64) -> Self {
        self.put(false);
        self.open = Some((Point::new(x, y), Vec::new(), true));
        self
    }

    /// A line to `(x, y)`.
    #[must_use]
    pub fn line_to(self, x: f64, y: f64) -> Self {
        self.segment(Segment::Line(Point::new(x, y)))
    }

    /// A quadratic by `control` to `end`.
    #[must_use]
    pub fn quadratic_to(self, control: (f64, f64), end: (f64, f64)) -> Self {
        self.segment(Segment::Quadratic(control.into(), end.into()))
    }

    /// A cubic by `first` and `second` to `end`.
    #[must_use]
    pub fn cubic_to(self, first: (f64, f64), second: (f64, f64), end: (f64, f64)) -> Self {
        self.segment(Segment::Cubic(first.into(), second.into(), end.into()))
    }

    /// Closes the contour. What is drawn next without a move starts where this contour did.
    #[must_use]
    pub fn close(mut self) -> Self {
        let start = self.open.as_ref().map(|(start, ..)| *start);
        if start.is_none() {
            self.refused.get_or_insert(PathError::NoStart);
        }
        self.put(true);
        self.open = start.map(|start| (start, Vec::new(), false));
        self
    }

    /// The path drawn. A move nothing was drawn from leaves no contour; a move closed at once leaves a point alone.
    ///
    /// # Errors
    ///
    /// The first thing that was wrong: [`PathError::NoStart`] for a segment or a close before any move,
    /// [`PathError::NotFinite`] or [`PathError::OutOfRange`] for a point no path may have.
    pub fn finish(mut self) -> Result<Path, PathError> {
        self.put(false);
        match self.refused {
            Some(why) => Err(why),
            None => Ok(Path { contours: self.contours }),
        }
    }

    /// Where the pen is, if it was put down.
    pub(crate) fn at(&self) -> Option<Point> {
        self.open.as_ref().map(|(start, segments, _)| segments.last().map_or(*start, Segment::end))
    }

    fn segment(mut self, segment: Segment) -> Self {
        match &mut self.open {
            Some((_, segments, _)) => segments.push(segment),
            None => {
                self.refused.get_or_insert(PathError::NoStart);
            }
        }
        self
    }

    /// Puts down the contour being drawn, where there is one to speak of.
    fn put(&mut self, closed: bool) {
        if let Some((start, segments, moved)) = self.open.take() {
            match Contour::new(start, segments, closed) {
                Ok(contour) if (closed && moved) || !contour.segments().is_empty() => self.contours.push(contour),
                Ok(_) => {}
                Err(why) => {
                    self.refused.get_or_insert(why);
                }
            }
        }
    }
}
