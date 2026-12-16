//! A sequence's clock: ticks on which its frames and its samples are both whole.

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;

use crate::exact::gcd;
use crate::{TimelineError, limits};

/// The clock of a sequence, from its frame rate and its sample rate.
///
/// It ticks at the least common multiple of the frame rate's numerator and the sample rate: 240,000 a second for
/// 30000/1001 and 48,000, where a frame is 8,008 ticks and a sample 5. Every place in the sequence is a whole number
/// of ticks, which is an exact instant ([`Clock::time`]) with no fraction to keep reduced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Clock {
    rate: FrameRate,
    samples: i64,
    hz: i64,
}

impl Clock {
    /// The clock of `rate` frames and `samples` samples a second.
    ///
    /// # Errors
    ///
    /// [`TimelineError::Rate`] for a rate past its limits, and [`TimelineError::ClockTooFine`] for two whose ticks
    /// would pass [`limits::CLOCK`] a second.
    pub fn new(rate: FrameRate, samples: i64) -> Result<Self, TimelineError> {
        check_rate(rate)?;
        check_rate(FrameRate::integer(samples))?;
        if samples < 1 {
            return Err(TimelineError::Rate);
        }
        let hz = rate.num() / gcd(rate.num(), samples) * samples;
        if hz > limits::CLOCK {
            return Err(TimelineError::ClockTooFine);
        }
        Ok(Self { rate, samples, hz })
    }

    /// Frames a second.
    #[must_use]
    pub const fn rate(&self) -> FrameRate {
        self.rate
    }

    /// Samples a second.
    #[must_use]
    pub const fn samples(&self) -> i64 {
        self.samples
    }

    /// Ticks a second.
    #[must_use]
    pub const fn hz(&self) -> i64 {
        self.hz
    }

    /// The ticks of one frame.
    #[must_use]
    pub const fn frame(&self) -> i64 {
        self.hz / self.rate.num() * self.rate.den()
    }

    /// The ticks of one sample.
    #[must_use]
    pub const fn sample(&self) -> i64 {
        self.hz / self.samples
    }

    /// Where frame `n` starts, in ticks, saturating past any a sequence can hold.
    #[must_use]
    pub const fn frames(&self, n: i64) -> i64 {
        n.saturating_mul(self.frame())
    }

    /// The frame on screen at `ticks`: the one whose interval holds it.
    #[must_use]
    pub const fn frame_at(&self, ticks: i64) -> i64 {
        ticks.div_euclid(self.frame())
    }

    /// The start of the sample nearest `ticks`, the later of two as near: where a cut in sound alone may go, to fall on
    /// a whole sample ([`Edit::Trim`](crate::Edit::Trim) or a roll by the difference).
    #[must_use]
    pub const fn nearest_sample(&self, ticks: i64) -> i64 {
        let each = self.sample();
        let into = ticks.rem_euclid(each);
        if into * 2 < each { ticks - into } else { ticks.saturating_add(each - into) }
    }

    /// `ticks` as an exact instant.
    #[must_use]
    pub const fn time(&self, ticks: i64) -> RationalTime {
        RationalTime::new(ticks, self.hz).reduced()
    }

    /// `time` in ticks, or `None` where it falls between two.
    #[must_use]
    pub fn ticks(&self, time: RationalTime) -> Option<i64> {
        let time = time.reduced();
        let (whole, rest) = (self.hz / time.rate(), self.hz % time.rate());
        (rest == 0).then(|| time.value().checked_mul(whole)).flatten()
    }
}

/// Holds a picture's rate to its limits. [`FrameRate`] itself corrects one that is not positive to 24.
pub(crate) fn check_rate(rate: FrameRate) -> Result<(), TimelineError> {
    if rate.num() > limits::RATE || rate.den() > limits::RATE_DENOMINATOR {
        return Err(TimelineError::Rate);
    }
    Ok(())
}
