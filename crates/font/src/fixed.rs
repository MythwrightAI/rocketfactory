//! The point type outlines are drawn in, and its roundings: every coordinate is 16.16 fixed in an `i64`, every product
//! and quotient is computed exactly in `i128` and rounded once to the nearest 16.16, ties away from zero, and sums are
//! exact. So native and WebAssembly draw the same bits, and only the last step, to a size, is `f64`.

/// A number in 16.16 fixed: the value times 65,536.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fixed(pub i64);

/// One unit of a font, in 16.16.
pub(crate) const ONE: i64 = 1 << 16;

/// The most font units a point or a bound may reach, either way: 2^24, so every value stays under 2^40 in 16.16.
pub const MOST_UNITS: i64 = 1 << 24;

impl Fixed {
    /// `units` whole font units.
    #[must_use]
    pub const fn units(units: i64) -> Self {
        Self(units << 16)
    }

    /// This value made `size` units long for each of the font's `units_per_em`: the value becomes `f64` exactly, since it
    /// is under 2^53, then is multiplied by `size` and divided by `units_per_em` times 65,536, each an operation IEEE 754
    /// fixes to the bit.
    #[must_use]
    pub fn scaled(self, size: f64, units_per_em: u16) -> f64 {
        self.0 as f64 * size / (f64::from(units_per_em) * 65_536.0)
    }

    /// The value as a number of font units, exactly where it is whole.
    #[must_use]
    pub fn to_f64(self) -> f64 {
        self.0 as f64 / 65_536.0
    }
}

/// A point of an outline, in 16.16 font units, y up from the baseline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point {
    /// Across.
    pub x: Fixed,
    /// Up.
    pub y: Fixed,
}

impl Point {
    /// The point at `x`, `y` in 16.16.
    #[must_use]
    pub const fn new(x: i64, y: i64) -> Self {
        Self { x: Fixed(x), y: Fixed(y) }
    }

    /// The point at `x`, `y` whole font units.
    #[must_use]
    pub const fn units(x: i64, y: i64) -> Self {
        Self { x: Fixed::units(x), y: Fixed::units(y) }
    }

    pub(crate) const fn plus(self, other: Self) -> Self {
        Self::new(self.x.0 + other.x.0, self.y.0 + other.y.0)
    }

    pub(crate) const fn minus(self, other: Self) -> Self {
        Self::new(self.x.0 - other.x.0, self.y.0 - other.y.0)
    }

    /// The point halfway to `other`, rounded once.
    pub(crate) fn halfway(self, other: Self) -> Self {
        let half = |a: i64, b: i64| quotient(i128::from(a) + i128::from(b), 2);
        Self::new(half(self.x.0, other.x.0), half(self.y.0, other.y.0))
    }

    /// The larger of its two distances from 0, in 16.16.
    pub(crate) const fn reach(self) -> i64 {
        let (x, y) = (self.x.0.unsigned_abs(), self.y.0.unsigned_abs());
        (if x > y { x } else { y }) as i64
    }
}

/// `numerator / denominator` rounded once to the nearest whole number, ties away from zero. The denominator is positive,
/// and the quotient of every call here fits in an `i64`, since every value stays under 2^40 in 16.16.
pub(crate) fn quotient(numerator: i128, denominator: i128) -> i64 {
    let (whole, rest) = (numerator / denominator, numerator % denominator);
    let away = 2 * rest.abs() >= denominator;
    let rounded = if away { whole + numerator.signum() } else { whole };
    rounded as i64
}

/// A component's 2 by 2 matrix in F2Dot14, as the format writes it: `x' = xx x + yx y` and `y' = xy x + yy y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Matrix {
    pub(crate) xx: i16,
    pub(crate) xy: i16,
    pub(crate) yx: i16,
    pub(crate) yy: i16,
}

impl Matrix {
    pub(crate) const IDENTITY: Self = Self { xx: 1 << 14, xy: 0, yx: 0, yy: 1 << 14 };

    /// `point` times the matrix, each coordinate one exact sum of products rounded once.
    pub(crate) fn apply(self, point: Point) -> Point {
        let (x, y) = (i128::from(point.x.0), i128::from(point.y.0));
        let across = i128::from(self.xx) * x + i128::from(self.yx) * y;
        let up = i128::from(self.xy) * x + i128::from(self.yy) * y;
        Point::new(quotient(across, 1 << 14), quotient(up, 1 << 14))
    }

    /// The most the matrix can lengthen a reach of `reach` in 16.16, rounding included: the larger of its rows' sums of
    /// magnitudes times the reach, rounded up, and one more for the rounding of the sum.
    pub(crate) fn reach(self, reach: i64) -> i64 {
        let row = |a: i16, b: i16| i128::from(a.unsigned_abs()) + i128::from(b.unsigned_abs());
        let most = row(self.xx, self.yx).max(row(self.xy, self.yy));
        let lengthened = (most * i128::from(reach) + (1 << 14) - 1) >> 14;
        lengthened as i64 + 1
    }
}
