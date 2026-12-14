//! How much effort an evaluation spends, and the instants a motion-blurred frame is sampled at.
//!
//! Ported from Argo's `argo-core` (`time.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.

use super::RationalTime;
use std::fmt;

/// How much effort an evaluation should spend. Every engine has a cheap approximation and an accurate answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Quality {
    /// Fast and rough: dragging a slider, scrubbing.
    Draft,
    /// The default for work on screen.
    #[default]
    Interactive,
    /// Export.
    Final,
}

impl Quality {
    /// Its stable name: `draft`, `interactive` or `final`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Interactive => "interactive",
            Self::Final => "final",
        }
    }
}

/// How one output frame is sampled across the shutter's open interval.
///
/// Render-only, and not part of a document: motion blur is a property of *how a frame was asked for*, not of the
/// artwork. A default value is disabled, so a document that never mentions it renders as it always did.
///
/// Angles are whole degrees rather than a float on purpose: every instant below is an exact fraction of the frame
/// interval, and an `f32` angle would put a rounding step in front of arithmetic whose job is to be exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TemporalSamplingOptions {
    /// Off unless asked for.
    pub enabled: bool,
    /// How many strata the shutter interval is cut into, `1..=MAX_SAMPLES`.
    pub samples: u32,
    /// How much of the frame interval the shutter is open for, `0..=360` degrees. 180 is the cinema convention.
    pub shutter_degrees: u32,
}

impl Default for TemporalSamplingOptions {
    fn default() -> Self {
        Self { enabled: false, samples: Self::DEFAULT_SAMPLES, shutter_degrees: Self::DEFAULT_SHUTTER_DEGREES }
    }
}

/// Why a set of options, or the frame they were asked about, cannot be sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemporalSamplingError {
    /// Samples outside `1..=MAX_SAMPLES`.
    Samples(u32),
    /// A shutter angle outside `0..=MAX_SHUTTER_DEGREES`.
    ShutterDegrees(u32),
    /// A frame rate that is not a positive number of frames a second.
    Rate(i64),
    /// A frame interval that is zero or runs backwards.
    FrameDuration(RationalTime),
    /// The exact instant exists but does not fit an `i64` tick count. Said rather than saturated: a picture that is
    /// quietly of the wrong moment is worse than a refusal that says so.
    Unrepresentable {
        /// The frame asked about.
        frame: i64,
    },
}

impl fmt::Display for TemporalSamplingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Samples(n) => write!(
                f,
                "Temporal samples must be {}..={}, not {n}.",
                TemporalSamplingOptions::MIN_SAMPLES,
                TemporalSamplingOptions::MAX_SAMPLES
            ),
            Self::ShutterDegrees(d) => {
                write!(
                    f,
                    "The shutter angle must be 0..={} degrees, not {d}.",
                    TemporalSamplingOptions::MAX_SHUTTER_DEGREES
                )
            }
            Self::Rate(r) => write!(f, "The frame rate must be at least 1 frame a second, not {r}."),
            Self::FrameDuration(d) => write!(f, "The frame interval must be positive, not {d}."),
            Self::Unrepresentable { frame } => {
                write!(f, "The shutter instants for frame {frame} do not fit a 64-bit tick count.")
            }
        }
    }
}

impl std::error::Error for TemporalSamplingError {}

/// One stratum of the shutter interval: when to evaluate, and how much it counts for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TemporalSample {
    /// The stratum's centre, exact and in lowest terms.
    pub time: RationalTime,
    /// This stratum's share of the exposure. Strata are equal and the shutter is a box, so every weight is
    /// `1/samples` and the set sums to one.
    pub weight: f64,
}

impl TemporalSamplingOptions {
    /// The fewest strata.
    pub const MIN_SAMPLES: u32 = 1;
    /// The most strata.
    pub const MAX_SAMPLES: u32 = 64;
    /// A shutter open for the whole frame.
    pub const MAX_SHUTTER_DEGREES: u32 = 360;
    /// Strata when not told otherwise.
    pub const DEFAULT_SAMPLES: u32 = 8;
    /// The cinema convention: open for half of each frame.
    pub const DEFAULT_SHUTTER_DEGREES: u32 = 180;

    /// Enabled, with the cinema default shutter.
    #[must_use]
    pub fn enabled() -> Self {
        Self { enabled: true, ..Self::default() }
    }

    /// Refuses options out of range rather than clamping them, whether or not sampling is enabled, so a disabled but
    /// nonsense configuration is caught where it was written.
    ///
    /// # Errors
    ///
    /// [`TemporalSamplingError::Samples`] or [`TemporalSamplingError::ShutterDegrees`] for a value out of range.
    pub fn validate(&self) -> Result<(), TemporalSamplingError> {
        if !(Self::MIN_SAMPLES..=Self::MAX_SAMPLES).contains(&self.samples) {
            return Err(TemporalSamplingError::Samples(self.samples));
        }
        if self.shutter_degrees > Self::MAX_SHUTTER_DEGREES {
            return Err(TemporalSamplingError::ShutterDegrees(self.shutter_degrees));
        }
        Ok(())
    }

    /// Whether sampling has more than one instant to visit. A closed shutter and a single sample both collapse to the
    /// frame instant itself, and take the ordinary single-time path exactly.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.enabled && self.samples > Self::MIN_SAMPLES && self.shutter_degrees > 0
    }

    /// The instants to evaluate for frame `frame` of a `rate`-per-second timeline, earliest first.
    ///
    /// # Errors
    ///
    /// [`TemporalSamplingError::Rate`] for a rate below 1, and whatever [`Self::schedule_over`] refuses.
    pub fn schedule(&self, frame: i64, rate: i64) -> Result<Vec<TemporalSample>, TemporalSamplingError> {
        if rate < 1 {
            return Err(TemporalSamplingError::Rate(rate));
        }
        self.schedule_over(frame, RationalTime::new(1, rate))
    }

    /// The instants to evaluate for frame `frame`, earliest first, on a timeline whose frames are `frame_duration`
    /// apart.
    ///
    /// The interval is rational so that 30000/1001 is exact here and stays that fraction all the way through. Each
    /// stratum centre is derived from `frame` directly, never by stepping from the previous one, so frame 100,000 is as
    /// exact as frame 0. With `N` samples, a shutter of `S` degrees and an interval `d = value/rate`, stratum `k` sits
    /// at `frame·d + d·(S/360)·((2k + 1)/(2N) − 1/2)`, the centred box shutter (the exposure straddles the frame
    /// instant), which over one denominator is
    ///
    /// ```text
    /// value·(frame·720·N + S·(2k + 1 − N)) / (rate·720·N)
    /// ```
    ///
    /// evaluated in checked `i128` and reduced. `2k + 1 − N` ascends with `k`, so the results come out ascending.
    ///
    /// # Errors
    ///
    /// The options' own refusal ([`Self::validate`]), [`TemporalSamplingError::FrameDuration`] for an interval that
    /// is not positive, and [`TemporalSamplingError::Unrepresentable`] where an instant fits no `i64`.
    pub fn schedule_over(
        &self,
        frame: i64,
        frame_duration: RationalTime,
    ) -> Result<Vec<TemporalSample>, TemporalSamplingError> {
        self.validate()?;
        // Reduced first, so the sign lives on the value alone and the rate is positive.
        let interval = frame_duration.reduced();
        if interval.value() < 1 {
            return Err(TemporalSamplingError::FrameDuration(frame_duration));
        }
        let overflow = || TemporalSamplingError::Unrepresentable { frame };

        if !self.is_active() {
            let numerator = (frame as i128).checked_mul(interval.value() as i128).ok_or_else(overflow)?;
            let time = RationalTime::exact(numerator, interval.rate() as i128).ok_or_else(overflow)?;
            return Ok(vec![TemporalSample { time, weight: 1.0 }]);
        }

        let n = self.samples as i128;
        let degrees = self.shutter_degrees as i128;
        // 720 = 360 degrees × 2, the stratum offsets being counted in half-strata.
        let strata = 720 * n;
        let denominator = (interval.rate() as i128).checked_mul(strata).ok_or_else(overflow)?;
        let frame_term = (frame as i128).checked_mul(strata).ok_or_else(overflow)?;
        let weight = 1.0 / self.samples as f64;
        (0..n)
            .map(|k| {
                let offset = degrees * (2 * k + 1 - n);
                let numerator = (interval.value() as i128)
                    .checked_mul(frame_term.checked_add(offset).ok_or_else(overflow)?)
                    .ok_or_else(overflow)?;
                let time = RationalTime::exact(numerator, denominator).ok_or_else(overflow)?;
                Ok(TemporalSample { time, weight })
            })
            .collect()
    }

    /// The schedule for `frame` at `rate`, with every instant held inside `[low, high]`.
    ///
    /// A centred shutter on the first frame opens before the timeline starts, and on the last closes after it ends.
    /// Those exposures are held at the boundary rather than dropped: dropping them would renormalise the weights and
    /// make the first and last frames flash. Clamping is monotonic, so the order is kept.
    ///
    /// # Errors
    ///
    /// Whatever [`Self::schedule`] refuses.
    pub fn schedule_within(
        &self,
        frame: i64,
        rate: i64,
        low: RationalTime,
        high: RationalTime,
    ) -> Result<Vec<TemporalSample>, TemporalSamplingError> {
        let mut schedule = self.schedule(frame, rate)?;
        for sample in &mut schedule {
            sample.time = sample.time.clamp(low, high).reduced();
        }
        Ok(schedule)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contract in floating point, computed from scratch, so the exact implementation is checked against
    /// something that shares none of its arithmetic.
    fn oracle(options: &TemporalSamplingOptions, frame: i64, rate_num: f64, rate_den: f64) -> Vec<f64> {
        let interval = rate_den / rate_num;
        let n = options.samples as f64;
        (0..options.samples)
            .map(|k| {
                let centre = (k as f64 + 0.5) / n - 0.5;
                frame as f64 * interval + interval * (options.shutter_degrees as f64 / 360.0) * centre
            })
            .collect()
    }

    fn active(samples: u32, shutter_degrees: u32) -> TemporalSamplingOptions {
        TemporalSamplingOptions { enabled: true, samples, shutter_degrees }
    }

    #[test]
    fn quality_has_stable_names_and_defaults_to_interactive() {
        assert_eq!(Quality::default(), Quality::Interactive);
        let names: Vec<_> = [Quality::Draft, Quality::Interactive, Quality::Final].map(Quality::name).into();
        assert_eq!(names, ["draft", "interactive", "final"]);
    }

    #[test]
    fn the_default_is_a_disabled_cinema_shutter() {
        let options = TemporalSamplingOptions::default();
        assert!(!options.enabled);
        assert_eq!((options.samples, options.shutter_degrees), (8, 180));
        assert!(!options.is_active());
        assert_eq!(options.validate(), Ok(()));
        let on = TemporalSamplingOptions::enabled();
        assert!(on.is_active());
        assert_eq!((on.samples, on.shutter_degrees), (8, 180));
    }

    /// At 24 fps a frame is 32/768 s and a 180° shutter is open for 16/768 of it, so eight strata are 2/768 wide and
    /// their centres run −7/768 .. +7/768 about the frame instant.
    #[test]
    fn a_centred_shutter_straddles_the_frame_instant() {
        let schedule = active(8, 180).schedule(0, 24).expect("schedule");
        let expected: Vec<RationalTime> = (0..8).map(|k| RationalTime::new(2 * k - 7, 768)).collect();
        let got: Vec<RationalTime> = schedule.iter().map(|sample| sample.time).collect();
        assert_eq!(got, expected, "{schedule:?}");
        let (first, last) = (schedule[0].time, schedule[7].time);
        assert_eq!(first.value() + last.value(), 0, "{first:?} {last:?}");
    }

    #[test]
    fn instants_match_the_oracle_at_whole_and_broadcast_rates() {
        for (numerator, denominator) in [(24i64, 1i64), (25, 1), (30000, 1001)] {
            for options in [active(8, 180), active(3, 90), active(64, 360), active(2, 17)] {
                for frame in [0i64, 1, 7, 12_345] {
                    let schedule = options.schedule_over(frame, RationalTime::new(denominator, numerator)).expect("ok");
                    let expected = oracle(&options, frame, numerator as f64, denominator as f64);
                    assert_eq!(schedule.len(), expected.len());
                    for (sample, want) in schedule.iter().zip(expected) {
                        assert!((sample.time.seconds() - want).abs() < 1e-12, "{options:?} frame {frame}: {sample:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_integer_rate_helper_agrees_with_the_rational_one() {
        for rate in [1i64, 24, 25, 48, 120] {
            let by_rate = active(8, 180).schedule(9, rate).expect("by rate");
            let by_interval = active(8, 180).schedule_over(9, RationalTime::new(1, rate)).expect("by interval");
            assert_eq!(by_rate, by_interval, "rate {rate}");
        }
    }

    #[test]
    fn weights_are_uniform_and_sum_to_one() {
        for samples in [1u32, 2, 3, 8, 17, 64] {
            let schedule = active(samples, 180).schedule(3, 24).expect("schedule");
            assert_eq!(schedule.len(), samples as usize);
            let total: f64 = schedule.iter().map(|sample| sample.weight).sum();
            assert!((total - 1.0).abs() < 1e-12, "{samples} samples sum to {total}");
            for sample in &schedule {
                assert!((sample.weight - 1.0 / samples as f64).abs() < 1e-15, "{samples}: {sample:?}");
            }
        }
    }

    #[test]
    fn instants_are_reduced_and_strictly_ascending() {
        let schedule = active(16, 270).schedule(5, 30).expect("schedule");
        for pair in schedule.windows(2) {
            assert!(pair[0].time < pair[1].time, "{pair:?}");
        }
        for sample in &schedule {
            let reduced = sample.time.reduced();
            assert_eq!((sample.time.value(), sample.time.rate()), (reduced.value(), reduced.rate()), "{sample:?}");
        }
    }

    #[test]
    fn a_closed_shutter_or_a_single_sample_is_the_frame_instant_alone() {
        let frame_instant = RationalTime::frames(7, 24);
        let disabled = TemporalSamplingOptions { enabled: false, samples: 8, shutter_degrees: 180 };
        for options in [active(8, 0), active(1, 180), active(1, 0), active(64, 0), disabled] {
            assert!(!options.is_active(), "{options:?}");
            let schedule = options.schedule(7, 24).expect("schedule");
            assert_eq!(schedule.len(), 1, "{options:?} -> {schedule:?}");
            assert_eq!(schedule[0].time, frame_instant, "{options:?}");
            assert_eq!(schedule[0].weight, 1.0, "{options:?}");
        }
    }

    /// A fully open shutter tiles the frame interval exactly: the strata are back to back and span one frame.
    #[test]
    fn a_full_shutter_tiles_exactly_one_frame_interval() {
        let samples = 4;
        let schedule = active(samples, 360).schedule(10, 24).expect("schedule");
        let half_stratum = RationalTime::new(1, 24 * i64::from(samples) * 2);
        let open = schedule[0].time.minus(half_stratum);
        let close = schedule[schedule.len() - 1].time.plus(half_stratum);
        assert_eq!(open, RationalTime::new(2 * 10 - 1, 48));
        assert_eq!(close, RationalTime::new(2 * 10 + 1, 48));
    }

    #[test]
    fn a_distant_frame_is_as_exact_as_the_first() {
        let options = active(8, 180);
        let interval = RationalTime::new(1001, 30000);
        let far = options.schedule_over(100_000, interval).expect("schedule");
        let near = options.schedule_over(0, interval).expect("schedule");
        let frame_instant = RationalTime::new(100_000 * 1001, 30000);
        for (far, near) in far.iter().zip(&near) {
            assert_eq!(far.time.minus(frame_instant), near.time, "{far:?} vs {near:?}");
        }
    }

    #[test]
    fn invalid_options_are_refused() {
        let too_many = TemporalSamplingOptions { enabled: true, samples: 65, shutter_degrees: 180 };
        assert_eq!(too_many.validate(), Err(TemporalSamplingError::Samples(65)));
        assert!(too_many.schedule(0, 24).is_err());
        let none = TemporalSamplingOptions { samples: 0, ..TemporalSamplingOptions::enabled() };
        assert_eq!(none.validate(), Err(TemporalSamplingError::Samples(0)));
        let too_wide = TemporalSamplingOptions { shutter_degrees: 361, ..TemporalSamplingOptions::enabled() };
        assert_eq!(too_wide.validate(), Err(TemporalSamplingError::ShutterDegrees(361)));
        let disabled_nonsense = TemporalSamplingOptions { enabled: false, samples: 900, shutter_degrees: 180 };
        assert!(disabled_nonsense.validate().is_err(), "disabled does not excuse nonsense");
        for options in [active(1, 0), active(64, 360), active(1, 360), active(64, 0)] {
            assert_eq!(options.validate(), Ok(()), "{options:?}");
        }
        let on = TemporalSamplingOptions::enabled();
        assert_eq!(on.schedule(4, 0), Err(TemporalSamplingError::Rate(0)));
        assert_eq!(on.schedule(4, -24), Err(TemporalSamplingError::Rate(-24)));
        assert!(on.schedule_over(4, RationalTime::new(0, 24)).is_err());
        assert_eq!(
            on.schedule_over(i64::MAX, RationalTime::new(i64::MAX, 1)),
            Err(TemporalSamplingError::Unrepresentable { frame: i64::MAX })
        );
        assert_eq!(
            TemporalSamplingError::Rate(0).to_string(),
            "The frame rate must be at least 1 frame a second, not 0."
        );
    }

    #[test]
    fn boundary_exposures_are_held_at_the_nearest_frame_instant() {
        let options = active(8, 180);
        let low = RationalTime::frames(0, 24);
        let high = RationalTime::frames(48, 24);
        let first = options.schedule_within(0, 24, low, high).expect("first");
        assert_eq!(first.len(), 8, "no exposure is dropped");
        let total: f64 = first.iter().map(|sample| sample.weight).sum();
        assert!((total - 1.0).abs() < 1e-12, "weights stay normalised");
        for sample in &first[..4] {
            assert_eq!(sample.time, low, "{sample:?}");
        }
        for (sample, k) in first[4..].iter().zip(4i64..) {
            assert_eq!(sample.time, RationalTime::new(2 * k - 7, 768), "{sample:?}");
        }
        let last = options.schedule_within(48, 24, low, high).expect("last");
        for sample in &last[4..] {
            assert_eq!(sample.time, high, "{sample:?}");
        }
        for pair in last.windows(2) {
            assert!(pair[0].time <= pair[1].time, "{pair:?}");
        }
        let middle = options.schedule_within(24, 24, low, high).expect("middle");
        assert_eq!(middle, options.schedule(24, 24).expect("unclamped"));
    }

    #[test]
    fn the_same_schedule_is_returned_every_time() {
        let options = active(13, 200);
        let interval = RationalTime::new(1001, 30000);
        let once = options.schedule_over(6, interval).expect("once");
        for _ in 0..4 {
            let again = options.schedule_over(6, interval).expect("again");
            for (a, b) in once.iter().zip(&again) {
                assert_eq!((a.time.value(), a.time.rate()), (b.time.value(), b.time.rate()));
                assert_eq!(a.weight.to_bits(), b.weight.to_bits());
            }
        }
    }
}
