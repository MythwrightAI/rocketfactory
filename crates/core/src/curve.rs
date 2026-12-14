//! A curve, as a value: the points a curves adjustment, a levels gamma or a brush's pressure response is drawn
//! through.
//!
//! Only the points are here, checked; how a curve is read between them (linear, a spline) is the engine's that reads
//! it, and is said by its handle.

use crate::hash::{ContentHasher, HashContent};
use std::fmt;
use std::sync::Arc;

/// Points `(x, y)`, at least two, every coordinate finite, `x` strictly ascending.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve(Arc<[(f64, f64)]>);

/// Why points are not a curve, said in a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveError {
    /// Fewer than two points.
    TooFew,
    /// More than [`Curve::MAX_POINTS`].
    TooMany,
    /// A coordinate is not finite.
    NotFinite,
    /// An `x` is not past the one before it.
    NotAscending,
}

impl fmt::Display for CurveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooFew => "A curve needs at least two points.",
            Self::TooMany => "A curve has at most 256 points.",
            Self::NotFinite => "A curve's points must be finite numbers.",
            Self::NotAscending => "A curve's points must run left to right, each x past the one before.",
        })
    }
}

impl std::error::Error for CurveError {}

impl Curve {
    /// The most points a curve holds: more than any hand-drawn curve, few enough to be read at once.
    pub const MAX_POINTS: usize = 256;

    /// The identity, `(0, 0)` to `(1, 1)`.
    pub const IDENTITY: &[(f64, f64)] = &[(0.0, 0.0), (1.0, 1.0)];

    /// Checks `points` and holds them.
    ///
    /// # Errors
    ///
    /// The [`CurveError`] that says what is wrong with them.
    pub fn new(points: &[(f64, f64)]) -> Result<Self, CurveError> {
        Self::check(points)?;
        Ok(Self(points.into()))
    }

    /// Whether `points` would make a curve, and if not, why.
    ///
    /// # Errors
    ///
    /// The [`CurveError`] that says what is wrong with them.
    pub fn check(points: &[(f64, f64)]) -> Result<(), CurveError> {
        if points.len() < 2 {
            return Err(CurveError::TooFew);
        }
        if points.len() > Self::MAX_POINTS {
            return Err(CurveError::TooMany);
        }
        if points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return Err(CurveError::NotFinite);
        }
        if points.windows(2).any(|pair| pair[1].0 <= pair[0].0) {
            return Err(CurveError::NotAscending);
        }
        Ok(())
    }

    /// The identity curve.
    #[must_use]
    pub fn identity() -> Self {
        Self(Self::IDENTITY.into())
    }

    /// The points, left to right.
    #[must_use]
    pub fn points(&self) -> &[(f64, f64)] {
        &self.0
    }
}

impl HashContent for Curve {
    fn hash_content(&self, hasher: &mut ContentHasher) {
        hasher.tag("curve").u64(self.0.len() as u64);
        for &(x, y) in self.points() {
            hasher.f64(x).f64(y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_is_checked_before_it_is_held() {
        assert_eq!(Curve::new(Curve::IDENTITY), Ok(Curve::identity()));
        assert_eq!(Curve::identity().points(), &[(0.0, 0.0), (1.0, 1.0)]);
        assert_eq!(Curve::new(&[(0.0, 0.0)]), Err(CurveError::TooFew));
        assert_eq!(Curve::new(&[(0.0, 0.0), (f64::NAN, 1.0)]), Err(CurveError::NotFinite));
        assert_eq!(Curve::new(&[(0.0, 0.0), (0.0, 1.0)]), Err(CurveError::NotAscending));
        assert_eq!(Curve::new(&[(0.5, 0.0), (0.25, 1.0)]), Err(CurveError::NotAscending));
        let many: Vec<_> = (0..=Curve::MAX_POINTS).map(|i| (i as f64, 0.0)).collect();
        assert_eq!(Curve::new(&many), Err(CurveError::TooMany));
        assert!(Curve::new(&many[..Curve::MAX_POINTS]).is_ok());
        assert_eq!(CurveError::TooMany.to_string(), format!("A curve has at most {} points.", Curve::MAX_POINTS));
    }

    #[test]
    fn its_content_hash_is_its_points() {
        let s = Curve::new(&[(0.0, 0.0), (0.25, 0.2), (1.0, 1.0)]).expect("a curve");
        assert_eq!(s.content_hash(), s.clone().content_hash());
        assert_ne!(s.content_hash(), Curve::identity().content_hash());
    }
}
