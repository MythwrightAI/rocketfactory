//! The two sides of a stroke, made piece by piece.

use super::Join;
use crate::arc::{arc, right};
use crate::roots::crossings;
use crate::{Curve, Point};

/// How many times a stretch of a moved curve, or of the centres, is halved at most: far enough for a curve that turns
/// about within a millionth of a millionth of its length. What is made is counted as it is made, so the depth bounds no
/// work; the count does.
const DEEPEST: u32 = 40;

/// Cuts `curve` where it stands still, into pieces that each have a direction everywhere between their ends: none for a
/// curve that is one point. A cubic stands still at a cusp, and a curve folded onto a line where it turns back.
pub(super) fn smooth(curve: Curve) -> Vec<Curve> {
    let hull = curve.hull();
    let reach = hull.width().max(hull.height());
    if reach == 0.0 {
        return Vec::new();
    }
    let points = curve.map(|p| p - curve.start());
    // The speed is least where the velocity and its change are square: their dot product, a polynomial.
    let mut dot = [0.0; 4];
    let count = match points {
        Curve::Line(_) => return vec![curve],
        Curve::Quadratic([a, b, c]) => {
            let v = [(b - a) * 2.0, ((c - b) - (b - a)) * 2.0];
            (dot[0], dot[1]) = (v[0].dot(v[1]), v[1].dot(v[1]));
            2
        }
        Curve::Cubic([a, b, c, d]) => {
            let (p, q, r) = (b - a, c - b, d - c);
            let v = [p * 3.0, (q - p) * 6.0, ((r - q) - (q - p)) * 3.0];
            dot = [v[0].dot(v[1]), v[1].dot(v[1]) + 2.0 * v[0].dot(v[2]), 3.0 * v[1].dot(v[2]), 2.0 * v[2].dot(v[2])];
            4
        }
    };
    let mut pieces = Vec::new();
    let mut from = 0.0;
    for &t in crossings(&dot[..count]).as_slice() {
        if t > 1e-6 && t < 1.0 - 1e-6 && curve.velocity(t).length() < reach * 1e-5 {
            pieces.push(curve.between(from, t));
            from = t;
        }
    }
    pieces.push(if from == 0.0 { curve } else { curve.between(from, 1.0) });
    pieces
}

/// The sides of one run: the one on its left, forward, and the one on its right, also as the run goes, to be turned
/// round when both are whole.
pub(super) struct Sides {
    pub(super) forward: Vec<Curve>,
    pub(super) back: Vec<Curve>,
    /// What the sides took off where they ran backward, as contours that put it on.
    pub(super) folds: Vec<Vec<Curve>>,
    half: f64,
    tolerance: f64,
    /// Where each side has come to: the left, the right.
    at: [Point; 2],
    /// How many more segments may be made, on either side and in the folds.
    pub(super) left: usize,
    /// Which sides are mitered as asked at the corners they are outside of: the left, the right. The other is beveled
    /// where a miter is asked; a round join is round on both, which is exact on either.
    joined: [bool; 2],
}

/// The segments a run may still make ran out.
#[derive(Debug)]
pub(super) struct Full;

/// Takes one from `left`, or says that none was left.
fn take(left: &mut usize) -> Result<(), Full> {
    *left = left.checked_sub(1).ok_or(Full)?;
    Ok(())
}

impl Sides {
    pub(super) fn new(start: Point, way: Point, half: f64, tolerance: f64, left: usize, joined: [bool; 2]) -> Self {
        let out = right(way) * half;
        Self {
            forward: Vec::new(),
            back: Vec::new(),
            folds: Vec::new(),
            half,
            tolerance,
            at: [start - out, start + out],
            left,
            joined,
        }
    }

    pub(super) fn segments(&self) -> usize {
        self.forward.len() + self.back.len() + self.folds.iter().map(Vec::len).sum::<usize>()
    }

    /// Runs both sides along `piece`, or stops where more would be made than are left.
    pub(super) fn along(&mut self, piece: &Curve) -> Result<(), Full> {
        for side in 0..2 {
            let moved = Moved { curve: piece, by: if side == 0 { -self.half } else { self.half } };
            let to = if side == 0 { &mut self.forward } else { &mut self.back };
            let mut fold: Option<Fold> = None;
            for (t0, t1, stretch) in moved.stretches(self.tolerance, &mut self.left)? {
                // Each starts where the one before it ended, to the bit.
                let stretch = stretch.with_ends(self.at[side], stretch.end());
                self.at[side] = stretch.end();
                to.push(stretch);
                if moved.over(0.5 * (t0 + t1)) > 1.0 {
                    fold.get_or_insert_with(|| Fold::at(moved.centre(t0))).go_on(
                        &moved,
                        t0,
                        t1,
                        stretch,
                        self.tolerance,
                        &mut self.left,
                    )?;
                } else if let Some(fold) = fold.take() {
                    self.folds.push(fold.close(moved.by));
                }
            }
            self.folds.extend(fold.map(|fold| fold.close(moved.by)));
        }
        Ok(())
    }

    /// Joins the sides round the corner `at`, which the run comes to going `from` and leaves going `to`.
    pub(super) fn join(&mut self, at: Point, from: Point, to: Point, join: Join) {
        let ends = [at - right(to) * self.half, at + right(to) * self.half];
        let (turn, on) = (from.cross(to), from.dot(to));
        // Turning right, the corner's outside is its left.
        let outside = usize::from(turn < 0.0);
        for (side, sign) in [(0, -1.0), (1, 1.0)] {
            let (start, end) = (self.at[side], ends[side]);
            let curves = if side == 0 { &mut self.forward } else { &mut self.back };
            if start.distance(end) <= self.tolerance * 1e-3 && on > 0.0 {
                // It goes straight on, but for rounding.
                curves.push(Curve::Line([start, end]));
            } else if side != outside {
                curves.extend([Curve::Line([start, at]), Curve::Line([at, end])]);
            } else {
                let (u, v) = (right(from) * sign, right(to) * sign);
                let join = match join {
                    Join::Miter { .. } if !self.joined[side] => Join::Bevel,
                    join => join,
                };
                match join {
                    Join::Round if on < 0.0 => {
                        // More than a quarter turn goes by way of its middle, which for half a turn is straight on.
                        let middle = (from - to).unit().unwrap_or(from);
                        curves.extend(round(at, self.half, u, middle, self.tolerance));
                        curves.extend(round(at, self.half, middle, v, self.tolerance));
                    }
                    Join::Round => curves.extend(round(at, self.half, u, v, self.tolerance)),
                    // The point is 1 / cos(half the turn) half widths out, and 2 / (1 + cos(turn)) is that squared.
                    Join::Miter { limit } if 2.0 <= limit * limit * (1.0 + on) => {
                        let tip = at + (u + v) * (self.half / (1.0 + on));
                        curves.extend([Curve::Line([start, tip]), Curve::Line([tip, end])]);
                    }
                    Join::Miter { .. } | Join::Bevel => curves.push(Curve::Line([start, end])),
                }
            }
            self.at[side] = end;
        }
    }
}

/// The arc of the circle of radius `half` about `at` from the way `from` to the way `to`, a quarter turn apart at most,
/// within `tolerance`.
pub(super) fn round(at: Point, half: f64, from: Point, to: Point, tolerance: f64) -> impl Iterator<Item = Curve> {
    arc(from, to, half, tolerance).map(move |cubic| Curve::Cubic(cubic.map(|way| at + way * half)))
}

/// A curve moved to its right by `by`, or to its left by less than 0.
struct Moved<'a> {
    curve: &'a Curve,
    by: f64,
}

impl Moved<'_> {
    /// Where the moved curve is at `t`, how fast it moves, and how tightly the curve itself turns there (above 0 to the
    /// right).
    fn at(&self, t: f64) -> (Point, Point, f64) {
        let curve = self.curve;
        let way = curve.direction(t).unwrap_or(Point::new(1.0, 0.0));
        // At an end where the curve stands still its turning is read a little within it.
        let speed = curve.velocity(t).length();
        let hull = curve.hull();
        let still = speed < (hull.width() + hull.height()) * 1e-9;
        let (near, velocity) = if still {
            let near = if t < 0.5 { t + 1e-4 } else { t - 1e-4 };
            (near, curve.velocity(near))
        } else {
            (t, curve.velocity(t))
        };
        let squared = velocity.dot(velocity);
        // How fast the direction turns, for each step of t; and, over the speed, for each step along the curve.
        let turning = if squared > 0.0 { velocity.cross(curve.acceleration(near)) / squared } else { 0.0 };
        let tight = if squared > 0.0 { turning / squared.sqrt() } else { 0.0 };
        (curve.at(t) + right(way) * self.by, way * (speed - self.by * turning), tight)
    }

    /// How many times over the moved curve is past the centre the curve turns about at `t`: past 1 it runs backward there.
    fn over(&self, t: f64) -> f64 {
        if let Curve::Line(_) = self.curve { 0.0 } else { self.by * self.at(t).2 }
    }

    /// That centre, where the moved curve is past it; and elsewhere the moved curve itself.
    fn centre(&self, t: f64) -> Point {
        let ((at, ..), curve) = (self.at(t), self.curve.at(t));
        curve + (at - curve) * (1.0 / self.over(t).max(1.0))
    }

    /// The moved curve as cubics within the tolerance, each with the stretch it stands for, and each running one way
    /// throughout: where the curve begins or ends to turn tighter than it is moved, the moved curve stands still and
    /// turns back, and is cut.
    fn stretches(&self, tolerance: f64, left: &mut usize) -> Result<Vec<(f64, f64, Curve)>, Full> {
        let mut first = Vec::new();
        self.follow(0.0, 1.0, tolerance, 0, &mut first, left)?;
        // The stretches are the shorter the tighter the curve turns, so they say where to look.
        let mut cuts = vec![0.0];
        for &(t0, t1, _) in &first {
            for i in 0..4 {
                let at = |i: i32| t0 + (t1 - t0) * (f64::from(i) / 4.0);
                let (mut a, mut b) = (at(i), at(i + 1));
                let back = self.over(a) > 1.0;
                if back != (self.over(b) > 1.0) {
                    for _ in 0..50 {
                        let middle = 0.5 * (a + b);
                        if (self.over(middle) > 1.0) == back { a = middle } else { b = middle }
                    }
                    cuts.push(0.5 * (a + b));
                }
            }
        }
        if cuts.len() == 1 {
            return Ok(first);
        }
        // They are made again, cut, and let go of.
        *left += first.len();
        drop(first);
        cuts.push(1.0);
        let mut stretches = Vec::new();
        for pair in cuts.windows(2).filter(|pair| pair[0] < pair[1]) {
            self.follow(pair[0], pair[1], tolerance, 0, &mut stretches, left)?;
        }
        Ok(stretches)
    }

    /// The moved curve from `t0` to `t1`, as cubics within the tolerance, each with the stretch it stands for.
    fn follow(
        &self,
        t0: f64,
        t1: f64,
        tolerance: f64,
        deep: u32,
        out: &mut Vec<(f64, f64, Curve)>,
        left: &mut usize,
    ) -> Result<(), Full> {
        let ((a, u, _), (b, v, _)) = (self.at(t0), self.at(t1));
        if let Curve::Line(_) = self.curve {
            take(left)?;
            out.push((t0, t1, Curve::Line([a, b])));
            return Ok(());
        }
        let third = (t1 - t0) / 3.0;
        let cubic = Curve::Cubic([a, a + u * third, b - v * third, b]);
        let near = [0.25, 0.5, 0.75].iter().all(|&s| {
            let (at, ..) = self.at(t0 + (t1 - t0) * s);
            cubic.at(s).distance(at) <= tolerance / 2.0
        });
        if near || deep == DEEPEST {
            take(left)?;
            out.push((t0, t1, cubic));
            return Ok(());
        }
        let middle = 0.5 * (t0 + t1);
        self.follow(t0, middle, tolerance, deep + 1, out, left)?;
        self.follow(middle, t1, tolerance, deep + 1, out, left)
    }
}

/// What lies between a moved curve and the centres the curve turns about, where it is past them: to be put back as a
/// contour of its own. Its one side is the moved curve's own cubics, so that what it puts back is bounded just as what
/// was taken off is.
struct Fold {
    side: Vec<Curve>,
    centres: Vec<Point>,
    /// The centre at the end of what it has gone along.
    end: Point,
}

impl Fold {
    /// One that begins where the path turns about `centre`.
    fn at(centre: Point) -> Self {
        Self { side: Vec::new(), centres: vec![centre], end: centre }
    }

    /// Goes on along `stretch`, the moved curve from `t0` to `t1`.
    ///
    /// The centres are a curve that every line square to the path touches, so all that those lines pass over is on its
    /// outer side. It is followed by points on it with lines between them, which are on its inner side or on it: what is
    /// put back is all of that and less than the tolerance more. Lines that touched it would leave a hair of it out, and
    /// that would be a hole.
    fn go_on(
        &mut self,
        moved: &Moved<'_>,
        t0: f64,
        t1: f64,
        stretch: Curve,
        tolerance: f64,
        left: &mut usize,
    ) -> Result<(), Full> {
        take(left)?;
        self.side.push(stretch);
        let to = moved.centre(t1);
        self.follow(moved, (t0, self.end), (t1, to), tolerance, 0, left)?;
        self.end = to;
        Ok(())
    }

    /// The centres from one to another, as points whose lines stray from them by less than the tolerance.
    fn follow(
        &mut self,
        moved: &Moved<'_>,
        from: (f64, Point),
        to: (f64, Point),
        tolerance: f64,
        deep: u32,
        left: &mut usize,
    ) -> Result<(), Full> {
        let t = 0.5 * (from.0 + to.0);
        let middle = moved.centre(t);
        let along = to.1 - from.1;
        let off = (middle - from.1).cross(along).abs() / along.length().max(f64::MIN_POSITIVE);
        // Where they turn back on themselves, at the path's tightest, the middle is past an end and near the line.
        let between = (middle - from.1).dot(along) >= 0.0 && (middle - to.1).dot(along) <= 0.0;
        if deep < 2 || (deep < DEEPEST && !(off <= tolerance / 2.0 && between)) {
            self.follow(moved, from, (t, middle), tolerance, deep + 1, left)?;
            self.follow(moved, (t, middle), to, tolerance, deep + 1, left)
        } else {
            take(left)?;
            self.centres.push(to.1);
            Ok(())
        }
    }

    /// The contour round it, clockwise on a screen, for a side moved by `by`.
    fn close(mut self, by: f64) -> Vec<Curve> {
        let (start, end) = (self.side[0].start(), self.side[self.side.len() - 1].end());
        let mut back = vec![end];
        back.extend(self.centres.iter().rev());
        back.push(start);
        self.side.extend(back.windows(2).map(|pair| Curve::Line([pair[0], pair[1]])));
        if by > 0.0 { self.side } else { super::reversed(&self.side) }
    }
}
