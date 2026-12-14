//! Premultiplied alpha.
//!
//! Ported from Argo's `argo-raster` (`buffer.rs`, `premultiply` and `unpremultiply`), Copyright (c) 2026 The Argo
//! Contributors, MIT OR Apache-2.0.
//!
//! A colour is held straight ([`Rgba`]) in the model and premultiplied ([`Premultiplied`]) where it is filtered,
//! resampled or composited, so a transparent pixel's meaningless colour cannot bleed into its neighbours. The two are
//! distinct types, so one cannot be taken for the other. Alpha is never a colour channel: it crosses each way bit for
//! bit, and it is not clamped here (that is coverage's business, where coverage is made).

use rocketfactory_core::Rgba;

/// A linear colour whose channels are already multiplied by its alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Premultiplied {
    /// Red, linear, times alpha.
    pub r: f32,
    /// Green, linear, times alpha.
    pub g: f32,
    /// Blue, linear, times alpha.
    pub b: f32,
    /// Coverage.
    pub a: f32,
}

impl Premultiplied {
    /// Nothing at all.
    pub const TRANSPARENT: Self = Self { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    /// The four channels, in order.
    #[must_use]
    pub const fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// Back to straight alpha. Where alpha is not above zero (NaN included) there is no colour left to recover, and
    /// the colour is black: a transparent pixel's colour is not a value.
    #[must_use]
    pub fn unpremultiply(self) -> Rgba {
        if self.a > 0.0 {
            Rgba { r: self.r / self.a, g: self.g / self.a, b: self.b / self.a, a: self.a }
        } else {
            Rgba { r: 0.0, g: 0.0, b: 0.0, a: self.a }
        }
    }
}

impl From<Rgba> for Premultiplied {
    fn from(c: Rgba) -> Self {
        Self { r: c.r * c.a, g: c.g * c.a, b: c.b * c.a, a: c.a }
    }
}

impl From<Premultiplied> for Rgba {
    fn from(p: Premultiplied) -> Self {
        p.unpremultiply()
    }
}

/// Every straight colour of `pixels`, premultiplied.
pub fn premultiply_slice(pixels: &[Rgba], out: &mut Vec<Premultiplied>) {
    out.clear();
    out.extend(pixels.iter().map(|p| Premultiplied::from(*p)));
}

/// Every premultiplied colour of `pixels`, back to straight alpha.
pub fn unpremultiply_slice(pixels: &[Premultiplied], out: &mut Vec<Rgba>) {
    out.clear();
    out.extend(pixels.iter().map(|p| p.unpremultiply()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiplying_scales_the_colour_and_keeps_alpha_bit_for_bit() {
        let p = Premultiplied::from(Rgba::new(0.8, 0.4, 2.0, 0.5));
        assert_eq!(p.to_array(), [0.4, 0.2, 1.0, 0.5]);
        for a in [0.0f32, -0.0, f32::MIN_POSITIVE, 0.25, 1.0, 1.25, f32::NAN] {
            let colour = Rgba::new(0.3, 0.6, 0.9, a);
            let p = Premultiplied::from(colour);
            assert_eq!(p.a.to_bits(), a.to_bits());
            assert_eq!(p.unpremultiply().a.to_bits(), a.to_bits());
        }
    }

    #[test]
    fn a_round_trip_returns_the_colour_where_there_is_coverage() {
        for a in [1.0f32, 0.75, 0.5, 0.1, 1.0 / 255.0, 1e-6] {
            for c in [0.0f32, 0.18, 0.5, 1.0, 4.0, -0.25] {
                let colour = Rgba::new(c, c * 0.5, c * 0.25, a);
                let back = Rgba::from(Premultiplied::from(colour));
                for (got, want) in back.to_array().iter().zip(colour.to_array()) {
                    assert!((got - want).abs() <= 1e-6 * want.abs().max(1.0), "{colour:?} came back {back:?}");
                }
            }
        }
        assert_eq!(Premultiplied::from(Rgba::WHITE).unpremultiply(), Rgba::WHITE);
    }

    #[test]
    fn a_transparent_colour_unpremultiplies_to_black_never_to_nan() {
        for a in [0.0f32, -0.0, -0.5, f32::NAN] {
            let back = Premultiplied { r: 0.3, g: 0.2, b: 0.1, a }.unpremultiply();
            assert_eq!([back.r, back.g, back.b], [0.0, 0.0, 0.0]);
        }
        assert_eq!(Premultiplied::from(Rgba::TRANSPARENT), Premultiplied::TRANSPARENT);
    }

    #[test]
    fn slices_are_done_pixel_by_pixel() {
        let pixels = [Rgba::new(1.0, 0.5, 0.25, 0.5), Rgba::TRANSPARENT, Rgba::BLACK];
        let mut premultiplied = Vec::new();
        premultiply_slice(&pixels, &mut premultiplied);
        assert_eq!(premultiplied.len(), 3);
        assert_eq!(premultiplied[0].to_array(), [0.5, 0.25, 0.125, 0.5]);
        let mut straight = Vec::new();
        unpremultiply_slice(&premultiplied, &mut straight);
        assert_eq!(straight, pixels);
    }
}
