//! A mask: one channel of tiles, 8 or 16 bits a pixel, that says how much of a layer or a group shows.
//!
//! It is stored as a layer's pixels are (decision 0006): sparse square tiles of the stack's size, shared until
//! written, a tile whose pixels are all one value kept as that value. What a tile never written holds is the mask's
//! own: everything shown (a mask that reveals all, the usual start) or nothing (one that hides all), so a new mask
//! costs nothing either way, and a tile written back to that value is let go.

use std::collections::BTreeMap;
use std::sync::Arc;

use rocketfactory_core::Rect;

use crate::stored::{Held, Shared, StoredMask};
use crate::tile::TileSize;

/// How many bits a mask keeps a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaskDepth {
    /// 256 steps from hidden to shown: a byte a pixel.
    U8,
    /// 65,536 steps: two bytes a pixel, for a mask a 16-bit document's file brings.
    U16,
}

impl MaskDepth {
    /// The word for `value`, held to 0 to 1 (not a number is 0), rounded to the nearest step.
    #[must_use]
    pub fn encode(self, value: f32) -> u16 {
        let value = if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) };
        (value * f32::from(self.most()) + 0.5) as u16
    }

    /// The value of `word`, 0 to 1.
    #[must_use]
    pub fn decode(self, word: u16) -> f32 {
        f32::from(word) / f32::from(self.most())
    }

    /// The word that means shown.
    #[must_use]
    pub const fn most(self) -> u16 {
        match self {
            Self::U8 => 255,
            Self::U16 => u16::MAX,
        }
    }

    const fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 => 2,
        }
    }
}

/// What a mask tile holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MaskTile {
    /// Every pixel this word, never the mask's own empty word, which is no tile.
    Solid(u16),
    /// An 8-bit mask's pixels, a byte each, row by row.
    Bytes(Arc<Vec<u8>>),
    /// A 16-bit mask's pixels, a word each, row by row.
    Words(Arc<Vec<u16>>),
}

impl MaskTile {
    /// The word of pixel `i`, row by row within the tile.
    pub(crate) fn word(&self, i: usize) -> u16 {
        match self {
            Self::Solid(word) => *word,
            Self::Bytes(bytes) => u16::from(bytes[i]),
            Self::Words(words) => words[i],
        }
    }

    /// Bytes of its pixels, where it keeps them pixel by pixel.
    pub(crate) fn bytes(&self) -> Option<(*const (), u64)> {
        match self {
            Self::Solid(_) => None,
            Self::Bytes(bytes) => Some((Arc::as_ptr(bytes).cast(), bytes.len() as u64)),
            Self::Words(words) => Some((Arc::as_ptr(words).cast(), words.len() as u64 * 2)),
        }
    }
}

/// A mask. A plain value: cloning it is one shared pointer, and a clone written to copies the map once and then each
/// tile it writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    depth: MaskDepth,
    size: TileSize,
    empty: u16,
    tiles: Arc<BTreeMap<(i32, i32), MaskTile>>,
}

impl Mask {
    /// A mask that shows everything (`reveal`) or nothing, nothing stored.
    pub(crate) fn new(depth: MaskDepth, size: TileSize, reveal: bool) -> Self {
        Self { depth, size, empty: if reveal { depth.most() } else { 0 }, tiles: Arc::new(BTreeMap::new()) }
    }

    /// How many bits it keeps a pixel.
    #[must_use]
    pub const fn depth(&self) -> MaskDepth {
        self.depth
    }

    /// Whether a pixel never written shows (`true`) or is hidden.
    #[must_use]
    pub const fn reveals(&self) -> bool {
        self.empty != 0
    }

    /// Tiles stored.
    #[must_use]
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// How much a pixel shows where no tile is stored, 0 to 1.
    #[must_use]
    pub fn empty_value(&self) -> f32 {
        self.depth.decode(self.empty)
    }

    /// The stored tiles `rect` reaches, with their indices `(column, row)`, row by row: what a device keeps a copy
    /// of ([`StoredMask`]). Where no tile is stored, a pixel shows [`Mask::empty_value`].
    pub fn stored(&self, rect: Rect) -> impl Iterator<Item = ((i32, i32), StoredMask<'_>)> {
        let tiles = (!rect.is_empty()).then(|| self.tiles_in(rect));
        tiles.into_iter().flatten().map(|(&(ty, tx), tile)| {
            let stored = match tile {
                MaskTile::Solid(word) => StoredMask::Solid(*word),
                MaskTile::Bytes(bytes) => StoredMask::Bytes(Shared::new(bytes)),
                MaskTile::Words(words) => StoredMask::Words(Shared::new(words)),
            };
            ((tx, ty), stored)
        })
    }

    /// How much of the pixel at `(x, y)` shows, 0 to 1.
    #[must_use]
    pub fn get(&self, x: i32, y: i32) -> f32 {
        let (tx, ty) = (self.size.index(x), self.size.index(y));
        let word = self.tiles.get(&(ty, tx)).map_or(self.empty, |tile| tile.word(self.size.offset(tx, ty, x, y)));
        self.depth.decode(word)
    }

    /// How much of each pixel of `rect` shows, row by row. Unchecked: the stack holds `rect` to its limits first
    /// ([`Stack::read_mask`](crate::Stack::read_mask)).
    pub(crate) fn read(&self, rect: Rect) -> Vec<f32> {
        let mut out = vec![self.depth.decode(self.empty); usize::try_from(rect.area()).unwrap_or(usize::MAX)];
        if rect.is_empty() {
            return out;
        }
        let width = i64::from(rect.width());
        for (&(ty, tx), tile) in self.tiles_in(rect) {
            let part = self.size.rect(tx, ty).intersect(rect);
            for y in part.y0..part.y1 {
                let row = (i64::from(y) - i64::from(rect.y0)) * width;
                for x in part.x0..part.x1 {
                    let i = (row + i64::from(x) - i64::from(rect.x0)) as usize;
                    out[i] = self.depth.decode(tile.word(self.size.offset(tx, ty, x, y)));
                }
            }
        }
        out
    }

    /// The most bytes a change over `rect` may allocate before it is done: each tile it writes pixel by pixel, as a
    /// word a pixel while it is written and then its own depth. A write (`value` none) writes every tile it reaches;
    /// a fill, the tiles it covers only in part, or, filling with the mask's empty value, only the stored ones.
    pub(crate) fn bytes_written(&self, rect: Rect, value: Option<f32>) -> u64 {
        if rect.is_empty() {
            return 0;
        }
        let tiles = match value {
            None => self.size.reached(rect),
            Some(v) if self.depth.encode(v) == self.empty => self
                .tiles_in(rect)
                .filter(|((ty, tx), _)| {
                    let whole = self.size.rect(*tx, *ty);
                    whole.intersect(rect) != whole
                        || whole.width() != self.size.side()
                        || whole.height() != self.size.side()
                })
                .count() as u64,
            Some(_) => self.size.reached(rect) - self.size.whole(rect),
        };
        tiles.saturating_mul((self.size.pixels() * (2 + self.depth.bytes())) as u64)
    }

    /// How many tiles a change over `rect` may add: those it reaches that are not stored, none for one that writes
    /// only the mask's empty value, which adds no tile.
    pub(crate) fn new_tiles(&self, rect: Rect, value: Option<f32>) -> u64 {
        if rect.is_empty() || value.is_some_and(|v| self.depth.encode(v) == self.empty) {
            return 0;
        }
        self.size.reached(rect) - self.tiles_in(rect).count() as u64
    }

    fn tiles_in(&self, rect: Rect) -> impl Iterator<Item = (&(i32, i32), &MaskTile)> {
        let (tx0, tx1) = (self.size.index(rect.x0), self.size.index(rect.x1 - 1));
        let rows = (self.size.index(rect.y0), i32::MIN)..=(self.size.index(rect.y1 - 1), i32::MAX);
        self.tiles.range(rows).filter(move |((_, tx), _)| (tx0..=tx1).contains(tx))
    }

    /// Writes `values` (0 to 1, row by row) over `rect`; the stack has checked their number.
    pub(crate) fn write(&mut self, rect: Rect, values: &[f32]) -> Result<(), crate::StackError> {
        let (depth, width) = (self.depth, rect.width() as usize);
        let mut words = Vec::new();
        let mut bytes = Vec::new();
        if self.size.reached(rect) == 1 {
            words.try_reserve_exact(self.size.pixels()).map_err(|_| crate::StackError::Memory)?;
            if depth == MaskDepth::U8 {
                bytes.try_reserve_exact(self.size.pixels()).map_err(|_| crate::StackError::Memory)?;
            }
        }
        self.edit(rect, None, (words, bytes), |x, y| {
            depth.encode(values[(y - rect.y0) as usize * width + (x - rect.x0) as usize])
        });
        Ok(())
    }

    /// Sets every pixel of `rect` to `value`.
    pub(crate) fn fill(&mut self, rect: Rect, value: f32) {
        let word = self.depth.encode(value);
        self.edit(rect, Some(word), Default::default(), |_, _| word);
    }

    /// The map of tiles, for counting what a history holds.
    pub(crate) fn map(&self) -> &Arc<BTreeMap<(i32, i32), MaskTile>> {
        &self.tiles
    }

    fn edit(
        &mut self,
        rect: Rect,
        same: Option<u16>,
        mut reserved: (Vec<u16>, Vec<u8>),
        mut at: impl FnMut(i32, i32) -> u16,
    ) {
        if rect.is_empty() {
            return;
        }
        let (size, depth, empty) = (self.size, self.depth, self.empty);
        let map = Arc::make_mut(&mut self.tiles);
        for ty in size.index(rect.y0)..=size.index(rect.y1 - 1) {
            for tx in size.index(rect.x0)..=size.index(rect.x1 - 1) {
                let whole = size.rect(tx, ty);
                let part = whole.intersect(rect);
                let stored = map.remove(&(ty, tx));
                let tile = match (same, stored) {
                    (Some(word), _)
                        if part == whole && whole.width() == size.side() && whole.height() == size.side() =>
                    {
                        MaskTile::Solid(word)
                    }
                    (Some(word), None) if word == empty => continue,
                    (_, stored) => {
                        let start = stored.unwrap_or(MaskTile::Solid(empty));
                        let mut words = std::mem::take(&mut reserved.0);
                        words.extend((0..size.pixels()).map(|i| start.word(i)));
                        for y in part.y0..part.y1 {
                            for x in part.x0..part.x1 {
                                words[size.offset(tx, ty, x, y)] = at(x, y);
                            }
                        }
                        let first = words[0];
                        if words.iter().all(|w| *w == first) {
                            MaskTile::Solid(first)
                        } else if depth == MaskDepth::U8 {
                            let mut bytes = std::mem::take(&mut reserved.1);
                            bytes.extend(words.iter().map(|w| *w as u8));
                            MaskTile::Bytes(Arc::new(bytes))
                        } else {
                            MaskTile::Words(Arc::new(words))
                        }
                    }
                };
                if tile != MaskTile::Solid(empty) {
                    map.insert((ty, tx), tile);
                }
            }
        }
    }

    /// Bytes a pixel takes where a tile keeps its pixels.
    #[must_use]
    pub const fn bytes_a_pixel(&self) -> usize {
        self.depth.bytes()
    }
}

/// What a selection (`crate::selection`) works with: a mask's tiles whole, its words exactly, and its empty word,
/// which a selection may flip.
impl Mask {
    /// A mask whose every pixel not stored is `empty`, nothing stored.
    pub(crate) fn blank(depth: MaskDepth, size: TileSize, empty: u16) -> Self {
        Self { depth, size, empty, tiles: Arc::new(BTreeMap::new()) }
    }

    /// The word of every pixel not stored.
    pub(crate) const fn empty_word(&self) -> u16 {
        self.empty
    }

    /// The side of its tiles.
    pub(crate) const fn tile_size(&self) -> TileSize {
        self.size
    }

    /// The places of its stored tiles, `(row, column)`, row by row.
    pub(crate) fn keys(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.tiles.keys().copied()
    }

    /// The one word every pixel of tile `key` holds, where they all hold one: a solid tile's, or the empty word where
    /// none is stored. `None` for a tile kept pixel by pixel.
    pub(crate) fn uniform(&self, key: (i32, i32)) -> Option<u16> {
        match self.tiles.get(&key) {
            None => Some(self.empty),
            Some(MaskTile::Solid(word)) => Some(*word),
            Some(_) => None,
        }
    }

    /// A handle on tile `key`'s stored pixels, where it keeps them pixel by pixel.
    pub(crate) fn held(&self, key: (i32, i32)) -> Option<Held> {
        match self.tiles.get(&key) {
            Some(MaskTile::Bytes(bytes)) => Some(Shared::new(bytes).hold()),
            Some(MaskTile::Words(words)) => Some(Shared::new(words).hold()),
            _ => None,
        }
    }

    /// Whether tile `key` is the same stored value in both masks: the same shared pixels, or the same word.
    pub(crate) fn same_tile(&self, other: &Self, key: (i32, i32)) -> bool {
        match (self.uniform(key), other.uniform(key)) {
            (Some(a), Some(b)) => a == b,
            (None, None) => match (self.tiles.get(&key), other.tiles.get(&key)) {
                (Some(MaskTile::Bytes(a)), Some(MaskTile::Bytes(b))) => Arc::ptr_eq(a, b) || a == b,
                (Some(MaskTile::Words(a)), Some(MaskTile::Words(b))) => Arc::ptr_eq(a, b) || a == b,
                _ => false,
            },
            _ => false,
        }
    }

    /// Tile `key`, where one is stored.
    pub(crate) fn tile(&self, key: (i32, i32)) -> Option<&MaskTile> {
        self.tiles.get(&key)
    }

    /// The word of the pixel at `(x, y)`.
    pub(crate) fn word(&self, x: i32, y: i32) -> u16 {
        let (tx, ty) = (self.size.index(x), self.size.index(y));
        self.tiles.get(&(ty, tx)).map_or(self.empty, |tile| tile.word(self.size.offset(tx, ty, x, y)))
    }

    /// The words of tile `key`'s pixels, row by row, all of them.
    pub(crate) fn tile_words(&self, key: (i32, i32)) -> Vec<u16> {
        match self.tiles.get(&key) {
            None => vec![self.empty; self.size.pixels()],
            Some(MaskTile::Solid(word)) => vec![*word; self.size.pixels()],
            Some(MaskTile::Bytes(bytes)) => bytes.iter().map(|b| u16::from(*b)).collect(),
            Some(MaskTile::Words(words)) => words.to_vec(),
        }
    }

    /// The words of `rect`, row by row. Unchecked: the selection holds `rect` to its limits first.
    pub(crate) fn read_words(&self, rect: Rect) -> Vec<u16> {
        let mut out = vec![self.empty; usize::try_from(rect.area()).unwrap_or(usize::MAX)];
        if rect.is_empty() {
            return out;
        }
        let width = rect.width() as usize;
        for (&(ty, tx), tile) in self.tiles_in(rect) {
            let part = self.size.rect(tx, ty).intersect(rect);
            for y in part.y0..part.y1 {
                let row = (y - rect.y0) as usize * width;
                let start = self.size.offset(tx, ty, part.x0, y);
                let to = &mut out[row + (part.x0 - rect.x0) as usize..row + (part.x1 - rect.x0) as usize];
                match tile {
                    MaskTile::Solid(word) => to.fill(*word),
                    MaskTile::Bytes(bytes) => {
                        to.iter_mut().zip(&bytes[start..]).for_each(|(w, b)| *w = u16::from(*b));
                    }
                    MaskTile::Words(words) => to.copy_from_slice(&words[start..start + to.len()]),
                }
            }
        }
        out
    }

    /// Puts `words` (every pixel of tile `key`, row by row) in place of what the tile held: kept as one word where
    /// they are all one, and let go where that is the empty word.
    pub(crate) fn set_tile(&mut self, key: (i32, i32), words: Vec<u16>) {
        let first = words[0];
        let tile = if words.iter().all(|w| *w == first) {
            MaskTile::Solid(first)
        } else if self.depth == MaskDepth::U8 {
            MaskTile::Bytes(Arc::new(words.iter().map(|w| *w as u8).collect()))
        } else {
            MaskTile::Words(Arc::new(words))
        };
        self.put(key, tile);
    }

    /// Makes every pixel of tile `key` `word`.
    pub(crate) fn set_solid(&mut self, key: (i32, i32), word: u16) {
        self.put(key, MaskTile::Solid(word));
    }

    /// Tile `key` of `other`, a mask of the same depth and tile size, shared rather than copied.
    pub(crate) fn share_tile(&mut self, key: (i32, i32), other: &Self) {
        match other.tiles.get(&key) {
            Some(tile) => self.put(key, tile.clone()),
            None => self.put(key, MaskTile::Solid(other.empty)),
        }
    }

    fn put(&mut self, key: (i32, i32), tile: MaskTile) {
        let map = Arc::make_mut(&mut self.tiles);
        if tile == MaskTile::Solid(self.empty) {
            map.remove(&key);
        } else {
            map.insert(key, tile);
        }
    }

    /// Every pixel's word `w` made `most − w`, the empty word with them: what was shown is hidden, and the other way.
    pub(crate) fn inverted(&self) -> Self {
        let most = self.depth.most();
        let tiles = self
            .tiles
            .iter()
            .map(|(key, tile)| {
                let flipped = match tile {
                    MaskTile::Solid(word) => MaskTile::Solid(most - word),
                    MaskTile::Bytes(bytes) => MaskTile::Bytes(Arc::new(bytes.iter().map(|b| 255 - b).collect())),
                    MaskTile::Words(words) => MaskTile::Words(Arc::new(words.iter().map(|w| most - w).collect())),
                };
                (*key, flipped)
            })
            .collect();
        Self { depth: self.depth, size: self.size, empty: most - self.empty, tiles: Arc::new(tiles) }
    }

    /// How many stored tiles keep their pixels one by one.
    pub(crate) fn pixel_tiles(&self) -> usize {
        self.tiles.values().filter(|tile| !matches!(tile, MaskTile::Solid(_))).count()
    }
}
