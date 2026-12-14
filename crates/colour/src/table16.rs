//! The 16-bit image path: encoded RGBA16 in, encoded RGBA16 out, through tables.
//!
//! The crate's values API ([`TransferFunction`], [`Conversion`]) computes a curve per channel per colour: right for a
//! colour, slow for an image (`powf` twice a channel). This is the same arithmetic tabled, as the language trial's
//! kernel 3 does it (docs/trials-results.md, the re-run on colour M1): the curve going in for every one of the 65,536
//! words, the curve coming out over 4,096 intervals of linear light, interpolated. [`Convert16`] is that path between
//! working spaces, and [`Transform::apply_rgba16`](crate::Transform::apply_rgba16) takes the ICC matrix-shaper case
//! through the same tables.
//!
//! **It keeps the crate's numbers.** The table going in holds exactly what the curve gives for each word, so the
//! linear values, and the matrix after them, are the values path's to the bit. Only the table coming out
//! approximates, and where its interpolation would stray more than [`MAX_TABLE_ERROR`] of a step from the curve (the
//! steep foot of a gamma, PQ or HLG), that interval is not tabled at all: its colours are computed by the curve, as
//! the values path computes them. So every channel is the values path's word or the one next to it, never further,
//! and the crate's tests hold that natively and in WebAssembly.

use rocketfactory_core::Rgba;

use crate::{Conversion, ProfileError, TransferFunction, WorkingSpace};

/// Entries of a table going in: one for every 16-bit word.
pub(crate) const INPUT_ENTRIES: usize = 65_536;

/// Intervals of a table coming out, over linear light from 0 to 1.
pub(crate) const OUTPUT_INTERVALS: usize = 4096;

/// How far, in 16-bit steps, an interval's interpolation may be from the curve at the points it is checked at before
/// the interval is left to the curve. A quarter of a step, so that rounding moves a channel one word at most.
const MAX_TABLE_ERROR: f64 = 0.25;

/// Points checked inside each interval, besides its ends (where the table is the curve).
const CHECKS: usize = 7;

/// A table going in: `curve` at every word, `f32::from(word) / 65535` as the values path reads one.
pub(crate) fn input_table(curve: impl Fn(f32) -> f32) -> Box<[f32]> {
    (0..INPUT_ENTRIES).map(|word| curve(f32::from(word as u16) / 65535.0)).collect()
}

/// A curve over [0, 1] in [`OUTPUT_INTERVALS`] intervals, in 16-bit units, linearly interpolated; the intervals
/// where interpolating would stray are marked to be computed by the curve.
#[derive(Clone, Debug)]
pub(crate) struct OutputTable {
    /// Each interval's start and its rise, so that one load serves an interpolation. A start below zero marks an
    /// interval left to the curve.
    intervals: Box<[[f32; 2]]>,
}

impl OutputTable {
    /// The table of `curve`, which takes linear light in [0, 1] to a value in [0, 1] (the word over 65535).
    pub(crate) fn new(curve: impl Fn(f32) -> f64) -> Self {
        let at = |x: f32| (curve(x) * 65535.0) as f32;
        let ends: Vec<f32> = (0..=OUTPUT_INTERVALS).map(|i| at(i as f32 / OUTPUT_INTERVALS as f32)).collect();
        let intervals = (0..OUTPUT_INTERVALS)
            .map(|k| {
                let entry = [ends[k], ends[k + 1] - ends[k]];
                let strays = (1..=CHECKS).any(|j| {
                    // A point inside the interval, exact in f32, and the fraction the lookup would compute there.
                    let x = (k as f32 + j as f32 / (CHECKS + 1) as f32) / OUTPUT_INTERVALS as f32;
                    let got = interpolate(entry, x * OUTPUT_INTERVALS as f32 - k as f32);
                    (f64::from(got) - curve(x) * 65535.0).abs() > MAX_TABLE_ERROR
                });
                if strays { [-1.0, 0.0] } else { entry }
            })
            .collect();
        Self { intervals }
    }

    /// The curve at `v` in [0, 1], in 16-bit units, or `None` where the interval is left to the curve.
    #[inline]
    pub(crate) fn lookup(&self, v: f32) -> Option<f32> {
        let t = v * OUTPUT_INTERVALS as f32;
        let k = (t as usize).min(OUTPUT_INTERVALS - 1);
        let entry = self.intervals[k];
        (entry[0] >= 0.0).then(|| interpolate(entry, t - k as f32))
    }

    /// How many intervals are left to the curve.
    #[cfg(test)]
    pub(crate) fn untabled(&self) -> usize {
        self.intervals.iter().filter(|entry| entry[0] < 0.0).count()
    }
}

#[inline]
fn interpolate([at, rise]: [f32; 2], fraction: f32) -> f32 {
    fraction * rise + at
}

/// `v` held to [0, 1], NaN to 0.
#[inline]
fn unit(v: f32) -> f32 {
    if v > 0.0 { v.min(1.0) } else { 0.0 }
}

/// A value in [0, 1] as a word, `floor(v * 65535 + 0.5)`; outside, held to it first.
#[inline]
fn round16(v: f32) -> u16 {
    (unit(v) * 65535.0 + 0.5) as u16
}

/// Encoded 16-bit images from one working space to another, through tables.
///
/// Each channel is decoded by `source`, the colour moved by the working spaces' [`Conversion`], held to [0, 1] (an
/// image of words holds nothing outside it), encoded by `target` and rounded, `floor(v * 65535 + 0.5)`: what the
/// values path gives, to the word or the one next to it ([`Convert16::rgb16_exact`] is the values path itself).
/// Alpha is handed back as it came. `Send + Sync`: built once, applied from any thread.
#[derive(Clone, Debug)]
pub struct Convert16 {
    source: TransferFunction,
    conversion: Conversion,
    target: TransferFunction,
    decode: Box<[f32]>,
    encode: OutputTable,
}

impl Convert16 {
    /// Images encoded by `source` in the working space `from`, to images encoded by `target` in `to`. Builds its
    /// tables (65,536 values going in, 4,096 intervals coming out).
    #[must_use]
    pub fn new(source: TransferFunction, from: WorkingSpace, to: WorkingSpace, target: TransferFunction) -> Self {
        Self {
            source,
            conversion: from.conversion_to(to),
            target,
            decode: input_table(|v| source.to_linear(v)),
            encode: OutputTable::new(|v| f64::from(unit(target.from_linear(v)))),
        }
    }

    /// The transfer function the images come in with.
    #[must_use]
    pub const fn source_transfer(&self) -> TransferFunction {
        self.source
    }

    /// The transfer function the images go out with.
    #[must_use]
    pub const fn target_transfer(&self) -> TransferFunction {
        self.target
    }

    /// The conversion between the working spaces.
    #[must_use]
    pub const fn conversion(&self) -> &Conversion {
        &self.conversion
    }

    /// One colour, through the tables.
    #[inline]
    #[must_use]
    pub fn rgb16(&self, rgb: [u16; 3]) -> [u16; 3] {
        let linear = self.conversion.rgb(rgb.map(|word| self.decode[usize::from(word)]));
        linear.map(|v| {
            let v = unit(v);
            match self.encode.lookup(v) {
                Some(word) => (word + 0.5) as u16,
                None => round16(self.target.from_linear(v)),
            }
        })
    }

    /// One colour by the values path, with no table: what [`Convert16::rgb16`] is held to.
    #[must_use]
    pub fn rgb16_exact(&self, rgb: [u16; 3]) -> [u16; 3] {
        let [r, g, b] = rgb.map(|word| f32::from(word) / 65535.0);
        let linear = self.conversion.apply(self.source.decode(Rgba::new(r, g, b, 1.0)));
        let encoded = self.target.encode(Rgba::new(unit(linear.r), unit(linear.g), unit(linear.b), 1.0));
        [encoded.r, encoded.g, encoded.b].map(round16)
    }

    /// Straight-alpha RGBA16 pixels: colour through the tables, each alpha copied across.
    ///
    /// # Errors
    ///
    /// `buffer_length_mismatch` unless the buffers hold as many pixels; nothing is written then.
    pub fn apply_rgba16(&self, src: &[[u16; 4]], dst: &mut [[u16; 4]]) -> Result<(), ProfileError> {
        if src.len() != dst.len() {
            return Err(ProfileError::LengthMismatch { input: src.len(), output: dst.len() });
        }
        for (out, pixel) in dst.iter_mut().zip(src) {
            let [r, g, b] = self.rgb16([pixel[0], pixel[1], pixel[2]]);
            *out = [r, g, b, pixel[3]];
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interval past the last one left to the curve, 0 where none is.
    fn untabled_below(table: &OutputTable) -> usize {
        (0..OUTPUT_INTERVALS).rev().find(|&k| table.intervals[k][0] < 0.0).map_or(0, |k| k + 1)
    }

    #[test]
    fn only_the_foot_of_a_curve_is_left_to_it() {
        let linear = OutputTable::new(f64::from);
        assert_eq!(linear.untabled(), 0);
        // sRGB's knee and the start of its power (linear 0.003 to 0.008), PQ's and HLG's steep feet: each under 1/64
        // of linear light, and few.
        for (transfer, at_most) in
            [(TransferFunction::Srgb, 24), (TransferFunction::Hlg, 40), (TransferFunction::Pq, 60)]
        {
            let table = OutputTable::new(|v| f64::from(unit(transfer.from_linear(v))));
            let (untabled, below) = (table.untabled(), untabled_below(&table));
            assert!(untabled > 0 && untabled <= at_most, "{}: {untabled} intervals untabled", transfer.name());
            assert!(below <= OUTPUT_INTERVALS / 64, "{}: untabled up to interval {below}", transfer.name());
            assert!(table.lookup(1.0).is_some(), "{}'s top is tabled", transfer.name());
        }
        for transfer in [TransferFunction::Hlg, TransferFunction::Pq] {
            let table = OutputTable::new(|v| f64::from(unit(transfer.from_linear(v))));
            assert!(table.lookup(0.0).is_none(), "{}'s foot is the curve's", transfer.name());
        }
    }

    #[test]
    fn the_ends_are_the_curves() {
        let convert = Convert16::new(
            TransferFunction::Srgb,
            WorkingSpace::LinearSrgb,
            WorkingSpace::LinearSrgb,
            TransferFunction::Srgb,
        );
        assert_eq!(convert.rgb16([0, 0, 0]), [0, 0, 0]);
        assert_eq!(convert.rgb16([65535; 3]), [65535; 3]);
        assert_eq!(convert.decode.len(), INPUT_ENTRIES);
        assert_eq!(convert.source_transfer(), TransferFunction::Srgb);
        assert_eq!(convert.target_transfer(), TransferFunction::Srgb);
        assert!(convert.conversion().is_identity());
    }
}
