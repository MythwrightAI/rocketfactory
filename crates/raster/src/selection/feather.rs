//! Feather: each pixel the mean of its neighbours weighted by a Gaussian, run across and then down.
//!
//! Laid out as work, as the composite is a plan (decision 0008): [`Selection::plan_feather`] says which tiles are made
//! again, each from its window (the tile grown by the reach) and the weights, and [`Selection::apply_feather`] puts
//! made tiles in place. The CPU makes them with [`Feather::blur`], spread over threads (decision 0015), which is the
//! oracle; `rocketfactory-gpu`'s feather pass makes them on a device and is held to it.

use rocketfactory_core::{Rect, parallel};

use super::reach::{checked, remade};
use super::{Selection, SelectionError};
use crate::{Held, Mask};

/// The largest feather radius, in pixels.
pub const MOST_FEATHER: f32 = 250.0;

/// A feather laid out: the tiles it makes again, the windows they are made from, and the weights, for the selection it
/// was laid out from.
#[derive(Clone, Debug)]
pub struct Feather {
    mask: Mask,
    reach: i32,
    weights: Vec<f32>,
    tiles: Vec<(i32, i32)>,
}

impl Feather {
    /// How many tiles it makes.
    #[must_use]
    pub fn tiles(&self) -> usize {
        self.tiles.len()
    }

    /// The side of a tile.
    #[must_use]
    pub const fn side(&self) -> u32 {
        self.mask.tile_size().side()
    }

    /// How far it reaches each way, in pixels: the radius rounded up.
    #[must_use]
    pub const fn reach(&self) -> u32 {
        self.reach.unsigned_abs()
    }

    /// The side of a window: a tile and the reach each side.
    #[must_use]
    pub const fn span(&self) -> u32 {
        self.side() + 2 * self.reach()
    }

    /// The weights from `−reach` to `reach`, summing to 1.
    #[must_use]
    pub fn weights(&self) -> &[f32] {
        &self.weights
    }

    /// Tile `i`'s window: the words of the tile grown by the reach each side, row by row, [`Feather::span`] square.
    ///
    /// # Panics
    ///
    /// If `i` is not below [`Feather::tiles`].
    #[must_use]
    pub fn window(&self, i: usize) -> Vec<u16> {
        let (ty, tx) = self.tiles[i];
        let tile = self.mask.tile_size().rect(tx, ty);
        let reach = self.reach;
        self.mask.read_words(Rect::new(tile.x0 - reach, tile.y0 - reach, tile.x1 + reach, tile.y1 + reach))
    }

    /// Tile `i` made on the CPU, the oracle: its window blurred across and then down, each word the sum of its taps
    /// in order from `−reach`, rounded to the nearest word. A window all one word is that word.
    ///
    /// # Panics
    ///
    /// As [`Feather::window`].
    #[must_use]
    pub fn blur(&self, i: usize) -> Vec<u16> {
        let words = self.window(i);
        let side = self.side() as usize;
        if words.iter().all(|w| *w == words[0]) {
            return vec![words[0]; side * side];
        }
        blurred(&words, self.span() as usize, side, &self.weights)
    }

    /// Tile `i`'s place: its row and column of tiles.
    ///
    /// # Panics
    ///
    /// If `i` is not below [`Feather::tiles`].
    #[must_use]
    pub fn key(&self, i: usize) -> (i32, i32) {
        self.tiles[i]
    }

    /// How many tiles a window reaches each way beyond its own: the reach in tiles, rounded up.
    #[must_use]
    pub const fn near(&self) -> u32 {
        self.reach().div_ceil(self.side())
    }

    /// The words of the selection's tile at `key` (row, column), as the feather reads them: one word throughout, where
    /// the tile is not stored or is kept as one word, or each pixel's, row by row.
    #[must_use]
    pub fn source(&self, key: (i32, i32)) -> Source {
        match self.mask.uniform(key) {
            Some(word) => Source::One(word),
            None => Source::Each(self.mask.tile_words(key)),
        }
    }

    /// A handle on the stored pixels of the selection's tile at `key`, where [`Feather::source`] gives each pixel's
    /// word: equal to a handle held from before, the tile's words are the ones read then, and need not be read again.
    #[must_use]
    pub fn held(&self, key: (i32, i32)) -> Option<Held> {
        self.mask.held(key)
    }

    /// Bytes one tile's making holds: the window's words and their values, the blur across, the blur down and the
    /// tile's words.
    const fn window_bytes(&self) -> u64 {
        let (span, side) = (self.span() as u64, self.side() as u64);
        span * span * 6 + span * side * 4 + side * side * 6
    }
}

/// A tile of the selection as a feather reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Every pixel this word.
    One(u16),
    /// Each pixel's word, row by row, [`Feather::side`] squared.
    Each(Vec<u16>),
}

impl Selection {
    /// Softens the selection's edges: each pixel becomes the mean of its neighbours weighted by a Gaussian of
    /// standard deviation `radius / 3`, reaching `radius` pixels (rounded up) each way, its weights summing to 1. A
    /// hard edge then rises from unselected to selected over about `radius` pixels each side of it. A radius below
    /// half a pixel changes nothing. Returns the region that changed. Its tiles are made on the CPU, spread over the
    /// selection's threads: [`Selection::plan_feather`], [`Feather::blur`] and [`Selection::apply_feather`].
    ///
    /// # Errors
    ///
    /// As [`Selection::plan_feather`], and [`SelectionError::PastLimit`] where even one thread's window passes the
    /// bytes beside the tiles made.
    pub fn feather(&mut self, radius: f32) -> Result<Rect, SelectionError> {
        let Some(feather) = self.plan_feather(radius)? else { return Ok(Rect::EMPTY) };
        let made = (feather.tiles() as u64).checked_mul(self.tile_bytes());
        let held = |workers: usize| made?.checked_add(feather.window_bytes().checked_mul(workers as u64)?);
        let workers = self.fitting(self.workers.min(feather.tiles()), held)?;
        let indices: Vec<usize> = (0..feather.tiles()).collect();
        let tiles = parallel::map(&indices, workers, |i| feather.blur(*i));
        self.apply_feather(&feather, tiles)
    }

    /// The feather of `radius` laid out: `None` for a radius below half a pixel, which changes nothing.
    ///
    /// # Errors
    ///
    /// [`SelectionError::NotFinite`] and [`SelectionError::OutOfRange`] for a radius not from 0 to
    /// [`MOST_FEATHER`]; [`SelectionError::OutOfRange`] where a window would reach past the canvas; and
    /// [`SelectionError::PastLimit`] where the tiles it visits or makes pass the tiles, or the tiles made, held until
    /// they are put in place, and one window pass the bytes.
    pub fn plan_feather(&self, radius: f32) -> Result<Option<Feather>, SelectionError> {
        let reach = checked("the feather's radius", radius, MOST_FEATHER)?.ceil() as i32;
        if radius < 0.5 {
            return Ok(None);
        }
        let tiles = remade(self, reach)?;
        let feather =
            Feather { mask: self.mask.clone(), reach, weights: gaussian(f64::from(radius) / 3.0, reach), tiles };
        let made = (feather.tiles() as u64).checked_mul(self.tile_bytes());
        self.within_bytes(made.and_then(|made| made.checked_add(feather.window_bytes())))?;
        Ok(Some(feather))
    }

    /// Puts `tiles`, made from `feather` (each [`Feather::side`] squared words, row by row, in the order it lists
    /// them), in place. Returns the region that changed.
    ///
    /// # Errors
    ///
    /// [`SelectionError::NotThisSelection`] where `feather` was laid out from another selection, or from this one
    /// before it changed; [`SelectionError::WrongTiles`] for another number of tiles, or a tile of another size.
    pub fn apply_feather(&mut self, feather: &Feather, tiles: Vec<Vec<u16>>) -> Result<Rect, SelectionError> {
        if feather.mask != self.mask {
            return Err(SelectionError::NotThisSelection);
        }
        let side = feather.side() as usize;
        if tiles.len() != feather.tiles() || tiles.iter().any(|t| t.len() != side * side) {
            let given = tiles.iter().find(|t| t.len() != side * side).map_or(tiles.len(), |t| t.len());
            return Err(SelectionError::WrongTiles { tiles: feather.tiles(), words: side * side, given });
        }
        let mut out = self.mask.clone();
        for (key, words) in feather.tiles.iter().zip(tiles) {
            out.set_tile(*key, words);
        }
        Ok(self.put(out))
    }
}

/// A Gaussian's weights of standard deviation `sigma` from `−reach` to `reach`, summing to 1.
fn gaussian(sigma: f64, reach: i32) -> Vec<f32> {
    let raw: Vec<f64> = (-reach..=reach).map(|k| (-f64::from(k * k) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f64 = raw.iter().sum();
    raw.iter().map(|w| (w / sum) as f32).collect()
}

/// The middle `side` square of a `span`-square window of words, blurred by `weights` across and then down, each
/// result rounded to the nearest word.
fn blurred(words: &[u16], span: usize, side: usize, weights: &[f32]) -> Vec<u16> {
    let values: Vec<f32> = words.iter().map(|w| f32::from(*w)).collect();
    // Across: every row of the window, the middle `side` columns.
    let mut across = vec![0.0f32; span * side];
    for (row, out) in values.chunks_exact(span).zip(across.chunks_exact_mut(side)) {
        for (k, weight) in weights.iter().enumerate() {
            for (o, v) in out.iter_mut().zip(&row[k..k + side]) {
                *o += weight * v;
            }
        }
    }
    // Down: the middle `side` rows.
    let mut down = vec![0.0f32; side * side];
    for (y, out) in down.chunks_exact_mut(side).enumerate() {
        for (k, weight) in weights.iter().enumerate() {
            for (o, v) in out.iter_mut().zip(&across[(y + k) * side..(y + k + 1) * side]) {
                *o += weight * v;
            }
        }
    }
    down.into_iter().map(|v| (v + 0.5).clamp(0.0, f32::from(u16::MAX)) as u16).collect()
}
