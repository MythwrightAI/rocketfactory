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
use crate::spill::{Spill, SpillTo};
use crate::stored::{Shared, Stored};
use crate::tile::{Tile, TileSize};

/// A layer's pixels. A plain value: cloning it is cheap (one shared pointer), and a clone written to copies the map
/// of tiles once and then each tile it writes, never the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    format: Format,
    size: TileSize,
    tiles: Arc<BTreeMap<(i32, i32), Tile>>,
    /// Where tiles it writes are spilled past their budget, if anywhere: not part of what the pixels are.
    spill: SpillTo,
}

impl Pixels {
    /// Empty pixels: every pixel transparent, nothing stored.
    pub(crate) fn new(format: Format, size: TileSize, spill: Option<Arc<Spill>>) -> Self {
        Self { format, size, tiles: Arc::new(BTreeMap::new()), spill: SpillTo(spill) }
    }

    /// The same, the tiles it writes from now on spilled to `spill` past its budget.
    pub(crate) fn spill_to(&mut self, spill: Option<Arc<Spill>>) {
        self.spill = SpillTo(spill);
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

    /// The stored tiles `rect` reaches, with their indices `(column, row)`, row by row: what a device keeps a copy
    /// of ([`Stored`]). A tile not stored is transparent.
    pub fn stored(&self, rect: Rect) -> impl Iterator<Item = ((i32, i32), Stored<'_>)> {
        let tiles = (!rect.is_empty()).then(|| self.tiles_in(rect));
        tiles.into_iter().flatten().map(|((ty, tx), tile)| {
            let stored = match tile {
                Tile::Solid(words) => Stored::Solid(*words),
                Tile::Pixels(cell) => Stored::Words(Shared::tile(cell)),
            };
            ((tx, ty), stored)
        })
    }

    /// The pixel at `(x, y)`, straight alpha; transparent where nothing is stored.
    #[must_use]
    pub fn get(&self, x: i32, y: i32) -> Rgba {
        let (tx, ty) = (self.size.index(x), self.size.index(y));
        let words = self.tiles.get(&(ty, tx)).map_or([0; 4], |tile| tile.words().pixel(self.offset(tx, ty, x, y)));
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
            let tile = tile.words();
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
            Change::Fill => self.tiles_reached(rect) - self.size.whole(rect),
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
        self.size.reached(rect)
    }

    /// Writes `pixels`, row by row, over `rect`; the stack has checked that there are as many as `rect` holds.
    pub(crate) fn write(&mut self, rect: Rect, pixels: &[Rgba]) -> Result<(), crate::StackError> {
        let (format, width) = (self.format, rect.width() as usize);
        // Readers write within a single tile. Reserve before removing anything from the map.
        let mut reserved = Vec::new();
        if self.size.reached(rect) == 1 {
            let key = (self.size.index(rect.y0), self.size.index(rect.x0));
            if !matches!(self.tiles.get(&key), Some(Tile::Pixels(_))) {
                reserved.try_reserve_exact(self.size.pixels() * 4).map_err(|_| crate::StackError::Memory)?;
            }
        }
        self.edit(rect, None, reserved, |x, y| {
            format.store(pixels[(y - rect.y0) as usize * width + (x - rect.x0) as usize])
        });
        Ok(())
    }

    /// Adopt a whole aligned tile directly. Edges and regions crossing tiles use the usual copy-on-write edit.
    pub(crate) fn write_words(&mut self, rect: Rect, words: Vec<[u16; 4]>) {
        if rect.area() == self.size.pixels() as u64 && self.size.whole(rect) == 1 {
            let key = (self.size.index(rect.y0), self.size.index(rect.x0));
            let map = Arc::make_mut(&mut self.tiles);
            map.remove(&key);
            if let Some(tile) = Tile::from_words(words.into_flattened(), self.spill.0.as_ref()) {
                map.insert(key, tile);
            }
        } else {
            let width = rect.width() as usize;
            self.edit(rect, None, Vec::new(), |x, y| words[(y - rect.y0) as usize * width + (x - rect.x0) as usize]);
        }
    }

    /// Sets every pixel of `rect` to `pixel`.
    pub(crate) fn fill(&mut self, rect: Rect, pixel: Rgba) {
        let words = self.format.store(pixel);
        self.edit(rect, Some(words), Vec::new(), |_, _| words);
    }

    /// The map of tiles, for counting what a history holds.
    pub(crate) fn map(&self) -> &Arc<BTreeMap<(i32, i32), Tile>> {
        &self.tiles
    }

    /// Writes the words `at` gives each pixel of `rect`. Where every pixel is given the same words (`same`), a tile
    /// `rect` covers whole is set without being written pixel by pixel. A tile left all one pixel's words is kept as
    /// those words, and one left transparent is let go.
    fn edit(
        &mut self,
        rect: Rect,
        same: Option<[u16; 4]>,
        mut reserved: Vec<u16>,
        mut at: impl FnMut(i32, i32) -> [u16; 4],
    ) {
        if rect.is_empty() {
            return;
        }
        let size = self.size;
        let spill = self.spill.0.as_ref();
        let map = Arc::make_mut(&mut self.tiles);
        for ty in size.index(rect.y0)..=size.index(rect.y1 - 1) {
            for tx in size.index(rect.x0)..=size.index(rect.x1 - 1) {
                let whole = size.rect(tx, ty);
                let part = whole.intersect(rect);
                let stored = map.remove(&(ty, tx));
                let tile = match (same, stored) {
                    // A tile cut where the canvas ends holds pixels no rect reaches, so it is never set whole.
                    (Some(words), _) if part == whole && !cut(size, whole) => Tile::solid(words),
                    (Some([0, 0, 0, 0]), None) => None,
                    (_, stored) => {
                        // A tile written whole is not read first: a spilled one is not read back to be overwritten.
                        let start = if part == whole && !cut(size, whole) { None } else { stored };
                        let mut words = match start.unwrap_or(Tile::Solid([0; 4])) {
                            Tile::Solid(pixel) if reserved.capacity() != 0 => {
                                let mut words = std::mem::take(&mut reserved);
                                for _ in 0..size.pixels() {
                                    words.extend_from_slice(&pixel);
                                }
                                words
                            }
                            tile => tile.into_words(size.pixels()),
                        };
                        for y in part.y0..part.y1 {
                            for x in part.x0..part.x1 {
                                let i = size.offset(tx, ty, x, y) * 4;
                                words[i..i + 4].copy_from_slice(&at(x, y));
                            }
                        }
                        Tile::from_words(words, spill)
                    }
                };
                if let Some(tile) = tile {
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
        self.size.rect(tx, ty)
    }

    fn offset(&self, tx: i32, ty: i32, x: i32, y: i32) -> usize {
        self.size.offset(tx, ty, x, y)
    }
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

/// Whether tile rect `whole` was cut where the canvas ends.
fn cut(size: TileSize, whole: Rect) -> bool {
    whole.width() != size.side() || whole.height() != size.side()
}
