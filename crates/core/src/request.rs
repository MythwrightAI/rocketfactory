//! How content is asked for: [`Request`].
//!
//! [`RegionRequest`] is ported from Argo's `argo-raster` (`field.rs`), Copyright (c) 2026 The Argo Contributors, MIT
//! OR Apache-2.0. [`IntervalRequest`] is new.
//!
//! Argo kept each request in its own engine, so the core would not be 2D-shaped. rocketfactory's spec puts the
//! requests in core, because a scheduler, a cache and an agent weigh every engine's work in the same terms. There are
//! two shapes, and an engine asks in one of them: a **region** of the canvas at a scale (raster, vector, text), or an
//! **interval** of time at a rate (audio, media, a timeline). Each is a cache key: its content hash is what was
//! asked, so a thumbnail never answers for a full-size frame, nor a draft scrub for an export.

use crate::hash::{ContentHasher, HashContent};
use crate::rect::Rect;
use crate::time::{FrameRate, Quality, Span};
use std::fmt;

/// What is asked of an engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    /// A region of the canvas, at a scale.
    Region(RegionRequest),
    /// An interval of time, at a rate.
    Interval(IntervalRequest),
}

impl Request {
    /// How much effort the answer should take.
    #[must_use]
    pub const fn quality(&self) -> Quality {
        match self {
            Self::Region(r) => r.quality,
            Self::Interval(r) => r.quality,
        }
    }
}

impl HashContent for Request {
    fn hash_content(&self, hasher: &mut ContentHasher) {
        match self {
            Self::Region(r) => hasher.value(r),
            Self::Interval(r) => hasher.value(r),
        };
    }
}

/// Why a request cannot be made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RequestError {
    /// A scale that is not a finite number above zero.
    Scale(f64),
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scale(scale) => write!(f, "A request's scale must be a finite number above zero, not {scale}."),
        }
    }
}

impl std::error::Error for RequestError {}

/// A region of the canvas, at a scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionRequest {
    region: Rect,
    scale: f64,
    shift: (i32, i32),
    /// How much effort the answer should take.
    pub quality: Quality,
}

impl RegionRequest {
    /// `region` at its own size, at [`Quality::Interactive`].
    #[must_use]
    pub const fn native(region: Rect) -> Self {
        Self { region, scale: 1.0, shift: (0, 0), quality: Quality::Interactive }
    }

    /// `region` at `scale` output pixels a canvas unit (a viewport passes its zoom), at [`Quality::Interactive`].
    ///
    /// # Errors
    ///
    /// [`RequestError::Scale`] for a scale that is not finite or not above zero: refused here, once, rather than
    /// becoming a NaN size downstream.
    pub fn new(region: Rect, scale: f64) -> Result<Self, RequestError> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(RequestError::Scale(scale));
        }
        Ok(Self { scale, ..Self::native(region) })
    }

    /// The same request for a window of its output: `shift` is where the output buffer's origin sits inside the
    /// region's own pixel mapping.
    ///
    /// `(0, 0)`, the usual case, means the buffer covers the region from its top-left. A band renderer filling output
    /// rows 300 onwards passes `(0, 300)` and a shorter buffer, and every engine maps canvas to pixels **from the
    /// region's origin, then subtracts this**. Subpixel phase so depends only on the region, and a windowed render is
    /// bit-identical to the same rows of a whole one; a translated region would not be.
    #[must_use]
    pub const fn shifted(self, shift: (i32, i32)) -> Self {
        Self { shift, ..self }
    }

    /// The same request at `quality`.
    #[must_use]
    pub const fn at(self, quality: Quality) -> Self {
        Self { quality, ..self }
    }

    /// The region of the canvas asked for, in canvas units.
    #[must_use]
    pub const fn region(&self) -> Rect {
        self.region
    }

    /// Output pixels a canvas unit; 1.0 is native. Always finite and above zero.
    #[must_use]
    pub const fn scale(&self) -> f64 {
        self.scale
    }

    /// The output window's origin inside the region's pixel mapping.
    #[must_use]
    pub const fn shift(&self) -> (i32, i32) {
        self.shift
    }

    /// The size of the whole output, in pixels: the region's size times the scale, rounded. Each side is at most
    /// `u32::MAX`; an engine holds the product to its own limits before it allocates anything.
    #[must_use]
    pub fn output_size(&self) -> (u32, u32) {
        let side = |units: u32| (f64::from(units) * self.scale).round().min(f64::from(u32::MAX)) as u32;
        (side(self.region.width()), side(self.region.height()))
    }

    /// The pixels of the whole output: [`Self::output_size`], multiplied in 64 bits.
    #[must_use]
    pub fn output_pixels(&self) -> u64 {
        let (w, h) = self.output_size();
        u64::from(w) * u64::from(h)
    }
}

impl HashContent for RegionRequest {
    fn hash_content(&self, hasher: &mut ContentHasher) {
        hasher.tag("request.region").value(&self.region).f64(self.scale).i32(self.shift.0).i32(self.shift.1);
        hasher.str(self.quality.name());
    }
}

/// An interval of time, at a rate: the samples or frames of a source whose instants fall in a half-open span.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IntervalRequest {
    /// The interval, half-open.
    pub span: Span,
    /// Samples or frames a second: 48000 for audio, 24000/1001 for a film's frames.
    pub rate: FrameRate,
    /// How much effort the answer should take.
    pub quality: Quality,
}

impl IntervalRequest {
    /// `span` at `rate`, at [`Quality::Interactive`].
    #[must_use]
    pub const fn new(span: Span, rate: FrameRate) -> Self {
        Self { span, rate, quality: Quality::Interactive }
    }

    /// The same request at `quality`.
    #[must_use]
    pub const fn at(self, quality: Quality) -> Self {
        Self { quality, ..self }
    }

    /// The index of the first sample at or after the span's start: sample `k` is at `k / rate` seconds.
    #[must_use]
    pub fn first(&self) -> i64 {
        clamp(ceil_index(self.span.start, self.rate))
    }

    /// How many samples fall inside the span, exactly: those at or after its start and before its end. Two requests
    /// whose spans share an edge count the sample on it once, in the later one.
    #[must_use]
    pub fn count(&self) -> u64 {
        let n = ceil_index(self.span.end, self.rate) - ceil_index(self.span.start, self.rate);
        u64::try_from(n.max(0)).unwrap_or(u64::MAX)
    }
}

/// `⌈at × rate⌉`: the index of the first sample at or after `at`, in `i128`.
fn ceil_index(at: crate::time::RationalTime, rate: FrameRate) -> i128 {
    let at = at.reduced();
    let numerator = at.value() as i128 * rate.num() as i128;
    let denominator = at.rate() as i128 * rate.den() as i128;
    let floor = numerator.div_euclid(denominator);
    if numerator.rem_euclid(denominator) == 0 { floor } else { floor + 1 }
}

fn clamp(value: i128) -> i64 {
    i64::try_from(value).unwrap_or(if value < 0 { i64::MIN } else { i64::MAX })
}

impl HashContent for IntervalRequest {
    fn hash_content(&self, hasher: &mut ContentHasher) {
        hasher.tag("request.interval").value(&self.span).i64(self.rate.num()).i64(self.rate.den());
        hasher.str(self.quality.name());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::RationalTime;

    #[test]
    fn a_region_request_refuses_a_scale_that_is_not_a_size() {
        let region = Rect::new(0, 0, 100, 50);
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(RegionRequest::new(region, bad), Err(RequestError::Scale(_))), "{bad}");
        }
        assert_eq!(
            RegionRequest::new(region, -1.0).unwrap_err().to_string(),
            "A request's scale must be a finite number above zero, not -1."
        );
        let half = RegionRequest::new(region, 0.5).expect("a scale");
        assert_eq!((half.region(), half.scale(), half.shift()), (region, 0.5, (0, 0)));
        assert_eq!(half.output_size(), (50, 25));
        assert_eq!(half.output_pixels(), 1_250);
        assert_eq!(RegionRequest::native(region).output_size(), (100, 50));
    }

    #[test]
    fn an_output_too_large_to_count_is_held_to_u32_sides() {
        let widest = Rect::new(i32::MIN, 0, i32::MAX, 1);
        let request = RegionRequest::new(widest, 1e300).expect("finite");
        assert_eq!(request.output_size(), (u32::MAX, u32::MAX));
        assert_eq!(request.output_pixels(), u64::from(u32::MAX) * u64::from(u32::MAX));
    }

    /// The cache key: everything asked is in it, so a thumbnail never answers for a full frame, a draft for an export,
    /// nor one band for another.
    #[test]
    fn every_part_of_a_request_is_in_its_hash() {
        let base = RegionRequest::native(Rect::new(0, 0, 64, 64));
        let variants = [
            base,
            RegionRequest::new(Rect::new(0, 0, 64, 64), 0.5).expect("a scale"),
            RegionRequest::native(Rect::new(0, 0, 64, 65)),
            base.shifted((0, 32)),
            base.at(Quality::Final),
        ];
        let hashes: Vec<_> = variants.iter().map(HashContent::content_hash).collect();
        for (i, a) in hashes.iter().enumerate() {
            for b in &hashes[i + 1..] {
                assert_ne!(a, b);
            }
        }
        let span = Span::new(RationalTime::ZERO, RationalTime::new(1, 1));
        let audio = IntervalRequest::new(span, FrameRate::integer(48_000));
        assert_ne!(audio.content_hash(), audio.at(Quality::Draft).content_hash());
        assert_ne!(audio.content_hash(), IntervalRequest::new(span, FrameRate::integer(44_100)).content_hash());
        assert_eq!(Request::Interval(audio).content_hash(), audio.content_hash());
        assert_eq!(Request::Region(base.at(Quality::Draft)).quality(), Quality::Draft);
        assert_eq!(Request::Interval(audio).quality(), Quality::Interactive);
    }

    /// Half-open: a sample on the start is in, one on the end is not, and abutting requests share no sample.
    #[test]
    fn an_interval_counts_its_samples_exactly() {
        let second = Span::new(RationalTime::ZERO, RationalTime::new(1, 1));
        let audio = IntervalRequest::new(second, FrameRate::integer(48_000));
        assert_eq!((audio.first(), audio.count()), (0, 48_000));

        let film = FrameRate::NTSC_FILM;
        let hour = IntervalRequest::new(Span::new(RationalTime::ZERO, film.frame_time(86_400)), film);
        assert_eq!(hour.count(), 86_400, "86,400 frames of 23.976, exactly: none lost or gained to rounding");

        let a = IntervalRequest::new(
            Span::new(RationalTime::new(1, 100), RationalTime::new(1, 10)),
            FrameRate::integer(24),
        );
        let b =
            IntervalRequest::new(Span::new(RationalTime::new(1, 10), RationalTime::new(1, 2)), FrameRate::integer(24));
        assert_eq!((a.first(), a.count()), (1, 2), "frames 1 and 2 are at 1/24 and 2/24 s");
        assert_eq!((b.first(), b.count()), (3, 9), "frames 3 to 11");

        let before_zero =
            IntervalRequest::new(Span::new(RationalTime::new(-1, 1), RationalTime::ZERO), FrameRate::integer(24));
        assert_eq!((before_zero.first(), before_zero.count()), (-24, 24));
        let backwards =
            IntervalRequest::new(Span::new(RationalTime::new(1, 1), RationalTime::ZERO), FrameRate::integer(24));
        assert_eq!(backwards.count(), 0, "a span written backwards holds nothing");
    }
}
