//! A layer's and a mask's stored tiles as they are, for a device to keep a copy of between composites (raster 6,
//! decision 0011).
//!
//! A device that keeps a tile's pixels needs to know, the next time it is asked for the tile, whether what it kept is
//! still the tile's. A tile's pixels are shared until written ([`Pixels`](crate::Pixels)), so a tile has a place, the
//! address its shared pixels are kept at, and a [`Held`] taken from it promises that while the `Held` is kept, the
//! place is never given to other pixels and the pixels there are never written: a write to the tile copies it to a
//! new place first, as a write to a tile an undo step holds does. So a place met again while held is the same pixels,
//! and a tile written since has a place of its own.

use std::sync::{Arc, Weak};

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
pub struct Shared<'a, T>(&'a Arc<Vec<T>>);

impl<T> Clone for Shared<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Shared<'_, T> {}

impl<'a, T> Shared<'a, T> {
    pub(crate) const fn new(values: &'a Arc<Vec<T>>) -> Self {
        Self(values)
    }

    /// The pixels, row by row.
    #[must_use]
    pub fn values(&self) -> &'a [T] {
        self.0.as_slice()
    }

    /// Where the pixels are kept: the same place is the same pixels for as long as a [`Held`] of it is kept.
    #[must_use]
    pub fn place(&self) -> usize {
        Arc::as_ptr(self.0) as usize
    }
}

impl Shared<'_, u16> {
    /// A promise that the pixels at this place stay these pixels for as long as it is kept, and that the place is
    /// given to no others.
    #[must_use]
    pub fn hold(&self) -> Held {
        Held(Kept::Words(Arc::downgrade(self.0)))
    }
}

impl Shared<'_, u8> {
    /// As the 16-bit [`Shared::hold`].
    #[must_use]
    pub fn hold(&self) -> Held {
        Held(Kept::Bytes(Arc::downgrade(self.0)))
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
}

impl Held {
    /// The place held.
    #[must_use]
    pub fn place(&self) -> usize {
        match &self.0 {
            Kept::Words(weak) => weak.as_ptr() as usize,
            Kept::Bytes(weak) => weak.as_ptr() as usize,
        }
    }

    /// Whether the stack, or anything, still has the tile's pixels there.
    #[must_use]
    pub fn alive(&self) -> bool {
        match &self.0 {
            Kept::Words(weak) => weak.strong_count() > 0,
            Kept::Bytes(weak) => weak.strong_count() > 0,
        }
    }
}
