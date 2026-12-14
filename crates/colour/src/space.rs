//! The working spaces: linear sRGB, Display P3, Rec.2020 and ACEScg, and the matrices between them.
//!
//! A working space here is linear light on a set of primaries and a white, and nothing else: how its values are
//! encoded for a file or a screen is a [`TransferFunction`](crate::TransferFunction), applied once, at the boundary.
//! Every matrix is derived by the compiler from the published chromaticities (and Bradford's adaptation where the
//! whites differ), never typed in, and each is held to its standard's published matrix by this module's tests and to
//! Argo's fixtures by the crate's.
//!
//! Alpha is never a colour channel (Argo's second rule): a [`Conversion`] moves `r`, `g` and `b` and hands `a` back
//! bit for bit.

use rocketfactory_core::Rgba;

use crate::Premultiplied;
use crate::matrix::{Chromaticity, Matrix3, bradford, invert, rgb_to_xyz};

/// D65, as IEC 61966-2-1, SMPTE EG 432-1 and ITU-R BT.2020 publish it.
pub const D65: Chromaticity = Chromaticity::new(0.3127, 0.3290);

/// The ACES white (SMPTE ST 2065-1), near D60.
pub const ACES_WHITE: Chromaticity = Chromaticity::new(0.32168, 0.33767);

/// A linear working space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkingSpace {
    /// The sRGB (and Rec.709) primaries, D65, linear: the document's working space unless it names another.
    LinearSrgb,
    /// The Display P3 primaries (those of DCI-P3, SMPTE RP 431-2), D65, linear.
    DisplayP3,
    /// The Rec.2020 primaries (ITU-R BT.2020), D65, linear.
    Rec2020,
    /// ACEScg: the ACES AP1 primaries and the ACES white (SMPTE S-2014-004), linear.
    AcesCg,
}

impl WorkingSpace {
    /// Every working space, in a fixed order.
    pub const ALL: [Self; 4] = [Self::LinearSrgb, Self::DisplayP3, Self::Rec2020, Self::AcesCg];

    /// Its stable name, for receipts, logs and tests: match on this, never on `Debug`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::LinearSrgb => "linear-srgb",
            Self::DisplayP3 => "display-p3-linear",
            Self::Rec2020 => "rec2020-linear",
            Self::AcesCg => "acescg",
        }
    }

    /// The working space with this stable name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|space| space.name() == name)
    }

    /// Its red, green and blue primaries.
    #[must_use]
    pub const fn primaries(self) -> [Chromaticity; 3] {
        let xy = Chromaticity::new;
        match self {
            Self::LinearSrgb => [xy(0.64, 0.33), xy(0.30, 0.60), xy(0.15, 0.06)],
            Self::DisplayP3 => [xy(0.680, 0.320), xy(0.265, 0.690), xy(0.150, 0.060)],
            Self::Rec2020 => [xy(0.708, 0.292), xy(0.170, 0.797), xy(0.131, 0.046)],
            Self::AcesCg => [xy(0.713, 0.293), xy(0.165, 0.830), xy(0.128, 0.044)],
        }
    }

    /// Its white.
    #[must_use]
    pub const fn white(self) -> Chromaticity {
        match self {
            Self::LinearSrgb | Self::DisplayP3 | Self::Rec2020 => D65,
            Self::AcesCg => ACES_WHITE,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::LinearSrgb => 0,
            Self::DisplayP3 => 1,
            Self::Rec2020 => 2,
            Self::AcesCg => 3,
        }
    }

    /// The matrix taking its linear RGB to CIE XYZ under its own white (Y of white = 1).
    #[must_use]
    pub const fn to_xyz(self) -> Matrix3 {
        TO_XYZ[self.index()]
    }

    /// The matrix taking CIE XYZ under its own white to its linear RGB.
    #[must_use]
    pub const fn from_xyz(self) -> Matrix3 {
        FROM_XYZ[self.index()]
    }

    /// The matrix taking linear RGB in `self` to linear RGB in `to`, through XYZ, adapting the white by Bradford
    /// where the two differ (relative colorimetric: white lands on white). The identity, exactly, when `to` is
    /// `self`.
    #[must_use]
    pub const fn matrix_to(self, to: Self) -> Matrix3 {
        CONVERSIONS[self.index()][to.index()]
    }

    /// The conversion from `self` to `to`, ready for pixels.
    #[must_use]
    pub const fn conversion_to(self, to: Self) -> Conversion {
        Conversion { from: self, to, m: self.matrix_to(to).to_f32() }
    }
}

const TO_XYZ: [Matrix3; 4] = {
    let mut out = [Matrix3::IDENTITY; 4];
    let mut i = 0;
    while i < 4 {
        let space = WorkingSpace::ALL[i];
        out[i] = rgb_to_xyz(space.primaries(), space.white());
        i += 1;
    }
    out
};

const FROM_XYZ: [Matrix3; 4] = {
    let mut out = [Matrix3::IDENTITY; 4];
    let mut i = 0;
    while i < 4 {
        out[i] = invert(&TO_XYZ[i]);
        i += 1;
    }
    out
};

const CONVERSIONS: [[Matrix3; 4]; 4] = {
    let mut out = [[Matrix3::IDENTITY; 4]; 4];
    let mut i = 0;
    while i < 4 {
        let mut j = 0;
        while j < 4 {
            if i != j {
                let (from, to) = (WorkingSpace::ALL[i], WorkingSpace::ALL[j]);
                let adapt = bradford(from.white().xyz(), to.white().xyz());
                out[i][j] = FROM_XYZ[j].mul(&adapt).mul(&TO_XYZ[i]);
            }
            j += 1;
        }
        i += 1;
    }
    out
};

/// A conversion between two working spaces, its matrix in `f32` for pixels.
///
/// The matrix is linear, so it commutes with premultiplication: converting a premultiplied colour gives the
/// premultiplied conversion of the straight one, and both forms are offered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conversion {
    from: WorkingSpace,
    to: WorkingSpace,
    m: [[f32; 3]; 3],
}

impl Conversion {
    /// The space it converts from.
    #[must_use]
    pub const fn source(&self) -> WorkingSpace {
        self.from
    }

    /// The space it converts to.
    #[must_use]
    pub const fn target(&self) -> WorkingSpace {
        self.to
    }

    /// Whether it changes nothing (`from` and `to` are the same space).
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.from == self.to
    }

    /// Linear RGB moved to the other space. Out-of-gamut colours come out negative or above one, never clamped:
    /// the working spaces are scene-referred, and clamping is a display's or an encoder's business.
    #[must_use]
    pub fn rgb(&self, rgb: [f32; 3]) -> [f32; 3] {
        if self.is_identity() {
            return rgb;
        }
        let m = &self.m;
        [
            m[0][0] * rgb[0] + m[0][1] * rgb[1] + m[0][2] * rgb[2],
            m[1][0] * rgb[0] + m[1][1] * rgb[1] + m[1][2] * rgb[2],
            m[2][0] * rgb[0] + m[2][1] * rgb[1] + m[2][2] * rgb[2],
        ]
    }

    /// A straight-alpha colour moved to the other space; `a` is handed back bit for bit.
    #[must_use]
    pub fn apply(&self, colour: Rgba) -> Rgba {
        let [r, g, b] = self.rgb([colour.r, colour.g, colour.b]);
        Rgba { r, g, b, a: colour.a }
    }

    /// A premultiplied colour moved to the other space; `a` is handed back bit for bit.
    #[must_use]
    pub fn apply_premultiplied(&self, colour: Premultiplied) -> Premultiplied {
        let [r, g, b] = self.rgb([colour.r, colour.g, colour.b]);
        Premultiplied { r, g, b, a: colour.a }
    }

    /// Every colour of `pixels` moved to the other space, in place.
    pub fn apply_slice(&self, pixels: &mut [Rgba]) {
        if self.is_identity() {
            return;
        }
        for pixel in pixels {
            *pixel = self.apply(*pixel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_matrix(got: Matrix3, want: [[f64; 3]; 3], tolerance: f64, what: &str) {
        for (i, (got_row, want_row)) in got.0.iter().zip(want).enumerate() {
            for (j, (g, w)) in got_row.iter().zip(want_row).enumerate() {
                assert!((g - w).abs() <= tolerance, "{what} [{i}][{j}] is {g}, published {w}\n{got:?}");
            }
        }
    }

    /// Each matrix, derived from its primaries, against the matrix its standard (or its reference implementation)
    /// publishes, to the digits published.
    #[test]
    fn the_derived_matrices_are_the_published_ones() {
        // IEC 61966-2-1, to four places.
        assert_matrix(
            WorkingSpace::LinearSrgb.to_xyz(),
            [[0.4124, 0.3576, 0.1805], [0.2126, 0.7152, 0.0722], [0.0193, 0.1192, 0.9505]],
            1e-4,
            "sRGB to XYZ",
        );
        // SMPTE EG 432-1 (P3 primaries at D65), to seven places.
        assert_matrix(
            WorkingSpace::DisplayP3.to_xyz(),
            [[0.4865709, 0.2656677, 0.1982173], [0.2289746, 0.6917385, 0.0792869], [0.0, 0.0451134, 1.0439444]],
            1e-6,
            "Display P3 to XYZ",
        );
        // ITU-R BT.2087, the BT.709 to BT.2020 conversion, to four places.
        assert_matrix(
            WorkingSpace::LinearSrgb.matrix_to(WorkingSpace::Rec2020),
            [[0.6274, 0.3293, 0.0433], [0.0691, 0.9195, 0.0114], [0.0164, 0.0880, 0.8956]],
            1e-4,
            "BT.709 to BT.2020",
        );
        // SMPTE S-2014-004 (ACEScg), AP1 to XYZ at the ACES white, to ten places.
        assert_matrix(
            WorkingSpace::AcesCg.to_xyz(),
            [
                [0.6624541811, 0.1340042065, 0.1561876870],
                [0.2722287168, 0.6740817658, 0.0536895174],
                [-0.0055746495, 0.0040607335, 1.0103391003],
            ],
            1e-9,
            "AP1 to XYZ",
        );
    }

    #[test]
    fn a_space_converted_to_itself_is_the_identity_exactly() {
        for space in WorkingSpace::ALL {
            assert_eq!(space.matrix_to(space), Matrix3::IDENTITY, "{}", space.name());
            let conversion = space.conversion_to(space);
            assert!(conversion.is_identity());
            let colour = Rgba::new(0.1, 2.5, -0.25, 0.5);
            assert_eq!(conversion.apply(colour), colour);
        }
    }

    #[test]
    fn white_lands_on_white_and_there_and_back_is_the_identity() {
        for from in WorkingSpace::ALL {
            for to in WorkingSpace::ALL {
                let white = from.matrix_to(to).apply([1.0, 1.0, 1.0]);
                for c in white {
                    assert!((c - 1.0).abs() < 1e-12, "white from {} to {} is {white:?}", from.name(), to.name());
                }
                let round = to.matrix_to(from).mul(&from.matrix_to(to));
                for i in 0..3 {
                    for j in 0..3 {
                        let want = if i == j { 1.0 } else { 0.0 };
                        assert!((round.0[i][j] - want).abs() < 1e-12, "{} and back: {round:?}", to.name());
                    }
                }
            }
        }
    }

    #[test]
    fn the_wider_spaces_hold_the_narrower_ones() {
        use WorkingSpace::{AcesCg, DisplayP3, LinearSrgb, Rec2020};
        // sRGB's primaries sit inside the other three gamuts, and P3's inside AP1's: no channel goes negative.
        for (from, to) in [(LinearSrgb, DisplayP3), (LinearSrgb, Rec2020), (LinearSrgb, AcesCg), (DisplayP3, AcesCg)] {
            for primary in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
                let moved = from.matrix_to(to).apply(primary);
                assert!(moved.iter().all(|c| *c > -1e-12), "{} {primary:?} in {}: {moved:?}", from.name(), to.name());
            }
        }
        // P3's red, (0.680, 0.320), lies just past the line from Rec.2020's red to its blue: a hair outside.
        let red = DisplayP3.matrix_to(Rec2020).apply([1.0, 0.0, 0.0]);
        assert!(red[2] < 0.0 && red[2] > -0.002, "{red:?}");
        // And P3's pure green is out of sRGB's gamut, kept, not clamped.
        let green = DisplayP3.conversion_to(LinearSrgb).rgb([0.0, 1.0, 0.0]);
        assert!(green[0] < 0.0 && green[1] > 1.0, "{green:?}");
    }

    #[test]
    fn alpha_is_handed_back_bit_for_bit_and_premultiplication_commutes() {
        let conversion = WorkingSpace::LinearSrgb.conversion_to(WorkingSpace::AcesCg);
        for a in [0.0f32, f32::MIN_POSITIVE, 0.3, 1.0, 1.5, -0.0, f32::NAN] {
            let colour = Rgba::new(0.8, 0.2, 0.05, a);
            assert_eq!(conversion.apply(colour).a.to_bits(), a.to_bits());
        }
        let colour = Rgba::new(0.8, 0.2, 0.05, 0.4);
        let premultiplied_after = Premultiplied::from(conversion.apply(colour));
        let premultiplied_before = conversion.apply_premultiplied(Premultiplied::from(colour));
        for (a, b) in premultiplied_after.to_array().iter().zip(premultiplied_before.to_array()) {
            assert!((a - b).abs() < 1e-6, "{premultiplied_after:?} {premultiplied_before:?}");
        }
        let mut pixels = [colour; 3];
        conversion.apply_slice(&mut pixels);
        assert!(pixels.iter().all(|p| *p == conversion.apply(colour)));
    }

    #[test]
    fn names_are_stable_and_distinct() {
        let names: Vec<_> = WorkingSpace::ALL.iter().map(|s| s.name()).collect();
        assert_eq!(names, ["linear-srgb", "display-p3-linear", "rec2020-linear", "acescg"]);
        for space in WorkingSpace::ALL {
            assert_eq!(WorkingSpace::from_name(space.name()), Some(space));
        }
        assert_eq!(WorkingSpace::from_name("srgb"), None);
    }
}
