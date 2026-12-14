//! Regions of an unbounded canvas.
//!
//! Ported from Argo's `argo-core` (`geom.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.
//!
//! Coordinates are signed and have no bounds: the canvas is infinite, and what costs is storage, which is sparse.
//! Nothing here grows a width and height describing "the document". Argo's arithmetic could overflow at the edges of
//! `i32`; here it saturates, and widths are measured in 64 bits, because a region may come from a hostile file.

use crate::hash::{ContentHasher, HashContent};

/// A half-open pixel region in canvas space: `x0..x1`, `y0..y1`.
///
/// Used both for what changed and for what is asked for. Coordinates are signed because the canvas has no origin
/// corner. A rect whose far edge is not past its near edge is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    /// The left edge, included.
    pub x0: i32,
    /// The top edge, included.
    pub y0: i32,
    /// The right edge, excluded.
    pub x1: i32,
    /// The bottom edge, excluded.
    pub y1: i32,
}

impl Rect {
    /// The empty rect at the origin.
    pub const EMPTY: Self = Self { x0: 0, y0: 0, x1: 0, y1: 0 };

    /// The rect with these edges, as given.
    #[must_use]
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// A rect of the given size with its top-left at `origin`; its far edges saturate at `i32::MAX`.
    #[must_use]
    pub const fn at(origin: (i32, i32), width: u32, height: u32) -> Self {
        Self {
            x0: origin.0,
            y0: origin.1,
            x1: origin.0.saturating_add_unsigned(width),
            y1: origin.1.saturating_add_unsigned(height),
        }
    }

    /// Nothing is inside.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    /// Columns inside; 0 for an empty rect. Every `i32` span fits a `u32`.
    #[must_use]
    pub const fn width(&self) -> u32 {
        span(self.x0, self.x1)
    }

    /// Rows inside; 0 for an empty rect.
    #[must_use]
    pub const fn height(&self) -> u32 {
        span(self.y0, self.y1)
    }

    /// Pixels inside: width times height, which every `i32` rect fits in a `u64`.
    #[must_use]
    pub const fn area(&self) -> u64 {
        self.width() as u64 * self.height() as u64
    }

    /// Whether the pixel at `(x, y)` is inside: the near edges included, the far edges not.
    #[must_use]
    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && y >= self.y0 && x < self.x1 && y < self.y1
    }

    /// The smallest rect holding both; an empty rect adds nothing.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    /// The overlap, or [`Rect::EMPTY`] where there is none.
    #[must_use]
    pub fn intersect(self, other: Self) -> Self {
        let r = Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        if r.is_empty() { Self::EMPTY } else { r }
    }

    /// Grown by `by` on every side, saturating; a negative `by` shrinks it. An operation with spatial reach (a blur,
    /// a wide stroke) grows the region asked of it into the region it must read. An empty rect stays as it is.
    #[must_use]
    pub const fn expand(self, by: i32) -> Self {
        if self.is_empty() {
            return self;
        }
        Self {
            x0: self.x0.saturating_sub(by),
            y0: self.y0.saturating_sub(by),
            x1: self.x1.saturating_add(by),
            y1: self.y1.saturating_add(by),
        }
    }

    /// Moved by `(dx, dy)`, saturating.
    #[must_use]
    pub const fn translate(self, dx: i32, dy: i32) -> Self {
        Self {
            x0: self.x0.saturating_add(dx),
            y0: self.y0.saturating_add(dy),
            x1: self.x1.saturating_add(dx),
            y1: self.y1.saturating_add(dy),
        }
    }
}

/// `to - from`, or 0 where it is not positive, measured in 64 bits.
const fn span(from: i32, to: i32) -> u32 {
    let d = to as i64 - from as i64;
    if d <= 0 { 0 } else { d as u32 }
}

impl HashContent for Rect {
    fn hash_content(&self, hasher: &mut ContentHasher) {
        hasher.tag("rect").i32(self.x0).i32(self.y0).i32(self.x1).i32(self.y1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rect_is_half_open() {
        let r = Rect::new(-2, -3, 4, 5);
        assert_eq!((r.width(), r.height(), r.area()), (6, 8, 48));
        assert!(r.contains(-2, -3), "the near corner is in");
        assert!(!r.contains(4, 0), "the far edge is out");
        assert!(r.contains(3, 4));
        assert!(Rect::EMPTY.is_empty());
        assert!(Rect::new(5, 0, 5, 10).is_empty(), "no columns is empty");
        assert!(Rect::new(5, 0, 1, 10).is_empty(), "inverted is empty");
        assert_eq!(Rect::new(5, 0, 1, 10).width(), 0);
        assert_eq!(Rect::at((10, 20), 3, 4), Rect::new(10, 20, 13, 24));
    }

    #[test]
    fn union_and_intersection() {
        let a = Rect::new(0, 0, 10, 10);
        let b = Rect::new(5, 5, 20, 8);
        assert_eq!(a.union(b), Rect::new(0, 0, 20, 10));
        assert_eq!(a.intersect(b), Rect::new(5, 5, 10, 8));
        assert_eq!(a.union(Rect::EMPTY), a, "empty adds nothing");
        assert_eq!(Rect::EMPTY.union(b), b);
        assert_eq!(a.intersect(Rect::new(10, 0, 20, 10)), Rect::EMPTY, "touching rects do not overlap");
    }

    #[test]
    fn expand_and_translate() {
        let a = Rect::new(0, 0, 10, 10);
        assert_eq!(a.expand(2), Rect::new(-2, -2, 12, 12));
        assert_eq!(a.expand(-2), Rect::new(2, 2, 8, 8));
        assert_eq!(Rect::EMPTY.expand(5), Rect::EMPTY, "an empty rect does not grow into a real one");
        assert_eq!(a.translate(-5, 3), Rect::new(-5, 3, 5, 13));
    }

    /// The edges of `i32` saturate rather than wrapping a rect inside out, and the widest rect is measured exactly.
    #[test]
    fn the_extremes_saturate_rather_than_wrapping() {
        let widest = Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert_eq!(widest.width(), u32::MAX);
        assert_eq!(widest.area(), u64::from(u32::MAX) * u64::from(u32::MAX));
        assert_eq!(widest.expand(1), widest);
        assert_eq!(
            Rect::new(0, 0, 1, 1).translate(i32::MAX, i32::MIN),
            Rect::new(i32::MAX, i32::MIN, i32::MAX, i32::MIN + 1)
        );
        assert_eq!(Rect::at((i32::MAX - 1, 0), u32::MAX, 1), Rect::new(i32::MAX - 1, 0, i32::MAX, 1));
    }

    #[test]
    fn its_content_hash_is_its_edges() {
        assert_eq!(Rect::new(1, 2, 3, 4).content_hash(), Rect::new(1, 2, 3, 4).content_hash());
        assert_ne!(Rect::new(1, 2, 3, 4).content_hash(), Rect::new(2, 1, 3, 4).content_hash());
    }
}
