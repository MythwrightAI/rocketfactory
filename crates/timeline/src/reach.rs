//! Where a clip stands in its source, exactly: for sound, which reads between samples, not only which one holds.
//!
//! [`Clip::place`] says which frame or sample holds the instants just after a moment, which is what a picture shows.
//! Sound is read between samples, so a mixer asks [`Clip::reach`]: the whole sample at or before the place, and the
//! exact fraction past it. And to carry a place down through a nested sequence it asks [`Clip::motion`]: the place at a
//! whole tick, how fast it moves there, and how much that changes, from which the place a part of a tick on is
//! `v·g + a·g²/2` further, exactly but for rounding, since speeds stand on whole ticks.

use rocketfactory_core::time::FrameRate;

use std::cmp::Ordering;

use crate::exact::{Split, compare};
use crate::{Clip, Clock, Meter, TimelineError, limits};

/// A place in a source: a whole sample (or frame) and the fraction past it, kept exactly as two fractions whose sum it
/// is. Added over one denominator, a ramp's would pass 128 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reach {
    index: i64,
    /// Numerators and positive denominators; their sum is the fraction, at least nothing and below one.
    parts: [(i128, i128); 2],
}

impl Reach {
    fn of(one: Split, two: Split) -> Self {
        let (whole, _) = one.plus(two);
        // The second part takes back the one carried into the whole, so the two sum to what is past it.
        let carried = whole - one.whole - two.whole;
        let parts = [(one.rest, one.of), (two.rest - carried * two.of, two.of)];
        // Only a clock of a few ticks a second can run so long that a sample's number passes 64 bits, and then it is
        // past any a source has, whichever it is said to be (as `Clip::place` says).
        match i64::try_from(whole) {
            Ok(index) => Self { index, parts },
            Err(_) => Self { index: if whole < 0 { i64::MIN } else { i64::MAX }, parts: [(0, 1), (0, 1)] },
        }
    }

    /// The whole sample at or before the place.
    #[must_use]
    pub const fn index(&self) -> i64 {
        self.index
    }

    /// The fraction past it, exactly, as two numerators over positive denominators.
    #[must_use]
    pub const fn parts(&self) -> [(i128, i128); 2] {
        self.parts
    }

    /// Whether the place is a whole sample.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        let [(a, b), (c, d)] = self.parts;
        // Nothing was carried and nothing is past; or one was, and the first part is what the second takes back.
        (a == 0 && c == 0) || (c < 0 && compare(a, b, -c, d) == Ordering::Equal)
    }

    /// The fraction past the whole sample, as a double.
    #[must_use]
    pub fn fraction(&self) -> f64 {
        let [(a, b), (c, d)] = self.parts;
        (a as f64 / b as f64 + c as f64 / d as f64).clamp(0.0, 1.0 - f64::EPSILON / 2.0)
    }

    /// The fraction past the whole sample times `by` (at most [`limits::CLOCK`]), as its whole part, exactly, and what
    /// is left of it, a double from nothing to below one: the place turned into ticks of a sample `by` ticks long.
    #[must_use]
    pub fn times(&self, by: i64) -> (i64, f64) {
        let [(a, b), (c, d)] = self.parts;
        let (one, two) = (Split::new(a * i128::from(by), b), Split::new(c * i128::from(by), d));
        let (whole, _) = one.plus(two);
        let carried = whole - one.whole - two.whole;
        let left = one.rest as f64 / one.of as f64 + (two.rest - carried * two.of) as f64 / two.of as f64;
        (whole as i64, left.clamp(0.0, 1.0 - f64::EPSILON / 2.0))
    }
}

/// A clip's motion at a whole tick: its place, how fast it moves there in samples a tick, and how much that changes a
/// tick. Within the tick both are constant, so `g` of a tick on it is `v·g + a·g²/2` further.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    /// The place at the tick.
    pub reach: Reach,
    /// Samples a tick, as a numerator over a positive denominator.
    pub speed: (i128, i128),
    /// The speed's change a tick, as a numerator over a positive denominator.
    pub change: (i128, i128),
}

impl Clip {
    /// Where in its source the clip stands `into` ticks after it starts, counted at `asked`: the whole sample at or
    /// before the place, and the exact fraction past it. [`Clip::place`] is the same whole sample, but one less where
    /// the place is on a boundary and the clip comes to it running backwards, or stands still there having run
    /// forwards.
    ///
    /// # Errors
    ///
    /// What [`Clip::place`] refuses.
    pub fn reach(&self, clock: Clock, into: i64, asked: FrameRate) -> Result<Reach, TimelineError> {
        self.check_place(into, asked)?;
        let (one, two) = self.speed.parts(self.start.reduced(), clock.hz(), self.head + into, asked);
        Ok(Reach::of(one, two))
    }

    /// The clip's [`Motion`] `into` ticks after it starts, counted at `asked`.
    ///
    /// # Errors
    ///
    /// What [`Clip::place`] refuses.
    pub fn motion(&self, clock: Clock, into: i64, asked: FrameRate) -> Result<Motion, TimelineError> {
        let reach = self.reach(clock, into, asked)?;
        let (speed, change) = self.speed.motion(clock.hz(), self.head + into, asked);
        Ok(Motion { reach, speed, change })
    }

    /// The largest magnitude of the clip's speed over `from..=to` ticks after it starts, in what it is counted at
    /// (`asked`) a tick, as a numerator over a positive denominator: an upper bound, paid for at `meter` (a search of
    /// a ramp's speeds and each speed read between the two).
    ///
    /// # Errors
    ///
    /// What [`Clip::place`] refuses, at either end, and [`TimelineError::PastBudget`].
    pub fn fastest(
        &self,
        clock: Clock,
        (from, to): (i64, i64),
        asked: FrameRate,
        meter: &mut Meter,
    ) -> Result<(i128, i128), TimelineError> {
        self.check_place(from, asked)?;
        self.check_place(to, asked)?;
        self.speed.fastest(clock.hz(), (self.head + from, self.head + to), asked, meter)
    }

    /// Where within `from..to` ticks after it starts the clip's speed is set by a key, or crosses nothing (put on the
    /// tick it falls in), in ticks after it starts, in order: between two of them its place only rises, only falls, or
    /// stands. A turn within the tick `from` begins is among them. Paid for at `meter`; a constant speed has none.
    ///
    /// # Errors
    ///
    /// What [`Clip::place`] refuses, at either end, and [`TimelineError::PastBudget`].
    pub fn turns(&self, (from, to): (i64, i64), meter: &mut Meter) -> Result<Vec<i64>, TimelineError> {
        if self.head.saturating_abs() > limits::TICKS
            || from.saturating_abs() > limits::TICKS
            || to.saturating_abs() > limits::TICKS
        {
            return Err(TimelineError::Length);
        }
        let mut turns = self.speed.turns_paid(self.head + from, self.head + to, meter)?;
        turns.iter_mut().for_each(|at| *at -= self.head);
        Ok(turns)
    }

    /// Holds what [`Clip::place`] holds.
    pub(crate) fn check_place(&self, into: i64, asked: FrameRate) -> Result<(), TimelineError> {
        if asked.num() > limits::ASKED || asked.den() > limits::RATE_DENOMINATOR {
            return Err(TimelineError::Rate);
        }
        if self.head.saturating_abs() > limits::TICKS || into.saturating_abs() > limits::TICKS {
            return Err(TimelineError::Length);
        }
        self.speed.check(self.start)
    }
}
