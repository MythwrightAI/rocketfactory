//! What a read keeps and the steps it takes, each counted before it is spent: one helper for each, so nothing is kept
//! or walked without being counted.

use rocketfactory_core::BLOCK;

use crate::error::{FontError, Where};

/// The bytes a read keeps, each block charged before it is made, with what the allocator may round it up to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kept {
    now: u64,
    peak: u64,
    most: u64,
}

impl Kept {
    pub(crate) const fn new(most: u64) -> Self {
        Self { now: 0, peak: 0, most }
    }

    /// Charges a block of `bytes` about to be kept and what the allocator may round it up to. Every block kept goes
    /// through here, an empty one too.
    pub(crate) fn block(&mut self, bytes: u64) -> Result<(), FontError> {
        let asked = bytes.checked_add(BLOCK as u64).and_then(|bytes| self.now.checked_add(bytes));
        match asked {
            Some(asked) if asked <= self.most => {
                self.now = asked;
                self.peak = self.peak.max(asked);
                Ok(())
            }
            asked => Err(FontError::Kept { asked, limit: self.most }),
        }
    }

    /// Charges a block of `count` things of `T`.
    pub(crate) fn things<T>(&mut self, count: usize) -> Result<(), FontError> {
        self.block((count as u64).saturating_mul(size_of::<T>() as u64))
    }

    /// Gives back a block of `bytes` charged with [`Kept::block`] and let go before the read returns.
    pub(crate) const fn release(&mut self, bytes: u64) {
        self.now -= bytes + BLOCK as u64;
    }

    /// The bytes kept now.
    pub(crate) const fn now(&self) -> u64 {
        self.now
    }

    /// The most bytes kept at once.
    pub(crate) const fn peak(&self) -> u64 {
        self.peak
    }
}

/// The steps a read takes: a table's record, a segment, a character walked, a name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Steps {
    used: u64,
    most: u64,
}

impl Steps {
    pub(crate) const fn new(most: u64) -> Self {
        Self { used: 0, most }
    }

    /// Takes `n` steps in `place`, or refuses where they pass what the read is allowed.
    pub(crate) fn take(&mut self, n: u64, place: Where) -> Result<(), FontError> {
        match self.used.checked_add(n) {
            Some(used) if used <= self.most => {
                self.used = used;
                Ok(())
            }
            _ => Err(FontError::Work { place, limit: self.most }),
        }
    }

    pub(crate) const fn used(&self) -> u64 {
        self.used
    }

    /// The steps left.
    pub(crate) const fn left(&self) -> u64 {
        self.most - self.used
    }

    /// The most steps allowed.
    pub(crate) const fn most(&self) -> u64 {
        self.most
    }
}
