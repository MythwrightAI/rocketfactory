//! What a question about sound costs, paid a step at a time before the step is taken.
//!
//! A mixer asks what is heard until when, and how far and how fast a clip reaches, under a budget of units. How much a
//! question costs is not known until it has been asked: it walks every track at every depth, asks places, and reads a
//! ramp's speeds. So each step is paid for before it is taken, and the question stops, with
//! [`TimelineError::PastBudget`], at the step that would pass what it may spend. No step is taken unpaid, so no question
//! does more than its budget.
//!
//! The steps, each at its [`Prices`]: a track stepped over, at any depth, whether it is heard or not (a track of
//! pictures, or one turned off, is still looked at); a clip's place or motion asked; a search of a ramp's speeds for a
//! range, at its worst whatever it finds, an empty range among them; and each of a ramp's speeds read in a range.

use crate::TimelineError;

/// What each step of a question costs, in units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prices {
    /// A track stepped over, at any depth.
    pub track: u64,
    /// A clip's place, or its motion, asked.
    pub place: u64,
    /// One of a ramp's speeds read.
    pub key: u64,
    /// A search of a ramp's speeds for where a range begins: a fixed price, its worst, whatever it finds.
    pub search: u64,
}

impl Prices {
    /// One unit a step of every kind: the units spent are then the steps taken.
    pub const STEPS: Self = Self { track: 1, place: 1, key: 1, search: 1 };
}

/// How many steps of each kind a question took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Steps {
    /// Tracks stepped over.
    pub tracks: u64,
    /// Places and motions asked.
    pub places: u64,
    /// Speeds read.
    pub keys: u64,
    /// Searches of a ramp's speeds.
    pub searches: u64,
}

/// Units that may be spent, what has been, and the steps taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meter {
    prices: Prices,
    most: u64,
    spent: u64,
    steps: Steps,
}

impl Meter {
    /// A meter at `prices` that may spend `most` units.
    #[must_use]
    pub const fn new(prices: Prices, most: u64) -> Self {
        Self { prices, most, spent: 0, steps: Steps { tracks: 0, places: 0, keys: 0, searches: 0 } }
    }

    /// A meter that counts and is never past its budget.
    #[must_use]
    pub const fn counting() -> Self {
        Self::new(Prices::STEPS, u64::MAX)
    }

    /// Its prices.
    #[must_use]
    pub const fn prices(&self) -> Prices {
        self.prices
    }

    /// The units it may spend.
    #[must_use]
    pub const fn most(&self) -> u64 {
        self.most
    }

    /// The units spent.
    #[must_use]
    pub const fn spent(&self) -> u64 {
        self.spent
    }

    /// The units left.
    #[must_use]
    pub const fn left(&self) -> u64 {
        self.most - self.spent
    }

    /// The steps taken.
    #[must_use]
    pub const fn steps(&self) -> Steps {
        self.steps
    }

    /// Pays `units`, or, where they would pass what it may spend, pays nothing and says so.
    ///
    /// # Errors
    ///
    /// [`TimelineError::PastBudget`].
    pub fn pay(&mut self, units: u64) -> Result<(), TimelineError> {
        match self.spent.checked_add(units) {
            Some(after) if after <= self.most => {
                self.spent = after;
                Ok(())
            }
            _ => Err(TimelineError::PastBudget { most: self.most, spent: self.spent }),
        }
    }

    pub(crate) fn track(&mut self) -> Result<(), TimelineError> {
        self.pay(self.prices.track)?;
        self.steps.tracks += 1;
        Ok(())
    }

    pub(crate) fn place(&mut self) -> Result<(), TimelineError> {
        self.pay(self.prices.place)?;
        self.steps.places += 1;
        Ok(())
    }

    pub(crate) fn key(&mut self) -> Result<(), TimelineError> {
        self.pay(self.prices.key)?;
        self.steps.keys += 1;
        Ok(())
    }

    pub(crate) fn search(&mut self) -> Result<(), TimelineError> {
        self.pay(self.prices.search)?;
        self.steps.searches += 1;
        Ok(())
    }
}
