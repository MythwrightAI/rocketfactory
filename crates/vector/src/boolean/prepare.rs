//! What is done to two paths before they are put on the grid, so that what they share is shared there too.
//!
//! Two shapes rarely share an edge whole: one was cut from the other, or one's side runs along part of the other's. Put
//! on the grid each by itself, the lines of the two would lie a hair apart and leave a sliver between them. So, with
//! "near" a few grid steps:
//!
//! 1. a curve that passes that near the end of another is split there, at that end exactly, so of two ends that near
//!    each other one is the other's;
//! 2. two stretches between the same two points that run along each other are made one stretch.

use super::BooleanError;
use super::snap::Tally;
use super::tree::Tree;
use crate::{Bounds, Curve, Path, Point};

/// A stretch of a curve, to be flattened and put on the grid.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stretch {
    pub(crate) curve: Curve,
    /// The curve it is a stretch of, and where on it its start and end are.
    pub(crate) origin: u32,
    pub(crate) t: (f64, f64),
    pub(crate) operand: u8,
}

/// The curves that bound what `paths` fill, and the stretches they are split into: `most` splits at most.
pub(crate) fn prepare(
    paths: &[&Path],
    near: f64,
    most: u64,
    asked: &Tally,
) -> Result<(Vec<Curve>, Vec<Stretch>), BooleanError> {
    let count = paths.iter().flat_map(|path| path.contours()).map(|contour| contour.segments().len() + 1).sum();
    let mut curves = Vec::with_capacity(count);
    let mut operands = Vec::with_capacity(count);
    for (path, operand) in paths.iter().zip(0u8..) {
        for curve in path.contours().iter().flat_map(crate::Contour::outline) {
            // A curve that is one point bounds nothing, and the contour is as closed without it.
            if curve.points().iter().any(|&p| p != curve.start()) {
                curves.push(curve);
                operands.push(operand);
            }
        }
    }
    let mut ends: Vec<Point> = Vec::with_capacity(2 * curves.len());
    curves.iter().for_each(|curve: &Curve| ends.extend([curve.start(), curve.end()]));
    ends.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    ends.dedup();

    let hulls: Vec<Bounds> = curves.iter().map(Curve::hull).collect();
    let tree = Tree::new(&hulls);
    let parts = Tally::new("lines", most);
    let mut splits: Vec<(u32, f64, Point)> = Vec::new();
    for &end in &ends {
        let boxes = tree.each_near(
            |held| held.distance(end) <= near,
            |c| {
                let curve = &curves[c as usize];
                // The nearest point of a curve costs as much as asking some hundred boxes, and is counted as that before
                // it is sought; once that is too many no more are.
                if curve.start() == end || curve.end() == end || !asked.within() {
                    return;
                }
                asked.add(cost(curve));
                let (t, point) = curve.nearest(end);
                // Each makes a line more at least. One end may be on every curve, and every end on as many.
                if t > 0.0 && t < 1.0 && point.distance(end) <= near && parts.add(1) {
                    splits.push((c, t, end));
                }
            },
        );
        asked.add(boxes);
        asked.held()?;
        parts.held()?;
    }
    splits.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));

    let mut stretches = Vec::with_capacity(curves.len() + splits.len());
    let mut splits = splits.into_iter().peekable();
    for ((curve, &operand), origin) in curves.iter().zip(&operands).zip(0u32..) {
        let mut from = (0.0, curve.start());
        let mut put = |from: (f64, Point), to: (f64, Point)| {
            let part = if (from.0, to.0) == (0.0, 1.0) { *curve } else { curve.between(from.0, to.0) };
            stretches.push(Stretch { curve: part.with_ends(from.1, to.1), origin, t: (from.0, to.0), operand });
        };
        while let Some((_, t, at)) = splits.next_if(|split| split.0 == origin) {
            if t > from.0 {
                put(from, (t, at));
                from = (t, at);
            }
        }
        put(from, (1.0, curve.end()));
    }
    share(&mut stretches, near);
    Ok((curves, stretches))
}

/// What the nearest point of a curve takes, in boxes asked: measured at some 1.3 µs for a cubic, where a box is asked in
/// 2 or 3 ns.
const fn cost(curve: &Curve) -> u64 {
    match curve {
        Curve::Line(_) => 16,
        Curve::Quadratic(_) => 256,
        Curve::Cubic(_) => 512,
    }
}

/// Makes stretches between the same two points that run along each other one: the first's curve is all of theirs.
fn share(stretches: &mut [Stretch], near: f64) {
    let key = |s: &Stretch| {
        let (a, b) = (s.curve.start(), s.curve.end());
        let (a, b) = if b.before(a) { (b, a) } else { (a, b) };
        [a.x, a.y, b.x, b.y].map(f64::to_bits)
    };
    let mut order: Vec<([u64; 4], usize)> = stretches.iter().map(key).zip(0..).collect();
    order.sort_unstable();
    for together in order.chunk_by(|a, b| a.0 == b.0) {
        // The first of each kind met among these: a handful, and one where nothing is shared.
        let mut kinds: Vec<Stretch> = Vec::new();
        for &(_, i) in together {
            let here = stretches[i];
            let same = kinds.iter().find_map(|kind| {
                if here.curve.runs_along(&kind.curve, near) {
                    return Some(*kind);
                }
                let back = Stretch { curve: kind.curve.reversed(), t: (kind.t.1, kind.t.0), ..*kind };
                here.curve.runs_along(&back.curve, near).then_some(back)
            });
            match same {
                Some(same) => stretches[i] = Stretch { operand: here.operand, ..same },
                // Past a few, they are many curves between two points, and no two of them one: left as they are.
                None if kinds.len() < 16 => kinds.push(here),
                None => {}
            }
        }
    }
}

impl Curve {
    /// The same curve with its ends moved to `start` and `end`, each control point going with the end it is nearest.
    pub(crate) fn with_ends(&self, start: Point, end: Point) -> Self {
        let (by, to) = (start - self.start(), end - self.end());
        match *self {
            Self::Line(_) => Self::Line([start, end]),
            Self::Quadratic([_, c, _]) => Self::Quadratic([start, c + (by + to) * 0.5, end]),
            Self::Cubic([_, c, d, _]) => Self::Cubic([start, c + by, d + to, end]),
        }
    }

    /// Whether this and `other`, which start and end at the same points, are one curve but for what is near: the same
    /// control points, or both as good as the line between their ends.
    fn runs_along(&self, other: &Self, near: f64) -> bool {
        if self.start() != other.start() || self.end() != other.end() {
            return false;
        }
        let straight = |curve: &Self| {
            let (a, along) = (curve.start(), curve.end() - curve.start());
            let length = along.dot(along);
            length > 0.0
                && curve.points().iter().all(|&p| {
                    let t = along.dot(p - a) / length;
                    (0.0..=1.0).contains(&t) && a.lerp(curve.end(), t).distance(p) <= near
                })
        };
        if straight(self) && straight(other) {
            return true;
        }
        // A part of a curve has the same control points wherever the cut was made from, but for rounding and for what
        // its ends were moved by.
        let (a, b) = (self.to_cubic(), other.to_cubic());
        a.iter().zip(&b).all(|(p, q)| p.distance(*q) <= 4.0 * near)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_are_counted_as_they_are_found() {
        // Twenty slivers along one line, each with its ends on nearly every other's side.
        let slivers: Path = (0..20)
            .flat_map(|i| {
                let x = f64::from(i);
                let drawn = Path::build().move_to(x, 0.0).line_to(x + 100.0, 0.0).line_to(x + 50.0, -1.0 - x);
                drawn.close().finish().expect("a sliver").contours().to_vec()
            })
            .collect();
        let split = |most| {
            let asked = Tally::new("comparisons of two edges", u64::MAX);
            prepare(&[&slivers], 1e-4, most, &asked).map(|(_, stretches)| stretches.len())
        };
        // Of 60 sides, each of the 20 along the line is split at 19 others' starts or ends.
        for _ in 0..3 {
            assert_eq!(split(380), Ok(60 + 380));
            assert_eq!(split(379), Err(BooleanError::TooMany { what: "lines", most: 379 }));
        }
    }

    #[test]
    fn no_nearest_place_is_sought_once_the_limit_is_passed() {
        // The end of one line within the hulls of a thousand cubics, which begin and end together. Where those begin takes
        // some 2,000 boxes and no nearest place; then the line's end would take a thousand, and the limit is passed at the
        // thirtieth or so.
        let mut drawn = Path::build().move_to(0.0, 3.0).line_to(0.0, 1.0);
        for i in 0..1_000 {
            let x = f64::from(i);
            drawn = drawn.move_to(-9.0, 9.0).cubic_to((-9.0 - x, -90.0), (9.0 + x, 50.0), (9.0, -9.0));
        }
        let path = drawn.finish().expect("a path");
        let most = 20_000;
        let asked = Tally::new("comparisons of two edges", most);
        let refused = prepare(&[&path], 1e-4, 1 << 20, &asked);
        assert_eq!(refused.map(|_| ()), Err(BooleanError::TooMany { what: "comparisons of two edges", most }));
        // No more than one past the limit, and the boxes of one search.
        let counted = asked.counted();
        assert!(counted > most && counted < most + 512 + 2_200, "{counted} counted past {most}");
    }

    #[test]
    fn only_the_first_sixteen_stretches_can_lend_their_origin() {
        let stretch = |origin: u32| {
            let curve =
                Curve::Quadratic([Point::default(), Point::new(1.0, f64::from(origin + 1)), Point::new(2.0, 0.0)]);
            Stretch { origin, curve, t: (0.0, 1.0), operand: 0 }
        };
        let mut pieces: Vec<_> = (0..17).map(stretch).collect();
        // The first half of each longer quadratic is exactly the corresponding stretch.
        for i in [15, 16] {
            let parent = Curve::Quadratic([
                Point::default(),
                Point::new(2.0, 2.0 * f64::from(i + 1)),
                Point::new(4.0, -4.0 * f64::from(i + 1)),
            ]);
            let curve = parent.split(0.5).0;
            assert_eq!(curve, stretch(i).curve);
            pieces.push(Stretch { curve, origin: i + 2, t: (0.0, 0.5), operand: 1 });
        }
        share(&mut pieces, 1e-4);
        assert_eq!((pieces[17].origin, pieces[17].t), (15, (0.0, 1.0)));
        assert_eq!((pieces[18].origin, pieces[18].t), (18, (0.0, 0.5)));
    }
}
