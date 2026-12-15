//! A tile: a square of pixels, each four 16-bit words, shared until it is written.

use std::sync::Arc;

use crate::StackError;
use crate::spill::{Cell, Spill};

/// The side of a stack's square tiles, in pixels: a power of two from 32 to 1024, chosen when the stack is made and
/// the same for every layer. 256 unless a stack asks for another (decision 0006 says why, with what was measured).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileSize(u32);

impl TileSize {
    /// 256 pixels a side: 512 KiB a tile.
    pub const DEFAULT: Self = Self(256);
    /// The smallest side a stack may ask for.
    pub const MIN: u32 = 32;
    /// The largest side a stack may ask for.
    pub const MAX: u32 = 1024;

    /// A tile `side` pixels square.
    ///
    /// # Errors
    ///
    /// [`StackError::TileSize`] when `side` is not a power of two from [`TileSize::MIN`] to [`TileSize::MAX`].
    pub const fn new(side: u32) -> Result<Self, StackError> {
        if side.is_power_of_two() && side >= Self::MIN && side <= Self::MAX {
            Ok(Self(side))
        } else {
            Err(StackError::TileSize(side))
        }
    }

    /// Pixels a side.
    #[must_use]
    pub const fn side(self) -> u32 {
        self.0
    }

    /// Pixels in a tile.
    #[must_use]
    pub const fn pixels(self) -> usize {
        (self.0 as usize) * (self.0 as usize)
    }

    /// Bytes of pixels in a tile written pixel by pixel: eight a pixel.
    #[must_use]
    pub const fn bytes(self) -> usize {
        self.pixels() * 8
    }

    /// The tile index holding canvas coordinate `v`, rounding down on both sides of 0.
    pub(crate) const fn index(self, v: i32) -> i32 {
        v.div_euclid(self.0 as i32)
    }

    /// The canvas coordinate where tile `index` begins.
    pub(crate) const fn origin(self, index: i32) -> i64 {
        index as i64 * self.0 as i64
    }

    /// Tile `(tx, ty)` on the canvas; a tile reaching past `i32` is cut where the canvas ends.
    pub(crate) fn rect(self, tx: i32, ty: i32) -> rocketfactory_core::Rect {
        let side = i64::from(self.0);
        let edge = |index: i32| {
            let near = self.origin(index);
            let clamped = near.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            (clamped, (near + side).min(i64::from(i32::MAX)) as i32)
        };
        let ((x0, x1), (y0, y1)) = (edge(tx), edge(ty));
        rocketfactory_core::Rect::new(x0, y0, x1, y1)
    }

    /// Pixel `(x, y)`'s place within tile `(tx, ty)`, row by row.
    pub(crate) const fn offset(self, tx: i32, ty: i32, x: i32, y: i32) -> usize {
        let (dx, dy) = (x as i64 - self.origin(tx), y as i64 - self.origin(ty));
        (dy * self.0 as i64 + dx) as usize
    }

    /// How many tiles `rect` covers whole: those every pixel of which it reaches.
    pub(crate) fn whole(self, rect: rocketfactory_core::Rect) -> u64 {
        let side = i64::from(self.0);
        let span = |a: i32, b: i32| {
            let first = (i64::from(a) + side - 1).div_euclid(side);
            let last = i64::from(b).div_euclid(side) - 1;
            (last - first + 1).max(0) as u64
        };
        span(rect.x0, rect.x1) * span(rect.y0, rect.y1)
    }

    /// How many tiles `rect` reaches, stored or not.
    pub(crate) fn reached(self, rect: rocketfactory_core::Rect) -> u64 {
        if rect.is_empty() {
            return 0;
        }
        let span = |a: i32, b: i32| (i64::from(self.index(b - 1)) - i64::from(self.index(a)) + 1) as u64;
        span(rect.x0, rect.x1) * span(rect.y0, rect.y1)
    }
}

impl Default for TileSize {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// What a tile holds. A tile no pixel of which is written does not exist; a tile all of whose pixels are the same
/// words is held as those words alone, so a layer filled with one colour costs a few bytes whatever its size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tile {
    /// Every pixel these four words: never four zeros, which is no tile.
    Solid([u16; 4]),
    /// Each pixel's four words, row by row, in memory or spilled to a disk ([`Spill`]). Shared between a stack and
    /// the undo steps that hold it; a write takes the words out, copied wherever another holds them.
    Pixels(Arc<Cell>),
}

/// A tile's words, read: one pixel's for every pixel, or each pixel's.
pub(crate) enum Words {
    Solid([u16; 4]),
    Each(Arc<Vec<u16>>),
}

impl Words {
    /// The words of pixel `i` (row by row within the tile).
    pub(crate) fn pixel(&self, i: usize) -> [u16; 4] {
        match self {
            Self::Solid(words) => *words,
            Self::Each(words) => {
                let w = &words[i * 4..i * 4 + 4];
                [w[0], w[1], w[2], w[3]]
            }
        }
    }
}

impl Tile {
    /// Its words, read back where they were spilled.
    pub(crate) fn words(&self) -> Words {
        match self {
            Self::Solid(words) => Words::Solid(*words),
            Self::Pixels(cell) => Words::Each(cell.words()),
        }
    }

    /// Its words to write, `pixels` of them: a solid tile spread out, or the tile's own, copied where another holds
    /// them.
    pub(crate) fn into_words(self, pixels: usize) -> Vec<u16> {
        match self {
            Self::Solid(words) => words.repeat(pixels),
            Self::Pixels(cell) => Cell::into_words(cell),
        }
    }

    /// One pixel's words for every pixel, or `None` for four zeros, which is no tile.
    pub(crate) fn solid(words: [u16; 4]) -> Option<Self> {
        (words != [0; 4]).then_some(Self::Solid(words))
    }

    /// The tile `words` make, held to `spill` where there is one: those words alone where every pixel has them, and
    /// `None` where they are all zero (the tile is let go).
    pub(crate) fn from_words(words: Vec<u16>, spill: Option<&Arc<Spill>>) -> Option<Self> {
        let first = [words[0], words[1], words[2], words[3]];
        if words.as_chunks::<4>().0.iter().all(|w| *w == first) {
            return Self::solid(first);
        }
        Some(Self::Pixels(Cell::new(words, spill)))
    }
}
