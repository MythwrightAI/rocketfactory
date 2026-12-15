//! A pointer sample: where the pen was, how hard it pressed, how it leaned, and when, as a `PointerEvent` says.

use crate::PaintError;

/// One pointer sample, in the terms of W3C's Pointer Events: a position on the canvas in pixels, `pressure` from 0
/// to 1, `tilt_x` and `tilt_y` in degrees from -90 to 90 (the pen's lean toward +x and toward +y, 0 upright), and
/// `time` in milliseconds (`PointerEvent.timeStamp`, or any clock that only goes forward).
///
/// A host takes one from each event and each of its coalesced events, which a pen reports between frames. A device
/// with no pressure is given 1 by the host ([`Sample::at`]), so it gets the brush as set: Pointer Events' 0.5 for a
/// pressed mouse button would halve every pressure-driven size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Pixels from the canvas's origin, rightward.
    pub x: f32,
    /// Pixels from the canvas's origin, downward.
    pub y: f32,
    /// 0 to 1.
    pub pressure: f32,
    /// Degrees from -90 to 90: the angle from upright toward +x.
    pub tilt_x: f32,
    /// Degrees from -90 to 90: the angle from upright toward +y.
    pub tilt_y: f32,
    /// Milliseconds.
    pub time: f64,
}

impl Sample {
    /// The largest distance from the origin a sample may be at, either way: 2²⁴ pixels, where a pixel's centre is
    /// still exact in an `f32`.
    pub const MOST_COORDINATE: f32 = 16_777_216.0;

    /// A sample of a device with no pressure and no tilt (a mouse, a finger): full pressure, upright.
    #[must_use]
    pub const fn at(x: f32, y: f32, time: f64) -> Self {
        Self { x, y, pressure: 1.0, tilt_x: 0.0, tilt_y: 0.0, time }
    }

    /// The same, at `pressure`.
    #[must_use]
    pub const fn pressing(self, pressure: f32) -> Self {
        Self { pressure, ..self }
    }

    /// The same, leaning `tilt_x` and `tilt_y` degrees.
    #[must_use]
    pub const fn leaning(self, tilt_x: f32, tilt_y: f32) -> Self {
        Self { tilt_x, tilt_y, ..self }
    }

    /// That every value is a number in its range.
    ///
    /// # Errors
    ///
    /// [`PaintError::Sample`] naming the first value that is not.
    pub fn check(&self) -> Result<(), PaintError> {
        let most = Self::MOST_COORDINATE;
        let within = |what: &'static str, value: f32, lo: f32, hi: f32, range: &'static str| {
            if value.is_finite() && (lo..=hi).contains(&value) {
                Ok(())
            } else {
                Err(PaintError::Sample { what, value: f64::from(value), range })
            }
        };
        within("x", self.x, -most, most, "a number of pixels within 2^24 of the origin")?;
        within("y", self.y, -most, most, "a number of pixels within 2^24 of the origin")?;
        within("pressure", self.pressure, 0.0, 1.0, "a number from 0 to 1")?;
        within("tilt x", self.tilt_x, -90.0, 90.0, "a number of degrees from -90 to 90")?;
        within("tilt y", self.tilt_y, -90.0, 90.0, "a number of degrees from -90 to 90")?;
        if !self.time.is_finite() {
            return Err(PaintError::Sample {
                what: "time",
                value: self.time,
                range: "a finite number of milliseconds",
            });
        }
        Ok(())
    }

    /// Which way the pen leans and how far it stands from the canvas, from its tilts, as Pointer Events Level 3
    /// converts them: the azimuth in radians from +x toward +y (0 to 2π, 0 when upright), and the altitude in radians
    /// from the canvas (π/2 upright, 0 lying on it).
    #[must_use]
    pub fn azimuth_altitude(&self) -> (f32, f32) {
        use std::f32::consts::{FRAC_PI_2, PI, TAU};
        let (tx, ty) = (self.tilt_x, self.tilt_y);
        if tx == 0.0 && ty == 0.0 {
            return (0.0, FRAC_PI_2);
        }
        // A tilt of 90 lies on the canvas; its tangent is not a number to divide by.
        if tx.abs() >= 90.0 || ty.abs() >= 90.0 {
            let (sx, sy) =
                (if tx.abs() >= 90.0 { tx.signum() } else { 0.0 }, if ty.abs() >= 90.0 { ty.signum() } else { 0.0 });
            return (sy.atan2(sx).rem_euclid(TAU), 0.0);
        }
        let (tan_x, tan_y) = (tx.to_radians().tan(), ty.to_radians().tan());
        let azimuth = if tx == 0.0 {
            if ty > 0.0 { FRAC_PI_2 } else { 3.0 * FRAC_PI_2 }
        } else if ty == 0.0 {
            if tx > 0.0 { 0.0 } else { PI }
        } else {
            tan_y.atan2(tan_x).rem_euclid(TAU)
        };
        let altitude = (1.0 / tan_x.hypot(tan_y)).atan();
        (azimuth, altitude)
    }
}
