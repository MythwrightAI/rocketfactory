//! A layer's and a mask's stored tiles as they are, for a device to keep a copy of between composites (raster 6,
//! decision 0013).
//!
//! A device that keeps a tile's pixels needs to know, the next time it is asked for the tile, whether what it kept is
//! still the tile's. A tile's pixels are shared until written ([`Pixels`](crate::Pixels)), so a tile has a place, the
//! address its shared pixels are kept at, and a [`Held`] taken from it promises that while the `Held` is kept, the
//! place is never given to other pixels and the pixels there are never written: a write to the tile copies it to a
//! new place first, as a write to a tile an undo step holds does. So a place met again while held is the same pixels,
//! and a tile written since has a place of its own.
//!
//! A layer's tile is known by its cell, which holds its words in memory or on a spill's disk (card rocketfactory-39):
//! a tile spilled and read back is still the same place, so a device that kept it sends it no second time, and
//! finding it kept reads nothing from the disk. Its words are read only when they are asked for ([`Shared::values`]).

use std::ops::Deref;
use std::sync::{Arc, Weak};

use crate::spill::Cell;

/// A stored tile of a layer, row by row, each pixel four words.
#[derive(Clone, Copy, Debug)]
pub enum Stored<'a> {
    /// Every pixel these four words.
    Solid([u16; 4]),
    /// Each pixel's four words, the tile's side squared of them.
    Words(Shared<'a, u16>),
}

/// A stored tile of a mask, row by row, each pixel one word of the mask's depth.
#[derive(Clone, Copy, Debug)]
pub enum StoredMask<'a> {
    /// Every pixel this word.
    Solid(u16),
    /// An 8-bit mask's pixels, a byte each.
    Bytes(Shared<'a, u8>),
    /// A 16-bit mask's pixels, a word each.
    Words(Shared<'a, u16>),
}

/// A tile's pixels, shared with the stack.
#[derive(Debug)]
pub struct Shared<'a, T>(Source<'a, T>);

/// Where a tile's pixels are: a mask's values, or a layer's tile's cell.
#[derive(Debug)]
enum Source<'a, T> {
    Values(&'a Arc<Vec<T>>),
    Cell(&'a Arc<Cell>),
}

impl<T> Clone for Shared<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Shared<'_, T> {}

impl<T> Clone for Source<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Source<'_, T> {}

impl<'a, T> Shared<'a, T> {
    pub(crate) const fn new(values: &'a Arc<Vec<T>>) -> Self {
        Self(Source::Values(values))
    }

    /// Where the pixels are kept: the same place is the same pixels for as long as a [`Held`] of it is kept. A layer's
    /// tile's place is its cell's, whether its words are in memory or on a spill's disk.
    #[must_use]
    pub fn place(&self) -> usize {
        match self.0 {
            Source::Values(values) => Arc::as_ptr(values) as usize,
            Source::Cell(cell) => Arc::as_ptr(cell) as usize,
        }
    }
}

impl<'a> Shared<'a, u16> {
    /// A layer's tile, known by its cell.
    pub(crate) const fn tile(cell: &'a Arc<Cell>) -> Self {
        Self(Source::Cell(cell))
    }

    /// The pixels, row by row: read back from a spill's disk where they are there, so asked for only when they are
    /// to be used.
    #[must_use]
    pub fn values(&self) -> Values<'a> {
        match self.0 {
            Source::Values(values) => Values::Lent(values.as_slice()),
            Source::Cell(cell) => Values::Read(cell.words()),
        }
    }

    /// A promise that the pixels at this place stay these pixels for as long as it is kept, and that the place is
    /// given to no others.
    #[must_use]
    pub fn hold(&self) -> Held {
        match self.0 {
            Source::Values(values) => Held(Kept::Words(Arc::downgrade(values))),
            Source::Cell(cell) => Held(Kept::Cell(Arc::downgrade(cell))),
        }
    }
}

impl<'a> Shared<'a, u8> {
    /// The pixels, row by row.
    #[must_use]
    pub fn values(&self) -> &'a [u8] {
        match self.0 {
            Source::Values(values) => values.as_slice(),
            Source::Cell(_) => unreachable!("only a layer's 16-bit tile is known by its cell"),
        }
    }

    /// As the 16-bit [`Shared::hold`].
    #[must_use]
    pub fn hold(&self) -> Held {
        match self.0 {
            Source::Values(values) => Held(Kept::Bytes(Arc::downgrade(values))),
            Source::Cell(cell) => Held(Kept::Cell(Arc::downgrade(cell))),
        }
    }
}

/// A tile's 16-bit pixels, row by row: lent by a mask, or a layer's tile's words, read.
#[derive(Debug)]
pub enum Values<'a> {
    /// Lent where they are kept.
    Lent(&'a [u16]),
    /// Read from their cell, from memory or a spill's disk, and held while these are.
    Read(Arc<Vec<u16>>),
}

impl Deref for Values<'_> {
    type Target = [u16];

    fn deref(&self) -> &[u16] {
        match self {
            Self::Lent(values) => values,
            Self::Read(values) => values.as_slice(),
        }
    }
}

/// A tile's place held: while it is kept, the pixels there are never written and the place is never another tile's.
/// It keeps no pixels alive: a tile let go of by the stack frees its pixels, and its place stays reserved, a few
/// bytes, until the `Held` is dropped.
#[derive(Clone, Debug)]
pub struct Held(Kept);

#[derive(Clone, Debug)]
enum Kept {
    Words(Weak<Vec<u16>>),
    Bytes(Weak<Vec<u8>>),
    Cell(Weak<Cell>),
}

impl Held {
    /// The place held.
    #[must_use]
    pub fn place(&self) -> usize {
        match &self.0 {
            Kept::Words(weak) => weak.as_ptr() as usize,
            Kept::Bytes(weak) => weak.as_ptr() as usize,
            Kept::Cell(weak) => weak.as_ptr() as usize,
        }
    }

    /// Whether the stack, or anything, still has the tile's pixels there.
    #[must_use]
    pub fn alive(&self) -> bool {
        match &self.0 {
            Kept::Words(weak) => weak.strong_count() > 0,
            Kept::Bytes(weak) => weak.strong_count() > 0,
            Kept::Cell(weak) => weak.strong_count() > 0,
        }
    }
}

/// Two promises are equal when they are of one place, which each keeps from being given to other pixels: so they are
/// of the same pixels, and one found again in a table is still them.
impl PartialEq for Held {
    fn eq(&self, other: &Self) -> bool {
        self.place() == other.place()
    }
}

impl Eq for Held {}

impl std::hash::Hash for Held {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.place().hash(state);
    }
}
