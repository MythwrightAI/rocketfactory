//! The gain and pan laws, and the desk's ramp: what a level or a position is as factors.
//!
//! - **Gain** is `10^(dB/20)`, from -144 to +24 dB. A value past that, or not a finite number, is refused, never held.
//! - **Pan**, of a mono voice, is constant power: `L = √((1 - p)/2)`, `R = √((1 + p)/2)`, so `L² + R² = 1` wherever
//!   it stands, and the centre is 3 dB down on each side. No trigonometry, so the same bits on every target.
//! - **Balance**, of a stereo voice, turns down the side panned away from, by `√(1 - |p|)`, and keeps the other at one.
//!   This is the one contract changed from Argo on purpose: Argo spread a mono clip to both sides at full gain.
//! - A stereo voice on a mono output is `(L + R) / 2`.
//! - **The desk's ramp**: a change to a fader moves over a hundredth of a second, `⌊rate / 100⌋` samples, from the value
//!   there, so nothing clicks. Mute and solo ramp to and from silence the same way.

use crate::math::db_to_gain;
use crate::{AudioError, limits};

/// A gain in decibels as a factor.
///
/// # Errors
///
/// [`AudioError::Gain`] for a gain that is not a finite number from [`limits::GAIN_MIN`] to [`limits::GAIN_MAX`].
pub fn gain(db: f64) -> Result<f64, AudioError> {
    if !db.is_finite() || !(limits::GAIN_MIN..=limits::GAIN_MAX).contains(&db) {
        return Err(AudioError::Gain(db));
    }
    Ok(db_to_gain(db))
}

/// A mono voice panned to `pan`, -1 left to 1 right, as its left and right factors.
///
/// # Errors
///
/// [`AudioError::Pan`] for a pan that is not a finite number from -1 to 1.
pub fn pan(pan: f64) -> Result<(f64, f64), AudioError> {
    check_pan(pan)?;
    Ok((((1.0 - pan) / 2.0).sqrt(), ((1.0 + pan) / 2.0).sqrt()))
}

/// A stereo voice balanced to `pan`, as its left and right factors.
///
/// # Errors
///
/// [`AudioError::Pan`] for a pan that is not a finite number from -1 to 1.
pub fn balance(pan: f64) -> Result<(f64, f64), AudioError> {
    check_pan(pan)?;
    let away = (1.0 - pan.abs()).sqrt();
    Ok(if pan < 0.0 { (1.0, away) } else { (away, 1.0) })
}

/// A stereo sample on a mono output.
#[must_use]
pub fn fold(left: f32, right: f32) -> f32 {
    ((f64::from(left) + f64::from(right)) / 2.0) as f32
}

fn check_pan(pan: f64) -> Result<(), AudioError> {
    if !pan.is_finite() || !(-1.0..=1.0).contains(&pan) {
        return Err(AudioError::Pan(pan));
    }
    Ok(())
}

/// A value moving from one setting to another over a hundredth of a second, from a sample on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    from: f64,
    to: f64,
    start: u64,
    length: u64,
}

impl Ramp {
    /// A ramp at `rate` from `from`, at sample `start`, to `to`, `⌊rate / 100⌋` samples later.
    ///
    /// # Errors
    ///
    /// [`AudioError::RampRate`] for a rate past its limits, and [`AudioError::RampValue`] for an end that is not a
    /// finite number of at most [`limits::RAMP`] in magnitude. The values are the caller's, checked by their own law
    /// first.
    pub fn new(rate: u32, start: u64, from: f64, to: f64) -> Result<Self, AudioError> {
        if !(limits::RATE_MIN..=limits::RATE_MAX).contains(&rate) {
            return Err(AudioError::RampRate(rate));
        }
        if let Some(bad) = [from, to].into_iter().find(|it| !it.is_finite() || it.abs() > limits::RAMP) {
            return Err(AudioError::RampValue(bad));
        }
        Ok(Self { from, to, start, length: u64::from(rate / 100) })
    }

    /// Its length in samples.
    #[must_use]
    pub const fn length(&self) -> u64 {
        self.length
    }

    /// Its value at `sample`: `from` up to its start, exactly; `to` from `length` samples after it on, exactly; and in
    /// a straight line between.
    #[must_use]
    pub fn at(&self, sample: u64) -> f64 {
        if sample <= self.start {
            return self.from;
        }
        let gone = sample - self.start;
        if gone >= self.length {
            return self.to;
        }
        self.from + (self.to - self.from) * (gone as f64 / self.length as f64)
    }
}
