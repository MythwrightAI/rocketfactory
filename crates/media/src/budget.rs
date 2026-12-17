//! What is kept, charged before it is kept against a most, and given back when it is let go.
//!
//! Every block a reader or a writer of movies keeps is charged here first. [`Budget::charge`] charges exactly the bytes
//! asked; [`Budget::block`] adds what the allocator may round a block up to ([`BLOCK`]), and is what a block about to
//! be made is charged through. [`Budget::release`] gives back exactly what was charged for something let go, so a join
//! that reads one movie after another holds at most one movie's tables at a time, under one most.

use std::fmt;

use rocketfactory_core::BLOCK;

/// Bytes charged so far, and the most there may be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Budget {
    charged: u64,
    most: u64,
}

/// A charge refused, or a release of more than was charged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetError {
    /// Charging `asked` more would pass the most: `left` was all there was.
    Past {
        /// The bytes asked for, with what the allocator may round them up to where a block was charged.
        asked: u64,
        /// The bytes that could still be charged.
        left: u64,
        /// The most.
        most: u64,
    },
    /// More was given back than was charged: a fault in the code that charged, never in a file.
    Unheld {
        /// The bytes given back.
        released: u64,
        /// The bytes that were charged.
        charged: u64,
    },
}

impl fmt::Display for BudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Past { asked, left, most } => {
                write!(f, "It would keep {asked} bytes more, and only {left} of the {most} it may keep are left.")
            }
            Self::Unheld { released, charged } => write!(
                f,
                "{released} bytes were given back, and only {charged} were charged: the code that charged them is wrong."
            ),
        }
    }
}

impl std::error::Error for BudgetError {}

impl Budget {
    /// A budget of `most` bytes, none charged.
    #[must_use]
    pub const fn new(most: u64) -> Self {
        Self { charged: 0, most }
    }

    /// Charges exactly `bytes` about to be kept.
    ///
    /// # Errors
    ///
    /// [`BudgetError::Past`] where they would pass the most; nothing is charged then.
    pub fn charge(&mut self, bytes: u64) -> Result<(), BudgetError> {
        let left = self.left();
        if bytes > left {
            return Err(BudgetError::Past { asked: bytes, left, most: self.most });
        }
        self.charged += bytes;
        Ok(())
    }

    /// Charges a block of `bytes` about to be made, and what the allocator may round it up to ([`BLOCK`]). Every block
    /// kept is charged through this, so none is charged without its rounding.
    ///
    /// # Errors
    ///
    /// As [`Budget::charge`].
    pub fn block(&mut self, bytes: usize) -> Result<(), BudgetError> {
        self.charge(Self::with_rounding(bytes))
    }

    /// Charges a list of `len` things of `T` made at exactly that room, as one block. Its bytes are counted in 64 bits
    /// on every target, so a list too long for a 32-bit address space is refused there as it is natively.
    ///
    /// # Errors
    ///
    /// As [`Budget::charge`]; a list whose bytes pass 64 bits is past any most.
    pub fn list<T>(&mut self, len: u64) -> Result<(), BudgetError> {
        let bytes = len.checked_mul(size_of::<T>() as u64).and_then(|it| it.checked_add(BLOCK as u64));
        let bytes = bytes.ok_or(BudgetError::Past { asked: u64::MAX, left: self.left(), most: self.most })?;
        self.charge(bytes)
    }

    /// Charges a block of a `T` and `more` bytes beside it, with its rounding.
    ///
    /// # Errors
    ///
    /// As [`Budget::charge`].
    pub fn keeps<T>(&mut self, more: usize) -> Result<(), BudgetError> {
        self.block(size_of::<T>().saturating_add(more))
    }

    /// Gives back exactly `bytes` charged before, for what is let go.
    ///
    /// # Errors
    ///
    /// [`BudgetError::Unheld`] where more is given back than is charged; nothing is given back then.
    pub fn release(&mut self, bytes: u64) -> Result<(), BudgetError> {
        if bytes > self.charged {
            return Err(BudgetError::Unheld { released: bytes, charged: self.charged });
        }
        self.charged -= bytes;
        Ok(())
    }

    /// The bytes charged now.
    #[must_use]
    pub const fn charged(&self) -> u64 {
        self.charged
    }

    /// The bytes that may still be charged.
    #[must_use]
    pub const fn left(&self) -> u64 {
        self.most - self.charged
    }

    /// The most there may be.
    #[must_use]
    pub const fn most(&self) -> u64 {
        self.most
    }

    /// What a block of `bytes` is charged: its bytes and the allocator's rounding, held to `u64`.
    fn with_rounding(bytes: usize) -> u64 {
        u64::try_from(bytes.saturating_add(BLOCK)).unwrap_or(u64::MAX)
    }
}
