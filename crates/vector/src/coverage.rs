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
//! its neighbours, and a few rows at a time or all at once.
//!
//! That last is what bounds its memory. A line leaves a cell in every pixel it passes through, so a few lines across a
//! tile take far more than themselves. The cells of some rows are counted before any is made, and no more rows are cut at
//! once than keep within the bytes given; only a single row that cannot is refused.

use rocketfactory_core::Rect;

use crate::{FillRule, Path, Point};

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
    /// The rows of `window` it passes through.
    fn rows(&self, window: Rect) -> std::ops::Range<i32> {
        let top = self.y0.max(f64::from(window.y0));
        let bottom = self.y1.min(f64::from(window.y1));
        if top < bottom { (top.floor() as i32)..(bottom.ceil() as i32) } else { 0..0 }
    }

    /// The most cells it has in `window`: one for each row it passes through, and one more for each column's edge it
    /// passes on the way.
    fn reach(&self, window: Rect) -> u64 {
        let rows = self.rows(window);
        if rows.is_empty() {
            return 0;
        }
        let (a, b) = (self.x_at(f64::from(window.y0)), self.x_at(f64::from(window.y1)));
        let column = |x: f64| x.clamp(f64::from(window.x0), f64::from(window.x1)).floor();
        // What it has left of the window is one cell a row, and counted as the row's own.
        u64::from(rows.end.abs_diff(rows.start)) * 2 + (column(a.max(b)) - column(a.min(b))) as u64
    }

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
    /// The bands of rows it reaches, the first and the last.
    bands: (i32, i32),
    /// Which edges reach each of its bands: those of `edges_of` from `starts[i]` to `starts[i + 1]`. Empty until
    /// [`Outline::index`], and for an outline in one band, whose edges all reach it.
    starts: Vec<usize>,
    edges_of: Vec<u32>,
}

/// How many rows a band is: as many as a tile of the usual size.
const BAND: i32 = 256;

/// The band row `y` is in.
const fn band(y: i32) -> i32 {
    y.div_euclid(BAND)
}

impl Outline {
    /// Bytes each line of a path takes as an edge.
    pub(crate) const LINE_BYTES: u64 = size_of::<Edge>() as u64;

    /// The lines of `path` within `tolerance` of it, those that reach `within` in height; `None` where it fills
    /// nothing there. The caller has counted them ([`Path::lines`]).
    pub(crate) fn new(path: &Path, tolerance: f64, within: Rect) -> Option<Self> {
        // A path wholly off what is drawn, a shape off the view, costs no more than finding that out.
        let outlines = || path.contours().iter().flat_map(crate::Contour::outline);
        let hull = outlines().map(|curve| curve.hull()).reduce(crate::Bounds::union)?;
        if hull.pixels().intersect(within).is_empty() {
            return None;
        }
        let (top, bottom) = (f64::from(within.y0), f64::from(within.y1));
        let reached = || {
            outlines().filter(|curve| {
                let hull = curve.hull();
                hull.most.y > top && hull.least.y < bottom
            })
        };
        let mut edges = Vec::new();
        edges.reserve_exact(reached().map(|curve| curve.pieces(tolerance) as usize).sum());
        for curve in reached() {
            let mut from = curve.start();
            curve.walk(curve.pieces(tolerance), |_, to| {
                edges.extend(edge(from, to).filter(|e| e.y0 < bottom && e.y1 > top));
                from = to;
            });
        }
        let mut reach: Option<crate::Bounds> = None;
        for e in &edges {
            let (a, b) = (Point::new(e.x0, e.y0), Point::new(e.x1, e.y1));
            reach = Some(reach.unwrap_or(crate::Bounds::of(a)).with(a).with(b));
        }
        let bounds = reach?.pixels().intersect(within);
        if bounds.is_empty() {
            return None;
        }
        Some(Self {
            edges,
            bounds,
            bands: (band(bounds.y0), band(bounds.y1 - 1)),
            starts: Vec::new(),
            edges_of: Vec::new(),
        })
    }

    /// The bands an edge reaches, counted from the outline's first.
    fn bands_of(&self, e: &Edge) -> std::ops::RangeInclusive<usize> {
        let (first, last) = self.bands;
        // A cast of an f64 to i32 saturates.
        let band_of = |y: f64| ((y / f64::from(BAND)).floor() as i32).clamp(first, last).abs_diff(first) as usize;
        band_of(e.y0)..=band_of(e.y1)
    }

    /// Bytes [`Outline::index`] takes: a place for each band, twice while they are counted, and for each edge one in each
    /// band it reaches. A canvas far taller than wide has many, whatever the lines are.
    pub(crate) fn index_bytes(&self) -> u64 {
        let bands = u64::from(self.bands.1.abs_diff(self.bands.0)) + 1;
        if bands == 1 {
            return 0;
        }
        let reached: u64 = self.edges.iter().map(|e| self.bands_of(e)).map(|b| (b.end() - b.start() + 1) as u64).sum();
        (bands + 1) * 2 * size_of::<usize>() as u64 + reached * size_of::<u32>() as u64
    }

    /// Finds which edges reach each band, so a window asks none but its own.
    pub(crate) fn index(&mut self) {
        let bands = self.bands.1.abs_diff(self.bands.0) as usize + 1;
        if bands == 1 {
            return;
        }
        let mut starts = vec![0usize; bands + 1];
        for e in &self.edges {
            self.bands_of(e).for_each(|band| starts[band + 1] += 1);
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut next = starts.clone();
        let mut edges_of = vec![0u32; starts[bands]];
        for (i, e) in (0..).zip(&self.edges) {
            for band in self.bands_of(e) {
                edges_of[next[band]] = i;
                next[band] += 1;
            }
        }
        (self.starts, self.edges_of) = (starts, edges_of);
    }

    /// The edges that reach band `band`, with their numbers.
    fn reaching(&self, band: i32) -> impl Iterator<Item = (u32, &Edge)> + Clone {
        let i = band.abs_diff(self.bands.0) as usize;
        let some = self.starts.get(i + 1).map(|&end| &self.edges_of[self.starts[i]..end]);
        let all = if some.is_none() { self.edges.len() as u32 } else { 0 };
        (0..all).chain(some.unwrap_or_default().iter().copied()).map(|e| (e, &self.edges[e as usize]))
    }

    /// The pixels it may cover: none outside are.
    pub(crate) const fn bounds(&self) -> Rect {
        self.bounds
    }

    /// Gives `each` the cover of every pixel of `window` the path covers by `rule`, as runs along a row (`y`, from `x0`
    /// to before `x1`) covered alike, more than 0 and at most 1, from the top and the left.
    ///
    /// Its cells take `bytes` at most at once, counted before they are made: where a band's would take more, fewer of its
    /// rows are cut at a time, which gives the same runs to the bit.
    ///
    /// # Errors
    ///
    /// The bytes a single row would take, where that is more than `bytes`; what was given to `each` before is part of the
    /// answer alone.
    pub(crate) fn cover(
        &self,
        rule: FillRule,
        window: Rect,
        bytes: u64,
        room: &mut Room,
        mut each: impl FnMut(i32, i32, i32, f64),
    ) -> Result<(), u64> {
        let window = window.intersect(self.bounds);
        if window.is_empty() {
            return Ok(());
        }
        for band in band(window.y0)..=band(window.y1 - 1) {
            // The last band's end may be past the last row there is.
            let (top, bottom) = (i64::from(band) * i64::from(BAND), (i64::from(band) + 1) * i64::from(BAND));
            let rows = Rect::new(
                window.x0,
                window.y0.max(i32::try_from(top).unwrap_or(window.y0)),
                window.x1,
                window.y1.min(i32::try_from(bottom).unwrap_or(window.y1)),
            );
            // A line that only climbs or falls passes into a new pixel at each row's edge and each column's.
            let most: u64 = self.reaching(band).map(|(_, e)| e.reach(rows)).sum();
            if taken(most, most) <= bytes {
                room.ready(most, most, bytes);
                self.rows(rule, rows, band, room, &mut each);
                continue;
            }
            let mut needs = [0u64; BAND as usize];
            for (_, e) in self.reaching(band) {
                for y in e.rows(rows) {
                    let row = Rect::new(rows.x0, y, rows.x1, y + 1);
                    needs[y.abs_diff(rows.y0) as usize] += e.reach(row);
                }
            }
            let (mut top, mut sum, mut largest) = (rows.y0, 0, 0);
            for y in rows.y0..rows.y1 {
                let need = needs[y.abs_diff(rows.y0) as usize];
                if taken(need, need) > bytes {
                    return Err(taken(need, need));
                }
                if taken(sum + need, need.max(largest)) > bytes {
                    room.ready(sum, largest, bytes);
                    self.rows(rule, Rect::new(rows.x0, top, rows.x1, y), band, room, &mut each);
                    (top, sum, largest) = (y, 0, 0);
                }
                (sum, largest) = (sum + need, need.max(largest));
            }
            room.ready(sum, largest, bytes);
            self.rows(rule, Rect { y0: top, ..rows }, band, room, &mut each);
        }
        Ok(())
    }

    /// The cover of some rows of band `band`, whose cells `room` is ready for.
    fn rows(
        &self,
        rule: FillRule,
        window: Rect,
        band: i32,
        room: &mut Room,
        each: &mut impl FnMut(i32, i32, i32, f64),
    ) {
        let Room { cells, left, pixel } = room;
        let most = cells.capacity();
        for (number, e) in self.reaching(band) {
            cut(e, number, window, cells);
        }
        debug_assert!(cells.capacity() == most, "{} cells, counted as {most}", cells.len());
        // By row, by column, and then by edge, so a pixel's cells are taken in the same order however it is asked for.
        cells.sort_unstable_by_key(|cell| (cell.y, cell.x, cell.edge));
        // A cell's column is counted from the one before the window, which a window at the first column there is has not.
        let column_of = |x: u32| window.x0.wrapping_add_unsigned(x.wrapping_sub(1));
        for row in cells.chunk_by(|a, b| a.y == b.y) {
            let y = window.y0.saturating_add_unsigned(row[0].y);
            left.start(row.len());
            let mut x = window.x0;
            for here in row.chunk_by(|a, b| a.x == b.x) {
                if here[0].x > 0 {
                    let column = column_of(here[0].x);
                    if column > x {
                        let cover = left.cover(rule);
                        if cover > 0.0 {
                            each(y, x, column, cover);
                        }
                    }
                    let cover = pixel.cover(rule, left, here);
                    if cover > 0.0 {
                        each(y, column, column + 1, cover);
                    }
                    x = column + 1;
                }
                left.pass(here);
            }
            let cover = left.cover(rule);
            if x < window.x1 && cover > 0.0 {
                each(y, x, window.x1, cover);
            }
        }
    }
}

/// Bytes `cells` take, `largest` of them in one row, where nothing is kept from before.
fn taken(cells: u64, largest: u64) -> u64 {
    Room::EMPTY.with(cells, largest)
}

/// `list` empty, with room for `count`: the room it had is let go first where it has to grow, so the two are never held
/// together.
fn emptied<T>(list: &mut Vec<T>, count: usize) {
    list.clear();
    if list.capacity() < count {
        *list = Vec::new();
        list.reserve_exact(count);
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
    /// Its row, from the window's first.
    y: u32,
    /// Its column, from the one before the window's first: 0 for what is left of the window.
    x: u32,
    edge: u32,
    winding: i32,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

/// What filling works in, kept from one shape and one group of rows to the next so that nothing is allocated for each,
/// and let go where what is kept and what is needed next would be more than may be held.
#[derive(Debug, Default)]
pub(crate) struct Room {
    cells: Vec<Cell>,
    left: Left,
    pixel: Pixel,
}

/// How many things each of a room's five lists has room for.
#[derive(Clone, Copy, Debug)]
struct Lists {
    cells: u64,
    steps: u64,
    new: u64,
    across: u64,
    heights: u64,
}

impl Lists {
    /// Bytes they take once there is room for `cells`, `largest` of them in one row, each list growing alone: in the
    /// fullest row every cell may leave two steps and be across one pixel, whose heights are its own two, every step's,
    /// two for each of its lines and one for each pair of those.
    fn with(self, cells: u64, largest: u64) -> u64 {
        let steps = largest.saturating_mul(2);
        let heights = steps.saturating_mul(2).saturating_add(FEW);
        let of = |kept: u64, needed: u64, size: usize| {
            let most = if kept > needed { kept } else { needed };
            most.saturating_mul(size as u64)
        };
        of(self.cells, cells, size_of::<Cell>())
            .saturating_add(of(self.steps, steps, size_of::<(f64, i32)>()))
            .saturating_add(of(self.new, steps, size_of::<(f64, i32)>()))
            .saturating_add(of(self.across, largest, size_of::<(f64, u32, i32)>()))
            .saturating_add(of(self.heights, heights, size_of::<f64>()))
    }
}

/// The most heights a pixel of few lines has beside two for each line and one for each step: its own two, and one for
/// each pair of [`MANY`]; and more than a thicket is read on.
const FEW: u64 = (2 + MANY * MANY / 2) as u64;

impl Room {
    const EMPTY: Lists = Lists { cells: 0, steps: 0, new: 0, across: 0, heights: 0 };

    const fn lists(&self) -> Lists {
        Lists {
            cells: self.cells.capacity() as u64,
            steps: self.left.steps.capacity() as u64,
            new: self.left.new.capacity() as u64,
            across: self.pixel.across.capacity() as u64,
            heights: self.pixel.heights.capacity() as u64,
        }
    }

    /// Makes it ready for `cells`, `largest` of them in one row, within `bytes`: what it keeps is let go where the two
    /// together would be more.
    fn ready(&mut self, cells: u64, largest: u64, bytes: u64) {
        if self.lists().with(cells, largest) > bytes {
            *self = Self::default();
        }
        emptied(&mut self.cells, cells as usize);
    }
}

/// Cuts an edge into the cells it has in `window`. What it has left of the window is one cell of the column before it,
/// since only its heights matter there; what it has to the right is left out.
fn cut(edge: &Edge, number: u32, window: Rect, cells: &mut Vec<Cell>) {
    let (left, right) = (f64::from(window.x0), f64::from(window.x1));
    for y in edge.rows(window) {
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
        let mut cell = |x: u32, x0: f64, y0: f64, x1: f64, y1: f64| {
            if y0 < y1 {
                cells.push(Cell { y: y.abs_diff(window.y0), x, edge: number, winding: edge.winding, x0, y0, x1, y1 });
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
            cell(0, 0.0, y0, 0.0, y1);
            if at.is_none() {
                continue;
            }
        }
        let first = near.max(left).floor() as i32;
        // A line that stops on a pixel's edge has nothing in the pixel past it, unless it runs along that edge.
        let last = (far.min(right).ceil() as i32).saturating_sub(1).max(first);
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
            let column = x.abs_diff(window.x0) + 1;
            if xa == xb {
                cell(column, xa - edge_near, u, xa - edge_near, v);
            } else {
                cell(column, a.0, a.1, b.0, b.1);
            }
        }
    }
}

/// The winding left of the next pixel, at every height of the row: `base` from its top, changed by each step in turn.
#[derive(Clone, Debug, Default)]
struct Left {
    base: i32,
    steps: Vec<(f64, i32)>,
    /// What one pixel's cells add to them, while it is put in order.
    new: Vec<(f64, i32)>,
    /// The most steps the row may leave, as it is counted: what `new` is made room for, and not what `steps` kept from
    /// a longer row before.
    most: usize,
}

/// The most cells of one pixel whose steps are put in one at a time.
const ONE_BY_ONE: usize = 4;

impl Left {
    /// Nothing passed yet, with room for what a row of `cells` may leave: where each starts and ends.
    fn start(&mut self, cells: usize) {
        self.base = 0;
        self.most = 2 * cells;
        emptied(&mut self.steps, self.most);
    }

    /// Takes in the cells of a pixel the row has now passed. Many are put in order by themselves and then merged with the
    /// steps there are, so a row crowded with lines takes no more than sorting them.
    fn pass(&mut self, cells: &[Cell]) {
        let many = cells.len() > ONE_BY_ONE;
        if many {
            // Room for all the row may bring is made once.
            emptied(&mut self.new, self.most);
        }
        for cell in cells {
            let first = (cell.y0, cell.winding);
            let last = (cell.y1 < 1.0).then_some((cell.y1, -cell.winding));
            if first.0 <= 0.0 {
                self.base += first.1;
            }
            for (y, by) in (first.0 > 0.0).then_some(first).into_iter().chain(last) {
                if many { self.new.push((y, by)) } else { self.step(y, by) }
            }
        }
        if many {
            self.new.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            merge(&mut self.steps, &self.new, |&step| step, |step| step.0);
            self.steps.dedup_by(|next, kept| {
                let same = next.0 == kept.0;
                if same {
                    kept.1 += next.1;
                }
                same
            });
            self.steps.retain(|step| step.1 != 0);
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

/// Puts `more` into `list`, both in order, in order: from the end, so in the list's own room.
fn merge<T: Copy, U>(list: &mut Vec<T>, more: &[U], of: impl Fn(&U) -> T, height: impl Fn(&T) -> f64) {
    let (mut kept, mut to) = (list.len(), list.len() + more.len());
    let Some(last) = more.last() else { return };
    list.resize(to, of(last));
    for next in more.iter().rev().map(of) {
        while kept > 0 && height(&list[kept - 1]) > height(&next) {
            (kept, to) = (kept - 1, to - 1);
            list[to] = list[kept];
        }
        to -= 1;
        list[to] = next;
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
        let Self { heights, across } = self;
        emptied(across, cells.len());
        if cells.len() > MANY {
            emptied(heights, LEVELS as usize + 1);
            heights.extend((0..=LEVELS).map(|i| f64::from(i) / f64::from(LEVELS)));
        } else {
            // The pixel's own, each step's, each cell's two, and one for each pair that may cross.
            emptied(heights, 2 + left.steps.len() + 2 * cells.len() + cells.len() * cells.len() / 2);
            heights.extend([0.0, 1.0]);
            for (i, a) in cells.iter().enumerate() {
                heights.extend([a.y0, a.y1]);
                heights.extend(cells[i + 1..].iter().filter_map(|b| a.crosses(b)));
            }
            heights.sort_unstable_by(f64::total_cmp);
            // The steps are in order already, and may be a thousand times as many.
            merge(heights, &left.steps, |step| step.0, |&y| y);
            heights.dedup();
        }
        // The heights go down and the steps with them, so each step is taken once and not again for every height.
        let (mut steps, mut beside) = (left.steps.iter().peekable(), left.base);
        let mut sum = 0.0;
        for pair in heights.windows(2) {
            let height = pair[1] - pair[0];
            let y = 0.5 * (pair[0] + pair[1]);
            // Between two heights a line is straight, so where it is half way is where it is on the whole.
            across.clear();
            across.extend(
                cells.iter().filter(|cell| cell.y0 < y && y < cell.y1).map(|cell| {
                    (between(cell.x0, cell.x1, (y - cell.y0) / (cell.y1 - cell.y0)), cell.edge, cell.winding)
                }),
            );
            across.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            while let Some(&(_, by)) = steps.next_if(|&&(at, _)| at < y) {
                beside += by;
            }
            let mut winding = beside;
            let (mut from, mut width) = (0.0, 0.0);
            for &(x, _, by) in across.iter() {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes `room`'s lists take, added up from the lists themselves and not as they are counted.
    fn held(room: &Room) -> u64 {
        let Room { cells, left, pixel } = room;
        let steps = (left.steps.capacity() + left.new.capacity()) * size_of::<(f64, i32)>();
        let across = pixel.across.capacity() * size_of::<(f64, u32, i32)>();
        let heights = pixel.heights.capacity() * size_of::<f64>();
        (cells.capacity() * size_of::<Cell>() + steps + across + heights) as u64
    }

    /// `path` as an outline on a tile.
    fn outline(path: &Path) -> Outline {
        let mut outline = Outline::new(path, 0.01, TILE).expect("it fills something");
        outline.index();
        outline
    }

    const TILE: Rect = Rect::new(0, 0, 256, 256);

    #[test]
    fn what_is_kept_from_one_shape_and_what_the_next_needs_are_held_to_the_bytes_together() {
        let bars = |count: u32, bar: &dyn Fn(f64) -> [f64; 4]| -> Vec<crate::Contour> {
            let of = |i| bar(f64::from(i) / f64::from(count));
            (0..count)
                .flat_map(|i| {
                    let [x, y, w, h] = of(i);
                    Path::rectangle(x, y, w, h).expect("a bar").contours().to_vec()
                })
                .collect()
        };
        // Many cells in all, a few in each row: lines from top to bottom of the tile. And one very full row: short bars in
        // one pixel, each at heights of its own, and a line in a later pixel, whose heights are every step of theirs.
        let tall = outline(&Path::new(bars(150, &|s| [250.0 * s, 0.0, 1.7, 256.0])));
        let mut crowd = bars(2_000, &|s| [10.1 + 0.5 * s, 100.0 + 0.9 * s, 0.2, 0.03]);
        crowd.extend(bars(1, &|_| [99.5, 100.0, 0.2, 1.0]));
        let full = outline(&Path::new(crowd));
        // Enough for either with nothing kept, and for no more: each is cut a few rows at a time. (The full row's steps are
        // put in order in a list of their own, as many again: its lines are all in one pixel.)
        let bytes = 5 << 18;
        let mut room = Room::default();
        let mut most = 0;
        for shape in [&tall, &full, &tall, &full] {
            let (mut kept, mut alone) = (Vec::new(), Vec::new());
            shape.cover(FillRule::NonZero, TILE, bytes, &mut room, |y, a, b, c| kept.push((y, a, b, c))).expect("room");
            shape
                .cover(FillRule::NonZero, TILE, 1 << 30, &mut Room::default(), |y, a, b, c| alone.push((y, a, b, c)))
                .expect("room");
            assert_eq!(kept, alone, "the same runs, whatever was kept");
            assert!(held(&room) <= bytes, "{} bytes kept, past {bytes}", held(&room));
            most = most.max(held(&room));
        }
        assert!(most > bytes / 2, "{most} of {bytes}: nothing was put to the proof");
    }

    #[test]
    fn a_crowded_row_is_counted_as_all_it_holds() {
        // Two thousand bars in one pixel of one row and on past the window, each its two heights, which every pixel after
        // it keeps: what making it holds, against what it was counted.
        let bars: Vec<crate::Contour> = (0..2_000)
            .flat_map(|i| {
                let y = 100.0 + 0.9 * f64::from(i) / 2_000.0;
                Path::rectangle(10.1, y, 400.0, 0.03).expect("a bar").contours().to_vec()
            })
            .collect();
        // A few lines crossing later in the row, which ask few heights of their own: so what the steps take is not hidden
        // in what was counted for those.
        let mut bars = bars;
        for i in 0..3 {
            let x = 120.0 + 9.0 * f64::from(i);
            let slant =
                Path::build().move_to(x, 99.0).line_to(x + 3.0, 102.0).line_to(x + 3.5, 102.0).line_to(x + 0.5, 99.0);
            bars.extend(slant.close().finish().expect("a slant").contours().to_vec());
        }
        let crowd = outline(&Path::new(bars));
        let row = Rect::new(0, 100, 256, 101);
        let mut room = Room::default();
        crowd.cover(FillRule::NonZero, row, 1 << 30, &mut room, |_, _, _, _| {}).expect("room");
        let holds = held(&room);
        // What it keeps is counted to the byte, every list of it.
        assert_eq!(room.lists().with(0, 0), holds, "what a room keeps, as counted");
        let mut short = Room::default();
        let asked = crowd.cover(FillRule::NonZero, row, holds - 1, &mut short, |_, _, _, _| {});
        assert!(asked.is_err() || held(&short) < holds, "{holds} held, and counted as less: {asked:?}");
    }

    #[test]
    fn a_room_kept_from_a_longer_row_holds_a_small_knot_within_its_bytes() {
        // A long row of at most four cells a pixel, which makes no list of a pixel's own, then a knot of eight cells in
        // one pixel with the room it kept, given the least that lets it be kept: what it holds then is within that.
        let bar = |x: f64, y: f64, w: f64, h: f64| Path::rectangle(x, y, w, h).expect("a bar").contours().to_vec();
        for width in [256, 4_096] {
            let window = Rect::new(0, 0, width, 512);
            let long: Path = (0..width - 1)
                .flat_map(|x| [0.1, 0.5].into_iter().flat_map(move |y| bar(f64::from(x) + 0.2, y, 0.5, 0.3)))
                .collect();
            let knot: Path = (0..4).flat_map(|i| bar(10.2, 300.1 + 0.2 * f64::from(i), 0.5, 0.1)).collect();
            let of = |path: &Path| {
                let mut outline = Outline::new(path, 0.01, window).expect("something");
                outline.index();
                outline
            };
            let mut room = Room::default();
            of(&long).cover(FillRule::NonZero, window, 1 << 32, &mut room, |_, _, _, _| {}).expect("room");
            assert_eq!(room.left.new.capacity(), 0, "the long row made no pixel's own list");
            let knot = of(&knot);
            let most: u64 = knot.edges.iter().map(|edge| edge.reach(window.intersect(knot.bounds()))).sum();
            let bytes = room.lists().with(most, most);
            knot.cover(FillRule::NonZero, window, bytes, &mut room, |_, _, _, _| {}).expect("room");
            assert!(room.left.new.capacity() > 0, "the knot made a pixel's own list");
            assert!(held(&room) <= bytes, "{} held at {width} wide, given {bytes}", held(&room));
        }
    }

    #[test]
    fn a_pixels_cells_leave_the_same_steps_taken_in_together_or_one_by_one() {
        // Heights on a coarse grid, so that many are the same and many cancel.
        let mut state = 3u64;
        let mut next = move |of: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % of
        };
        let mut longest = 0;
        for _ in 0..200 {
            let (mut together, mut apart) = (Left::default(), Left::default());
            together.start(400);
            apart.start(400);
            for _ in 0..next(12) {
                let cells: Vec<Cell> = (0..next(30))
                    .map(|i| {
                        let (a, b) = (next(40), next(40));
                        let (y0, y1) = (a.min(b) as f64 / 40.0, (a.max(b) + 1) as f64 / 40.0);
                        let winding = if next(2) == 0 { 1 } else { -1 };
                        Cell { y: 0, x: 1, edge: i as u32, winding, x0: 0.5, y0, x1: 0.5, y1 }
                    })
                    .collect();
                together.pass(&cells);
                cells.chunks(1).for_each(|cell| apart.pass(cell));
                assert_eq!((together.base, &together.steps), (apart.base, &apart.steps));
                assert!(together.steps.is_sorted_by(|a, b| a.0 < b.0));
                longest = longest.max(together.steps.len());
            }
        }
        assert!(longest > 30, "{longest} steps at the most");
    }
}
