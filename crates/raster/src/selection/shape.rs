//! The shapes a marquee and a lasso select: a rectangle, an ellipse, and a polygon, which both lassos make (the
//! polygon lasso from clicks, the free lasso from a drag's points).
//!
//! Without anti-aliasing a pixel is selected whole when the path winds around its centre, either way, any number of
//! times: the nonzero rule, exactly. Anti-aliased, a pixel is covered by the signed area the path encloses in it, its
//! windings summed and the sum's size held to 1. That is the method of signed areas accumulated along each row, which
//! Argo's vector filler takes from font-rs, written here afresh in 64-bit floats, a band of tile rows at a time, so
//! memory is a band's whatever the polygon's size.
//!
//! For a path that does not cross itself the signed area is the area it encloses, exactly. Where a path crosses
//! itself or goes round twice, a pixel wholly inside or wholly outside is the same as by the nonzero rule. A pixel the
//! path's edges pass through is not: where the two lobes of a crossing share it their areas, of opposite windings,
//! cancel, and where an edge is gone over twice its area counts twice before the hold. The tests pin both. An ellipse
//! is a polygon too, its points close enough that no edge strays more than 1/1024 of a pixel from the ellipse.
//!
//! Time grows with the rows each edge spans, and the rows times the edges without anti-aliasing: the limit on points
//! bounds memory, not time. A dragged path's edges are short, so a drag costs little; a few thousand edges each the
//! height of an 8k canvas take about a second (the council's measure, a zigzag of 4,096 points).

use std::collections::BTreeSet;
use std::f64::consts::PI;

use rocketfactory_core::Rect;

use super::{MOST_COORDINATE, Selection, SelectionError};
use crate::Mask;

/// The most points a polygon may have: a free lasso dragged for a long while, with room to spare.
pub const MOST_POINTS: usize = 1 << 20;

/// How far an ellipse's polygon may stray from the ellipse, in pixels.
const ELLIPSE_TOLERANCE: f64 = 1.0 / 1024.0;

/// A shape to select.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Every pixel of a rectangle, whole: the rectangle marquee.
    Rectangle(Rect),
    /// The ellipse inscribed in `bounds`: the ellipse marquee.
    Ellipse {
        /// The rectangle the ellipse touches on each side.
        bounds: Rect,
        /// Whether its edge is soft, each pixel selected as much as the ellipse covers it, or each pixel selected
        /// whole or not at all by its centre.
        anti_alias: bool,
    },
    /// A closed polygon, its last point joined to its first: the polygon lasso and the free lasso. A path that crosses
    /// itself selects every part it winds around, either way and however many times; anti-aliased, the pixels its
    /// crossings and doubled edges pass through differ from that (the module says how).
    Polygon {
        /// Its points in canvas pixels, `(x, y)`, a pixel's edges on whole numbers.
        points: Vec<(f64, f64)>,
        /// As for [`Shape::Ellipse`].
        anti_alias: bool,
    },
}

impl Shape {
    /// The shape as a fresh mask of the selection's depth and tiles, selecting nothing outside itself, within the
    /// selection's limits.
    pub(super) fn rasterise(&self, selection: &Selection) -> Result<Mask, SelectionError> {
        let mut fresh = Mask::blank(selection.depth(), selection.tile_size(), 0);
        match self {
            Self::Rectangle(rect) => {
                selection.on_canvas(*rect)?;
                selection.region(*rect)?;
                selection.tiles(fresh.new_tiles(*rect, Some(1.0)))?;
                selection.within_bytes(Some(fresh.bytes_written(*rect, Some(1.0))))?;
                fresh.fill(*rect, 1.0);
            }
            Self::Ellipse { bounds, anti_alias } => {
                selection.on_canvas(*bounds)?;
                if !bounds.is_empty() {
                    Polygon::new(ellipse(*bounds))?.fill(selection, &mut fresh, *anti_alias)?;
                }
            }
            Self::Polygon { points, anti_alias } => {
                if points.len() < 3 {
                    return Err(SelectionError::TooFewPoints { given: points.len() });
                }
                if points.len() > MOST_POINTS {
                    return Err(SelectionError::TooManyPoints { given: points.len(), most: MOST_POINTS });
                }
                Polygon::new(points.clone())?.fill(selection, &mut fresh, *anti_alias)?;
            }
        }
        Ok(fresh)
    }
}

/// The ellipse inscribed in `bounds` as a polygon whose edges stray at most [`ELLIPSE_TOLERANCE`] from it: a chord
/// of a circle of radius `r` over `2π/n` strays `r (1 − cos(π/n))`, about `r π² / 2n²`.
fn ellipse(bounds: Rect) -> Vec<(f64, f64)> {
    let (rx, ry) = (f64::from(bounds.width()) / 2.0, f64::from(bounds.height()) / 2.0);
    let (cx, cy) = (f64::from(bounds.x0) + rx, f64::from(bounds.y0) + ry);
    let n = (PI * (rx.max(ry) / (2.0 * ELLIPSE_TOLERANCE)).sqrt()).ceil().clamp(16.0, 65_536.0) as usize;
    (0..n)
        .map(|i| {
            let angle = 2.0 * PI * i as f64 / n as f64;
            (cx + rx * angle.cos(), cy + ry * angle.sin())
        })
        .collect()
}

/// A closed polygon's edges, each from a higher point to a lower one with the way it ran.
struct Polygon {
    edges: Vec<Edge>,
    /// The level edges, `(x0, x1, y)`: they enclose no area, so the cover leaves them out, but a tile one passes
    /// through is not one value either side of it, so they mark tiles as the others do.
    level: Vec<(f64, f64, f64)>,
    bounds: Rect,
}

/// One edge: `(x0, y0)` above `(x1, y1)` (`y0 < y1`), and +1 where the path ran downward, −1 upward.
#[derive(Clone, Copy)]
struct Edge {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    winding: f64,
}

impl Edge {
    /// The edge's x at height `y`, which it spans.
    fn x_at(&self, y: f64) -> f64 {
        self.x0 + (self.x1 - self.x0) * (y - self.y0) / (self.y1 - self.y0)
    }
}

impl Polygon {
    fn new(points: Vec<(f64, f64)>) -> Result<Self, SelectionError> {
        let mut edges = Vec::with_capacity(points.len());
        let mut level = Vec::new();
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (i, &(ax, ay)) in points.iter().enumerate() {
            if !ax.is_finite() || !ay.is_finite() {
                return Err(SelectionError::NotFinite { what: "a point of the polygon" });
            }
            for value in [ax, ay] {
                if value.abs() > f64::from(MOST_COORDINATE) {
                    let most = f64::from(MOST_COORDINATE);
                    return Err(SelectionError::OutOfRange { what: "a point's coordinate", value, least: -most, most });
                }
            }
            (x0, y0, x1, y1) = (x0.min(ax), y0.min(ay), x1.max(ax), y1.max(ay));
            let (bx, by) = points[(i + 1) % points.len()];
            if ay < by {
                edges.push(Edge { x0: ax, y0: ay, x1: bx, y1: by, winding: 1.0 });
            } else if by < ay {
                edges.push(Edge { x0: bx, y0: by, x1: ax, y1: ay, winding: -1.0 });
            } else {
                level.push((ax.min(bx), ax.max(bx), ay));
            }
        }
        let bounds = Rect::new(x0.floor() as i32, y0.floor() as i32, x1.ceil() as i32, y1.ceil() as i32);
        Ok(Self { edges, level, bounds })
    }

    /// The tiles an edge passes through or touches, `(row, column)`, level edges among them: every other tile of the
    /// bounds is one value throughout, the winding at its centre held to 1.
    fn edge_tiles(&self, side: i32) -> BTreeSet<(i32, i32)> {
        let side_f = f64::from(side);
        let mut tiles = BTreeSet::new();
        for edge in &self.edges {
            let (top, bottom) = ((edge.y0 / side_f).floor() as i32, (edge.y1 / side_f).floor() as i32);
            for ty in top..=bottom {
                let ya = edge.y0.max(f64::from(ty) * side_f);
                let yb = edge.y1.min(f64::from(ty + 1) * side_f);
                let (xa, xb) = (edge.x_at(ya), edge.x_at(yb));
                let (left, right) = ((xa.min(xb) / side_f).floor() as i32, (xa.max(xb) / side_f).floor() as i32);
                tiles.extend((left..=right).map(|tx| (ty, tx)));
            }
        }
        // A level edge marks the row of tiles it runs through, and the row above too where it lies on their edge.
        for &(x0, x1, y) in &self.level {
            let row = (y / side_f).floor() as i32;
            let rows = if f64::from(row) * side_f == y { row - 1..=row } else { row..=row };
            let (left, right) = ((x0 / side_f).floor() as i32, (x1 / side_f).floor() as i32);
            for ty in rows {
                tiles.extend((left..=right).map(|tx| (ty, tx)));
            }
        }
        tiles
    }

    /// Fills `fresh` with the polygon's coverage, a band of tile rows at a time, within the selection's limits.
    fn fill(&self, selection: &Selection, fresh: &mut Mask, anti_alias: bool) -> Result<(), SelectionError> {
        let bounds = self.bounds;
        if bounds.is_empty() || self.edges.is_empty() {
            return Ok(());
        }
        let size = selection.tile_size();
        let side = size.side() as i32;
        selection.region(bounds)?;
        selection.tiles(size.reached(bounds))?;
        let edges = self.edge_tiles(side);
        // A band's coverage, a float a pixel and two more a row; then every tile an edge crosses, made pixel by pixel.
        let band = (u64::from(bounds.width()) + 2) * u64::from(size.side()) * 8;
        let tiles = edges.len() as u64 * selection.tile_bytes();
        selection.within_bytes(band.checked_add(tiles))?;

        let width = bounds.width() as usize;
        let mut coverage = vec![0.0f64; (width + 2) * size.side() as usize];
        let (first, last) = (size.index(bounds.y0), size.index(bounds.y1 - 1));
        let depth = selection.depth();
        for ty in first..=last {
            let tile_row = size.rect(0, ty);
            let rows = Rect::new(bounds.x0, tile_row.y0.max(bounds.y0), bounds.x1, tile_row.y1.min(bounds.y1));
            let band = &mut coverage[..(width + 2) * rows.height() as usize];
            band.fill(0.0);
            if anti_alias {
                self.areas(rows, width, band);
            } else {
                self.centres(rows, width, band);
            }
            let at = |x: i32, y: i32| band[(y - rows.y0) as usize * (width + 2) + (x - bounds.x0) as usize];
            for tx in size.index(bounds.x0)..=size.index(bounds.x1 - 1) {
                let tile = size.rect(tx, ty);
                let part = tile.intersect(rows).intersect(bounds);
                if edges.contains(&(ty, tx)) {
                    let mut words = vec![0u16; size.pixels()];
                    for y in part.y0..part.y1 {
                        for x in part.x0..part.x1 {
                            words[size.offset(tx, ty, x, y)] = depth.encode(at(x, y) as f32);
                        }
                    }
                    fresh.set_tile((ty, tx), words);
                } else {
                    fresh.set_solid((ty, tx), depth.encode(at(part.x0, part.y0) as f32));
                }
            }
        }
        Ok(())
    }

    /// Each pixel of `rows` (within the bounds) as the area of it the polygon encloses, its winding counted and held
    /// to 1: each edge adds, along each row it crosses, the signed area it leaves to its right, and a running sum
    /// along the row gives every pixel's.
    fn areas(&self, rows: Rect, width: usize, band: &mut [f64]) {
        let (x_origin, stride) = (f64::from(self.bounds.x0), width + 2);
        for edge in &self.edges {
            let (top, bottom) = (edge.y0.max(f64::from(rows.y0)), edge.y1.min(f64::from(rows.y1)));
            if top >= bottom {
                continue;
            }
            for y in (top.floor() as i32)..(bottom.ceil() as i32) {
                let (ya, yb) = (top.max(f64::from(y)), bottom.min(f64::from(y + 1)));
                if ya >= yb {
                    continue;
                }
                let row = &mut band[(y - rows.y0) as usize * stride..][..stride];
                let (xa, xb) = (edge.x_at(ya) - x_origin, edge.x_at(yb) - x_origin);
                deposit(row, xa.min(xb), xa.max(xb), edge.winding * (yb - ya));
            }
        }
        for row in band.chunks_mut(stride) {
            let mut sum = 0.0;
            for cell in row.iter_mut() {
                sum += *cell;
                *cell = sum.abs().min(1.0);
            }
        }
    }

    /// Each pixel of `rows` as 1 where its centre is inside (a winding not 0) and 0 elsewhere: the edges crossing each
    /// row's centre line, their windings summed from the left.
    fn centres(&self, rows: Rect, width: usize, band: &mut [f64]) {
        let (x_origin, stride) = (f64::from(self.bounds.x0), width + 2);
        let mut crossings: Vec<(f64, f64)> = Vec::new();
        for y in rows.y0..rows.y1 {
            let centre = f64::from(y) + 0.5;
            crossings.clear();
            crossings.extend(
                self.edges
                    .iter()
                    .filter(|e| e.y0 <= centre && centre < e.y1)
                    .map(|e| (e.x_at(centre) - x_origin, e.winding)),
            );
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let row = &mut band[(y - rows.y0) as usize * stride..][..stride];
            let (mut winding, mut next) = (0.0, 0);
            for (x, cell) in row.iter_mut().enumerate().take(width) {
                let centre = x as f64 + 0.5;
                while next < crossings.len() && crossings[next].0 < centre {
                    winding += crossings[next].1;
                    next += 1;
                }
                *cell = if winding == 0.0 { 0.0 } else { 1.0 };
            }
        }
    }
}

/// Adds to `row` what one piece of an edge within one row leaves to its right: it runs from `x0` to `x1` (`x0 <=
/// x1`, both within the row's cells) and is `height` high, signed by its winding. Pixel `i` of the row is then
/// covered by the sum of the row's cells up to `i`. Uniform in x along the piece, pixel `i`'s cover is the mean over
/// the piece of `clamp(i + 1 − x, 0, 1)`, whose integral is `H(i + 1 − x0) − H(i + 1 − x1)` with `H` the integral of
/// `clamp(u, 0, 1)`; each cell takes the difference of its cover from the one before.
fn deposit(row: &mut [f64], x0: f64, x1: f64, height: f64) {
    let cover = |i: f64| {
        if x1 - x0 < 1e-9 {
            (i + 1.0 - x0).clamp(0.0, 1.0)
        } else {
            (integral(i + 1.0 - x0) - integral(i + 1.0 - x1)) / (x1 - x0)
        }
    };
    let (first, last) = (x0.floor().max(0.0) as usize, (x1.floor() as usize + 1).min(row.len() - 1));
    let mut before = 0.0;
    for (i, cell) in row.iter_mut().enumerate().take(last + 1).skip(first) {
        let now = cover(i as f64);
        *cell += height * (now - before);
        before = now;
    }
}

/// The integral of `clamp(t, 0, 1)` from 0 to `u`.
fn integral(u: f64) -> f64 {
    if u <= 0.0 {
        0.0
    } else if u < 1.0 {
        u * u / 2.0
    } else {
        u - 0.5
    }
}
