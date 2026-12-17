//! What an outline is drawn through: a pen given each contour's start, its lines and curves, and its close, in 16.16 font
//! units, y up. Quadratic curves stay quadratic, as TrueType draws them, and cubic ones cubic, as CFF does.

use crate::fixed::{MOST_UNITS, ONE, Point};

/// What draws an outline. A contour begins with [`Pen::move_to`] and ends with [`Pen::close`], which closes it with a
/// line back to its start where its last segment does not end there.
pub trait Pen {
    /// A contour begins at `to`.
    fn move_to(&mut self, to: Point);
    /// A line to `to`.
    fn line_to(&mut self, to: Point);
    /// A quadratic curve through `control` to `to`.
    fn quad_to(&mut self, control: Point, to: Point);
    /// A cubic curve through `first` and `second` to `to`.
    fn cubic_to(&mut self, first: Point, second: Point, to: Point);
    /// The contour ends.
    fn close(&mut self);
}

/// A pen that keeps nothing: what a read draws every glyph through, counting its points and the farthest of them.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counting {
    pub(crate) points: u64,
    pub(crate) reach: i64,
}

impl Counting {
    fn saw(&mut self, point: Point) {
        self.points += 1;
        self.reach = self.reach.max(point.reach());
    }

    /// Whether every point it saw is within [`MOST_UNITS`].
    pub(crate) const fn within(&self) -> bool {
        self.reach <= MOST_UNITS * ONE
    }
}

impl Pen for Counting {
    fn move_to(&mut self, to: Point) {
        self.saw(to);
    }

    fn line_to(&mut self, to: Point) {
        self.saw(to);
    }

    fn quad_to(&mut self, control: Point, to: Point) {
        self.saw(control);
        self.saw(to);
    }

    fn cubic_to(&mut self, first: Point, second: Point, to: Point) {
        self.saw(first);
        self.saw(second);
        self.saw(to);
    }

    fn close(&mut self) {}
}
