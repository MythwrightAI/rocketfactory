//! The display as a 33³ lookup table: the working space onto a display-p3 canvas, for a GPU to sample.
//!
//! Colour management per pixel on the GPU is one texture lookup. A [`DisplayLut`] samples a [`Transform`] from the
//! linear working space onto the canvas (the display-p3 canvas is the Display P3 primaries with the sRGB curve, as a
//! browser's `display-p3` canvas holds its values) at 33 nodes along each axis, and the GPU's trilinear filtering
//! finds every value between. Its nodes are spaced evenly in sRGB-encoded working values, not in linear light, so
//! the shadows get the nodes they need: the lookup encodes the linear value first (the shaper), then samples.
//!
//! A soft proof is the same table made from a proofing transform: its colours are the print as the display shows it,
//! and its fourth channel says where the print cannot reach (1 outside the proof's gamut, 0 inside), so the shader
//! can paint the alarm as it likes, an overlay or a stripe, rather than having one colour baked in.
//!
//! The layout is a 3D texture's: red along x (fastest), then green along y, then blue along z, four channels a
//! texel, as `rgba16float` (filterable in every WebGPU implementation) or `rgba32float`. [`DisplayLut::sample`] is
//! the lookup on the CPU, the oracle the GPU's is held to, and [`DisplayLut::WGSL`] is the lookup as a shader.

use rocketfactory_core::{linear_to_srgb, srgb_to_linear};

use crate::icc::{ColourSpace, Intent, Profile, ProfileError, Transform, TransformOptions};

/// Nodes along each axis of a [`DisplayLut`].
pub const DISPLAY_LUT_SIZE: usize = 33;

/// The display transform as a 33³ table of RGBA: colour, and where it is a soft proof, the gamut flag.
#[derive(Clone, PartialEq)]
pub struct DisplayLut {
    nodes: Vec<[f32; 4]>,
}

impl std::fmt::Debug for DisplayLut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let flagged = self.nodes.iter().filter(|node| node[3] > 0.5).count();
        f.debug_struct("DisplayLut").field("size", &DISPLAY_LUT_SIZE).field("flagged", &flagged).finish_non_exhaustive()
    }
}

impl DisplayLut {
    /// The lookup as a WGSL function: `lut` is the table as a 3D texture and `trilinear` a linear, clamp-to-edge
    /// sampler. It returns the canvas's colour and, in `a`, the gamut flag (above one half: out of gamut).
    pub const WGSL: &str = r"
fn rocketfactory_display_lut(lut: texture_3d<f32>, trilinear: sampler, linear: vec3<f32>) -> vec4<f32> {
    let x = clamp(linear, vec3<f32>(0.0), vec3<f32>(1.0));
    let encoded = select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
    let uvw = (encoded * 32.0 + 0.5) / 33.0;
    return textureSampleLevel(lut, trilinear, uvw, 0.0);
}
";

    /// The table of `transform`, which must take linear working RGB to the display's RGB.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless the transform is RGB to RGB.
    pub fn new(transform: &Transform) -> Result<Self, ProfileError> {
        for (space, expected) in
            [(transform.input_space(), ColourSpace::Rgb), (transform.output_space(), ColourSpace::Rgb)]
        {
            if space != expected {
                return Err(ProfileError::SpaceMismatch { expected, found: Some(space) });
            }
        }
        let n = DISPLAY_LUT_SIZE;
        let node = |i: usize| srgb_to_linear(i as f32 / (n - 1) as f32);
        let mut nodes = Vec::with_capacity(n * n * n);
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    let linear = [node(r), node(g), node(b)];
                    let colour = transform.colour(linear);
                    let flag = if transform.out_of_gamut(linear) { 1.0 } else { 0.0 };
                    nodes.push([colour[0], colour[1], colour[2], flag]);
                }
            }
        }
        Ok(Self { nodes })
    }

    /// The working space shown on a display-p3 canvas, with `options` (relative colorimetric with black point
    /// compensation by default).
    #[must_use]
    pub fn display_p3(working: &Profile, options: TransformOptions) -> Self {
        Self::of(&Transform::new(working, &Profile::display_p3_canvas(), options))
    }

    /// The working space soft proofed on `proof` and shown on a display-p3 canvas: `print` into the press, the
    /// press shown absolute colorimetric (paper white as paper), and the gamut flag in the fourth channel.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless `working` is RGB and `proof` is CMYK.
    pub fn soft_proof(working: &Profile, proof: &Profile, print: TransformOptions) -> Result<Self, ProfileError> {
        let canvas = Profile::display_p3_canvas();
        let transform = Transform::proofing(
            working,
            &canvas,
            proof,
            print,
            Intent::AbsoluteColorimetric,
            Some([0xffff, 0, 0xffff]),
        )?;
        Self::new(&transform)
    }

    fn of(transform: &Result<Transform, ProfileError>) -> Self {
        match transform.as_ref().map(Self::new) {
            Ok(Ok(lut)) => lut,
            _ => unreachable!("a transform between two RGB profiles is RGB to RGB"),
        }
    }

    /// The node at red `r`, green `g` and blue `b` (each `0..33`).
    #[must_use]
    pub fn node(&self, r: usize, g: usize, b: usize) -> [f32; 4] {
        let n = DISPLAY_LUT_SIZE;
        self.nodes[r + g * n + b * n * n]
    }

    /// The lookup, as the GPU makes it: the linear colour held to 0 to 1, encoded with the sRGB curve, and the table
    /// sampled trilinearly. The CPU oracle a shader's output is held to.
    #[must_use]
    pub fn sample(&self, linear: [f32; 3]) -> [f32; 4] {
        self.sample_with(linear, None)
    }

    /// [`DisplayLut::sample`] with the filter's weights rounded to `bits` bits, as a GPU's filtering hardware rounds
    /// them (WebGPU allows as few as 8).
    #[must_use]
    pub fn sample_with_weight_bits(&self, linear: [f32; 3], bits: u32) -> [f32; 4] {
        self.sample_with(linear, Some(bits))
    }

    fn sample_with(&self, linear: [f32; 3], bits: Option<u32>) -> [f32; 4] {
        let last = (DISPLAY_LUT_SIZE - 1) as f32;
        let mut base = [0usize; 3];
        let mut t = [0.0f32; 3];
        for k in 0..3 {
            let position = linear_to_srgb(linear[k].clamp(0.0, 1.0)) * last;
            let i = (position.floor() as usize).min(DISPLAY_LUT_SIZE - 2);
            let mut w = position - i as f32;
            if let Some(bits) = bits {
                let steps = (1u32 << bits) as f32;
                w = (w * steps).round() / steps;
            }
            base[k] = i;
            t[k] = w;
        }
        let mut out = [0.0f32; 4];
        for corner in 0..8 {
            let pick = |k: usize| (corner >> k) & 1;
            let weight: f32 = (0..3).map(|k| if pick(k) == 1 { t[k] } else { 1.0 - t[k] }).product();
            let node = self.node(base[0] + pick(0), base[1] + pick(1), base[2] + pick(2));
            for c in 0..4 {
                out[c] += weight * node[c];
            }
        }
        out
    }

    /// The texels as `rgba32float`.
    #[must_use]
    pub fn rgba32f(&self) -> Vec<f32> {
        self.nodes.iter().flatten().copied().collect()
    }

    /// The texels as `rgba16float`: each channel an IEEE half, rounded to nearest, ties to even.
    #[must_use]
    pub fn rgba16f(&self) -> Vec<u16> {
        self.nodes.iter().flatten().map(|v| half(*v)).collect()
    }
}

/// `x` as an IEEE 754 half's bits, rounded to nearest, ties to even.
fn half(x: f32) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x7f_ffff;
    if exponent == 0xff {
        return sign | 0x7c00 | if mantissa == 0 { 0 } else { 0x200 };
    }
    let e = exponent - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    let round = |value: u32, shift: u32| {
        let (q, rest, half) = (value >> shift, value & ((1 << shift) - 1), 1 << (shift - 1));
        if rest > half || (rest == half && q & 1 == 1) { q + 1 } else { q }
    };
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        return sign | round(mantissa | 0x80_0000, (14 - e) as u32) as u16;
    }
    sign | round(((e as u32) << 23) | mantissa, 13) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_round_to_nearest_even_through_the_subnormals() {
        assert_eq!(half(0.0), 0);
        assert_eq!(half(-0.0), 0x8000);
        assert_eq!(half(1.0), 0x3c00);
        assert_eq!(half(0.5), 0x3800);
        assert_eq!(half(65504.0), 0x7bff);
        assert_eq!(half(65520.0), 0x7c00);
        assert_eq!(half(f32::INFINITY), 0x7c00);
        assert_eq!(half(f32::NAN) & 0x7e00, 0x7e00);
        assert_eq!(half(1.0 + 1.0 / 2048.0), 0x3c00); // a tie, to even
        assert_eq!(half(1.0 + 3.0 / 2048.0), 0x3c02); // a tie, to even
        assert_eq!(half(2.0f32.powi(-24)), 1); // the smallest subnormal
        assert_eq!(half(2.0f32.powi(-25)), 0); // half of it: a tie, to even
        assert_eq!(half(1e-7), 2);
        assert_eq!(half(2.0f32.powi(-14)), 0x0400); // the smallest normal
    }
}
