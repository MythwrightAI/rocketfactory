//! A view of a stack, and the CPU oracle of drawing it through tiles of the composite at mip levels (decision 0010).
//!
//! The composite is cut into square tiles of [`VIEW_TILE`] pixels at each mip level: a tile at level 0 is the
//! composite of its 256 document pixels a side; a tile at level `L` covers `256 × 2^L` document pixels a side, each of
//! its pixels the mean of a 2 × 2 block of its level below. Tiles are kept as half floats, premultiplied, as a GPU
//! keeps them. A view picks the level its zoom needs (the coarsest whose pixels are no larger than the view's), maps
//! each of its columns and rows to a pixel of that level (nearest), and draws only the tiles it reaches.
//!
//! `rocketfactory-gpu`'s viewer draws the same way on the device, with a cache of tiles invalidated by the regions
//! changes return; [`render`] here is what it is held to.

use std::collections::HashMap;

use rocketfactory_colour::{Premultiplied, half};
use rocketfactory_core::Rect;

use crate::{Entry, Stack, StackError, composite};

/// A view tile's side, in pixels of its level.
pub const VIEW_TILE: u32 = 256;

/// The coarsest mip level a view uses: a level-12 tile covers a million document pixels a side.
pub const MOST_LEVEL: u32 = 12;

/// A tile's pixels as half floats, premultiplied: four words a pixel, row by row, `VIEW_TILE²` pixels.
pub type TileWords = Vec<[u16; 4]>;

/// What part of a document is shown and how large: the view's top-left corner in document pixels, how many document
/// pixels one view pixel spans (`scale`, above 1 zoomed out), and the view's size in its own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The document x of the view's left edge.
    pub x: f32,
    /// The document y of the view's top edge.
    pub y: f32,
    /// Document pixels a view pixel spans: 1 is actual size, 2 half size, ½ double.
    pub scale: f32,
    /// The view's width, in its pixels.
    pub width: u32,
    /// The view's height, in its pixels.
    pub height: u32,
}

/// A tile of the composite: its level and its column and row there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileKey {
    /// Its mip level, 0 the document's own pixels.
    pub level: u32,
    /// Its column at that level.
    pub x: i32,
    /// Its row at that level.
    pub y: i32,
}

impl TileKey {
    /// The document rect it covers, cut where the canvas ends.
    #[must_use]
    pub fn rect(&self) -> Rect {
        let side = i64::from(VIEW_TILE) << self.level;
        let edge = |i: i32| {
            let near = i64::from(i) * side;
            let clamp = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            (clamp(near), clamp(near + side))
        };
        let ((x0, x1), (y0, y1)) = (edge(self.x), edge(self.y));
        Rect::new(x0, y0, x1, y1)
    }

    /// The four tiles of the level below it, top-left, top-right, bottom-left, bottom-right; `None` at level 0.
    #[must_use]
    pub fn children(&self) -> Option<[Self; 4]> {
        let level = self.level.checked_sub(1)?;
        let (x, y) = (self.x * 2, self.y * 2);
        Some([(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(x, y)| Self { level, x, y }))
    }
}

impl View {
    /// The mip level it draws from: the coarsest whose pixels are no larger than its own (`floor(log2(scale))`), 0
    /// zoomed in, at most [`MOST_LEVEL`].
    #[must_use]
    pub fn level(&self) -> u32 {
        if self.scale.is_nan() || self.scale <= 1.0 {
            return 0;
        }
        (self.scale.log2().floor() as u32).min(MOST_LEVEL)
    }

    /// For each of its columns, the column of its level's pixels it shows (nearest: the one under the column's
    /// centre). Computed once, here, and given to a device as it is, so both sides draw the same pixels.
    #[must_use]
    pub fn columns(&self) -> Vec<i32> {
        self.map(self.x, self.width)
    }

    /// For each of its rows, the row of its level's pixels it shows.
    #[must_use]
    pub fn rows(&self) -> Vec<i32> {
        self.map(self.y, self.height)
    }

    fn map(&self, start: f32, count: u32) -> Vec<i32> {
        let unit = f64::from(1u32 << self.level());
        (0..count)
            .map(|i| {
                let document = f64::from(start) + (f64::from(i) + 0.5) * f64::from(self.scale);
                (document / unit).floor().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
            })
            .collect()
    }

    /// The tiles of its level it reaches, row by row: those its columns and rows fall in.
    #[must_use]
    pub fn tiles(&self) -> Vec<TileKey> {
        let level = self.level();
        let span = |v: &[i32]| -> Option<(i32, i32)> {
            let tile = |c: i32| c.div_euclid(VIEW_TILE as i32);
            Some((tile(*v.iter().min()?), tile(*v.iter().max()?)))
        };
        let (Some((x0, x1)), Some((y0, y1))) = (span(&self.columns()), span(&self.rows())) else { return Vec::new() };
        (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| TileKey { level, x, y })).collect()
    }
}

/// Where a stack has anything to show: every entry's stored tiles. A view tile outside it is transparent.
#[must_use]
pub fn content(stack: &Stack) -> Rect {
    stack.entries().iter().fold(Rect::EMPTY, |bounds, entry: &Entry| bounds.union(entry.bounds()))
}

/// A premultiplied colour as a tile keeps it: each channel a half float, rounded to nearest, ties to even.
#[must_use]
pub fn quantize(c: Premultiplied) -> [u16; 4] {
    c.to_array().map(half::encode)
}

/// A level-0 tile: the composite of its rect, as half floats.
///
/// # Errors
///
/// As [`composite`].
pub fn composite_tile(stack: &Stack, key: TileKey) -> Result<TileWords, StackError> {
    Ok(composite(stack, key.rect())?.into_iter().map(quantize).collect())
}

/// A tile of a level from its four children (top-left, top-right, bottom-left, bottom-right; `None` transparent):
/// each pixel the mean of the 2 × 2 block under it, `((a + b) + (c + d)) × ¼` in `f32` from the halves, then rounded
/// to a half. The order of the sum is the GPU's.
#[must_use]
pub fn downsample(children: [Option<&TileWords>; 4]) -> TileWords {
    let side = VIEW_TILE as usize;
    let half_side = side / 2;
    let mut out = vec![[0u16; 4]; side * side];
    for y in 0..side {
        for x in 0..side {
            let Some(child) = children[x / half_side + 2 * (y / half_side)] else { continue };
            let (cx, cy) = ((x % half_side) * 2, (y % half_side) * 2);
            let at = |dx: usize, dy: usize| child[(cy + dy) * side + cx + dx].map(half::decode);
            let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
            out[y * side + x] = [0, 1, 2, 3].map(|k| half::encode(((a[k] + b[k]) + (c[k] + d[k])) * 0.25));
        }
    }
    out
}

/// The view drawn on the CPU: the oracle. Every tile it reaches is made (a level-0 tile composited, a coarser one from
/// its children), and each view pixel is the nearest pixel of its level, premultiplied, as `f32`.
///
/// # Errors
///
/// As [`composite`], for each level-0 tile.
pub fn render(stack: &Stack, view: &View) -> Result<Vec<[f32; 4]>, StackError> {
    let mut tiles: HashMap<TileKey, Option<TileWords>> = HashMap::new();
    let bounds = content(stack);
    for key in view.tiles() {
        make(stack, bounds, key, &mut tiles)?;
    }
    let (columns, rows, level) = (view.columns(), view.rows(), view.level());
    let side = VIEW_TILE as i32;
    let mut out = Vec::with_capacity(columns.len() * rows.len());
    for &row in &rows {
        for &column in &columns {
            let key = TileKey { level, x: column.div_euclid(side), y: row.div_euclid(side) };
            let pixel = match tiles.get(&key).and_then(Option::as_ref) {
                Some(tile) => tile[(row.rem_euclid(side) * side + column.rem_euclid(side)) as usize].map(half::decode),
                None => [0.0; 4],
            };
            out.push(pixel);
        }
    }
    Ok(out)
}

/// Makes tile `key` into `tiles` (`None` where nothing is), and the tiles it is made from.
fn make(
    stack: &Stack,
    bounds: Rect,
    key: TileKey,
    tiles: &mut HashMap<TileKey, Option<TileWords>>,
) -> Result<(), StackError> {
    if tiles.contains_key(&key) {
        return Ok(());
    }
    let made = if key.rect().intersect(bounds).is_empty() {
        None
    } else {
        match key.children() {
            None => Some(composite_tile(stack, key)?),
            Some(children) => {
                for child in children {
                    make(stack, bounds, child, tiles)?;
                }
                let child = |k: TileKey| tiles.get(&k).and_then(Option::as_ref);
                Some(downsample(children.map(child)))
            }
        }
    };
    tiles.insert(key, made);
    Ok(())
}
