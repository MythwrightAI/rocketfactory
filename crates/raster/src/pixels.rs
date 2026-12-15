//! A layer's pixels: a sparse map of tiles over an unbounded canvas, shared until written.
//!
//! The contract is Argo's `argo-raster` storage (its `tiles.rs`), taken as a contract and written here afresh: a
//! tile no pixel of which was ever written does not exist, so empty canvas costs nothing; the map is ordered by tile
//! (row, then column, as Argo's `BTreeMap` is) so walking it is the same on every machine; and copying a layer copies
//! the map's pointers, not its pixels. Two things are new. A tile is 16-bit words in a [`Format`], where Argo's are
//! 32-bit floats; and a tile whose pixels are all the same words is kept as those words alone, so a layer filled with
//! one colour, or a tile a fill covers whole, costs a few bytes.

use std::collections::BTreeMap;
use std::sync::Arc;

use rocketfactory_core::{Rect, Rgba};

use crate::Format;
use crate::tile::{Tile, TileSize};

/// A layer's pixels. A plain value: cloning it is cheap (one shared pointer), and a clone written to copies the map
/// of tiles once and then each tile it writes, never the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    format: Format,
    size: TileSize,
    tiles: Arc<BTreeMap<(i32, i32), Tile>>,
}

impl Pixels {
    /// Empty pixels: every pixel transparent, nothing stored.
    pub(crate) fn new(format: Format, size: TileSize) -> Self {
        Self { format, size, tiles: Arc::new(BTreeMap::new()) }
    }

    /// What the words mean.
    #[must_use]
    pub const fn format(&self) -> Format {
        self.format
    }

    /// The side of its tiles.
    #[must_use]
    pub const fn tile_size(&self) -> TileSize {
        self.size
    }

    /// Tiles stored: those held pixel by pixel and those held as one pixel's words.
    #[must_use]
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// Tiles stored as one pixel's words, every pixel the same.
    #[must_use]
    pub fn solid_tile_count(&self) -> usize {
        self.tiles.values().filter(|tile| matches!(tile, Tile::Solid(_))).count()
    }

    /// The smallest rect holding every stored tile, whole; empty when nothing is stored.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        self.tiles.keys().fold(Rect::EMPTY, |bounds, &(ty, tx)| bounds.union(self.tile_rect(tx, ty)))
    }

    /// The pixel at `(x, y)`, straight alpha; transparent where nothing is stored.
    #[must_use]
    pub fn get(&self, x: i32, y: i32) -> Rgba {
        let (tx, ty) = (self.size.index(x), self.size.index(y));
        let words = self.tiles.get(&(ty, tx)).map_or([0; 4], |tile| tile.pixel(self.offset(tx, ty, x, y)));
        self.format.load(words)
    }

    /// The pixels of `rect`, row by row, straight alpha. Unchecked: the stack holds `rect` to its limits first
    /// ([`Stack::read`](crate::Stack::read)).
    pub(crate) fn read(&self, rect: Rect) -> Vec<Rgba> {
        let mut out = vec![self.format.load([0; 4]); usize::try_from(rect.area()).unwrap_or(usize::MAX)];
        self.visit(rect, |i, words| out[i] = self.format.load(words));
        out
    }

    /// Each stored pixel of `rect`, with its place in `rect` (row by row) and its words, a tile at a time; a pixel
    /// where no tile is stored (four zero words) is passed over. Unchecked, as [`Pixels::read`] is.
    pub(crate) fn visit(&self, rect: Rect, mut each: impl FnMut(usize, [u16; 4])) {
        if rect.is_empty() {
            return;
        }
        let width = i64::from(rect.width());
        for ((ty, tx), tile) in self.tiles_in(rect) {
            let part = self.tile_rect(tx, ty).intersect(rect);
            for y in part.y0..part.y1 {
                let row = (i64::from(y) - i64::from(rect.y0)) * width;
                for x in part.x0..part.x1 {
                    let i = row + i64::from(x) - i64::from(rect.x0);
                    each(i as usize, tile.pixel(self.offset(tx, ty, x, y)));
                }
            }
        }
    }

    /// How many tiles a change over `rect` may add: those it reaches that are not stored, none for one that writes
    /// only zero words (a clear), which adds no tile.
    pub(crate) fn new_tiles(&self, rect: Rect, clearing: bool) -> u64 {
        if clearing || rect.is_empty() {
            return 0;
        }
        self.tiles_reached(rect) - self.tiles_in(rect).count() as u64
    }

    /// The most bytes of tiles a change over `rect` may allocate before it is done: every tile it reaches for a
    /// write, which writes them pixel by pixel; for a fill, the tiles it covers only in part (those it covers whole
    /// become one pixel's words); for a clear, the stored tiles it covers only in part (whole ones are let go, and
    /// absent ones stay absent).
    pub(crate) fn bytes_written(&self, rect: Rect, change: Change) -> u64 {
        if rect.is_empty() {
            return 0;
        }
        let tile = self.size.bytes() as u64;
        let tiles = match change {
            Change::Write => self.tiles_reached(rect),
            Change::Fill => self.tiles_reached(rect) - whole_tiles(self.size, rect),
            Change::Clear => self
                .tiles_in(rect)
                .filter(|((ty, tx), _)| {
                    let whole = self.tile_rect(*tx, *ty);
                    whole.intersect(rect) != whole || cut(self.size, whole)
                })
                .count() as u64,
        };
        tiles.saturating_mul(tile)
    }

    /// How many tiles `rect` reaches, stored or not: what a write over it may copy.
    #[must_use]
    pub fn tiles_reached(&self, rect: Rect) -> u64 {
        if rect.is_empty() {
            return 0;
        }
        let span = |a: i32, b: i32| (i64::from(self.size.index(b - 1)) - i64::from(self.size.index(a)) + 1) as u64;
        span(rect.x0, rect.x1) * span(rect.y0, rect.y1)
    }

    /// Writes `pixels`, row by row, over `rect`; the stack has checked that there are as many as `rect` holds.
    pub(crate) fn write(&mut self, rect: Rect, pixels: &[Rgba]) {
        let (format, width) = (self.format, rect.width() as usize);
        self.edit(rect, None, |x, y| format.store(pixels[(y - rect.y0) as usize * width + (x - rect.x0) as usize]));
    }

    /// Sets every pixel of `rect` to `pixel`.
    pub(crate) fn fill(&mut self, rect: Rect, pixel: Rgba) {
        let words = self.format.store(pixel);
        self.edit(rect, Some(words), |_, _| words);
    }

    /// The map of tiles, for counting what a history holds.
    pub(crate) fn map(&self) -> &Arc<BTreeMap<(i32, i32), Tile>> {
        &self.tiles
    }

    /// Writes the words `at` gives each pixel of `rect`. Where every pixel is given the same words (`same`), a tile
    /// `rect` covers whole is set without being written pixel by pixel. A tile left all one pixel's words is kept as
    /// those words, and one left transparent is let go.
    fn edit(&mut self, rect: Rect, same: Option<[u16; 4]>, mut at: impl FnMut(i32, i32) -> [u16; 4]) {
        if rect.is_empty() {
            return;
        }
        let size = self.size;
        let map = Arc::make_mut(&mut self.tiles);
        for ty in size.index(rect.y0)..=size.index(rect.y1 - 1) {
            for tx in size.index(rect.x0)..=size.index(rect.x1 - 1) {
                let whole = tile_rect_of(size, tx, ty);
                let part = whole.intersect(rect);
                let stored = map.remove(&(ty, tx));
                let tile = match (same, stored) {
                    // A tile cut where the canvas ends holds pixels no rect reaches, so it is never set whole.
                    (Some(words), _) if part == whole && !cut(size, whole) => Some(Tile::Solid(words)),
                    (Some([0, 0, 0, 0]), None) => None,
                    (_, stored) => {
                        let mut tile = stored.unwrap_or(Tile::Solid([0; 4]));
                        let words = tile.words_mut(size.pixels());
                        for y in part.y0..part.y1 {
                            for x in part.x0..part.x1 {
                                let i = offset(size, tx, ty, x, y) * 4;
                                words[i..i + 4].copy_from_slice(&at(x, y));
                            }
                        }
                        Some(tile)
                    }
                };
                if let Some(tile) = tile.and_then(Tile::settled) {
                    map.insert((ty, tx), tile);
                }
            }
        }
    }

    /// The stored tiles `rect` reaches, with their indices, `(row, column)`.
    fn tiles_in(&self, rect: Rect) -> impl Iterator<Item = ((i32, i32), &Tile)> {
        let (tx0, tx1) = (self.size.index(rect.x0), self.size.index(rect.x1 - 1));
        let rows = (self.size.index(rect.y0), i32::MIN)..=(self.size.index(rect.y1 - 1), i32::MAX);
        self.tiles.range(rows).filter(move |((_, tx), _)| (tx0..=tx1).contains(tx)).map(|(key, tile)| (*key, tile))
    }

    fn tile_rect(&self, tx: i32, ty: i32) -> Rect {
        tile_rect_of(self.size, tx, ty)
    }

    fn offset(&self, tx: i32, ty: i32, x: i32, y: i32) -> usize {
        offset(self.size, tx, ty, x, y)
    }
}

/// Tile `(tx, ty)` on the canvas; a tile reaching past `i32` is cut where the canvas ends.
fn tile_rect_of(size: TileSize, tx: i32, ty: i32) -> Rect {
    let side = i64::from(size.side());
    let edge = |index: i32| {
        let near = size.origin(index);
        (near.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32, (near + side).min(i64::from(i32::MAX)) as i32)
    };
    let ((x0, x1), (y0, y1)) = (edge(tx), edge(ty));
    Rect::new(x0, y0, x1, y1)
}

/// What a change does to the tiles it reaches, for what it may allocate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// Pixels written one by one.
    Write,
    /// Every pixel set to the same words, not all zero.
    Fill,
    /// Every pixel set to zero words.
    Clear,
}

/// How many tiles `rect` covers whole: those every pixel of which it reaches.
fn whole_tiles(size: TileSize, rect: Rect) -> u64 {
    let side = i64::from(size.side());
    let span = |a: i32, b: i32| {
        let first = (i64::from(a) + side - 1).div_euclid(side);
        let last = i64::from(b).div_euclid(side) - 1;
        (last - first + 1).max(0) as u64
    };
    span(rect.x0, rect.x1) * span(rect.y0, rect.y1)
}

/// Whether tile rect `whole` was cut where the canvas ends.
fn cut(size: TileSize, whole: Rect) -> bool {
    whole.width() != size.side() || whole.height() != size.side()
}

/// Pixel `(x, y)`'s place within tile `(tx, ty)`, row by row.
fn offset(size: TileSize, tx: i32, ty: i32, x: i32, y: i32) -> usize {
    let (dx, dy) = (i64::from(x) - size.origin(tx), i64::from(y) - size.origin(ty));
    (dy * i64::from(size.side()) + dx) as usize
}
