//! 3×3 matrices, and the two constructions every working space is made of: RGB to XYZ from primaries and a white,
//! and Bradford chromatic adaptation between two whites.
//!
//! Everything here is `const`, so each matrix the crate uses is computed once, by the compiler, from the published
//! chromaticities; a degenerate set of primaries would stop the build rather than give a wrong matrix at run time.

/// A chromaticity, CIE 1931 xy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chromaticity {
    /// x.
    pub x: f64,
    /// y.
    pub y: f64,
}

impl Chromaticity {
    /// The chromaticity (x, y).
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Its tristimulus value XYZ, with Y = 1.
    #[must_use]
    pub const fn xyz(self) -> [f64; 3] {
        [self.x / self.y, 1.0, (1.0 - self.x - self.y) / self.y]
    }
}

/// A 3×3 matrix of `f64`, row major: `apply` multiplies a column vector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix3(pub [[f64; 3]; 3]);

impl Matrix3 {
    /// The identity.
    pub const IDENTITY: Self = Self([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    /// The diagonal matrix of `d`.
    #[must_use]
    pub const fn diagonal(d: [f64; 3]) -> Self {
        Self([[d[0], 0.0, 0.0], [0.0, d[1], 0.0], [0.0, 0.0, d[2]]])
    }

    /// `self · v`.
    #[must_use]
    pub const fn apply(&self, v: [f64; 3]) -> [f64; 3] {
        let m = &self.0;
        [
            m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
            m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
            m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
        ]
    }

    /// `self · other`.
    #[must_use]
    pub const fn mul(&self, other: &Self) -> Self {
        let (a, b) = (&self.0, &other.0);
        let mut out = [[0.0; 3]; 3];
        let mut i = 0;
        while i < 3 {
            let mut j = 0;
            while j < 3 {
                out[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
                j += 1;
            }
            i += 1;
        }
        Self(out)
    }

    /// The determinant.
    #[must_use]
    pub const fn determinant(&self) -> f64 {
        let m = &self.0;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }

    /// The inverse, or `None` when the matrix is singular (or near enough that its inverse means nothing).
    #[must_use]
    pub const fn inverse(&self) -> Option<Self> {
        let m = &self.0;
        let det = self.determinant();
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let r = 1.0 / det;
        Some(Self([
            [
                (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * r,
                (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * r,
                (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * r,
            ],
            [
                (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * r,
                (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * r,
                (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * r,
            ],
            [
                (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * r,
                (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * r,
                (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * r,
            ],
        ]))
    }

    /// The same matrix in `f32`, for the per-pixel path.
    #[must_use]
    pub const fn to_f32(&self) -> [[f32; 3]; 3] {
        let m = &self.0;
        let mut out = [[0.0f32; 3]; 3];
        let mut i = 0;
        while i < 3 {
            let mut j = 0;
            while j < 3 {
                out[i][j] = m[i][j] as f32;
                j += 1;
            }
            i += 1;
        }
        out
    }
}

/// The inverse of a matrix that is known to have one; used only in constants, where a singular matrix stops the
/// build.
pub(crate) const fn invert(m: &Matrix3) -> Matrix3 {
    match m.inverse() {
        Some(inverse) => inverse,
        None => panic!("a colour matrix is singular"),
    }
}

/// The matrix taking linear RGB on `primaries` (red, green, blue) to XYZ, with `white` (RGB 1, 1, 1) at Y = 1.
pub(crate) const fn rgb_to_xyz(primaries: [Chromaticity; 3], white: Chromaticity) -> Matrix3 {
    let (r, g, b) = (primaries[0].xyz(), primaries[1].xyz(), primaries[2].xyz());
    let p = Matrix3([[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]]);
    let s = invert(&p).apply(white.xyz());
    p.mul(&Matrix3::diagonal(s))
}

/// Bradford's cone response matrix (Lam, 1985), as the ICC specification and Little CMS use it.
const BRADFORD: Matrix3 = Matrix3([[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]]);

/// The Bradford chromatic adaptation taking XYZ seen under `from` (a white's XYZ) to XYZ seen under `to`.
pub(crate) const fn bradford(from: [f64; 3], to: [f64; 3]) -> Matrix3 {
    let (s, d) = (BRADFORD.apply(from), BRADFORD.apply(to));
    let scale = Matrix3::diagonal([d[0] / s[0], d[1] / s[1], d[2] / s[2]]);
    invert(&BRADFORD).mul(&scale).mul(&BRADFORD)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &Matrix3, b: &Matrix3, tolerance: f64) -> bool {
        (0..3).all(|i| (0..3).all(|j| (a.0[i][j] - b.0[i][j]).abs() <= tolerance))
    }

    #[test]
    fn a_matrix_times_its_inverse_is_the_identity() {
        let inverse = BRADFORD.inverse().expect("Bradford's matrix is invertible");
        assert!(close(&BRADFORD.mul(&inverse), &Matrix3::IDENTITY, 1e-12));
        assert!(close(&inverse.mul(&BRADFORD), &Matrix3::IDENTITY, 1e-12));
    }

    #[test]
    fn a_singular_matrix_has_no_inverse() {
        let singular = Matrix3([[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 1.0, 1.0]]);
        assert_eq!(singular.inverse(), None);
        assert_eq!(Matrix3([[f64::NAN; 3]; 3]).inverse(), None);
    }

    #[test]
    fn adapting_a_white_to_itself_changes_nothing_and_lands_one_white_on_the_other() {
        let d65 = Chromaticity::new(0.3127, 0.3290).xyz();
        let d50 = [0.9642, 1.0, 0.8249];
        assert!(close(&bradford(d65, d65), &Matrix3::IDENTITY, 1e-12));
        let landed = bradford(d65, d50).apply(d65);
        for (got, want) in landed.iter().zip(d50) {
            assert!((got - want).abs() < 1e-12, "{landed:?}");
        }
    }

    #[test]
    fn white_rgb_lands_on_the_white_point() {
        let white = Chromaticity::new(0.3127, 0.3290);
        let primaries = [Chromaticity::new(0.64, 0.33), Chromaticity::new(0.30, 0.60), Chromaticity::new(0.15, 0.06)];
        let xyz = rgb_to_xyz(primaries, white).apply([1.0, 1.0, 1.0]);
        for (got, want) in xyz.iter().zip(white.xyz()) {
            assert!((got - want).abs() < 1e-12, "{xyz:?}");
        }
    }
}
