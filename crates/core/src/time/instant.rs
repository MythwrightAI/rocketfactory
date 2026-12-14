//! Instants, picture rates and half-open spans.
//!
//! Ported from Argo's `argo-core` (`time.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.

use super::{clamp_i64, div_round_i128, reduce};
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

/// An exact instant: `value` ticks at `rate` ticks a second.
///
/// Two instants are equal when they name the same moment, not when they are written the same way: frame 12 at
/// 24 fps *is* frame 6 at 12 fps. Comparison and hashing both go through the reduced fraction so that holds; a cache
/// keyed on time would otherwise miss depending on which rate the caller phrased its question in.
///
/// The rate is never zero: [`RationalTime::new`] corrects it, and the fields are reached only through it.
#[derive(Clone, Copy, Debug)]
pub struct RationalTime {
    value: i64,
    rate: i64,
}

impl RationalTime {
    /// The instant zero.
    pub const ZERO: Self = Self { value: 0, rate: 1 };

    /// `value` ticks at `rate` ticks a second.
    ///
    /// A rate of zero is meaningless and would divide by it everywhere downstream, so it is corrected to 1 rather
    /// than panicking: an editor that dies because a document declared 0 fps is worse than one that reads it as
    /// seconds.
    #[must_use]
    pub const fn new(value: i64, rate: i64) -> Self {
        Self { value, rate: if rate == 0 { 1 } else { rate } }
    }

    /// Frame `frame` of a `rate`-per-second timeline.
    #[must_use]
    pub const fn frames(frame: i64, rate: i64) -> Self {
        Self::new(frame, rate)
    }

    /// The ticks, as written.
    #[must_use]
    pub const fn value(&self) -> i64 {
        self.value
    }

    /// Ticks a second, as written; never zero.
    #[must_use]
    pub const fn rate(&self) -> i64 {
        self.rate
    }

    /// Seconds as a float, for a label. Never for arithmetic.
    #[must_use]
    pub fn seconds(&self) -> f64 {
        self.value as f64 / self.rate as f64
    }

    /// The same instant in lowest terms, with a positive rate: the canonical form equality and hashing are defined
    /// on. An instant whose reduced form no `i64` holds (`i64::MIN` ticks at a negative rate) saturates.
    #[must_use]
    pub const fn reduced(&self) -> Self {
        let (value, rate) = reduce(self.value as i128, self.rate as i128);
        Self { value, rate }
    }

    /// This instant as a frame number at `rate`, to the nearest frame; 0 at a rate of zero.
    ///
    /// Rounding rather than truncating, because a playhead that lands a hair before a frame boundary means that
    /// frame, not the one before it. Half a frame rounds away from zero, so it is symmetric about zero.
    #[must_use]
    pub fn frames_at(&self, rate: i64) -> i64 {
        if rate == 0 {
            return 0;
        }
        div_round_i128(self.value as i128 * rate as i128, self.rate as i128).map_or(0, clamp_i64)
    }

    /// The same instant expressed at `rate`, to the nearest tick.
    #[must_use]
    pub fn rescale(&self, rate: i64) -> Self {
        Self::new(self.frames_at(rate), rate)
    }

    /// `frames` further along, at this instant's own rate, saturating.
    #[must_use]
    pub const fn stepped(&self, frames: i64) -> Self {
        Self { value: self.value.saturating_add(frames), rate: self.rate }
    }

    /// Held within `[low, high]`, comparing exactly across rates.
    #[must_use]
    pub fn clamp(&self, low: Self, high: Self) -> Self {
        if *self < low {
            low
        } else if *self > high {
            high
        } else {
            *self
        }
    }

    /// `self + other`, exactly; saturating only where the exact answer fits no `i64`.
    #[must_use]
    pub const fn plus(&self, other: Self) -> Self {
        let (a, b) = (self.reduced(), other.reduced());
        Self::from_i128(
            a.value as i128 * b.rate as i128 + b.value as i128 * a.rate as i128,
            a.rate as i128 * b.rate as i128,
        )
    }

    /// `self - other`, exactly; saturating only where the exact answer fits no `i64`.
    #[must_use]
    pub const fn minus(&self, other: Self) -> Self {
        let (a, b) = (self.reduced(), other.reduced());
        Self::from_i128(
            a.value as i128 * b.rate as i128 - b.value as i128 * a.rate as i128,
            a.rate as i128 * b.rate as i128,
        )
    }

    /// `value / rate` in lowest terms, saturated into `i64`.
    pub(super) const fn from_i128(value: i128, rate: i128) -> Self {
        let (value, rate) = reduce(value, rate);
        Self { value, rate }
    }

    /// `numerator / denominator` in lowest terms, or `None` where it does not fit an `i64` or the denominator is not
    /// positive.
    ///
    /// Reduction happens in `i128` *before* the fit is judged, because the unreduced pair routinely runs far past
    /// `i64` where the instant it names is ordinary: frame 5 at 24 fps with 8 samples names `28800/138240`.
    pub(super) fn exact(numerator: i128, denominator: i128) -> Option<Self> {
        if denominator <= 0 {
            return None;
        }
        let divisor = super::gcd_u128(numerator.unsigned_abs(), denominator.unsigned_abs()).max(1) as i128;
        let value = i64::try_from(numerator / divisor).ok()?;
        let rate = i64::try_from(denominator / divisor).ok()?;
        Some(Self { value, rate })
    }
}

impl Default for RationalTime {
    fn default() -> Self {
        Self::ZERO
    }
}

impl PartialEq for RationalTime {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for RationalTime {}

impl PartialOrd for RationalTime {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RationalTime {
    fn cmp(&self, other: &Self) -> Ordering {
        // Cross-multiplied in `i128` over positive rates, so an hour at 96,000 ticks a second compares exactly
        // rather than overflowing into the wrong answer.
        let (a, b) = (self.reduced(), other.reduced());
        (a.value as i128 * b.rate as i128).cmp(&(b.value as i128 * a.rate as i128))
    }
}

impl Hash for RationalTime {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let reduced = self.reduced();
        reduced.value.hash(state);
        reduced.rate.hash(state);
    }
}

impl fmt::Display for RationalTime {
    /// `value/rate` in lowest terms: `1/2`, `-7/768`, `5/1`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reduced = self.reduced();
        write!(f, "{}/{}", reduced.value, reduced.rate)
    }
}

/// An exact picture rate: `num` frames every `den` seconds, in lowest terms.
///
/// Separate from [`RationalTime`] because a rate and an instant are different kinds of number. An integer cannot say
/// 23.976: the real rate is 24000/1001, and every attempt to write it as a float or round it to 24 either drifts over
/// a sequence or lies about which frame a timecode names. A fraction says it exactly and costs two integers.
///
/// Held in lowest terms with a positive denominator, so two rates that mean the same speed are the same value: 24/1
/// and 48/2 are equal and hash alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameRate {
    num: i64,
    den: i64,
}

impl FrameRate {
    /// 24000/1001, "23.976", the rate an integer field cannot hold. Already in lowest terms: 1001 is 7 × 11 × 13 and
    /// 24000 has none of those factors.
    pub const NTSC_FILM: Self = Self { num: 24000, den: 1001 };

    /// `num` frames every `den` seconds, reduced.
    ///
    /// A nonsense rate (zero or negative frames, or zero seconds) is corrected to 24 fps rather than panicking, on
    /// [`RationalTime::new`]'s reasoning: an editor that dies on a document that declared 0 fps is worse than one
    /// that opens it at a sane rate.
    #[must_use]
    pub const fn new(num: i64, den: i64) -> Self {
        if den == 0 || num == 0 || (num < 0) != (den < 0) {
            return Self::DEFAULT;
        }
        let (num, den) = reduce(num as i128, den as i128);
        Self { num, den }
    }

    /// A whole number of frames a second.
    #[must_use]
    pub const fn integer(fps: i64) -> Self {
        Self::new(fps, 1)
    }

    /// Frames, in lowest terms.
    #[must_use]
    pub const fn num(&self) -> i64 {
        self.num
    }

    /// Seconds, in lowest terms; always positive.
    #[must_use]
    pub const fn den(&self) -> i64 {
        self.den
    }

    /// Whether this rate is a whole number of frames a second.
    #[must_use]
    pub const fn is_integral(&self) -> bool {
        self.den == 1
    }

    /// The nearest whole frames a second: 24 for 24000/1001. For display only; rounding 23.976 to 24 in arithmetic is
    /// the error this type exists to stop.
    #[must_use]
    pub fn rounded(&self) -> i64 {
        div_round_i128(self.num as i128, self.den as i128).map_or(0, clamp_i64)
    }

    /// Frames a second as a float, for a label. Never for arithmetic.
    #[must_use]
    pub fn fps(&self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// When frame `frame` starts, exactly.
    ///
    /// `frame` frames at `num/den` frames a second is `frame × den / num` seconds, which is `frame × den` ticks of a
    /// `num`-per-second clock: exact in integers, with no float. At an integral rate it is
    /// `RationalTime::frames(frame, fps)` unchanged.
    #[must_use]
    pub const fn frame_time(&self, frame: i64) -> RationalTime {
        RationalTime::new(frame.saturating_mul(self.den), self.num)
    }

    /// Which frame `time` falls on, to the nearest frame: the inverse of [`FrameRate::frame_time`], rounding rather
    /// than truncating for the reason [`RationalTime::frames_at`] does.
    #[must_use]
    pub fn frame_at(&self, time: RationalTime) -> i64 {
        // `time.value / time.rate` seconds is `time.value × num / (time.rate × den)` frames, cross-multiplied in
        // `i128` so an hour at 24,000 ticks a second divides exactly.
        div_round_i128(time.value as i128 * self.num as i128, time.rate as i128 * self.den as i128).map_or(0, clamp_i64)
    }

    /// The duration of one frame.
    #[must_use]
    pub const fn interval(&self) -> RationalTime {
        RationalTime::new(self.den, self.num)
    }

    const DEFAULT: Self = Self { num: 24, den: 1 };
}

impl Default for FrameRate {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for FrameRate {
    /// `24` for a whole rate, `24000/1001` for one that is not; never `23.976`, because a reader who copies that
    /// number back in has lost the rate.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_integral() { write!(f, "{}", self.num) } else { write!(f, "{}/{}", self.num, self.den) }
    }
}

/// A half-open interval of time: `[start, end)`.
///
/// Half-open everywhere, without exception, because the alternative is a boundary convention per consumer and then a
/// frame rendered twice where two clips meet, or not at all. The start is sampled, the end is not, and two spans that
/// share an edge tile the timeline exactly once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    /// The first instant inside.
    pub start: RationalTime,
    /// The first instant past the end.
    pub end: RationalTime,
}

impl Span {
    /// `[start, end)`, as given.
    #[must_use]
    pub const fn new(start: RationalTime, end: RationalTime) -> Self {
        Self { start, end }
    }

    /// The two instants as a span, lowest first.
    ///
    /// What a reversed mapping needs: running a source backwards swaps which end of the source the clip begins on,
    /// and does *not* turn the span it occupies inside out. A decoder reads forwards whichever way the clip plays.
    #[must_use]
    pub fn ordered(a: RationalTime, b: RationalTime) -> Self {
        if a <= b { Self::new(a, b) } else { Self::new(b, a) }
    }

    /// Nothing is inside. `start == end` is empty rather than one instant long: that is what half-open means.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    /// Start included, end excluded.
    #[must_use]
    pub fn contains(&self, at: RationalTime) -> bool {
        at >= self.start && at < self.end
    }

    /// `end - start`; negative for a span written backwards.
    #[must_use]
    pub const fn duration(&self) -> RationalTime {
        self.end.minus(self.start)
    }

    /// The overlap, or `None` where they do not meet. Two spans that merely touch, one's end the other's start, do
    /// not overlap, which is the whole point of the convention.
    #[must_use]
    pub fn intersect(&self, other: Self) -> Option<Self> {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        (end > start).then_some(Self::new(start, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::hash_map::DefaultHasher;

    fn hash_of(time: RationalTime) -> u64 {
        let mut hasher = DefaultHasher::new();
        time.hash(&mut hasher);
        hasher.finish()
    }

    /// The whole reason for a rational: the same moment written two ways is the same moment.
    #[test]
    fn the_same_instant_is_equal_however_it_is_written() {
        let quarter_second = [RationalTime::frames(6, 24), RationalTime::frames(3, 12), RationalTime::frames(12, 48)];
        for time in quarter_second {
            assert_eq!(time, quarter_second[0], "{time:?}");
            assert_eq!(hash_of(time), hash_of(quarter_second[0]), "hash disagrees: {time:?}");
        }
        assert_eq!(RationalTime::new(1, -2), RationalTime::new(-1, 2));
        assert_eq!(hash_of(RationalTime::new(1, -2)), hash_of(RationalTime::new(-1, 2)));
    }

    #[test]
    fn instants_order_across_rates() {
        assert!(RationalTime::frames(1, 24) < RationalTime::frames(1, 12));
        assert!(RationalTime::frames(25, 24) > RationalTime::frames(1, 1));
        assert!(RationalTime::frames(-1, 24) < RationalTime::ZERO);
        assert!(RationalTime::new(i64::MIN, 1) < RationalTime::new(i64::MAX, 1));
        assert!(RationalTime::new(i64::MAX, 1) > RationalTime::new(i64::MAX, 2));
    }

    /// 23.976 is 24000/1001 and cannot be an integer frame rate. Holding a long sequence at that rate without
    /// drifting is the reason floats were refused.
    #[test]
    fn a_drop_frame_rate_stays_exact_over_an_hour() {
        let rate = 24000;
        let hour = RationalTime::new(1001 * 60 * 60 * 24, rate);
        assert!((hour.seconds() - 3603.6).abs() < 1e-9);
        let mut walked = RationalTime::new(0, rate);
        for _ in 0..(60 * 60 * 24) {
            walked = walked.stepped(1001);
        }
        assert_eq!(walked, hour);
    }

    #[test]
    fn frames_at_rounds_to_the_nearest_frame() {
        assert_eq!(RationalTime::new(601, 4800).frames_at(24), 3);
        assert_eq!(RationalTime::new(799, 4800).frames_at(24), 4);
        assert_eq!(RationalTime::new(-601, 4800).frames_at(24), -3);
        assert_eq!(RationalTime::new(5, 1).frames_at(0), 0);
        assert_eq!(RationalTime::new(1, 2).rescale(48), RationalTime::new(24, 48));
    }

    /// A count of frames no `i64` holds saturates rather than wrapping into a frame on the other side of zero.
    #[test]
    fn frames_at_saturates_rather_than_wrapping() {
        assert_eq!(RationalTime::new(i64::MAX, 1).frames_at(1_000), i64::MAX);
        assert_eq!(RationalTime::new(i64::MIN, 1).frames_at(1_000), i64::MIN);
        assert_eq!(RationalTime::new(i64::MAX, 1).stepped(1).value(), i64::MAX);
    }

    #[test]
    fn a_zero_rate_is_corrected_rather_than_dividing_by_it() {
        let time = RationalTime::new(5, 0);
        assert_eq!(time.rate(), 1);
        assert_eq!(time.seconds(), 5.0);
    }

    #[test]
    fn arithmetic_is_exact_across_rates() {
        assert_eq!(RationalTime::new(1, 24).plus(RationalTime::new(1, 48_000)), RationalTime::new(2_001, 48_000));
        assert_eq!(RationalTime::new(1, 3).minus(RationalTime::new(1, 2)), RationalTime::new(-1, 6));
        assert_eq!(RationalTime::new(3, 4).to_string(), "3/4");
        assert_eq!(RationalTime::new(6, -8).to_string(), "-3/4");
    }

    /// The rate an integer field cannot hold. If this ever reads 24, every timecode a 23.976 sequence shows is wrong
    /// by a frame a thousand.
    #[test]
    fn the_ntsc_film_rate_is_exact_and_is_not_twenty_four() {
        let rate = FrameRate::NTSC_FILM;
        assert_eq!((rate.num(), rate.den()), (24000, 1001));
        assert!(!rate.is_integral());
        assert_ne!(rate, FrameRate::integer(24));
        assert_eq!(rate.rounded(), 24);
        assert!((rate.fps() - 23.976_023_976).abs() < 1e-9);
        assert_eq!(rate.to_string(), "24000/1001");
        assert_eq!(FrameRate::integer(24).to_string(), "24");
        assert_eq!(rate.interval(), RationalTime::new(1001, 24000));
    }

    /// A rate is a speed, not a spelling: 48 frames every 2 seconds is 24 fps.
    #[test]
    fn a_rate_is_held_in_lowest_terms() {
        assert_eq!(FrameRate::new(48, 2), FrameRate::integer(24));
        assert_eq!(FrameRate::new(-24, -1), FrameRate::integer(24));
        assert_eq!(FrameRate::new(24, 1).num(), 24);
        assert_eq!(FrameRate::new(24, 0), FrameRate::default());
        assert_eq!(FrameRate::new(0, 1), FrameRate::default());
        assert_eq!(FrameRate::new(-24, 1), FrameRate::default());
        assert_eq!(FrameRate::new(24, -1), FrameRate::default());
        assert_eq!(FrameRate::new(i64::MIN, -1), FrameRate::integer(i64::MAX));
    }

    /// An hour of 23.976 lands on the second it should, and every frame index survives the trip.
    #[test]
    fn ntsc_frames_and_instants_invert_exactly_over_an_hour() {
        let rate = FrameRate::NTSC_FILM;
        let hour = 24 * 60 * 60;
        let at_hour = rate.frame_time(hour);
        assert_eq!(at_hour, RationalTime::new(hour * 1001, 24000));
        assert!((at_hour.seconds() - 3603.6).abs() < 1e-9);
        for frame in [0, 1, 2, 999, 1000, 44_045, hour] {
            let time = rate.frame_time(frame);
            assert_eq!(rate.frame_at(time), frame, "frame {frame} did not invert");
            let just_past = RationalTime::new(time.value() * 2 + 1, time.rate() * 2);
            assert_eq!(rate.frame_at(just_past), frame, "a hair past frame {frame} should still read as it");
        }
    }

    /// The exact rate agrees with the integer one wherever the integer one was right.
    #[test]
    fn an_integral_rate_matches_the_frame_grid_it_replaces() {
        let rate = FrameRate::integer(24);
        for frame in -5..200 {
            assert_eq!(rate.frame_time(frame), RationalTime::frames(frame, 24));
            assert_eq!(rate.frame_at(RationalTime::frames(frame, 24)), frame);
        }
        assert_eq!(rate.frame_at(RationalTime::frames(6, 12)), 12);
    }

    #[test]
    fn frames_before_zero_round_the_same_way() {
        let rate = FrameRate::NTSC_FILM;
        assert_eq!(rate.frame_at(rate.frame_time(-3)), -3);
        assert_eq!(rate.frame_at(RationalTime::ZERO), 0);
    }

    #[test]
    fn clamping_compares_across_rates() {
        let low = RationalTime::frames(0, 24);
        let high = RationalTime::frames(48, 24);
        assert_eq!(RationalTime::frames(-5, 12).clamp(low, high), low);
        assert_eq!(RationalTime::frames(100, 12).clamp(low, high), high);
        let inside = RationalTime::frames(12, 12);
        assert_eq!(inside.clamp(low, high), inside);
    }

    #[test]
    fn a_span_is_half_open_at_both_ends() {
        let span = Span::new(RationalTime::frames(24, 24), RationalTime::frames(48, 24));
        assert!(span.contains(RationalTime::frames(24, 24)), "the start is in");
        assert!(!span.contains(RationalTime::frames(48, 24)), "the end is out");
        assert!(span.contains(RationalTime::frames(47, 24)), "one tick before the end is in");
        assert!(span.contains(RationalTime::new(95_999, 48_000)), "one 48 kHz sample before the end is in");
        assert!(!span.contains(RationalTime::new(2, 1)));

        // Touching spans tile exactly once: the shared edge belongs to the later one.
        let next = Span::new(RationalTime::frames(48, 24), RationalTime::frames(72, 24));
        assert_eq!(span.intersect(next), None, "abutting spans do not overlap");
        assert!(next.contains(RationalTime::frames(48, 24)));
        assert!(Span::new(RationalTime::ZERO, RationalTime::ZERO).is_empty());

        let overlap = Span::new(RationalTime::frames(36, 24), RationalTime::frames(60, 24));
        assert_eq!(span.intersect(overlap), Some(Span::new(RationalTime::new(3, 2), RationalTime::new(2, 1))));
        assert_eq!(span.duration(), RationalTime::new(1, 1));
        assert_eq!(Span::ordered(span.end, span.start), span);
    }
}
