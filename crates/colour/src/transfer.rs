//! Transfer functions: how linear light is encoded for a file, a signal or a screen, and decoded again.
//!
//! An encoding happens once, at a boundary (import, presentation, export), never inside the model; everything between
//! is linear. A transfer function says nothing of primaries or white: it is paired with a
//! [`WorkingSpace`](crate::WorkingSpace) by whoever crosses the boundary.
//!
//! - **sRGB** (IEC 61966-2-1) is `rocketfactory-core`'s curve, the one definition in the workspace. It is defined on
//!   the whole line: both branches extrapolate, so scene-referred values above one survive.
//! - **PQ** (SMPTE ST 2084, ITU-R BT.2100) is absolute: linear 1.0 is [`PQ_PEAK_NITS`], 10,000 cd/m². Its domain
//!   is [0, 1] each way, and a value outside it (or NaN) is clamped to it, so no input gives NaN.
//! - **HLG** (ARIB STD-B67, ITU-R BT.2100) is the OETF and its inverse on normalised scene light, linear 1.0 at a
//!   signal of 1.0. Below zero it clamps to zero (NaN with it); above one the log branch extrapolates, as BT.2100's
//!   signal range above 1.0 needs. The OOTF (the display's system gamma) belongs to the display, a later slice.
//!
//! PQ and HLG are computed in `f64` and rounded once; sRGB is computed in `f32`, as core's curve is.

use rocketfactory_core::{Rgba, linear_to_srgb, srgb_to_linear};

/// The luminance, in cd/m², that PQ's linear 1.0 stands for.
pub const PQ_PEAK_NITS: f64 = 10_000.0;

/// A transfer function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransferFunction {
    /// No encoding: the values are linear already.
    Linear,
    /// The sRGB curve (IEC 61966-2-1), also Display P3's.
    Srgb,
    /// The perceptual quantiser (SMPTE ST 2084), absolute, linear 1.0 at 10,000 cd/m².
    Pq,
    /// Hybrid log-gamma (ARIB STD-B67), on normalised scene light.
    Hlg,
}

impl TransferFunction {
    /// Every transfer function, in a fixed order.
    pub const ALL: [Self; 4] = [Self::Linear, Self::Srgb, Self::Pq, Self::Hlg];

    /// Its stable name, for receipts, logs and tests: match on this, never on `Debug`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Srgb => "srgb",
            Self::Pq => "pq",
            Self::Hlg => "hlg",
        }
    }

    /// The transfer function with this stable name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|transfer| transfer.name() == name)
    }

    /// An encoded value, decoded to linear.
    #[must_use]
    pub fn to_linear(self, encoded: f32) -> f32 {
        match self {
            Self::Linear => encoded,
            Self::Srgb => srgb_to_linear(encoded),
            Self::Pq => pq_to_linear(f64::from(encoded)) as f32,
            Self::Hlg => hlg_to_linear(f64::from(encoded)) as f32,
        }
    }

    /// A linear value, encoded.
    #[must_use]
    pub fn from_linear(self, linear: f32) -> f32 {
        match self {
            Self::Linear => linear,
            Self::Srgb => linear_to_srgb(linear),
            Self::Pq => linear_to_pq(f64::from(linear)) as f32,
            Self::Hlg => linear_to_hlg(f64::from(linear)) as f32,
        }
    }

    /// An encoded straight-alpha colour, decoded to linear; `a` is handed back bit for bit.
    #[must_use]
    pub fn decode(self, colour: Rgba) -> Rgba {
        Rgba { r: self.to_linear(colour.r), g: self.to_linear(colour.g), b: self.to_linear(colour.b), a: colour.a }
    }

    /// A linear straight-alpha colour, encoded; `a` is handed back bit for bit.
    #[must_use]
    pub fn encode(self, colour: Rgba) -> Rgba {
        Rgba {
            r: self.from_linear(colour.r),
            g: self.from_linear(colour.g),
            b: self.from_linear(colour.b),
            a: colour.a,
        }
    }
}

// SMPTE ST 2084's constants, exact as it states them.
const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;

/// `x` held to [0, 1], NaN to 0.
fn unit(x: f64) -> f64 {
    if x > 0.0 { x.min(1.0) } else { 0.0 }
}

/// The PQ EOTF: a signal in [0, 1] to linear light, 1.0 at [`PQ_PEAK_NITS`].
#[must_use]
pub fn pq_to_linear(signal: f64) -> f64 {
    let p = unit(signal).powf(1.0 / PQ_M2);
    ((p - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1)
}

/// The PQ inverse EOTF: linear light, 1.0 at [`PQ_PEAK_NITS`], to a signal in [0, 1].
#[must_use]
pub fn linear_to_pq(linear: f64) -> f64 {
    let y = unit(linear).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
}

// ARIB STD-B67's constants, as BT.2100 states them.
const HLG_A: f64 = 0.178_832_77;
const HLG_B: f64 = 1.0 - 4.0 * HLG_A;
const HLG_C: f64 = 0.559_910_73;

/// `x` held at or above 0, NaN to 0.
fn non_negative(x: f64) -> f64 {
    if x > 0.0 { x } else { 0.0 }
}

/// The HLG inverse OETF: a signal to normalised scene light (signal 1.0 to linear 1.0).
#[must_use]
pub fn hlg_to_linear(signal: f64) -> f64 {
    let e = non_negative(signal);
    if e <= 0.5 { e * e / 3.0 } else { (((e - HLG_C) / HLG_A).exp() + HLG_B) / 12.0 }
}

/// The HLG OETF: normalised scene light to a signal (linear 1/12 to 0.5, linear 1.0 to 1.0).
#[must_use]
pub fn linear_to_hlg(linear: f64) -> f64 {
    let e = non_negative(linear);
    if e <= 1.0 / 12.0 { (3.0 * e).sqrt() } else { HLG_A * (12.0 * e - HLG_B).ln() + HLG_C }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(got: f64, want: f64, tolerance: f64, what: &str) {
        assert!((got - want).abs() <= tolerance, "{what}: {got}, want {want}");
    }

    /// Reference points of ST 2084 and BT.2100, as BT.2408 and the standards tabulate them.
    #[test]
    fn pq_meets_its_reference_points() {
        assert_close(linear_to_pq(0.0), PQ_C1.powf(PQ_M2), 0.0, "PQ of black");
        assert!(linear_to_pq(0.0) < 1e-6);
        assert_close(linear_to_pq(1.0), 1.0, 1e-12, "PQ at 10,000 cd/m²");
        assert_close(linear_to_pq(100.0 / PQ_PEAK_NITS), 0.508_078, 1e-6, "PQ at 100 cd/m²");
        assert_close(linear_to_pq(203.0 / PQ_PEAK_NITS), 0.580_690, 1e-5, "PQ at 203 cd/m² (BT.2408 white)");
        assert_close(linear_to_pq(1000.0 / PQ_PEAK_NITS), 0.751_827, 1e-6, "PQ at 1,000 cd/m²");
        assert_close(pq_to_linear(0.0), 0.0, 0.0, "black from PQ");
        assert_close(pq_to_linear(1.0), 1.0, 1e-12, "peak from PQ");
    }

    #[test]
    fn hlg_meets_its_reference_points() {
        assert_close(linear_to_hlg(0.0), 0.0, 0.0, "HLG of black");
        assert_close(linear_to_hlg(1.0 / 12.0), 0.5, 1e-12, "HLG at the knee");
        assert_close(linear_to_hlg(1.0), 1.0, 1e-7, "HLG at 1.0");
        assert_close(hlg_to_linear(0.5), 1.0 / 12.0, 1e-12, "the knee from HLG");
        assert_close(hlg_to_linear(1.0), 1.0, 1e-7, "1.0 from HLG");
        // The two branches meet: continuous at the knee.
        let knee = 1.0 / 12.0;
        assert_close(HLG_A * (12.0 * knee - HLG_B).ln() + HLG_C, 0.5, 1e-7, "the log branch at the knee");
    }

    #[test]
    fn every_curve_round_trips_and_is_monotonic_on_its_domain() {
        for transfer in TransferFunction::ALL {
            let mut last = f32::NEG_INFINITY;
            for step in 0..=1000 {
                let linear = step as f32 / 1000.0;
                let encoded = transfer.from_linear(linear);
                assert!(encoded >= last, "{} is not monotonic at {linear}", transfer.name());
                last = encoded;
                let back = transfer.to_linear(encoded);
                // PQ spends its range on the dark end: near 10,000 cd/m² one f32 step of signal is ~0.1% of light.
                let tolerance = match transfer {
                    TransferFunction::Pq => 2e-5 + 2e-3 * linear,
                    _ => 2e-6 + 1e-5 * linear,
                };
                assert!((back - linear).abs() <= tolerance, "{} round trip at {linear} gave {back}", transfer.name());
            }
        }
    }

    #[test]
    fn no_input_gives_nan_and_out_of_domain_values_are_clamped_or_extrapolated_as_documented() {
        let awkward = [f32::NAN, f32::NEG_INFINITY, -1.0, -0.0, 1.5, 64.0, f32::INFINITY];
        for transfer in [TransferFunction::Pq, TransferFunction::Hlg] {
            for x in awkward {
                assert!(!transfer.to_linear(x).is_nan(), "{} to_linear({x})", transfer.name());
                assert!(!transfer.from_linear(x).is_nan(), "{} from_linear({x})", transfer.name());
            }
        }
        // PQ is bounded each way.
        assert_eq!(TransferFunction::Pq.to_linear(2.0), 1.0);
        assert_eq!(TransferFunction::Pq.from_linear(2.0), TransferFunction::Pq.from_linear(1.0));
        assert_eq!(TransferFunction::Pq.to_linear(-0.5), 0.0);
        // HLG's super-whites survive, and its log branch keeps rising.
        assert!(TransferFunction::Hlg.to_linear(1.05) > 1.0);
        assert!(TransferFunction::Hlg.from_linear(1.5) > TransferFunction::Hlg.from_linear(1.0));
        assert_eq!(TransferFunction::Hlg.to_linear(-0.5), 0.0);
        // sRGB is core's, extrapolating each way.
        assert!(TransferFunction::Srgb.to_linear(1.5) > 1.0);
        assert!(TransferFunction::Srgb.to_linear(-0.5) < 0.0);
    }

    #[test]
    fn srgb_is_cores_curve_and_alpha_is_untouched() {
        for step in 0..=255u8 {
            let c = f32::from(step) / 255.0;
            assert_eq!(TransferFunction::Srgb.to_linear(c).to_bits(), srgb_to_linear(c).to_bits());
        }
        let colour = Rgba::new(0.5, 0.25, 0.75, 0.3);
        for transfer in TransferFunction::ALL {
            assert_eq!(transfer.decode(colour).a.to_bits(), colour.a.to_bits());
            assert_eq!(transfer.encode(colour).a.to_bits(), colour.a.to_bits());
        }
        assert_eq!(TransferFunction::Linear.decode(colour), colour);
        let encoded = TransferFunction::Srgb.encode(Rgba::srgb8(255, 128, 0, 1.0));
        for (got, want) in [encoded.r, encoded.g, encoded.b].into_iter().zip([1.0, 128.0 / 255.0, 0.0]) {
            assert!((got - want).abs() < 1e-6, "{encoded:?}");
        }
    }

    #[test]
    fn names_are_stable_and_distinct() {
        let names: Vec<_> = TransferFunction::ALL.iter().map(|t| t.name()).collect();
        assert_eq!(names, ["linear", "srgb", "pq", "hlg"]);
        for transfer in TransferFunction::ALL {
            assert_eq!(TransferFunction::from_name(transfer.name()), Some(transfer));
        }
    }
}
