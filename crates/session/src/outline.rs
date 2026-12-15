//! The selection as a host draws it over the canvas (card rocketfactory-50): a grid of how much of each cell is
//! selected, for a tinted mask, and the edge between what is selected and what is not, for marching ants. Both are
//! found as the selection changes, not each frame.
//!
//! The grid covers the selection's tiles (the whole document where everything outside them is selected), a cell a
//! pixel for a selection up to [`MOST_CELLS`] pixels across and a square of pixels past that, each cell the selection
//! at its middle. The edge runs between cells half selected or more and cells less, along their sides, as a path of
//! straight runs in the document's pixels; one with more runs than [`MOST_RUNS`] is found on coarser cells, and one
//! still past it at the coarsest is not drawn ([`Picture::dense`]).

use rocketfactory_core::Rect;
use rocketfactory_raster::Selection;

/// The most cells the grid has along a side.
pub const MOST_CELLS: u32 = 1024;

/// The most straight runs the edge is drawn with.
pub const MOST_RUNS: usize = 20_000;

/// The coarsest cell the edge is looked for on, in pixels a side.
const COARSEST: u32 = 64;

/// The selection as a host draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The document's pixels the grid covers.
    pub rect: Rect,
    /// Pixels a cell is, a side.
    pub step: u32,
    /// Cells across.
    pub width: u32,
    /// Cells down.
    pub height: u32,
    /// How much of each cell is selected, 0 to 255, row by row.
    pub cells: Vec<u8>,
    /// How much of everything outside `rect` is selected: 0 or 255.
    pub background: u8,
    /// The edge, an SVG path of runs in the document's pixels (`M x y H x` and `M x y V y`); empty where `dense`.
    pub outline: String,
    /// Pixels a cell of the edge is, a side: `step`, or coarser where the edge had too many runs.
    pub outline_step: u32,
    /// Whether the edge has more runs than are drawn even on the coarsest cells.
    pub dense: bool,
}

impl Picture {
    /// The picture of `selection` within a document of `size`, or `None` where nothing is selected.
    #[must_use]
    pub fn of(selection: &Selection, size: (u32, u32)) -> Option<Self> {
        if selection.is_none() {
            return None;
        }
        let whole = Rect::new(0, 0, size.0 as i32, size.1 as i32);
        let background = if selection.background() > 0.0 { 255 } else { 0 };
        let rect = if background > 0 { whole } else { selection.bounds().intersect(whole) };
        if rect.is_empty() {
            return None;
        }
        let side = rect.width().max(rect.height());
        let step = side.div_ceil(MOST_CELLS).max(1);
        let cells = sample(selection, rect, step);
        let (width, height) = (rect.width().div_ceil(step), rect.height().div_ceil(step));
        let mut outline_step = step;
        let mut coarse = None;
        let (outline, dense) = loop {
            let grid = coarse.as_ref().map_or(&cells, |(_, cells)| cells);
            let (w, h) = (rect.width().div_ceil(outline_step), rect.height().div_ceil(outline_step));
            if let Some(path) = edge(grid, w, h, rect, outline_step) {
                break (path, false);
            }
            if outline_step >= COARSEST {
                break (String::new(), true);
            }
            outline_step *= 2;
            coarse = Some((outline_step, sample(selection, rect, outline_step)));
        };
        Some(Self { rect, step, width, height, cells, background, outline, outline_step, dense })
    }

    /// The picture's numbers as JSON, without its cells (which a host is handed as bytes).
    #[must_use]
    pub fn json(&self) -> String {
        let r = self.rect;
        format!(
            "{{\"rect\":[{},{},{},{}],\"step\":{},\"width\":{},\"height\":{},\"background\":{},\"outline\":\"{}\",\"outline_step\":{},\"dense\":{}}}",
            r.x0,
            r.y0,
            r.x1,
            r.y1,
            self.step,
            self.width,
            self.height,
            self.background,
            self.outline,
            self.outline_step,
            self.dense
        )
    }
}

/// The selection at the middle of each cell of `step` pixels over `rect`, row by row, 0 to 255.
fn sample(selection: &Selection, rect: Rect, step: u32) -> Vec<u8> {
    let (w, h) = (rect.width().div_ceil(step), rect.height().div_ceil(step));
    let half = (step / 2) as i32;
    let mut cells = Vec::with_capacity((w * h) as usize);
    for cy in 0..h {
        let y = (rect.y0 + (cy * step) as i32 + half).min(rect.y1 - 1);
        for cx in 0..w {
            let x = (rect.x0 + (cx * step) as i32 + half).min(rect.x1 - 1);
            cells.push((selection.get(x, y).clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    cells
}

/// The edge between cells half selected or more and the rest, as runs along their sides; `None` past [`MOST_RUNS`].
/// Outside the grid nothing is: the document's edge is an edge of what is selected, as an image editor draws it.
fn edge(cells: &[u8], w: u32, h: u32, rect: Rect, step: u32) -> Option<String> {
    let at = |x: i64, y: i64| -> bool {
        if x < 0 || y < 0 || x >= i64::from(w) || y >= i64::from(h) {
            false
        } else {
            cells[(y as u32 * w + x as u32) as usize] >= 128
        }
    };
    // A cell's side in the document's pixels, cut where the grid's last cells pass the rect.
    let px = |cx: i64| (i64::from(rect.x0) + cx * i64::from(step)).min(i64::from(rect.x1));
    let py = |cy: i64| (i64::from(rect.y0) + cy * i64::from(step)).min(i64::from(rect.y1));
    let mut path = String::new();
    let mut runs = 0usize;
    let mut run = |path: &mut String, text: String| -> bool {
        runs += 1;
        path.push_str(&text);
        runs <= MOST_RUNS
    };
    // Sides between rows y - 1 and y, the grid's own edge included where the outside differs.
    for y in 0..=i64::from(h) {
        let mut start = None;
        for x in 0..=i64::from(w) {
            let differs = x < i64::from(w) && at(x, y - 1) != at(x, y);
            match (start, differs) {
                (None, true) => start = Some(x),
                (Some(s), false) => {
                    if !run(&mut path, format!("M{} {}H{}", px(s), py(y), px(x))) {
                        return None;
                    }
                    start = None;
                }
                _ => {}
            }
        }
    }
    for x in 0..=i64::from(w) {
        let mut start = None;
        for y in 0..=i64::from(h) {
            let differs = y < i64::from(h) && at(x - 1, y) != at(x, y);
            match (start, differs) {
                (None, true) => start = Some(y),
                (Some(s), false) => {
                    if !run(&mut path, format!("M{} {}V{}", px(x), py(s), py(y))) {
                        return None;
                    }
                    start = None;
                }
                _ => {}
            }
        }
    }
    Some(path)
}
