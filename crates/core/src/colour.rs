//! A colour, as a value.
//!
//! Ported from Argo's `argo-core` (`colour.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.
//!
//! Linear and scene-referred everywhere, with straight (not premultiplied) alpha. sRGB encoding happens once, at
//! presentation or export, never in between. It is here rather than in `colour` because a colour parameter is a
//! value every engine passes (a vector fill, a brush, a tint); colour management itself is the `colour` crate's.

use crate::hash::{ContentHasher, HashContent};

/// A linear, straight-alpha colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    /// Red, linear.
    pub r: f32,
    /// Green, linear.
    pub g: f32,
    /// Blue, linear.
    pub b: f32,
    /// Coverage, never a colour channel.
    pub a: f32,
}

impl Rgba {
    /// Nothing at all.
    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);
    /// Opaque black.
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);
    /// Opaque white.
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0, 1.0);

    /// The colour with these linear channels.
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// From sRGB-encoded 8-bit channels, as a colour picker hands them over, decoded to linear at once.
    #[must_use]
    pub fn srgb8(r: u8, g: u8, b: u8, a: f32) -> Self {
        let decode = |c: u8| srgb_to_linear(f32::from(c) / 255.0);
        Self { r: decode(r), g: decode(g), b: decode(b), a }
    }

    /// `self` moved `t` of the way to `other`, channel by channel.
    #[must_use]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    /// The four channels, in order.
    #[must_use]
    pub const fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// Whether every channel is finite.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.to_array().iter().all(|c| c.is_finite())
    }
}

impl HashContent for Rgba {
    fn hash_content(&self, hasher: &mut ContentHasher) {
        hasher.tag("rgba").f32(self.r).f32(self.g).f32(self.b).f32(self.a);
    }
}

/// The IEC 61966-2-1 sRGB *encoding* curve, decoded.
///
/// A transfer function, not colour management: it says nothing of primaries or white point, so it is right only for
/// components already known to be sRGB-primaried (a picker's 8-bit triple, a constant of the interface). An image
/// with a profile crosses the `colour` crate's transform instead.
///
/// Defined on the whole finite line: both branches extrapolate rather than clamp, so scene-referred values above 1.0
/// survive and no input gives NaN.
#[must_use]
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// The IEC 61966-2-1 sRGB *encoding* curve, applied: the inverse of [`srgb_to_linear`], with the same caveat.
#[must_use]
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_encoding_round_trips_inside_the_unit_range() {
        for step in 0..=100 {
            let encoded = step as f32 / 100.0;
            let back = linear_to_srgb(srgb_to_linear(encoded));
            assert!((back - encoded).abs() < 1e-5, "round trip at {encoded} came back {back}");
        }
    }

    /// Scene-referred values above 1.0 are routine; a curve that clamped or gave NaN there would destroy them.
    #[test]
    fn srgb_encoding_extrapolates_rather_than_clamping_or_producing_nan() {
        for c in [-4.0f32, -1.0, -0.001, 1.5, 4.0, 64.0] {
            let linear = srgb_to_linear(c);
            assert!(linear.is_finite(), "srgb_to_linear({c}) = {linear}");
            let encoded = linear_to_srgb(linear);
            assert!(encoded.is_finite(), "linear_to_srgb({linear}) = {encoded}");
            assert!((encoded - c).abs() < 1e-4 * c.abs().max(1.0), "round trip at {c} came back {encoded}");
        }
        assert!(srgb_to_linear(4.0) > srgb_to_linear(1.5));
        assert!(srgb_to_linear(-0.5) < 0.0);
    }

    #[test]
    fn eight_bit_srgb_decodes_to_linear() {
        assert_eq!(Rgba::srgb8(0, 0, 0, 1.0), Rgba::BLACK);
        assert_eq!(Rgba::srgb8(255, 255, 255, 1.0), Rgba::WHITE);
        let grey = Rgba::srgb8(128, 128, 128, 1.0);
        assert!((grey.r - 0.215_861).abs() < 1e-5, "{grey:?}");
        assert_eq!(Rgba::BLACK.lerp(Rgba::WHITE, 0.25), Rgba::new(0.25, 0.25, 0.25, 1.0));
        assert!(!Rgba::new(f32::NAN, 0.0, 0.0, 1.0).is_finite());
    }
}
