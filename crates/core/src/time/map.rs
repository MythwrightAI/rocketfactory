//! The time map: which moment of a source is this moment of the timeline.
//!
//! Ported from Argo's `argo-core` (`time.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.
//!
//! ```text
//! source(timeline) = source_origin + (timeline - timeline_origin) × rate
//! ```
//!
//! One mapping, stated once, for every engine that asks it. Evaluation moves the *instant* something is evaluated at,
//! while a bounded media source transforms a *request* carrying its own range; those are different operations over
//! the same arithmetic, and giving them one implementation keeps picture and sound from drifting apart by a few
//! samples an hour in. Every interval is half-open and every number an integer ratio.

use super::{RationalTime, Span, div_floor_i128, reduce};
use std::fmt;

impl RationalTime {
    /// `self × by`, exactly; saturating only where the exact answer fits no `i64`.
    #[must_use]
    pub const fn scaled(&self, by: Rate) -> Self {
        Self::from_i128(self.value() as i128 * by.num as i128, self.rate() as i128 * by.den as i128)
    }

    /// `self ÷ by`, exactly. `None` for a freeze, which has no inverse: every instant of a frozen clip names the same
    /// source instant, so there is no single answer to hand back.
    #[must_use]
    pub const fn unscaled(&self, by: Rate) -> Option<Self> {
        if by.is_freeze() {
            return None;
        }
        Some(Self::from_i128(self.value() as i128 * by.den as i128, self.rate() as i128 * by.num as i128))
    }
}

/// An exact ratio of source time to timeline time, in lowest terms with a positive denominator.
///
/// A ratio rather than an `f64` because the two directions of the map have to agree: [`TimeMap::source_at`] walks
/// forwards with it and [`TimeMap::timeline_at`] inverts it. A float a hair under a third makes those two disagree by
/// more the longer the clip, and the symptom (a clip whose last milliseconds are missing) looks nothing like its
/// cause. It also makes a rate of NaN or infinity unrepresentable rather than a case every consumer defends against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rate {
    num: i64,
    den: i64,
}

impl Rate {
    /// Real time: one source second a timeline second.
    pub const ONE: Self = Self::new(1, 1);
    /// A freeze. See [`Rate::is_freeze`].
    pub const FREEZE: Self = Self::new(0, 1);
    /// Backwards at real speed.
    pub const REVERSE: Self = Self::new(-1, 1);

    /// The largest denominator [`Rate::from_scalar`] makes: finer than any speed a person can tell apart, and coarse
    /// enough that the `i128` products the map forms cannot overflow on a timeline of any plausible length.
    pub const LIMIT: i64 = 1_000_000;

    /// `num / den`, reduced. A zero denominator is not a ratio; like [`RationalTime::new`]'s zero rate it is
    /// corrected to one rather than panicking, because a document that declares nonsense should open and read
    /// oddly, not take the editor down.
    #[must_use]
    pub const fn new(num: i64, den: i64) -> Self {
        let (num, den) = reduce(num as i128, den as i128);
        Self { num, den }
    }

    /// The numerator, in lowest terms; negative for a reverse.
    #[must_use]
    pub const fn num(&self) -> i64 {
        self.num
    }

    /// The denominator, in lowest terms; always positive.
    #[must_use]
    pub const fn den(&self) -> i64 {
        self.den
    }

    /// Whether this rate freezes: every timeline instant maps to the source origin.
    #[must_use]
    pub const fn is_freeze(&self) -> bool {
        self.num == 0
    }

    /// Whether the source runs backwards as the timeline runs forwards.
    #[must_use]
    pub const fn is_reverse(&self) -> bool {
        self.num < 0
    }

    /// The rate as a float, for a label. Never for arithmetic.
    #[must_use]
    pub fn as_f64(&self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// The other way round. `None` for a freeze, which has no reciprocal.
    #[must_use]
    pub const fn recip(&self) -> Option<Self> {
        if self.is_freeze() { None } else { Some(Self::new(self.den, self.num)) }
    }

    /// The closest rate to a document's `f64`, or **`None` if it is not finite**.
    ///
    /// A `None` rather than a silent zero, so that a NaN speed cannot be mistaken for a deliberate freeze: those are
    /// different documents and must not render the same.
    ///
    /// Continued fractions rather than `value × 1,000,000` rounded, because the rates people type are small ones: a
    /// half, a third, 24/25 for a PAL conversion. This recovers those exactly, where a fixed denominator would turn a
    /// third into `333333/1000000`. Deterministic: integer arithmetic over the value's own binary expansion.
    #[must_use]
    pub fn from_scalar(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        let limit = Self::LIMIT;
        let negative = value < 0.0;
        let mut remainder = value.abs();
        // Beyond this an `f64` has no fractional part left to approximate, and the integer it names is the answer.
        if remainder >= i64::MAX as f64 / limit as f64 {
            let whole = remainder.min(i64::MAX as f64) as i64;
            return Some(Self::new(if negative { -whole } else { whole }, 1));
        }
        let (mut prev_num, mut prev_den) = (1i64, 0i64);
        let (mut num, mut den) = (remainder.floor() as i64, 1i64);
        remainder -= remainder.floor();
        while remainder > 0.0 {
            let next = 1.0 / remainder;
            let whole = next.floor();
            if !whole.is_finite() || whole > limit as f64 {
                break;
            }
            let whole = whole as i64;
            let candidate_num = whole.saturating_mul(num).saturating_add(prev_num);
            let candidate_den = whole.saturating_mul(den).saturating_add(prev_den);
            if candidate_den > limit {
                break;
            }
            (prev_num, prev_den, num, den) = (num, den, candidate_num, candidate_den);
            remainder = next - whole as f64;
        }
        Some(Self::new(if negative { -num } else { num }, den.max(1)))
    }
}

impl Default for Rate {
    fn default() -> Self {
        Self::ONE
    }
}

impl fmt::Display for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}

/// **The mapping.** `source = source_origin + (timeline - timeline_origin) × rate`.
///
/// Three exact numbers and nothing else. A consumer supplies the extent (a clip's placement, a track's keyed range,
/// a request's block), because extent is what consumers differ about, while the mapping is what they must not.
///
/// What the map does *not* decide:
///
/// - **Whether a timeline instant is in range.** An animated parameter holds its nearest key outside its range; a
///   media source gives silence or no frame outside its interval. Both are right, they are opposite, and the
///   difference is the consumer's.
/// - **How long a freeze lasts.** At a rate of zero every timeline instant maps to the source origin, so there is no
///   derived end. [`TimeMap::span_of`] says `None` there; a consumer with a duration of its own uses
///   [`TimeMap::freeze_span`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimeMap {
    timeline_origin: RationalTime,
    source_origin: RationalTime,
    rate: Rate,
}

impl Default for TimeMap {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl TimeMap {
    /// The map that changes nothing, exactly free of rounding.
    pub const IDENTITY: Self =
        Self { timeline_origin: RationalTime::ZERO, source_origin: RationalTime::ZERO, rate: Rate::ONE };

    /// The map with these origins and rate.
    #[must_use]
    pub const fn new(timeline_origin: RationalTime, source_origin: RationalTime, rate: Rate) -> Self {
        Self { timeline_origin, source_origin, rate }
    }

    /// The map a document's `f64` parameters describe, or `None` if any is not finite: the rejection boundary in one
    /// call, so a command or reader gets an exact map or a refusal, never a map that makes NaN instants downstream.
    #[must_use]
    pub fn from_scalars(timeline_origin_seconds: f64, source_origin_seconds: f64, rate: f64) -> Option<Self> {
        let origin = |seconds: f64| Rate::from_scalar(seconds).map(|r| RationalTime::new(r.num(), r.den()));
        Some(Self::new(origin(timeline_origin_seconds)?, origin(source_origin_seconds)?, Rate::from_scalar(rate)?))
    }

    /// The timeline instant the source origin is shown at.
    #[must_use]
    pub const fn timeline_origin(&self) -> RationalTime {
        self.timeline_origin
    }

    /// The source instant shown at the timeline origin.
    #[must_use]
    pub const fn source_origin(&self) -> RationalTime {
        self.source_origin
    }

    /// Source seconds a timeline second.
    #[must_use]
    pub const fn rate(&self) -> Rate {
        self.rate
    }

    /// Whether this map freezes on its source origin.
    #[must_use]
    pub const fn is_freeze(&self) -> bool {
        self.rate.is_freeze()
    }

    /// Whether the source runs backwards.
    #[must_use]
    pub const fn is_reverse(&self) -> bool {
        self.rate.is_reverse()
    }

    /// **The mapping, forwards.** Exact at every instant, at any rate, including the endpoints.
    #[must_use]
    pub const fn source_at(&self, timeline: RationalTime) -> RationalTime {
        self.source_origin.plus(timeline.minus(self.timeline_origin).scaled(self.rate))
    }

    /// The mapping, backwards. `None` at a freeze, which shows one source instant forever and so has no single
    /// timeline instant to name.
    #[must_use]
    pub const fn timeline_at(&self, source: RationalTime) -> Option<RationalTime> {
        match source.minus(self.source_origin).unscaled(self.rate) {
            Some(offset) => Some(self.timeline_origin.plus(offset)),
            None => None,
        }
    }

    /// The source span a half-open timeline span reads, ordered low to high.
    ///
    /// Both edges go through the same mapping rather than a midpoint and a length, so a rate change shortens or
    /// lengthens the result by construction. Reverse changes the direction the source is read in, not the order of
    /// the span: every decoder and mixer reads forwards. `None` at a freeze; see [`TimeMap::freeze_span`].
    #[must_use]
    pub fn source_span(&self, timeline: Span) -> Option<Span> {
        (!self.is_freeze()).then(|| Span::ordered(self.source_at(timeline.start), self.source_at(timeline.end)))
    }

    /// The timeline span a half-open source span occupies, ordered low to high; `None` at a freeze.
    #[must_use]
    pub fn span_of(&self, source: Span) -> Option<Span> {
        Some(Span::ordered(self.timeline_at(source.start)?, self.timeline_at(source.end)?))
    }

    /// The timeline span a frozen map occupies, given the duration its consumer supplies.
    ///
    /// `None` for a map that is not a freeze, so a caller cannot reach for a duration it was not entitled to invent:
    /// a moving clip's extent is derived from its source, and only a freeze has none to derive.
    #[must_use]
    pub fn freeze_span(&self, duration: RationalTime) -> Option<Span> {
        self.is_freeze().then(|| Span::new(self.timeline_origin, self.timeline_origin.plus(duration)))
    }
}

/// The most steps [`integrate`] takes before refusing: about twelve hours at 24 fps, a quarter of an hour at 48 kHz.
/// Past it the answer is a refusal rather than an approximation or an unbounded loop, because a wrong instant is
/// indistinguishable from a right one until something is out of sync.
pub const INTEGRATION_LIMIT: u32 = 1 << 20;

/// A varying rate, integrated from an anchor on a fixed clock: the source position at `at`.
///
/// A speed *curve* means the source position at `t` is `source_origin + ∫ rate(τ) dτ` from the anchor. The
/// instantaneous shortcut `(t - anchor) × rate(t)` is a different function that agrees only where the rate never
/// changes; on a ramp it double-counts the change, so a clip ramping to double speed arrives twice as far along as it
/// should. That shortcut is the bug this exists to name.
///
/// The integral is a midpoint sum on the `clock`-per-second grid: **exact for a rate that is piecewise linear between
/// keys** (the shape a keyed speed ramp has) and deterministic elsewhere, since every step is rational. `clock` is the
/// output clock being filled, so preview and export integrate the same curve the same way.
///
/// `rate_at` returns `None` for a rate that is not finite, and one such sample refuses the whole integral: a curve
/// with a NaN in it does not describe a motion. So does a span past [`INTEGRATION_LIMIT`] steps. Integrating
/// backwards from the anchor is the mirror image, and is supported.
pub fn integrate<F>(
    anchor: RationalTime,
    source_origin: RationalTime,
    at: RationalTime,
    clock: i64,
    mut rate_at: F,
) -> Option<RationalTime>
where
    F: FnMut(RationalTime) -> Option<Rate>,
{
    let clock = clock.max(1);
    if at == anchor {
        return Some(source_origin);
    }
    let backwards = at < anchor;
    let (from, to) = if backwards { (at, anchor) } else { (anchor, at) };

    // How many whole ticks of the clock fit, and what is left over. Both exact.
    let span = to.minus(from);
    let whole = div_floor_i128(span.value() as i128 * clock as i128, span.rate() as i128);
    if !(0..=INTEGRATION_LIMIT as i128).contains(&whole) {
        return None;
    }
    let tick = RationalTime::new(1, clock);
    let half_tick = RationalTime::new(1, clock.saturating_mul(2));

    let mut travelled = RationalTime::ZERO;
    let mut cursor = from;
    for _ in 0..whole {
        let rate = rate_at(cursor.plus(half_tick))?;
        travelled = travelled.plus(tick.scaled(rate));
        cursor = cursor.plus(tick);
    }
    // The partial step at the end, sampled at its own midpoint, so a span that is not a whole number of ticks is
    // integrated rather than truncated.
    let remainder = to.minus(cursor);
    if remainder > RationalTime::ZERO {
        let rate = rate_at(cursor.plus(remainder.scaled(Rate::new(1, 2))))?;
        travelled = travelled.plus(remainder.scaled(rate));
    }
    Some(if backwards { source_origin.minus(travelled) } else { source_origin.plus(travelled) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_reorders_the_source_and_not_the_span() {
        let map = TimeMap::new(RationalTime::frames(24, 24), RationalTime::new(10, 1), Rate::REVERSE);
        let timeline = Span::new(RationalTime::frames(24, 24), RationalTime::frames(48, 24));
        assert_eq!(map.source_at(timeline.start), RationalTime::new(10, 1));
        assert_eq!(map.source_at(timeline.end), RationalTime::new(9, 1));
        let source = map.source_span(timeline).expect("not a freeze");
        assert_eq!(source.start, RationalTime::new(9, 1));
        assert_eq!(source.end, RationalTime::new(10, 1));
        assert!(!source.is_empty());
        assert_eq!(map.span_of(source), Some(timeline));
    }

    #[test]
    fn a_freeze_has_no_span_until_a_consumer_supplies_a_duration() {
        let frozen = TimeMap::new(RationalTime::frames(24, 24), RationalTime::new(5, 2), Rate::FREEZE);
        let anywhere = Span::new(RationalTime::ZERO, RationalTime::new(1_000, 1));
        assert_eq!(frozen.source_span(anywhere), None);
        assert_eq!(frozen.span_of(anywhere), None);
        assert_eq!(frozen.timeline_at(RationalTime::new(5, 2)), None);

        let held = frozen.freeze_span(RationalTime::new(2, 1)).expect("a freeze may be given a duration");
        assert_eq!(held, Span::new(RationalTime::new(1, 1), RationalTime::new(3, 1)));
        assert!(held.contains(RationalTime::new(1, 1)));
        assert!(!held.contains(RationalTime::new(3, 1)), "half-open at the end");
        assert_eq!(TimeMap::IDENTITY.freeze_span(RationalTime::new(2, 1)), None, "a moving clip derives its extent");
    }

    /// A non-finite parameter is refused once, here, and as a `None` rather than a zero, because a NaN speed and a
    /// deliberate freeze are different documents.
    #[test]
    fn a_non_finite_parameter_is_rejected_rather_than_becoming_a_freeze() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(Rate::from_scalar(bad), None, "{bad}");
            assert_eq!(TimeMap::from_scalars(0.0, 0.0, bad), None, "rate {bad}");
            assert_eq!(TimeMap::from_scalars(bad, 0.0, 1.0), None, "origin {bad}");
            assert_eq!(TimeMap::from_scalars(0.0, bad, 1.0), None, "source {bad}");
        }
        assert!(TimeMap::from_scalars(0.0, 0.0, 0.0).expect("zero is finite").is_freeze());
        let map = TimeMap::from_scalars(1.5, 0.25, 2.0).expect("finite");
        assert_eq!(map.timeline_origin(), RationalTime::new(3, 2));
        assert_eq!(map.source_origin(), RationalTime::new(1, 4));
    }

    /// The scalars people type come back as the ratio they meant.
    #[test]
    fn a_scalar_rate_becomes_the_ratio_a_person_meant() {
        assert_eq!(Rate::from_scalar(0.5), Some(Rate::new(1, 2)));
        assert_eq!(Rate::from_scalar(1.0 / 3.0), Some(Rate::new(1, 3)));
        assert_eq!(Rate::from_scalar(24.0 / 25.0), Some(Rate::new(24, 25)));
        assert_eq!(Rate::from_scalar(-1.0), Some(Rate::REVERSE));
        assert_eq!(Rate::from_scalar(0.0), Some(Rate::FREEZE));
        assert_eq!(Rate::from_scalar(1e300), Some(Rate::new(i64::MAX, 1)));
        assert_eq!(Rate::ONE.recip(), Some(Rate::ONE));
        assert_eq!(Rate::new(-2, 3).recip(), Some(Rate::new(-3, 2)));
        assert_eq!(Rate::FREEZE.recip(), None);
        assert_eq!(Rate::new(2, -4), Rate::new(-1, 2), "sign normalised, reduced");
        assert_eq!(Rate::new(3, 0), Rate::new(3, 1), "a zero denominator is taken as one");
        assert_eq!(Rate::new(i64::MIN, -1), Rate::new(i64::MAX, 1), "saturates rather than overflowing");
        assert_eq!(Rate::new(-1, 2).to_string(), "-1/2");
    }

    /// Mixed rates, the case a float loses first: 24 fps, 48 kHz and 90 kHz have no common rate any one of them can
    /// hold, and the map crosses all three without a remainder.
    #[test]
    fn the_map_crosses_mixed_clocks_without_a_remainder() {
        let map = TimeMap::new(RationalTime::new(90_000, 90_000), RationalTime::new(48_000, 48_000), Rate::ONE);
        for frame in [0_i64, 1, 24, 2_400, 86_400] {
            let timeline = RationalTime::new(90_000, 90_000).plus(RationalTime::new(frame, 24));
            let samples = map.source_at(timeline).minus(RationalTime::new(1, 1));
            assert_eq!(samples, RationalTime::new(frame * 2_000, 48_000), "frame {frame}");
        }
    }

    #[test]
    fn an_hour_of_stepping_through_the_map_does_not_drift() {
        let map = TimeMap::new(RationalTime::ZERO, RationalTime::ZERO, Rate::new(1, 3));
        let mut walked = RationalTime::ZERO;
        for frame in 0..(60 * 60 * 24) {
            walked = map.source_at(RationalTime::new(frame, 24));
        }
        assert_eq!(walked, RationalTime::new(60 * 60 * 24 - 1, 72));
    }

    /// A constant rate integrates to the constant-rate map, exactly and at every instant: the common case is not
    /// approximated by the integral, it is it.
    #[test]
    fn integrating_a_constant_rate_is_the_constant_rate_map() {
        for rate in [Rate::ONE, Rate::new(2, 1), Rate::new(1, 3), Rate::REVERSE] {
            let map = TimeMap::new(RationalTime::new(1, 1), RationalTime::new(5, 1), rate);
            for frame in [-48_i64, -1, 0, 1, 23, 24, 240] {
                let at = RationalTime::new(frame, 24);
                assert_eq!(
                    integrate(map.timeline_origin(), map.source_origin(), at, 24, |_| Some(rate)),
                    Some(map.source_at(at)),
                    "{rate} at frame {frame}"
                );
            }
        }
    }

    /// A rate that ramps is integrated from the anchor, not multiplied by absolute time, and the two disagree. Here
    /// rate(t) = 2t, whose integral from zero is t²; the midpoint sum is exact for a straight line.
    #[test]
    fn a_ramped_rate_is_integrated_rather_than_multiplied() {
        let curve = |t: RationalTime| Rate::from_scalar(2.0 * t.seconds());
        let integrated = |frame: i64| {
            integrate(RationalTime::ZERO, RationalTime::ZERO, RationalTime::new(frame, 24), 24, curve)
                .expect("a finite curve integrates")
        };
        assert_eq!(integrated(12), RationalTime::new(1, 4));
        assert_eq!(integrated(24), RationalTime::new(1, 1));

        let instantaneous = |frame: i64| {
            let t = RationalTime::new(frame, 24);
            t.scaled(Rate::from_scalar(2.0 * t.seconds()).expect("finite"))
        };
        assert_eq!(instantaneous(12), RationalTime::new(1, 2));
        assert_eq!(instantaneous(24), RationalTime::new(2, 1));
        assert_ne!(integrated(12), instantaneous(12));
        assert_ne!(integrated(24), instantaneous(24));
    }

    #[test]
    fn the_integral_runs_backwards_from_its_anchor_too() {
        let curve = |_: RationalTime| Some(Rate::new(1, 2));
        let anchor = RationalTime::new(24, 24);
        assert_eq!(
            integrate(anchor, RationalTime::new(10, 1), RationalTime::ZERO, 24, curve),
            Some(RationalTime::new(19, 2)),
            "half a second of source, taken off"
        );
        assert_eq!(integrate(anchor, RationalTime::new(10, 1), anchor, 24, curve), Some(RationalTime::new(10, 1)));
    }

    #[test]
    fn a_partial_step_is_integrated_rather_than_dropped() {
        let curve = |_: RationalTime| Some(Rate::new(2, 1));
        let at = RationalTime::new(3, 48);
        assert_eq!(
            integrate(RationalTime::ZERO, RationalTime::ZERO, at, 24, curve),
            Some(RationalTime::new(1, 8)),
            "3/48 s at double speed is 1/8 s of source"
        );
    }

    #[test]
    fn a_non_finite_sample_refuses_the_whole_integral() {
        let poisoned = |t: RationalTime| {
            if t > RationalTime::new(12, 24) { Rate::from_scalar(f64::NAN) } else { Some(Rate::ONE) }
        };
        assert_eq!(integrate(RationalTime::ZERO, RationalTime::ZERO, RationalTime::new(24, 24), 24, poisoned), None);
    }

    #[test]
    fn the_integral_refuses_rather_than_running_unboundedly() {
        let steps = INTEGRATION_LIMIT as i64;
        let curve = |_: RationalTime| Some(Rate::ONE);
        assert!(integrate(RationalTime::ZERO, RationalTime::ZERO, RationalTime::new(steps, 24), 24, curve).is_some());
        assert_eq!(
            integrate(RationalTime::ZERO, RationalTime::ZERO, RationalTime::new(steps + 1, 24), 24, curve),
            None,
            "past the limit is a refusal, not a wrong instant"
        );
        assert_eq!(
            integrate(RationalTime::ZERO, RationalTime::ZERO, RationalTime::new(i64::MAX, 1), i64::MAX, curve),
            None,
            "a span no count of steps could cover is refused before any step is taken"
        );
    }
}
