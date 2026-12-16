//! How much of each pixel a path covers: the exact area of its filled part, by its rule.
//!
//! A path's lines are cut at the edges of pixels, row by row. Going along a row, the winding left of the next pixel is
//! known at every height of the row: nearly always one number, and where a line ended part way down the row, a few
//! numbers over its height. A pixel no line passes through takes its cover from that alone, and a run of such pixels
//! takes it once.
//!
//! In a pixel lines do pass through, the pixel is cut across at every height where a line starts, ends or crosses
//! another. Between two such heights no two lines cross, so each has its place from left to right, the winding between
//! two neighbours is a whole number, the rule says whether it is filled, and its area is a trapezium's. With one line,
//! which is nearly every pixel, that is one product.
//!
//! So a crossing, an edge two shapes share and a path wound twice are all measured as they are. Summing signed areas
//! and holding the sum to 1, which is quicker by little and is what a filler usually does, gives the two lobes of a
//! crossing areas that cancel and a doubled edge twice its area (raster's lasso says so of itself, decision 0012).
//!
//! Every number asked of a line (where it is at a height, at what height it passes a pixel's edge) is worked out from
//! the line's own ends, never from the pixel before. So a tile gives the same bits whether it is filled alone or with
//! its neighbours.

use rocketfactory_core::Rect;

use crate::{FillRule, Path, PathError, Point};

/// The most lines in one pixel whose crossings are sought. Past it the pixel is measured on [`LEVELS`] level lines:
/// that many lines within one pixel are a shape no eye can tell, and their crossings grow as the square.
const MANY: usize = 24;

/// The level lines a pixel past [`MANY`] is measured on.
const LEVELS: u32 = 64;

/// A line of a path, from its higher end to its lower (`y0 < y1`), and what crossing it from left to right adds to the
/// winding: 1 where the path ran upward, -1 where it ran down.
#[derive(Clone, Copy, Debug)]
struct Edge {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    winding: i32,
}

impl Edge {
    /// Its x at height `y`, which it spans: the same for the same `y` whoever asks.
    fn x_at(&self, y: f64) -> f64 {
        if y <= self.y0 {
            self.x0
        } else if y >= self.y1 {
            self.x1
        } else {
            between(self.x0, self.x1, (y - self.y0) / (self.y1 - self.y0))
        }
    }
}

/// The number `t` of the way from `a` to `b`, never outside them.
fn between(a: f64, b: f64, t: f64) -> f64 {
    (a + (b - a) * t).clamp(a.min(b), a.max(b))
}

/// A path's lines, ready to be filled a window at a time.
#[derive(Clone, Debug)]
pub(crate) struct Outline {
    edges: Vec<Edge>,
    bounds: Rect,
    /// For each band of rows the path reaches, from `first_band`, which edges reach it: `edges_of[starts[i]..starts[i + 1]]`.
    first_band: i32,
    starts: Vec<u32>,
    edges_of: Vec<u32>,
}

/// How many rows a band is: as many as a tile of the usual size.
const BAND: i32 = 256;

impl Outline {
    /// The lines of `path` within `tolerance` of it, those that reach `within` in height; `None` where it fills
    /// nothing there.
    pub(crate) fn new(path: &Path, tolerance: f64, within: Rect) -> Result<Option<Self>, PathError> {
        path.lines(tolerance)?;
        // A path wholly off what is drawn, a shape off the view, costs no more than finding that out.
        let hulls = path.contours().iter().flat_map(crate::Contour::outline).map(|curve| curve.hull());
        if hulls.reduce(crate::Bounds::union).is_none_or(|hull| hull.pixels().intersect(within).is_empty()) {
            return Ok(None);
        }
        let (top, bottom) = (f64::from(within.y0), f64::from(within.y1));
        let mut edges = Vec::new();
        for contour in path.contours() {
            for curve in contour.outline() {
                let hull = curve.hull();
                if hull.most.y <= top || hull.least.y >= bottom {
                    continue;
                }
                let mut from = curve.start();
                curve.walk(curve.pieces(tolerance), |_, to| {
                    edges.extend(edge(from, to).filter(|e| e.y0 < bottom && e.y1 > top));
                    from = to;
                });
            }
        }
        let mut reach: Option<crate::Bounds> = None;
        for e in &edges {
            let (a, b) = (Point::new(e.x0, e.y0), Point::new(e.x1, e.y1));
            reach = Some(reach.unwrap_or(crate::Bounds::of(a)).with(a).with(b));
        }
        let Some(reach) = reach else { return Ok(None) };
        let bounds = reach.pixels().intersect(within);
        if bounds.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self::banded(edges, bounds)))
    }

    /// The edges with the bands each reaches.
    fn banded(edges: Vec<Edge>, bounds: Rect) -> Self {
        let first_band = bounds.y0.div_euclid(BAND);
        let last_band = (bounds.y1 - 1).div_euclid(BAND);
        let band_of = |y: f64| ((y / f64::from(BAND)).floor() as i32).clamp(first_band, last_band) - first_band;
        let reach = |e: &Edge| band_of(e.y0)..=band_of(e.y1);
        let mut starts = vec![0u32; (last_band - first_band) as usize + 2];
        for e in &edges {
            reach(e).for_each(|band| starts[band as usize + 1] += 1);
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut next = starts.clone();
        let mut edges_of = vec![0u32; starts.last().map_or(0, |&n| n as usize)];
        for (i, e) in edges.iter().enumerate() {
            for band in reach(e) {
                edges_of[next[band as usize] as usize] = i as u32;
                next[band as usize] += 1;
            }
        }
        Self { edges, bounds, first_band, starts, edges_of }
    }

    /// The pixels it may cover: none outside are.
    pub(crate) const fn bounds(&self) -> Rect {
        self.bounds
    }

    /// Gives `each` the cover of every pixel of `window` the path covers by `rule`, as runs along a row (`y`, from `x0`
    /// to before `x1`) covered alike, more than 0 and at most 1, from the top and the left.
    pub(crate) fn cover(
        &self,
        rule: FillRule,
        window: Rect,
        room: &mut Room,
        mut each: impl FnMut(i32, i32, i32, f64),
    ) {
        let window = window.intersect(self.bounds);
        if window.is_empty() {
            return;
        }
        room.cells.clear();
        let (from, to) = (window.y0.div_euclid(BAND), (window.y1 - 1).div_euclid(BAND));
        for band in from..=to {
            let rows = Rect::new(window.x0, window.y0.max(band * BAND), window.x1, window.y1.min((band + 1) * BAND));
            let i = (band - self.first_band) as usize;
            for &e in &self.edges_of[self.starts[i] as usize..self.starts[i + 1] as usize] {
                cut(&self.edges[e as usize], e, rows, &mut room.cells);
            }
        }
        // By row, by column, and then by edge, so a pixel's cells are taken in the same order however it is asked for.
        room.cells.sort_unstable_by_key(|cell| (cell.y, cell.x, cell.edge));
        let Room { cells, pixel } = room;
        for row in cells.chunk_by(|a, b| a.y == b.y) {
            let y = row[0].y;
            let mut left = Left::default();
            let mut x = window.x0;
            for here in row.chunk_by(|a, b| a.x == b.x) {
                let column = here[0].x;
                if column > x {
                    let cover = left.cover(rule);
                    if cover > 0.0 {
                        each(y, x, column, cover);
                    }
                }
                if column >= window.x0 {
                    let cover = pixel.cover(rule, &left, here);
                    if cover > 0.0 {
                        each(y, column, column + 1, cover);
                    }
                    x = column + 1;
                }
                here.iter().for_each(|cell| left.pass(cell));
            }
            let cover = left.cover(rule);
            if x < window.x1 && cover > 0.0 {
                each(y, x, window.x1, cover);
            }
        }
    }
}

/// The line from `a` to `b` as an edge; a level one bounds nothing from left to right, and is none.
fn edge(a: Point, b: Point) -> Option<Edge> {
    if a.y < b.y {
        Some(Edge { x0: a.x, y0: a.y, x1: b.x, y1: b.y, winding: -1 })
    } else if b.y < a.y {
        Some(Edge { x0: b.x, y0: b.y, x1: a.x, y1: a.y, winding: 1 })
    } else {
        None
    }
}

/// The part of an edge within one pixel, in the pixel's own measure: from `(x0, y0)` down to `(x1, y1)`, each 0 to 1.
#[derive(Clone, Copy, Debug)]
struct Cell {
    y: i32,
    x: i32,
    edge: u32,
    winding: i32,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

/// What filling works in, kept from one window to the next so that nothing is allocated for each.
#[derive(Debug, Default)]
pub(crate) struct Room {
    cells: Vec<Cell>,
    pixel: Pixel,
}

/// Cuts an edge into the cells it has in `window`. What it has left of the window is one cell of the column before it,
/// since only its heights matter there; what it has to the right is left out.
fn cut(edge: &Edge, number: u32, window: Rect, cells: &mut Vec<Cell>) {
    let top = edge.y0.max(f64::from(window.y0));
    let bottom = edge.y1.min(f64::from(window.y1));
    if top >= bottom {
        return;
    }
    let (left, right) = (f64::from(window.x0), f64::from(window.x1));
    for y in (top.floor() as i32)..(bottom.ceil() as i32) {
        let row = f64::from(y);
        let (ya, yb) = (edge.y0.max(row), edge.y1.min(row + 1.0));
        if ya >= yb {
            continue;
        }
        let (xa, xb) = (edge.x_at(ya), edge.x_at(yb));
        let (near, far) = (xa.min(xb), xa.max(xb));
        if near >= right {
            continue;
        }
        let (u, v) = (ya - row, yb - row);
        // The height at which it passes the pixels' edge at `x`.
        let height = |x: f64| between(u, v, (x - xa) / (xb - xa));
        let mut cell = |x: i32, x0: f64, y0: f64, x1: f64, y1: f64| {
            if y0 < y1 {
                cells.push(Cell { y, x, edge: number, winding: edge.winding, x0, y0, x1, y1 });
            }
        };
        let falls_right = xb > xa;
        if near < left {
            // All it has left of the window.
            let at = if far <= left { None } else { Some(height(left)) };
            let (y0, y1) = match at {
                None => (u, v),
                Some(h) if falls_right => (u, h),
                Some(h) => (h, v),
            };
            cell(window.x0 - 1, 0.0, y0, 0.0, y1);
            if at.is_none() {
                continue;
            }
        }
        let first = near.max(left).floor() as i32;
        // A line that stops on a pixel's edge has nothing in the pixel past it, unless it runs along that edge.
        let last = ((far.min(right).ceil() as i32) - 1).max(first);
        for x in first..=last.min(window.x1 - 1) {
            let (edge_near, edge_far) = (f64::from(x), f64::from(x) + 1.0);
            // Where it comes into the pixel's column and where it leaves it, from the left.
            let into = if near < edge_near {
                (0.0, height(edge_near))
            } else {
                (near - edge_near, if falls_right { u } else { v })
            };
            let out = if far > edge_far {
                (1.0, height(edge_far))
            } else {
                (far - edge_near, if falls_right { v } else { u })
            };
            let (a, b) = if falls_right { (into, out) } else { (out, into) };
            if xa == xb {
                cell(x, xa - edge_near, u, xa - edge_near, v);
            } else {
                cell(x, a.0, a.1, b.0, b.1);
            }
        }
    }
}

/// The winding left of the next pixel, at every height of the row: `base` from its top, changed by each step in turn.
#[derive(Clone, Debug, Default)]
struct Left {
    base: i32,
    steps: Vec<(f64, i32)>,
}

impl Left {
    /// Takes in a cell the row has now passed.
    fn pass(&mut self, cell: &Cell) {
        if cell.y0 <= 0.0 {
            self.base += cell.winding;
        } else {
            self.step(cell.y0, cell.winding);
        }
        if cell.y1 < 1.0 {
            self.step(cell.y1, -cell.winding);
        }
    }

    /// Where one line ends the next begins, at the same height to the bit, so steps that cancel are gone.
    fn step(&mut self, y: f64, by: i32) {
        let i = self.steps.partition_point(|&(at, _)| at < y);
        match self.steps.get_mut(i) {
            Some((at, sum)) if *at == y => {
                *sum += by;
                if *sum == 0 {
                    self.steps.remove(i);
                }
            }
            _ => self.steps.insert(i, (y, by)),
        }
    }

    /// How much of a pixel no line passes through is filled.
    fn cover(&self, rule: FillRule) -> f64 {
        let (mut winding, mut from, mut sum) = (self.base, 0.0, 0.0);
        for &(y, by) in &self.steps {
            if rule.fills(winding) {
                sum += y - from;
            }
            winding += by;
            from = y;
        }
        if rule.fills(winding) { (sum + (1.0 - from)).min(1.0) } else { sum }
    }
}

/// What measuring one pixel works in.
#[derive(Debug, Default)]
struct Pixel {
    heights: Vec<f64>,
    across: Vec<(f64, u32, i32)>,
}

impl Pixel {
    /// How much of a pixel `cells` pass through is filled, the winding left of it as `left` says.
    fn cover(&mut self, rule: FillRule, left: &Left, cells: &[Cell]) -> f64 {
        let filled = |winding: i32| if rule.fills(winding) { 1.0 } else { 0.0 };
        if let ([cell], []) = (cells, left.steps.as_slice()) {
            let (height, middle) = (cell.y1 - cell.y0, 0.5 * (cell.x0 + cell.x1));
            let before = filled(left.base);
            let after = filled(left.base + cell.winding);
            return (before + height * (1.0 - middle) * (after - before)).clamp(0.0, 1.0);
        }
        let heights = &mut self.heights;
        heights.clear();
        if cells.len() > MANY {
            heights.extend((0..=LEVELS).map(|i| f64::from(i) / f64::from(LEVELS)));
        } else {
            heights.extend([0.0, 1.0]);
            heights.extend(left.steps.iter().map(|&(y, _)| y));
            for (i, a) in cells.iter().enumerate() {
                heights.extend([a.y0, a.y1]);
                heights.extend(cells[i + 1..].iter().filter_map(|b| a.crosses(b)));
            }
            heights.sort_unstable_by(f64::total_cmp);
            heights.dedup();
        }
        let mut sum = 0.0;
        for pair in heights.windows(2) {
            let height = pair[1] - pair[0];
            let y = 0.5 * (pair[0] + pair[1]);
            // Between two heights a line is straight, so where it is half way is where it is on the whole.
            self.across.clear();
            self.across.extend(
                cells.iter().filter(|cell| cell.y0 < y && y < cell.y1).map(|cell| {
                    (between(cell.x0, cell.x1, (y - cell.y0) / (cell.y1 - cell.y0)), cell.edge, cell.winding)
                }),
            );
            self.across.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let steps = left.steps.iter().take_while(|&&(at, _)| at < y);
            let mut winding = left.base + steps.map(|&(_, by)| by).sum::<i32>();
            let (mut from, mut width) = (0.0, 0.0);
            for &(x, _, by) in &self.across {
                width += (x - from) * filled(winding);
                winding += by;
                from = x;
            }
            sum += height * (width + (1.0 - from) * filled(winding));
        }
        sum.clamp(0.0, 1.0)
    }
}

impl Cell {
    /// The height at which it crosses `other` inside the pixel, if it does.
    fn crosses(&self, other: &Self) -> Option<f64> {
        let (top, bottom) = (self.y0.max(other.y0), self.y1.min(other.y1));
        if top >= bottom {
            return None;
        }
        let gap = |y: f64| {
            let at = |c: &Self| c.x0 + (c.x1 - c.x0) * ((y - c.y0) / (c.y1 - c.y0));
            at(self) - at(other)
        };
        let (a, b) = (gap(top), gap(bottom));
        // Their distance apart changes evenly, so where it is 0 is in proportion.
        ((a < 0.0) != (b < 0.0)).then(|| between(top, bottom, a / (a - b))).filter(|y| top < *y && *y < bottom)
    }
}
