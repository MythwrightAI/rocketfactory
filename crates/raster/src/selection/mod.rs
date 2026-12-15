//! A selection: one channel of mask tiles over the unbounded canvas, saying how much of each pixel is selected.
//!
//! Selection M1 (docs/spec.md, Pieces and sizes; card rocketfactory-42), and decision 0012 on its shape. A selection
//! is a [`Mask`] as raster's masks are (decision 0008): sparse square tiles, shared until written, a tile all of whose
//! pixels are one word kept as that word. What every tile not stored holds is the selection's *background*: nothing
//! selected, or everything, so selecting all, selecting none and inverting cost nothing however large the canvas is.
//!
//! Every change makes a new mask beside the old one and puts it in place only when it is whole, so a refused change
//! changes nothing; and each is counted against the selection's limits before anything is allocated. The contract for
//! the operations is Argo's editor's selection (`argo-editor`'s `painting/selection.rs`), read as a contract: a fresh
//! shape met with the standing selection, add as a maximum, soft selections kept soft through every combination. Each
//! module says what it takes and where it departs.

mod error;
mod feather;
mod reach;
mod shape;
mod transform;
mod wand;

pub use error::SelectionError;
pub use feather::{Feather, MOST_FEATHER, Source};
pub use reach::MOST_GROW;
pub use shape::{MOST_POINTS, Shape};
pub use transform::{Affine, MOST_SHRINK};
pub use wand::{Sample, Wand};

use std::collections::BTreeSet;

use rocketfactory_core::{Count, Limits, Rect, Refusal, parallel};

use crate::{Mask, MaskDepth, TileSize};

/// The region every pixel of the canvas is in: what a change that reaches the whole canvas returns.
pub const EVERYWHERE: Rect = Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);

/// How far from the origin a selection may select, each way: far past any canvas, and near enough that every window
/// an operation reads around a selected pixel stays on the canvas of 32-bit coordinates.
pub const MOST_COORDINATE: i32 = 1 << 30;

/// How a fresh shape meets the standing selection. Each acts on the words, so each is exact and the four keep the
/// laws of sets to the word: adding a selection to itself or intersecting it with itself changes nothing, and
/// subtracting is intersecting with the inverse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Combine {
    /// The shape alone, the standing selection let go.
    Replace,
    /// Each pixel the more selected of the two: the larger word.
    Add,
    /// Each pixel the standing selection, held to what the shape does not select: the smaller of the standing word
    /// and the shape's inverse.
    Subtract,
    /// Each pixel the less selected of the two: the smaller word.
    Intersect,
}

/// A selection. A plain value: cloning it is one shared pointer, two compare by what they select (and their limits),
/// and a change to one never shows in another. Undo is [`Document`](crate::Document)'s, which keeps the selection
/// before each change.
#[derive(Clone, Debug)]
pub struct Selection {
    mask: Mask,
    limits: Limits,
    /// Threads its slow changes (the wand, feather, grow and shrink) spread over; the same answer on any number.
    workers: usize,
}

impl PartialEq for Selection {
    fn eq(&self, other: &Self) -> bool {
        self.mask == other.mask && self.limits == other.limits
    }
}

impl Eq for Selection {}

impl Selection {
    /// Nothing selected, in tiles of `size` and words of `depth`, held to `limits`: the pixels in one change, the
    /// tiles a selection keeps, and the bytes a change may allocate at once.
    #[must_use]
    pub fn new(depth: MaskDepth, size: TileSize, limits: Limits) -> Self {
        Self { mask: Mask::blank(depth, size, 0), limits, workers: parallel::workers() }
    }

    /// The same, its slow changes spread over at most `workers` threads (1 works on the calling thread alone). The
    /// default is the machine's count ([`parallel::workers`]); the answer is the same on any number, and the memory
    /// a change may hold grows with it, each thread holding its own window or band within the limits.
    #[must_use]
    pub fn with_workers(self, workers: usize) -> Self {
        Self { workers: workers.clamp(1, parallel::MOST_WORKERS), ..self }
    }

    /// The same, its changes from now on held to `limits`; what it holds is kept as it is.
    #[must_use]
    pub fn with_limits(self, limits: Limits) -> Self {
        Self { limits, ..self }
    }

    /// Threads its slow changes spread over.
    #[must_use]
    pub const fn workers(&self) -> usize {
        self.workers
    }

    /// How many bits it keeps a pixel.
    #[must_use]
    pub const fn depth(&self) -> MaskDepth {
        self.mask.depth()
    }

    /// The side of its tiles.
    #[must_use]
    pub const fn tile_size(&self) -> TileSize {
        self.mask.tile_size()
    }

    /// The limits it is held to.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// Its tiles as a mask, read only: what a composite or a brush multiplies by.
    #[must_use]
    pub const fn mask(&self) -> &Mask {
        &self.mask
    }

    /// How much of the pixel at `(x, y)` is selected, 0 to 1.
    #[must_use]
    pub fn get(&self, x: i32, y: i32) -> f32 {
        self.mask.get(x, y)
    }

    /// The word kept for the pixel at `(x, y)`: 0 unselected to the depth's most, selected.
    #[must_use]
    pub fn word(&self, x: i32, y: i32) -> u16 {
        self.mask.word(x, y)
    }

    /// How much of everything outside [`Selection::bounds`] is selected: 0 or 1.
    #[must_use]
    pub fn background(&self) -> f32 {
        self.mask.depth().decode(self.mask.empty_word())
    }

    /// The smallest rect holding every stored tile, whole: outside it every pixel is [`Selection::background`].
    #[must_use]
    pub fn bounds(&self) -> Rect {
        let size = self.tile_size();
        self.mask.keys().fold(Rect::EMPTY, |bounds, (ty, tx)| bounds.union(size.rect(tx, ty)))
    }

    /// Whether nothing at all is selected.
    #[must_use]
    pub fn is_none(&self) -> bool {
        self.mask.empty_word() == 0 && self.mask.tile_count() == 0
    }

    /// Whether everything is selected.
    #[must_use]
    pub fn is_all(&self) -> bool {
        self.mask.empty_word() == self.depth().most() && self.mask.tile_count() == 0
    }

    /// How much of each pixel of `rect` is selected, row by row.
    ///
    /// # Errors
    ///
    /// [`SelectionError::PastLimit`] where `rect` passes the pixels in one change, or its values (4 bytes a pixel) the
    /// bytes, before anything is allocated.
    pub fn read(&self, rect: Rect) -> Result<Vec<f32>, SelectionError> {
        self.region(rect)?;
        self.within_bytes(Some(rect.area() * 4))?;
        Ok(self.mask.read(rect))
    }

    /// Selects everything. Returns the region that changed: [`EVERYWHERE`] unless everything was selected already.
    pub fn select_all(&mut self) -> Rect {
        self.put(Mask::blank(self.depth(), self.tile_size(), self.depth().most()))
    }

    /// Selects nothing. Returns the region that changed.
    pub fn select_none(&mut self) -> Rect {
        self.put(Mask::blank(self.depth(), self.tile_size(), 0))
    }

    /// Selects what was not, and the other way: each word `w` made `most − w`, the background too, so inverting
    /// twice is the selection again, to the word. Returns [`EVERYWHERE`], since the background changes.
    ///
    /// # Errors
    ///
    /// [`SelectionError::PastLimit`] where the tiles kept pixel by pixel, each copied, pass the bytes.
    pub fn invert(&mut self) -> Result<Rect, SelectionError> {
        self.within_bytes(Some(self.mask.pixel_tiles() as u64 * self.tile_bytes()))?;
        Ok(self.put(self.mask.inverted()))
    }

    /// Meets `shape` with the selection as `combine` says. Returns the region that changed.
    ///
    /// # Errors
    ///
    /// What [`Shape`] refuses (too few points, a number not finite), and [`SelectionError::PastLimit`] where the
    /// shape's region passes the pixels in one change or what it may allocate passes the tiles or bytes.
    pub fn select(&mut self, shape: &Shape, combine: Combine) -> Result<Rect, SelectionError> {
        let fresh = shape.rasterise(self)?;
        self.meet(&fresh, combine)
    }

    /// `fresh`, a mask whose background selects nothing, met with the selection as `combine` says, within the limits.
    fn meet(&mut self, fresh: &Mask, combine: Combine) -> Result<Rect, SelectionError> {
        debug_assert_eq!(fresh.empty_word(), 0, "a fresh shape selects nothing outside itself");
        let held = fresh.pixel_tiles() as u64 * self.tile_bytes();
        let made = combined_tiles(&self.mask, fresh, combine) * self.tile_bytes();
        self.within_bytes(held.checked_add(made))?;
        self.tiles(self.mask.tile_count() as u64 + fresh.tile_count() as u64)?;
        Ok(self.put(combined(&self.mask, fresh, combine)))
    }

    /// Puts `mask` in place, returning the region where it differs from what was there.
    fn put(&mut self, mask: Mask) -> Rect {
        let changed = changed(&self.mask, &mask);
        self.mask = mask;
        changed
    }

    /// The bytes one tile may take while it is made: a word a pixel while it is written, then its own depth.
    fn tile_bytes(&self) -> u64 {
        self.tile_size().pixels() as u64 * (2 + self.mask.bytes_a_pixel() as u64)
    }

    /// That `rect` stays within [`MOST_COORDINATE`] of the origin.
    fn on_canvas(&self, rect: Rect) -> Result<(), SelectionError> {
        let most = MOST_COORDINATE.unsigned_abs();
        match [rect.x0, rect.y0, rect.x1, rect.y1].into_iter().find(|v| v.unsigned_abs() > most) {
            Some(value) if !rect.is_empty() => Err(SelectionError::OutOfRange {
                what: "a selected pixel's coordinate",
                value: f64::from(value),
                least: -f64::from(MOST_COORDINATE),
                most: f64::from(MOST_COORDINATE),
            }),
            _ => Ok(()),
        }
    }

    /// The most threads, from `most` down to one, whose change holds (`held` of the count, `None` past counting)
    /// within the bytes; a change that one thread would pass is refused as one thread's.
    fn fitting(&self, most: usize, held: impl Fn(usize) -> Option<u64>) -> Result<usize, SelectionError> {
        let most = most.max(1);
        let fits = |workers: usize| held(workers).is_some_and(|bytes| bytes <= self.limits.decompressed_bytes);
        match (1..=most).rev().find(|w| fits(*w)) {
            Some(workers) => Ok(workers),
            None => self.within_bytes(held(1)).map(|()| 1),
        }
    }

    /// That `rect`'s pixels stay within the pixels in one change.
    fn region(&self, rect: Rect) -> Result<u64, SelectionError> {
        self.limits.pixels(u64::from(rect.width()), u64::from(rect.height())).map_err(SelectionError::PastLimit)
    }

    /// That `count` tiles stay within the tiles a selection keeps.
    fn tiles(&self, count: u64) -> Result<(), SelectionError> {
        self.limits.count(Count::Tiles, count).map(|_| ()).map_err(SelectionError::PastLimit)
    }

    /// That a change allocating `asked` bytes at once (`None`: more than can be counted) stays within the bytes.
    fn within_bytes(&self, asked: Option<u64>) -> Result<(), SelectionError> {
        let limit = self.limits.decompressed_bytes;
        match asked {
            Some(asked) if asked <= limit => Ok(()),
            asked => Err(SelectionError::PastLimit(Refusal::PastLimit { what: "bytes", asked, limit })),
        }
    }
}

/// How many tiles meeting `fresh` with `standing` makes pixel by pixel: where the shape is kept pixel by pixel, or is
/// one word that neither leaves a standing tile kept pixel by pixel as it is nor makes it one word.
fn combined_tiles(standing: &Mask, fresh: &Mask, combine: Combine) -> u64 {
    if combine == Combine::Replace {
        return 0;
    }
    let most = fresh.depth().most();
    fresh
        .keys()
        .filter(|&key| match fresh.uniform(key) {
            None => true,
            Some(word) => standing.uniform(key).is_none() && word != most,
        })
        .count() as u64
}

/// `fresh` met with `standing` as `combine` says, a tile at a time: only the tiles `fresh` holds are visited, since
/// elsewhere `fresh` selects nothing and each way leaves the standing selection as it is, or (intersecting) nothing.
fn combined(standing: &Mask, fresh: &Mask, combine: Combine) -> Mask {
    let most = fresh.depth().most();
    let each: fn(u16, u16, u16) -> u16 = match combine {
        Combine::Replace => return fresh.clone(),
        Combine::Add => |s, f, _| s.max(f),
        Combine::Subtract => |s, f, most| s.min(most - f),
        Combine::Intersect => |s, f, _| s.min(f),
    };
    let mut out = if combine == Combine::Intersect {
        Mask::blank(standing.depth(), standing.tile_size(), 0)
    } else {
        standing.clone()
    };
    for key in fresh.keys() {
        match (standing.uniform(key), fresh.uniform(key)) {
            (Some(s), Some(f)) => out.set_solid(key, each(s, f, most)),
            // The shape selects the whole tile: adding selects it all, subtracting none of it, and intersecting
            // keeps the standing tile as it is, shared.
            (None, Some(f)) if f == most => match combine {
                Combine::Add => out.set_solid(key, most),
                Combine::Subtract => out.set_solid(key, 0),
                _ => out.share_tile(key, standing),
            },
            _ => {
                let words =
                    standing.tile_words(key).into_iter().zip(fresh.tile_words(key)).map(|(s, f)| each(s, f, most));
                out.set_tile(key, words.collect());
            }
        }
    }
    out
}

/// Where `after` differs from `before`: every pixel when their backgrounds differ, and otherwise the tiles whose
/// words differ, whole.
fn changed(before: &Mask, after: &Mask) -> Rect {
    if before.empty_word() != after.empty_word() {
        return EVERYWHERE;
    }
    let size = after.tile_size();
    let keys: BTreeSet<(i32, i32)> = before.keys().chain(after.keys()).collect();
    keys.into_iter()
        .filter(|&key| !before.same_tile(after, key))
        .fold(Rect::EMPTY, |region, (ty, tx)| region.union(size.rect(tx, ty)))
}
