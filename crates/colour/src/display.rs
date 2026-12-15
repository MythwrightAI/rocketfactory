//! The display as a 45³ lookup table: the working space onto a display-p3 canvas, for a GPU to sample.
//!
//! Colour management per pixel on the GPU is one texture lookup. A [`DisplayLut`] samples a [`Transform`] from the
//! linear working space onto the canvas (the display-p3 canvas is the Display P3 primaries with the sRGB curve, as a
//! browser's `display-p3` canvas holds its values) at 45 nodes along each axis, and the GPU's trilinear filtering
//! finds every value between. Its nodes are spaced evenly in sRGB-encoded working values, not in linear light, so
//! the shadows get the nodes they need: the lookup encodes the linear value first (the shaper), then samples.
//!
//! **What the table covers.** Working values are not held to 0 to 1: in the default working space, linear sRGB, a
//! colour only the P3 canvas can show has a channel below 0 (P3's green is about -0.225 red), and one above 1 is
//! brighter than the working white. The table made for the canvas ([`DisplayLut::display_p3`],
//! [`DisplayLut::soft_proof`]) covers its [domain](DisplayLut::domain): the smallest box holding both the working
//! cube 0 to 1 and every colour the canvas can show, so each of those reaches the screen. The shaper is the sRGB
//! curve made odd (`sign(x)·srgb(|x|)`), so the nodes below 0 are spaced as those above it are. A value beyond the
//! box is held to the box, channel by channel in the working space, and then clipped: after the lookup, whatever
//! the canvas cannot show is held to 0 to 1, channel by channel in the canvas's encoding. Inside the box that is
//! the canvas's own clip; beyond it (a colour brighter than the canvas's white, say) holding to the box first is
//! not, and its hue may move further than the canvas alone would move it. Nothing is compressed: a colour the
//! canvas can show is shown as it is,
//! and bringing brighter or wider colours in gently is a view's choice, made before the table. 45 nodes keep the
//! default table's spacing inside the cube as fine as a 33³ table over the cube alone (proposed on rocketfactory-16;
//! `trials/display-range/` measures each way that was weighed: clip, compress, two tables, and this one).
//!
//! A soft proof is the same table made from a proofing transform: its colours are the print as the display shows it,
//! and its fourth channel says where the print cannot reach (1 outside the proof's gamut, 0 inside), so the shader
//! can paint the alarm as it likes, an overlay or a stripe, rather than having one colour baked in. The flag is
//! [`Transform::out_of_gamut`]'s at each node: inside the working cube Little CMS's, read from its table of the
//! gamut check, and beyond the cube, where that table ends, Little CMS's flag of the cube's nearest edge or the check
//! of the node's own colour, so a colour the print cannot reach may be flagged though the print reaches that edge.
//! Not every such colour is: the check weighs its first miss against a second, and clears a large one where the print
//! misses on its second trip too (a small region of saturated oranges on the synthetic press, at
//! [`Transform::out_of_gamut`]; rocketfactory-38).
//!
//! The layout is a 3D texture's: red along x (fastest), then green along y, then blue along z, four channels a
//! texel, as `rgba16float` (filterable in every WebGPU implementation) or `rgba32float`. [`DisplayLut::sample`] is
//! the lookup on the CPU, the oracle the GPU's is held to, and [`DisplayLut::WGSL`] is the lookup as a shader.

use rocketfactory_core::{linear_to_srgb, srgb_to_linear};

use crate::icc::{ColourSpace, Intent, Profile, ProfileError, Transform, TransformOptions};

/// Nodes along each axis of a [`DisplayLut`].
pub const DISPLAY_LUT_SIZE: usize = 45;

/// The display transform as a 45³ table of RGBA over a box of working values: colour, and where it is a soft proof,
/// the gamut flag.
#[derive(Clone, PartialEq)]
pub struct DisplayLut {
    nodes: Vec<[f32; 4]>,
    /// The box, encoded by the shaper: its lowest and highest corner.
    encoded: [[f32; 3]; 2],
}

impl std::fmt::Debug for DisplayLut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let flagged = self.nodes.iter().filter(|node| node[3] > 0.5).count();
        f.debug_struct("DisplayLut")
            .field("size", &DISPLAY_LUT_SIZE)
            .field("domain", &self.domain())
            .field("flagged", &flagged)
            .finish_non_exhaustive()
    }
}

/// The shaper: the sRGB encoding made odd, so values below 0 are encoded as those above it are.
fn encode(x: f32) -> f32 {
    if x < 0.0 { -linear_to_srgb(-x) } else { linear_to_srgb(x) }
}

/// The shaper's inverse.
fn decode(u: f32) -> f32 {
    if u < 0.0 { -srgb_to_linear(-u) } else { srgb_to_linear(u) }
}

impl DisplayLut {
    /// The lookup as a WGSL function: `lut` is the table as a 3D texture, `trilinear` a linear, clamp-to-edge sampler,
    /// and `lo` and `hi` the table's [`DisplayLut::encoded_domain`] (uniforms, the same for every pixel). It returns
    /// the canvas's colour, held to 0 to 1, and in `a` the gamut flag (above one half: out of gamut). Its first line
    /// names it, as every shader the crates ship is named, so that `rocketfactory-gpu`'s list of shaders, which runs
    /// each against its oracle, cannot miss it.
    pub const WGSL: &str = r"
// rocketfactory shader: colour.display-lut
fn rocketfactory_display_lut(
    lut: texture_3d<f32>, trilinear: sampler, linear: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>,
) -> vec4<f32> {
    let m = abs(linear);
    let shaped = select(1.055 * pow(m, vec3<f32>(1.0 / 2.4)) - 0.055, m * 12.92, m <= vec3<f32>(0.0031308));
    let encoded = clamp(sign(linear) * shaped, lo, hi);
    let uvw = ((encoded - lo) / (hi - lo) * 44.0 + 0.5) / 45.0;
    let texel = textureSampleLevel(lut, trilinear, uvw, 0.0);
    return vec4<f32>(clamp(texel.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), texel.a);
}
";

    /// The table of `transform`, which must take linear working RGB to the display's RGB, over the working cube 0 to
    /// 1 alone: a value outside it is held to it. [`DisplayLut::display_p3`] and [`DisplayLut::soft_proof`] cover
    /// the canvas's whole gamut.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless the transform is RGB to RGB.
    pub fn new(transform: &Transform) -> Result<Self, ProfileError> {
        Self::over(transform, [[0.0; 3], [1.0; 3]])
    }

    /// The table of `transform` over the box `domain` (its lowest and highest corner, in linear working values).
    fn over(transform: &Transform, domain: [[f32; 3]; 2]) -> Result<Self, ProfileError> {
        for (space, expected) in
            [(transform.input_space(), ColourSpace::Rgb), (transform.output_space(), ColourSpace::Rgb)]
        {
            if space != expected {
                return Err(ProfileError::SpaceMismatch { expected, found: Some(space) });
            }
        }
        let encoded = domain.map(|corner| corner.map(encode));
        let n = DISPLAY_LUT_SIZE;
        let node = |k: usize, i: usize| {
            let [lo, hi] = [encoded[0][k], encoded[1][k]];
            decode(lo + (hi - lo) * i as f32 / (n - 1) as f32)
        };
        let mut nodes = Vec::with_capacity(n * n * n);
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    let linear = [node(0, r), node(1, g), node(2, b)];
                    let colour = transform.colour(linear);
                    let flag = if transform.out_of_gamut(linear) { 1.0 } else { 0.0 };
                    nodes.push([colour[0], colour[1], colour[2], flag]);
                }
            }
        }
        Ok(Self { nodes, encoded })
    }

    /// The box a table for the canvas covers in `working`: the working cube 0 to 1, and the display-p3 canvas's
    /// cube taken back into the working space with `options`. A matrix-shaper working space (every linear one is)
    /// takes the canvas's cube to a parallelepiped, which its eight corners bound.
    ///
    /// `working` must be RGB, which both callers have made sure of: [`DisplayLut::display_p3`] by building the
    /// transform onto the canvas first, [`DisplayLut::soft_proof`] by building the proof. A transform between two RGB
    /// profiles is always made, so there is no case in which the box falls back to the cube.
    fn reach(working: &Profile, options: TransformOptions) -> [[f32; 3]; 2] {
        let Ok(back) = Transform::new(&Profile::display_p3_canvas(), working, options) else {
            unreachable!("the canvas and an RGB working space make a transform between two RGB profiles")
        };
        let mut domain = [[0.0f32; 3], [1.0; 3]];
        for corner in 0..8 {
            let canvas = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1].map(|bit| bit as f32);
            let at = back.colour(canvas);
            for k in 0..3 {
                domain[0][k] = domain[0][k].min(at[k]);
                domain[1][k] = domain[1][k].max(at[k]);
            }
        }
        domain
    }

    /// The working space shown on a display-p3 canvas, with `options` (relative colorimetric with black point
    /// compensation by default), over the box holding the working cube and every colour the canvas can show.
    #[must_use]
    pub fn display_p3(working: &Profile, options: TransformOptions) -> Self {
        let transform = Transform::new(working, &Profile::display_p3_canvas(), options);
        match transform.as_ref().map(|transform| Self::over(transform, Self::reach(working, options))) {
            Ok(Ok(lut)) => lut,
            _ => unreachable!("a transform between two RGB profiles is RGB to RGB"),
        }
    }

    /// The working space soft proofed on `proof` and shown on a display-p3 canvas: `print` into the press, the
    /// press shown absolute colorimetric (paper white as paper), and the gamut flag in the fourth channel. It covers
    /// the box [`DisplayLut::display_p3`] covers with `print`.
    ///
    /// The colours and the flags are the proof's across the whole box: each node is flagged by
    /// [`Transform::out_of_gamut`] at its own colour. Inside the cube the flag is Little CMS's, whose table flags a
    /// little beyond the gamut's edge; beyond it, Little CMS's flag of the nearest edge or the colour's own check, so
    /// no flag ends at the cube's faces, and a colour only the P3 canvas can show may be flagged though the press
    /// prints the working cube's nearest edge to it. It is not always flagged where the press cannot print it: the
    /// own check is Little CMS's rule, which clears a large first miss where the print misses on its second trip too,
    /// and a small region of saturated oranges the press cannot print is left clear (at
    /// [`Transform::out_of_gamut`]; rocketfactory-38).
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
        Self::over(&transform, Self::reach(working, print))
    }

    /// The box of linear working values the table covers: its lowest and its highest corner. A value beyond it is
    /// held to it before the lookup.
    #[must_use]
    pub fn domain(&self) -> [[f32; 3]; 2] {
        self.encoded.map(|corner| corner.map(decode))
    }

    /// The box encoded by the shaper: what [`DisplayLut::WGSL`] is given as `lo` and `hi`.
    #[must_use]
    pub const fn encoded_domain(&self) -> [[f32; 3]; 2] {
        self.encoded
    }

    /// The node at red `r`, green `g` and blue `b` (each `0..45`): the transform as it stands, the canvas's colour
    /// not yet clipped.
    #[must_use]
    pub fn node(&self, r: usize, g: usize, b: usize) -> [f32; 4] {
        let n = DISPLAY_LUT_SIZE;
        self.nodes[r + g * n + b * n * n]
    }

    /// The lookup, as the GPU makes it: the linear colour encoded by the shaper and held to the table's box, the
    /// table sampled trilinearly, and the colour held to 0 to 1, as the canvas holds it. The CPU oracle a shader's
    /// output is held to.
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
        let [lo, hi] = self.encoded;
        let mut base = [0usize; 3];
        let mut t = [0.0f32; 3];
        for k in 0..3 {
            let position = (encode(linear[k]).clamp(lo[k], hi[k]) - lo[k]) / (hi[k] - lo[k]) * last;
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
        for c in &mut out[..3] {
            *c = c.clamp(0.0, 1.0);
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
