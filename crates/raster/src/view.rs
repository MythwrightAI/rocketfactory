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
//!
//! A view is held to [`View::check`] before anything is worked out for it: its size, at most [`MOST_VIEW_SIDE`] a
//! side and [`MOST_VIEW_PIXELS`] in all, and a place and scale that are numbers. A tile cut where the canvas ends is
//! still 256 pixels a side, transparent past the canvas, each pixel where its place in the tile says.

use std::collections::HashMap;

use rocketfactory_colour::{Premultiplied, half};
use rocketfactory_core::Rect;

use rocketfactory_core::Refusal;

use crate::{Entry, Stack, StackError, composite, plan};

/// A view tile's side, in pixels of its level.
pub const VIEW_TILE: u32 = 256;

/// The coarsest mip level a view uses: a level-12 tile covers a million document pixels a side.
pub const MOST_LEVEL: u32 = 12;

/// The widest and tallest a view may be, in its pixels.
pub const MOST_VIEW_SIDE: u32 = 8192;

/// The scale a view stays below: 2¹³ document pixels a view pixel. Past level 12 ([`MOST_LEVEL`]) the level stops
/// rising, so a view's tiles would grow with its scale; below this a level's pixels stay under two to a view pixel, and
/// the largest view reaches at most 65 × 33 tiles. A 1920-wide view shows at most about 15.7 million document pixels
/// across.
pub const MOST_SCALE: f32 = 8192.0;

/// The most pixels a view may have: 8192 × 4096, a frame of 512 MiB as `f32`.
pub const MOST_VIEW_PIXELS: u64 = 1 << 25;

/// Bytes a tile holds as half floats: 512 KiB.
pub const TILE_BYTES: u64 = (VIEW_TILE as u64) * (VIEW_TILE as u64) * 8;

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

#[cfg(feature = "count-tile-visits")]
std::thread_local! {
    static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Returns and resets the number of calls to [`TileKey::children`] on this test thread.
#[cfg(feature = "count-tile-visits")]
pub fn take_tile_visits() -> usize {
    VISITS.replace(0)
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

    /// Where it would begin in the document were the canvas unbounded: its rect's top-left corner, but for a tile
    /// cut where the canvas begins.
    #[must_use]
    pub fn origin(&self) -> (i64, i64) {
        let side = i64::from(VIEW_TILE) << self.level;
        (i64::from(self.x) * side, i64::from(self.y) * side)
    }

    /// The four tiles of the level below it, top-left, top-right, bottom-left, bottom-right; `None` at level 0.
    #[must_use]
    pub fn children(&self) -> Option<[Self; 4]> {
        #[cfg(feature = "count-tile-visits")]
        VISITS.set(VISITS.get() + 1);
        let level = self.level.checked_sub(1)?;
        let (x, y) = (self.x * 2, self.y * 2);
        Some([(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(x, y)| Self { level, x, y }))
    }
}

impl View {
    /// Whether it may be drawn: at most [`MOST_VIEW_SIDE`] pixels a side and [`MOST_VIEW_PIXELS`] in all, its place a
    /// number and its scale a number above 0 and below [`MOST_SCALE`]. Everything else here is worked out only for a
    /// view that passes, so the tiles it reaches are bounded before any is listed.
    ///
    /// # Errors
    ///
    /// [`StackError::PastLimit`] past its size, [`StackError::NotAView`] for its place or scale.
    pub fn check(&self) -> Result<(), StackError> {
        let past = |what, asked: u64, limit| {
            Err(StackError::PastLimit(Refusal::PastLimit { what, asked: Some(asked), limit }))
        };
        if self.width > MOST_VIEW_SIDE || self.height > MOST_VIEW_SIDE {
            return past("view pixels a side", u64::from(self.width.max(self.height)), u64::from(MOST_VIEW_SIDE));
        }
        let pixels = u64::from(self.width) * u64::from(self.height);
        if pixels > MOST_VIEW_PIXELS {
            return past("view pixels", pixels, MOST_VIEW_PIXELS);
        }
        if !(self.x.is_finite() && self.y.is_finite()) {
            return Err(StackError::NotAView("its place is not a number"));
        }
        if !(self.scale.is_finite() && self.scale > 0.0) {
            return Err(StackError::NotAView("its scale is not a number above 0"));
        }
        if self.scale >= MOST_SCALE {
            return Err(StackError::NotAView(
                "its scale is 2^13 or more, and a view pixel spans fewer than 8,192 document pixels",
            ));
        }
        Ok(())
    }

    /// The most tiles a view at `level` reaching `tiles` tiles with something in them holds at once while they are
    /// made depth first: its own, and for the one being made, four at the level below it and three at each level
    /// below that, made or found, each kept until its parent is made from it.
    #[must_use]
    pub const fn held_at_once(tiles: u64, level: u32) -> u64 {
        if level == 0 { tiles } else { tiles + 3 * level as u64 + 1 }
    }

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
        (0..count).map(|i| self.place(start, i)).collect()
    }

    /// The level's pixel under the centre of view pixel `i` from `start`.
    fn place(&self, start: f32, i: u32) -> i32 {
        let unit = f64::from(1u32 << self.level());
        let document = f64::from(start) + (f64::from(i) + 0.5) * f64::from(self.scale);
        (document / unit).floor().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    }

    /// The tiles of its level it reaches, row by row: those its columns and rows fall in. Worked out from its first
    /// and last columns and rows, which are the least and the most, without listing the others.
    #[must_use]
    pub fn tiles(&self) -> Vec<TileKey> {
        if self.width == 0 || self.height == 0 {
            return Vec::new();
        }
        let level = self.level();
        let tile = |c: i32| c.div_euclid(VIEW_TILE as i32);
        let (x0, x1) = (tile(self.place(self.x, 0)), tile(self.place(self.x, self.width - 1)));
        let (y0, y1) = (tile(self.place(self.y, 0)), tile(self.place(self.y, self.height - 1)));
        (y0.min(y1)..=y1.max(y0))
            .flat_map(|y| (x0.min(x1)..=x1.max(x0)).map(move |x| TileKey { level, x, y }))
            .collect()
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

/// A level-0 tile: the composite of its rect, as half floats, each pixel at its place in the tile; a tile cut where
/// the canvas ends is transparent past it.
///
/// # Errors
///
/// As [`composite`].
pub fn composite_tile(stack: &Stack, key: TileKey) -> Result<TileWords, StackError> {
    composite_tile_in(stack, key, key.rect())
}

/// [`composite_tile`] within `canvas`: every pixel outside it transparent, whatever a layer holds there. A document's
/// layer may hang over its canvas's edge; cut here, at level 0, before any coarser tile averages it in, nothing past
/// the edge reaches a tile at any level (card rocketfactory-91).
///
/// # Errors
///
/// As [`composite`].
pub fn composite_tile_in(stack: &Stack, key: TileKey, canvas: Rect) -> Result<TileWords, StackError> {
    let rect = key.rect().intersect(canvas);
    let side = VIEW_TILE as usize;
    let mut out = vec![[0u16; 4]; side * side];
    if rect.is_empty() {
        return Ok(out);
    }
    let pixels = composite(stack, rect)?;
    let (ox, oy) = key.origin();
    let (left, top) = ((i64::from(rect.x0) - ox) as usize, (i64::from(rect.y0) - oy) as usize);
    let width = rect.width() as usize;
    for (i, pixel) in pixels.into_iter().enumerate() {
        out[(top + i / width) * side + left + i % width] = quantize(pixel);
    }
    Ok(out)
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

/// Makes again the part of tile `key` that `region` (the document's pixels) reaches, in `tile`, a tile of `key` made
/// before: the block of the document's pixels under those of the tile composited, then halved level by level as
/// [`downsample`] halves them, rounded to a half at each level. The result is the tile a full make would give, to the
/// word, without the finer tiles under it. Returns the document's pixels made again, empty where `region` misses the
/// tile.
///
/// # Errors
///
/// As [`composite`], for the block.
pub fn remake_region(stack: &Stack, key: TileKey, tile: &mut TileWords, region: Rect) -> Result<Rect, StackError> {
    remake_region_in(stack, key, tile, region, key.rect())
}

/// [`remake_region`] within `canvas`: the block's pixels outside it are made transparent at level 0, before it is
/// halved, so the tile is to the word what [`composite_tile_in`] and [`downsample`] make of the same canvas.
///
/// The whole block is held to the stack's limits as [`composite`] holds it, before anything is allocated, whatever
/// part of it the canvas holds: what [`remake_region`] refuses, this refuses, at no cost, and its caller makes the tile
/// again a piece at a time. Only the part inside the canvas is composited, and before the block is allocated, so the
/// two are never held at their peaks together.
///
/// # Errors
///
/// As [`composite`], for the block.
pub fn remake_region_in(
    stack: &Stack,
    key: TileKey,
    tile: &mut TileWords,
    region: Rect,
    canvas: Rect,
) -> Result<Rect, StackError> {
    let unit = 1i64 << key.level;
    let side = i64::from(VIEW_TILE);
    let (ox, oy) = key.origin();
    let reach = region.intersect(key.rect());
    if reach.is_empty() {
        return Ok(Rect::EMPTY);
    }
    // The tile's own pixels the region touches, and the block of the document's pixels under them.
    let px0 = (i64::from(reach.x0) - ox).div_euclid(unit);
    let py0 = (i64::from(reach.y0) - oy).div_euclid(unit);
    let px1 = (i64::from(reach.x1) - ox + unit - 1).div_euclid(unit).min(side);
    let py1 = (i64::from(reach.y1) - oy + unit - 1).div_euclid(unit).min(side);
    let block = Rect::new(
        (ox + px0 * unit) as i32,
        (oy + py0 * unit) as i32,
        (ox + px1 * unit) as i32,
        (oy + py1 * unit) as i32,
    );
    let mut width = block.width() as usize;
    let inside = block.intersect(canvas);
    let mut words: Vec<[u16; 4]> = if inside == block {
        composite(stack, block)?.into_iter().map(quantize).collect()
    } else {
        // The block as a whole is what the limits are asked of, as if it were composited whole: a block past them is
        // refused here, before its scratch or the inside's buffers are allocated.
        plan(stack, block)?;
        // Only what is inside the canvas is composited; the rest of the block is transparent.
        let made = if inside.is_empty() { Vec::new() } else { composite(stack, inside)? };
        // Within the limits just held, so its pixels fit a `usize` wherever the crate is built.
        let mut words = vec![[0u16; 4]; block.area() as usize];
        // Where the canvas misses the block, the block is transparent, and nothing places what was composited: an
        // empty `inside` may stand anywhere, and its offsets from a block at the edge of `i32` would overflow.
        if !inside.is_empty() {
            let (left, top) = ((inside.x0 - block.x0) as usize, (inside.y0 - block.y0) as usize);
            let across = inside.width() as usize;
            for (i, pixel) in made.into_iter().enumerate() {
                words[(top + i / across) * width + left + i % across] = quantize(pixel);
            }
        }
        words
    };
    // Halved level by level, each pixel the mean of the 2 × 2 block under it as `downsample` takes it.
    for _ in 0..key.level {
        let (w, h) = (width / 2, words.len() / width / 2);
        let mut halved = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let at = |dx: usize, dy: usize| words[(2 * y + dy) * width + 2 * x + dx].map(half::decode);
                let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
                halved.push([0, 1, 2, 3].map(|k| half::encode(((a[k] + b[k]) + (c[k] + d[k])) * 0.25)));
            }
        }
        words = halved;
        width = w;
    }
    let tile_side = VIEW_TILE as usize;
    for (i, word) in words.into_iter().enumerate() {
        let (x, y) = (px0 as usize + i % width, py0 as usize + i / width);
        tile[y * tile_side + x] = word;
    }
    Ok(block)
}

/// The view drawn on the CPU: the oracle. Every tile it reaches is made (a level-0 tile composited, a coarser one from
/// its children, depth first, each child let go once its parent is made), and each view pixel is the nearest pixel of
/// its level, premultiplied, as `f32`.
///
/// # Errors
///
/// As [`View::check`]; [`StackError::PastLimit`] where what it holds at once (the tiles [`View::held_at_once`]
/// counts, the frame and its columns and rows) passes the stack's decompressed bytes, refused before anything is made;
/// and as [`composite`], for each level-0 tile.
pub fn render(stack: &Stack, view: &View) -> Result<Vec<[f32; 4]>, StackError> {
    view.check()?;
    let bounds = content(stack);
    let keys = view.tiles();
    let shown = keys.iter().filter(|key| !key.rect().intersect(bounds).is_empty()).count() as u64;
    let frame = u64::from(view.width) * u64::from(view.height) * 16 + u64::from(view.width + view.height) * 4;
    stack.holds(View::held_at_once(shown, view.level()) * TILE_BYTES + frame)?;
    let mut tiles: HashMap<TileKey, Option<TileWords>> = HashMap::new();
    for key in keys {
        let made = make(stack, bounds, key)?;
        tiles.insert(key, made);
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

/// Tile `key` made (`None` where nothing is) from the tiles below it, each let go once it is used.
fn make(stack: &Stack, bounds: Rect, key: TileKey) -> Result<Option<TileWords>, StackError> {
    if key.rect().intersect(bounds).is_empty() {
        return Ok(None);
    }
    match key.children() {
        None => Ok(Some(composite_tile(stack, key)?)),
        Some(children) => {
            let mut made = [None, None, None, None];
            for (k, child) in children.into_iter().enumerate() {
                made[k] = make(stack, bounds, child)?;
            }
            Ok(Some(downsample([0, 1, 2, 3].map(|k| made[k].as_ref()))))
        }
    }
}
