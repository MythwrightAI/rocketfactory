//! A call's account: what it may spend, paid before each step, and what each kind of work came to.

use rocketfactory_timeline::{Meter, TimelineError};

use crate::units::{self, Counts};

/// The timeline's meter, which pays for its own questions and for the mixer's, and the mixer's own counts beside it.
#[derive(Clone, Debug)]
pub(crate) struct Account {
    meter: Meter,
    own: Counts,
    /// Units paid for no work done in this pass: the next pass's, and entries reserved.
    ahead: u64,
}

impl Account {
    /// An account that may spend `most` units.
    pub(crate) const fn new(most: u64) -> Self {
        Self { meter: Meter::new(units::PRICES, most), own: Counts::zero(), ahead: 0 }
    }

    /// The meter, for a question of the timeline's.
    pub(crate) fn meter(&mut self) -> &mut Meter {
        &mut self.meter
    }

    pub(crate) const fn spent(&self) -> u64 {
        self.meter.spent()
    }

    pub(crate) const fn left(&self) -> u64 {
        self.meter.left()
    }

    /// Units paid for no work of this pass.
    pub(crate) fn ahead(&mut self, units: u64) -> Result<(), TimelineError> {
        self.meter.pay(units)?;
        self.ahead += units;
        Ok(())
    }

    pub(crate) const fn paid_ahead(&self) -> u64 {
        self.ahead
    }

    pub(crate) fn place(&mut self) -> Result<(), TimelineError> {
        self.meter.pay(units::PLACE)?;
        self.own.places += 1;
        Ok(())
    }

    /// A place asked for a voice's samples.
    pub(crate) fn position(&mut self) -> Result<(), TimelineError> {
        self.meter.pay(units::PLACE)?;
        self.own.positions += 1;
        Ok(())
    }

    /// A voice of `levels` levels opened for a piece.
    pub(crate) fn open(&mut self, levels: usize) -> Result<(), TimelineError> {
        self.meter.pay(levels as u64 * units::OPEN)?;
        self.own.opened += levels as u64;
        Ok(())
    }

    pub(crate) fn effect(&mut self) -> Result<(), TimelineError> {
        self.meter.pay(units::EFFECT)?;
        self.own.effects += 1;
        Ok(())
    }

    pub(crate) fn setting(&mut self) -> Result<(), TimelineError> {
        self.meter.pay(units::SETTING)?;
        self.own.settings += 1;
        Ok(())
    }

    pub(crate) fn entry(&mut self) -> Result<(), TimelineError> {
        self.meter.pay(units::ENTRY)?;
        self.own.entries += 1;
        Ok(())
    }

    /// Work counted after it is done, by a pass whose charge came before.
    pub(crate) fn done(&mut self, places: u64, taps: u64) -> Result<(), TimelineError> {
        self.meter.pay(places * units::PLACE + taps)?;
        self.own.positions += places;
        self.own.taps += taps;
        Ok(())
    }

    /// The work done, by its kind: the timeline's steps and the mixer's own.
    pub(crate) fn counts(&self) -> Counts {
        let steps = self.meter.steps();
        self.own.and(Counts {
            tracks: steps.tracks,
            places: steps.places,
            keys: steps.keys,
            searches: steps.searches,
            ..Counts::zero()
        })
    }
}
