//! What an engine is handed and hands back: [`Value`].
//!
//! Ported from Argo's `argo-core` (`value.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.
//!
//! Two halves of different natures. Immediates are a finite, stable set (nobody invents a new kind of number), so
//! they are an enum and matched exhaustively. Content is where new engines arrive, so it stays open behind a trait
//! object, and this crate never names a concrete kind of content. Argo's graph stays Argo's: engines take values,
//! not the graph (docs/spec.md, What Argo gives).

use crate::colour::Rgba;
use crate::curve::Curve;
use crate::hash::{ContentHash, ContentHasher, HashContent};
use crate::rect::Rect;
use crate::time::RationalTime;
use std::any::Any;
use std::fmt;
use std::sync::Arc;

/// The kind of a value, as a stable, namespaced name (`core.scalar`, `raster.layer`), so a handle's ports are
/// checked when they are joined rather than when they are run.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct ValueTypeId(pub &'static str);

impl ValueTypeId {
    /// A number: [`Value::Scalar`].
    pub const SCALAR: Self = Self("core.scalar");
    /// A colour: [`Value::Colour`].
    pub const COLOUR: Self = Self("core.colour");
    /// A truth: [`Value::Bool`].
    pub const BOOL: Self = Self("core.bool");
    /// Text: [`Value::Text`].
    pub const TEXT: Self = Self("core.text");
    /// A region: [`Value::Rect`].
    pub const RECT: Self = Self("core.rect");
    /// An instant: [`Value::Time`].
    pub const TIME: Self = Self("core.time");
    /// A curve: [`Value::Curve`].
    pub const CURVE: Self = Self("core.curve");
}

/// A description of content not yet computed.
///
/// Deliberately small: its kind, its identity, and a way to reach the concrete type. **How content is asked for is
/// not part of it.** A raster engine asks by region and scale, audio by span and sample rate, so each engine
/// defines its own trait over this one and its own [`Request`](crate::Request) shape; a consumer downcasts to the
/// engine's type it understands and asks in that engine's terms.
pub trait Deferred: Send + Sync {
    /// The kind of content this is.
    fn value_type(&self) -> ValueTypeId;

    /// Its identity: equal hashes must mean interchangeable content. Consulted on every evaluation, so it should be
    /// cheap: an implementation hashes what describes the content (its inputs' hashes and its parameters), never the
    /// pixels.
    fn content_hash(&self) -> ContentHash;

    /// The concrete type, to downcast to. Always `fn as_any(&self) -> &dyn Any { self }`.
    fn as_any(&self) -> &dyn Any;
}

/// A value an engine is handed or hands back.
#[derive(Clone)]
pub enum Value {
    /// A number.
    Scalar(f64),
    /// A linear, straight-alpha colour.
    Colour(Rgba),
    /// A truth.
    Bool(bool),
    /// Text.
    Text(Arc<str>),
    /// A region of the canvas. One idea, not four scalars: an artboard's extent, a crop, a selection's bound.
    Rect(Rect),
    /// An instant.
    Time(RationalTime),
    /// A curve's points.
    Curve(Curve),
    /// Content not yet computed.
    Deferred(Arc<dyn Deferred>),
}

/// By hand, because `Deferred` has no `Debug`, and should not: it describes work, perhaps a whole layer stack, and
/// printing it would recurse through the document. Its kind and hash identify it, and those are shown.
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scalar(v) => write!(f, "{v:?}"),
            Self::Colour(c) => write!(f, "rgba({:?}, {:?}, {:?}, {:?})", c.r, c.g, c.b, c.a),
            Self::Bool(v) => write!(f, "{v}"),
            Self::Text(t) => write!(f, "{t:?}"),
            Self::Rect(r) => write!(f, "rect({}, {}, {}, {})", r.x0, r.y0, r.x1, r.y1),
            Self::Time(t) => write!(f, "time({t})"),
            Self::Curve(c) => write!(f, "curve({:?})", c.points()),
            Self::Deferred(d) => write!(f, "{}@{}", d.value_type().0, d.content_hash()),
        }
    }
}

impl Value {
    /// The kind of this value.
    #[must_use]
    pub fn value_type(&self) -> ValueTypeId {
        match self {
            Self::Scalar(_) => ValueTypeId::SCALAR,
            Self::Colour(_) => ValueTypeId::COLOUR,
            Self::Bool(_) => ValueTypeId::BOOL,
            Self::Text(_) => ValueTypeId::TEXT,
            Self::Rect(_) => ValueTypeId::RECT,
            Self::Time(_) => ValueTypeId::TIME,
            Self::Curve(_) => ValueTypeId::CURVE,
            Self::Deferred(d) => d.value_type(),
        }
    }

    /// The content as concrete type `T`, or `None` where it is something else or not content at all. A mismatch
    /// means two handles were joined that the check of their ports should have refused: a bug, not a case.
    #[must_use]
    pub fn expect<T: 'static>(&self) -> Option<&T> {
        match self {
            Self::Deferred(d) => d.as_any().downcast_ref::<T>(),
            _ => None,
        }
    }

    /// The number, if this is one.
    #[must_use]
    pub const fn as_scalar(&self) -> Option<f64> {
        if let Self::Scalar(v) = self { Some(*v) } else { None }
    }

    /// The colour, if this is one.
    #[must_use]
    pub const fn as_colour(&self) -> Option<Rgba> {
        if let Self::Colour(c) = self { Some(*c) } else { None }
    }

    /// The truth, if this is one.
    #[must_use]
    pub const fn as_bool(&self) -> Option<bool> {
        if let Self::Bool(v) = self { Some(*v) } else { None }
    }

    /// The text, if this is text.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        if let Self::Text(t) = self { Some(t) } else { None }
    }

    /// The region, if this is one.
    #[must_use]
    pub const fn as_rect(&self) -> Option<Rect> {
        if let Self::Rect(r) = self { Some(*r) } else { None }
    }

    /// The instant, if this is one.
    #[must_use]
    pub const fn as_time(&self) -> Option<RationalTime> {
        if let Self::Time(t) = self { Some(*t) } else { None }
    }

    /// The curve, if this is one.
    #[must_use]
    pub const fn as_curve(&self) -> Option<&Curve> {
        if let Self::Curve(c) = self { Some(c) } else { None }
    }
}

impl HashContent for Value {
    /// Each kind under its own tag. Content hashes itself, since it knows what makes it distinct; it is written
    /// under its kind, so two engines' content cannot share a hash by sharing an inner one.
    fn hash_content(&self, hasher: &mut ContentHasher) {
        match self {
            Self::Scalar(v) => hasher.tag(ValueTypeId::SCALAR.0).f64(*v),
            Self::Colour(c) => hasher.tag(ValueTypeId::COLOUR.0).value(c),
            Self::Bool(v) => hasher.tag(ValueTypeId::BOOL.0).bool(*v),
            Self::Text(t) => hasher.tag(ValueTypeId::TEXT.0).str(t),
            Self::Rect(r) => hasher.tag(ValueTypeId::RECT.0).value(r),
            Self::Time(t) => hasher.tag(ValueTypeId::TIME.0).value(t),
            Self::Curve(c) => hasher.tag(ValueTypeId::CURVE.0).value(c),
            Self::Deferred(d) => hasher.tag("core.deferred").str(d.value_type().0).hash(d.content_hash()),
        };
    }
}

impl HashContent for RationalTime {
    /// By the reduced fraction, so the same instant hashes alike however it is written.
    fn hash_content(&self, hasher: &mut ContentHasher) {
        let reduced = self.reduced();
        hasher.tag("time").i64(reduced.value()).i64(reduced.rate());
    }
}

impl HashContent for crate::time::Span {
    fn hash_content(&self, hasher: &mut ContentHasher) {
        hasher.tag("span").value(&self.start).value(&self.end);
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Self::Scalar(v)
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Self::Text(v.into())
    }
}

impl From<Rgba> for Value {
    fn from(v: Rgba) -> Self {
        Self::Colour(v)
    }
}

impl From<Rect> for Value {
    fn from(v: Rect) -> Self {
        Self::Rect(v)
    }
}

impl From<RationalTime> for Value {
    fn from(v: RationalTime) -> Self {
        Self::Time(v)
    }
}

impl From<Curve> for Value {
    fn from(v: Curve) -> Self {
        Self::Curve(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Layer(u32);

    impl Deferred for Layer {
        fn value_type(&self) -> ValueTypeId {
            ValueTypeId("raster.layer")
        }
        fn content_hash(&self) -> ContentHash {
            ContentHasher::new().u32(self.0).finish()
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    fn all() -> Vec<Value> {
        vec![
            Value::from(0.5),
            Value::from(Rgba::WHITE),
            Value::from(true),
            Value::from("hello"),
            Value::from(Rect::new(0, 0, 2, 2)),
            Value::from(RationalTime::new(1, 2)),
            Value::from(Curve::identity()),
            Value::Deferred(Arc::new(Layer(7))),
        ]
    }

    #[test]
    fn every_value_knows_its_kind_and_reads_back() {
        let kinds: Vec<_> = all().iter().map(|v| v.value_type().0).collect();
        assert_eq!(
            kinds,
            [
                "core.scalar",
                "core.colour",
                "core.bool",
                "core.text",
                "core.rect",
                "core.time",
                "core.curve",
                "raster.layer"
            ]
        );
        let values = all();
        assert_eq!(values[0].as_scalar(), Some(0.5));
        assert_eq!(values[1].as_colour(), Some(Rgba::WHITE));
        assert_eq!(values[2].as_bool(), Some(true));
        assert_eq!(values[3].as_text(), Some("hello"));
        assert_eq!(values[4].as_rect(), Some(Rect::new(0, 0, 2, 2)));
        assert_eq!(values[5].as_time(), Some(RationalTime::new(2, 4)));
        assert_eq!(values[6].as_curve(), Some(&Curve::identity()));
        assert_eq!(values[7].expect::<Layer>().map(|l| l.0), Some(7));
        assert!(values[7].expect::<String>().is_none(), "a mismatch is None, not a guess");
        assert!(values[0].expect::<Layer>().is_none());
        assert_eq!(values[0].as_text(), None);
    }

    /// Every kind hashes apart from every other, and equal values alike: the cache key's contract.
    #[test]
    fn content_hashes_tell_every_kind_apart() {
        let hashes: Vec<_> = all().iter().map(HashContent::content_hash).collect();
        for (i, a) in hashes.iter().enumerate() {
            for b in &hashes[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(
            Value::from(RationalTime::new(1, 2)).content_hash(),
            Value::from(RationalTime::new(3, 6)).content_hash()
        );
        assert_ne!(Value::from(0.0).content_hash(), Value::from(-0.0).content_hash());
        assert_ne!(
            Value::Deferred(Arc::new(Layer(1))).content_hash(),
            Value::Deferred(Arc::new(Layer(2))).content_hash()
        );
    }

    #[test]
    fn debug_shows_deferred_content_by_kind_and_hash_only() {
        let shown = format!("{:?}", Value::Deferred(Arc::new(Layer(7))));
        assert!(shown.starts_with("raster.layer@sha256:"), "{shown}");
        assert_eq!(format!("{:?}", Value::from(RationalTime::new(2, 4))), "time(1/2)");
        assert_eq!(format!("{:?}", Value::from("a\"b")), "\"a\\\"b\"");
    }
}
