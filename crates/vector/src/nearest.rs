//! The point of a path nearest a point.
//!
//! The distance to a curve is least at one of its ends or where the line to the point stands square on the curve:
//! where `(curve(t) - point) · velocity(t)`, of degree 5 for a cubic, crosses zero. Every crossing is found and
//! compared, so a nearer bend is never missed for a near one that was found first.

use crate::roots::crossings;
use crate::{Curve, Path, Point};

/// The place of a path nearest a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    /// Which contour.
    pub contour: usize,
    /// Which of the contour's curves ([`Contour::curves`](crate::Contour::curves)): its segment of the same number, or
    /// the line that closes it.
    pub segment: usize,
    /// Where on that curve, 0 to 1.
    pub t: f64,
    /// The point there.
    pub point: Point,
    /// How far it is from the point asked about.
    pub distance: f64,
}

impl Path {
    /// The place of the path nearest `to`, the first along it where several are as near; `None` where the path has no
    /// contour or `to` is not finite. The inside is not looked at: a point well inside a shape is nearest its outline.
    #[must_use]
    pub fn nearest(&self, to: Point) -> Option<Nearest> {
        if !to.is_finite() {
            return None;
        }
        let mut best: Option<Nearest> = None;
        let mut offer = |contour, segment, t, point: Point| {
            let distance = point.distance(to);
            if best.is_none_or(|b| distance < b.distance) {
                best = Some(Nearest { contour, segment, t, point, distance });
            }
            best.map_or(f64::INFINITY, |b| b.distance)
        };
        for (c, contour) in self.contours().iter().enumerate() {
            let mut reach = offer(c, 0, 0.0, contour.start());
            for (s, curve) in contour.curves().enumerate() {
                // A curve lies inside its points' box, so one whose box is further than the best is passed over.
                if curve.hull().distance(to) < reach {
                    for &t in square_on(&curve, to).as_slice() {
                        offer(c, s, t, curve.at(t));
                    }
                    reach = offer(c, s, 1.0, curve.end());
                }
            }
        }
        best
    }
}

impl Curve {
    /// Where on the curve is nearest `to`, and the point there.
    pub(crate) fn nearest(&self, to: Point) -> (f64, Point) {
        let mut best = (0.0, self.start());
        for &t in square_on(self, to).as_slice().iter().chain(&[1.0]) {
            let point = self.at(t);
            if point.distance(to) < best.1.distance(to) {
                best = (t, point);
            }
        }
        best
    }
}

/// Where the line from `to` stands square on the curve, the way its distance changes from shrinking to growing or back.
fn square_on(curve: &Curve, to: Point) -> crate::roots::Roots {
    // The curve less `to`, as a polynomial in t.
    let mut c = [Point::default(); 4];
    let count = match curve.map(|p| p - to) {
        Curve::Line([a, b]) => {
            c[..2].copy_from_slice(&[a, b - a]);
            2
        }
        Curve::Quadratic([a, b, d]) => {
            c[..3].copy_from_slice(&[a, (b - a) * 2.0, (d - b) - (b - a)]);
            3
        }
        Curve::Cubic([a, b, d, e]) => {
            let (u, v, w) = (b - a, d - b, e - d);
            c = [a, u * 3.0, (v - u) * 3.0, (w - v) - (v - u)];
            4
        }
    };
    let mut f = [0.0; 6];
    for i in 0..count {
        for j in 1..count {
            f[i + j - 1] += j as f64 * c[i].dot(c[j]);
        }
    }
    crossings(&f[..2 * count - 2])
}
