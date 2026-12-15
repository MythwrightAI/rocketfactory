//! Transforms between profiles, soft proofing, and the gamut alarm.
//!
//! Ported from Argo's `argo-colour` (`transform.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.
//! Argo built its transforms with Little CMS; here they are built and run by this crate, in Rust, natively and in
//! WebAssembly alike, to Little CMS's numbers (Little CMS is MIT licensed; its notice is in this crate's
//! `LICENSE-LITTLE-CMS`). Argo's rules hold:
//!
//! - the component methods take colour components only, never alpha;
//! - the RGBA methods split the colour off, transform it, and assign the original alpha straight across, so
//!   `dst[i][3].to_bits() == src[i][3].to_bits()` for every pixel, NaN payloads and all;
//! - a buffer of the wrong shape or length is refused with a stable code, never half converted.
//!
//! Two changes from Argo. The gamut alarm's colour belongs to the proofing transform that paints it, not to the
//! process (Little CMS keeps one alarm for everything, which is why Argo's was global). And a colour outside the
//! input's cube 0 to 1, where Little CMS's table of the check ends, is checked against the proof's gamut itself as
//! well as at the cube's nearest edge ([`Transform::out_of_gamut`]); inside the cube the flags are Little CMS's. The
//! check at the colour itself is Little CMS's rule, which clears a large first miss where the print misses on its
//! second trip too, so beyond the cube a small region of colours the press cannot print is still left clear
//! (rocketfactory-38).

use std::sync::{Arc, OnceLock};

use super::clut::{Clut16, Interpolation};
use super::fixed::{byte, byte_of_word, unit_of_word, word, word_of_byte};
use super::link::{Intent, Link, link};
use super::pipeline::{MAX_CHANNELS, Pipeline, Stage, decode_lab, encode_lab};
use super::profile::{ColourSpace, Model, Profile, ProfileError};
use super::shaper16::MatrixShaper16;
use crate::lab::Lab;

/// How a transform converts: which intent, and whether black points are mapped onto each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TransformOptions {
    /// The rendering intent.
    pub intent: Intent,
    /// Whether the source's black lands on the destination's (black point compensation).
    pub black_point_compensation: bool,
}

impl TransformOptions {
    /// `intent`, with or without black point compensation.
    #[must_use]
    pub const fn new(intent: Intent, black_point_compensation: bool) -> Self {
        Self { intent, black_point_compensation }
    }
}

impl Default for TransformOptions {
    /// Relative colorimetric with black point compensation: Argo's default print intent, and the sane default
    /// everywhere else; it keeps in-gamut colour exactly and does not crush shadows.
    fn default() -> Self {
        Self::new(Intent::RelativeColorimetric, true)
    }
}

/// The gamut check of a proofing transform: a table over the input's cube of how far each colour misses the proof's
/// gamut, the check the table's nodes are made with, for a colour outside the cube, and the colour that paints those
/// that miss.
#[derive(Clone, Debug)]
struct Gamut {
    table: Clut16,
    check: RoundTrip,
    alarm: [u16; 3],
}

/// How far a colour may move on a round trip through the proof before it counts as out of its gamut, in ΔE76:
/// Little CMS's threshold for a table-based proof (`ERR_THERESHOLD`).
const GAMUT_THRESHOLD: f64 = 5.0;

/// Nodes along each input of the gamut table: Little CMS's high-resolution grid for the proof's four channels.
const GAMUT_GRID: usize = 23;

/// The fast 8-bit path for one matrix-shaper RGB onto another (Little CMS's `OptimizeMatrixShaper`): curves to
/// 1.14 fixed point, the matrix in 1.14, and the inverse curves tabulated over 16385 steps, straight to bytes.
#[derive(Clone, Debug)]
struct MatrixShaper8 {
    first: [Box<[i32; 256]>; 3],
    matrix: [[i32; 3]; 3],
    second: [Box<[u16]>; 3],
}

/// A built conversion between profiles. `Send + Sync`: it can live in a cache keyed by the profiles' hashes and
/// [`TransformOptions`] and be applied from any thread.
#[derive(Clone)]
pub struct Transform {
    input: ColourSpace,
    output: ColourSpace,
    pipeline: Pipeline,
    gamut: Option<Gamut>,
    encoded8: Option<MatrixShaper8>,
    /// The 16-bit image path's tables, built on its first use (`None` where the pipeline is not a matrix-shaper's).
    tables16: OnceLock<Option<Arc<MatrixShaper16>>>,
}

impl std::fmt::Debug for Transform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transform")
            .field("input", &self.input)
            .field("output", &self.output)
            .field("gamut_alarm", &self.gamut.as_ref().map(|gamut| gamut.alarm))
            .finish_non_exhaustive()
    }
}

fn chain_link(model: &Model, options: TransformOptions) -> Link<'_> {
    Link { model, intent: options.intent, bpc: options.black_point_compensation }
}

impl Transform {
    /// A conversion from `input` to `output`.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` from CMYK to CMYK: a separation change, not a conversion this crate makes (Argo's
    /// contract).
    pub fn new(input: &Profile, output: &Profile, options: TransformOptions) -> Result<Self, ProfileError> {
        if input.space() == ColourSpace::Cmyk && output.space() == ColourSpace::Cmyk {
            return Err(ProfileError::SpaceMismatch { expected: ColourSpace::Rgb, found: Some(ColourSpace::Cmyk) });
        }
        let pipeline = link(&[chain_link(input.model(), options), chain_link(output.model(), options)]);
        let encoded8 = MatrixShaper8::of(input.model(), output.model(), &pipeline);
        Ok(Self {
            input: input.space(),
            output: output.space(),
            pipeline,
            gamut: None,
            encoded8,
            tables16: OnceLock::new(),
        })
    }

    /// A soft proof: `input` as it would print on `proof`, shown on `display`.
    ///
    /// `print` is how the document is converted into the print condition; `proof_intent` is how that condition is
    /// shown on the display, and absolute colorimetric shows the paper's white rather than normalising it away.
    /// With `gamut_alarm`, a colour the proof cannot print is painted that colour (16-bit RGB), and
    /// [`Transform::out_of_gamut`] says which those are.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless `input` and `display` are RGB and `proof` is CMYK.
    pub fn proofing(
        input: &Profile,
        display: &Profile,
        proof: &Profile,
        print: TransformOptions,
        proof_intent: Intent,
        gamut_alarm: Option<[u16; 3]>,
    ) -> Result<Self, ProfileError> {
        input.require(ColourSpace::Rgb)?;
        display.require(ColourSpace::Rgb)?;
        proof.require(ColourSpace::Cmyk)?;
        let pipeline = link(&[
            chain_link(input.model(), print),
            chain_link(proof.model(), print),
            Link { model: proof.model(), intent: Intent::RelativeColorimetric, bpc: false },
            Link { model: display.model(), intent: proof_intent, bpc: false },
        ]);
        let gamut = gamut_alarm.map(|alarm| {
            let check = RoundTrip::new(input.model(), proof.model(), print);
            Gamut { table: check.table(), check, alarm }
        });
        Ok(Self {
            input: ColourSpace::Rgb,
            output: ColourSpace::Rgb,
            pipeline,
            gamut,
            encoded8: None,
            tables16: OnceLock::new(),
        })
    }

    /// The input's device space.
    #[must_use]
    pub const fn input_space(&self) -> ColourSpace {
        self.input
    }

    /// The output's device space.
    #[must_use]
    pub const fn output_space(&self) -> ColourSpace {
        self.output
    }

    /// Whether a proofing transform with a gamut alarm finds `rgb` outside the proof's gamut. Always `false` for a
    /// transform without one.
    ///
    /// The check takes the colour's Lab to the proof's device and back, and flags a colour that comes back more
    /// than Little CMS's threshold away (ΔE76 5, and half a unit more by its rounding; where the proof's own tables
    /// do not bring the print back to itself either, the first miss is weighed against the second, as Little CMS
    /// weighs it). Inside the input's cube, 0 to 1 a channel, it is read from a table of that check at 23 nodes
    /// along each channel, through 16-bit words, exactly as Little CMS reads its own: its flags are Little CMS's,
    /// the table's interpolation included, which flags most of a cell around each node that misses (of 103,847
    /// canvas colours inside linear sRGB's cube, 3,052 on the synthetic press, where the check itself flags 137).
    ///
    /// Little CMS holds a colour outside the cube to it first, so a colour only a wider display shows (in linear
    /// sRGB, a channel below 0 or above 1) is checked as the cube's nearest edge, which is less saturated and which
    /// the press may print. Here such a colour is flagged where Little CMS flags it, and also where its own check
    /// misses, as a node of the table placed at it would: no flag Little CMS raises is cleared, so none ends at the
    /// cube's faces. A channel that is not a number is held to 0, and a colour too far to have a Lab (an infinite
    /// one) is out of gamut.
    ///
    /// What that was measured to catch, on the synthetic press, with each colour printed (8-bit ink) and measured
    /// apart from the check. In one sample of 200,000 display-p3 canvas colours (the test's seed), 96,153 lie
    /// beyond the cube: 5,365 were flagged held to the cube and 69,020 are, and each of the 49,440 that print more
    /// than ΔE76 8 away is flagged. That is the sample's, not a rule. In a second sample of 400,000, 2 of the 98,440
    /// beyond the cube that print more than 8 away are left clear, saturated oranges printing 10.2 and 15.8 away;
    /// and of 335,464 such oranges sampled densely (display-p3 red 0.95 to 1, green 0.40 to 0.56, blue 0 to 0.40),
    /// 737 are left clear, the worst 27.6 away. Inside the cube, in that sample, none printing more than 8 away is
    /// left clear (the worst left clear prints 7.3 away).
    ///
    /// The cause is the ratio in Little CMS's rule, which the own check keeps: where the print misses on its second
    /// trip too (by the threshold or more), the first miss counts only past 5.5 times the second, so a first miss up
    /// to about 27 can be cleared. The oranges print to a corner of the press's gamut (ink 0, 148, 255, 1), whose
    /// second trip misses by about the threshold. Flagging on the first miss alone beyond the cube is the follow-up
    /// (rocketfactory-38).
    #[must_use]
    pub fn out_of_gamut(&self, rgb: [f32; 3]) -> bool {
        self.gamut.as_ref().is_some_and(|gamut| {
            let rgb = rgb.map(|c| if c.is_nan() { 0.0 } else { c });
            // Little CMS's flag, of the colour held to the cube (the table's reader holds it), on both sides.
            let mut miss = [0.0f32];
            gamut.table.eval_float(Interpolation::Tetrahedral, &[rgb[0], rgb[1], rgb[2], 0.0], &mut miss);
            miss[0] > 0.0 || (rgb.iter().any(|c| *c < 0.0 || *c > 1.0) && gamut.check.miss(rgb) > 0)
        })
    }

    /// The colour at `rgb`, never the gamut alarm's: what a soft proof shows under its alarm.
    pub(crate) fn colour(&self, rgb: [f32; 3]) -> [f32; 3] {
        let p = self.pipeline.eval(&rgb);
        [p[0], p[1], p[2]]
    }

    /// One pixel's colour, as `f32` in the pipeline's units (0 to 1 a channel, ink as coverage).
    fn pixel(&self, input: &[f32]) -> [f32; MAX_CHANNELS] {
        if let Some(gamut) = &self.gamut
            && self.out_of_gamut([input[0], input[1], input[2]])
        {
            let alarm = gamut.alarm.map(|w| f32::from(w) / 65535.0);
            return [alarm[0], alarm[1], alarm[2], 0.0];
        }
        self.pipeline.eval(input)
    }

    fn wrong_shape(&self, expected_in: ColourSpace, expected_out: ColourSpace) -> ProfileError {
        if self.input == expected_in {
            ProfileError::SpaceMismatch { expected: expected_out, found: Some(self.output) }
        } else {
            ProfileError::SpaceMismatch { expected: expected_in, found: Some(self.input) }
        }
    }

    fn shape(&self, input: ColourSpace, output: ColourSpace) -> Result<(), ProfileError> {
        if self.input == input && self.output == output { Ok(()) } else { Err(self.wrong_shape(input, output)) }
    }

    /// RGB float in, RGB float out: the presentation and import path. Alpha is absent by construction.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless RGB to RGB; `buffer_length_mismatch` unless the buffers are as long.
    pub fn apply_rgb_f32(&self, src: &[[f32; 3]], dst: &mut [[f32; 3]]) -> Result<(), ProfileError> {
        self.shape(ColourSpace::Rgb, ColourSpace::Rgb)?;
        same_length(src.len(), dst.len())?;
        for (out, rgb) in dst.iter_mut().zip(src) {
            let p = self.pixel(rgb);
            *out = [p[0], p[1], p[2]];
        }
        Ok(())
    }

    /// RGB float in, 8-bit CMYK out: the print path.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless RGB to CMYK; `buffer_length_mismatch` unless the buffers are as long.
    pub fn apply_rgb_f32_to_cmyk8(&self, src: &[[f32; 3]], dst: &mut [[u8; 4]]) -> Result<(), ProfileError> {
        self.shape(ColourSpace::Rgb, ColourSpace::Cmyk)?;
        same_length(src.len(), dst.len())?;
        for (out, rgb) in dst.iter_mut().zip(src) {
            let p = self.pixel(rgb);
            *out = p.map(|v| byte(f64::from(v)));
        }
        Ok(())
    }

    /// CMYK float in, RGB float out: a tagged CMYK source arriving in the working space.
    ///
    /// **Units: ink coverage in 0 to 1**, one value a channel, as everywhere in this crate (Little CMS's own float
    /// CMYK is percent ink, which Argo scaled to; nothing here does). Values outside are held to the table's domain.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless CMYK to RGB; `buffer_length_mismatch` unless the buffers are as long.
    pub fn apply_cmyk_f32_to_rgb_f32(&self, src: &[[f32; 4]], dst: &mut [[f32; 3]]) -> Result<(), ProfileError> {
        self.shape(ColourSpace::Cmyk, ColourSpace::Rgb)?;
        same_length(src.len(), dst.len())?;
        for (out, ink) in dst.iter_mut().zip(src) {
            let p = self.pixel(ink);
            *out = [p[0], p[1], p[2]];
        }
        Ok(())
    }

    /// Straight-alpha RGBA float pixels: colour through the transform, alpha assigned across bit for bit.
    ///
    /// # Errors
    ///
    /// As [`Transform::apply_rgb_f32`].
    pub fn apply_rgba_f32(&self, src: &[[f32; 4]], dst: &mut [[f32; 4]]) -> Result<(), ProfileError> {
        self.shape(ColourSpace::Rgb, ColourSpace::Rgb)?;
        same_length(src.len(), dst.len())?;
        for (out, pixel) in dst.iter_mut().zip(src) {
            let p = self.pixel(&pixel[..3]);
            *out = [p[0], p[1], p[2], pixel[3]];
        }
        Ok(())
    }

    /// Straight-alpha RGBA16 pixels, the 16-bit image path: each channel's word through the transform to a word, as
    /// Little CMS saturates one, and each alpha copied across.
    ///
    /// Between two matrix-shaper profiles (no proof, no table) it runs through tables, built once on the first call,
    /// as [`Convert16`](crate::Convert16) does: every channel is what the float pipeline gives for it, as a word, or
    /// the word next to it ([`Transform::rgb16_exact`]). Any other transform runs its pipeline per pixel.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless RGB to RGB; `buffer_length_mismatch` unless the buffers hold as many pixels.
    /// Nothing is written then.
    pub fn apply_rgba16(&self, src: &[[u16; 4]], dst: &mut [[u16; 4]]) -> Result<(), ProfileError> {
        self.shape(ColourSpace::Rgb, ColourSpace::Rgb)?;
        same_length(src.len(), dst.len())?;
        let tables = self
            .tables16
            .get_or_init(|| if self.gamut.is_some() { None } else { MatrixShaper16::of(&self.pipeline).map(Arc::new) });
        match tables {
            Some(tables) => {
                for (out, pixel) in dst.iter_mut().zip(src) {
                    let [r, g, b] = tables.rgb16([pixel[0], pixel[1], pixel[2]]);
                    *out = [r, g, b, pixel[3]];
                }
            }
            None => {
                for (out, pixel) in dst.iter_mut().zip(src) {
                    let [r, g, b] = self.rgb16_of_pipeline([pixel[0], pixel[1], pixel[2]]);
                    *out = [r, g, b, pixel[3]];
                }
            }
        }
        Ok(())
    }

    /// One RGB colour of words by the float pipeline, with no table: what [`Transform::apply_rgba16`] is held to.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless RGB to RGB.
    pub fn rgb16_exact(&self, rgb: [u16; 3]) -> Result<[u16; 3], ProfileError> {
        self.shape(ColourSpace::Rgb, ColourSpace::Rgb)?;
        Ok(self.rgb16_of_pipeline(rgb))
    }

    fn rgb16_of_pipeline(&self, rgb: [u16; 3]) -> [u16; 3] {
        let p = self.pixel(&rgb.map(unit_of_word));
        [p[0], p[1], p[2]].map(|v| word(f64::from(v)))
    }

    /// Straight-alpha 8-bit RGBA, four interleaved bytes a pixel; each output alpha byte is the input's, copied.
    ///
    /// # Errors
    ///
    /// `profile_space_mismatch` unless RGB to RGB; `buffer_length_mismatch` unless both buffers are whole pixels and
    /// as many.
    pub fn apply_encoded8_rgba(&self, src: &[u8], dst: &mut [u8]) -> Result<(), ProfileError> {
        self.shape(ColourSpace::Rgb, ColourSpace::Rgb)?;
        if !src.len().is_multiple_of(4) || !dst.len().is_multiple_of(4) {
            return Err(ProfileError::LengthMismatch { input: src.len(), output: dst.len() });
        }
        same_length(src.len() / 4, dst.len() / 4)?;
        for (out, pixel) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
            self.encoded_pixel(&pixel[..3], &mut out[..3]);
            out[3] = pixel[3];
        }
        Ok(())
    }

    /// 8-bit components in and out, interleaved, no alpha: three bytes a pixel for RGB, four for CMYK.
    ///
    /// # Errors
    ///
    /// `buffer_length_mismatch` unless both buffers are whole pixels and as many.
    pub fn apply_encoded8(&self, src: &[u8], dst: &mut [u8]) -> Result<(), ProfileError> {
        let (n_in, n_out) = (self.input.components(), self.output.components());
        if !src.len().is_multiple_of(n_in) || !dst.len().is_multiple_of(n_out) {
            return Err(ProfileError::LengthMismatch { input: src.len(), output: dst.len() });
        }
        same_length(src.len() / n_in, dst.len() / n_out)?;
        for (out, pixel) in dst.chunks_exact_mut(n_out).zip(src.chunks_exact(n_in)) {
            self.encoded_pixel(pixel, out);
        }
        Ok(())
    }

    fn encoded_pixel(&self, pixel: &[u8], out: &mut [u8]) {
        if let Some(fast) = &self.encoded8 {
            fast.eval(pixel, out);
            return;
        }
        let mut input = [0.0f32; MAX_CHANNELS];
        for (i, b) in input.iter_mut().zip(pixel) {
            *i = f32::from(*b) / 255.0;
        }
        let p = self.pixel(&input);
        for (o, v) in out.iter_mut().zip(p) {
            *o = byte(f64::from(v));
        }
    }
}

fn same_length(input: usize, output: usize) -> Result<(), ProfileError> {
    if input == output { Ok(()) } else { Err(ProfileError::LengthMismatch { input, output }) }
}

/// Little CMS's 1.14 fixed point, `DOUBLE_TO_1FIXED14`.
fn fixed14(x: f64) -> i32 {
    (x * 16384.0 + 0.5).floor() as i32
}

impl MatrixShaper8 {
    /// The fast path, where the pipeline is curves, a matrix that is not the identity, and inverse curves.
    fn of(input: &Model, output: &Model, pipeline: &Pipeline) -> Option<Self> {
        let (Model::MatrixShaper { curves: first, .. }, Model::MatrixShaper { curves: second, .. }) = (input, output)
        else {
            return None;
        };
        let m = pipeline.single_matrix()?;
        let first = first.map(|curve| {
            Box::new(std::array::from_fn(|i| {
                let y = f64::from(curve.eval(f64::from((i as f64 / 255.0) as f32)) as f32);
                if y < 131_072.0 { fixed14(y) } else { i32::MAX }
            }))
        });
        let second = second.map(|curve| {
            (0..=16384)
                .map(|i| {
                    let v = f64::from(curve.eval_inverse(f64::from((f64::from(i) / 16384.0) as f32)) as f32);
                    word_of_byte(byte_of_word(word(v.clamp(0.0, 1.0))))
                })
                .collect()
        });
        Some(Self { first, matrix: m.map(|row| row.map(fixed14)), second })
    }

    fn eval(&self, pixel: &[u8], out: &mut [u8]) {
        let v = [0, 1, 2].map(|k| i64::from(self.first[k][usize::from(pixel[k])]));
        for (k, row) in self.matrix.iter().enumerate() {
            let row = row.map(i64::from);
            let l = (row[0] * v[0] + row[1] * v[1] + row[2] * v[2] + 0x2000) >> 14;
            out[k] = byte_of_word(self.second[k][l.clamp(0, 16384) as usize]);
        }
    }
}

impl Pipeline {
    /// The matrix of a curves, matrix, inverse-curves pipeline.
    fn single_matrix(&self) -> Option<[[f64; 3]; 3]> {
        match self.stages() {
            [Stage::Curves(_), Stage::Matrix { m, offset: None }, Stage::InverseCurves(_)] => Some(*m),
            _ => None,
        }
    }
}

/// The gamut check of a soft proof at one colour (the sampler of Little CMS's `_cmsCreateGamutCheckPipeline`): the
/// colour in Lab is taken to the proof's device and back twice, and the miss is how far past the threshold the first
/// trip lands (or, where both miss, the ratio of the misses).
#[derive(Clone, Debug)]
struct RoundTrip {
    to_lab: Pipeline,
    forward: Pipeline,
    reverse: Pipeline,
}

impl RoundTrip {
    fn new(input: &Model, proof: &Model, print: TransformOptions) -> Self {
        let relative = Intent::RelativeColorimetric;
        let lab = Link { model: &Model::Lab, intent: relative, bpc: false };
        let press = Link { model: proof, intent: relative, bpc: false };
        Self {
            to_lab: link(&[chain_link(input, print), lab]),
            forward: link(&[lab, press]),
            reverse: link(&[press, lab]),
        }
    }

    fn trip(&self, lab: Lab) -> Lab {
        let ink = self.forward.eval(&encode_lab(lab)).map(|v| f32::from(word(f64::from(v))) / 65535.0);
        decode_lab(&self.reverse.eval(&ink))
    }

    /// The miss at `rgb`, as a node of the gamut table holds it: a whole number, 0 inside the gamut. A colour too
    /// far from any gamut to have a Lab (an infinite one) misses by the most a node holds.
    fn miss(&self, rgb: [f32; 3]) -> u16 {
        let lab_in = decode_lab(&self.to_lab.eval(&rgb));
        let lab_out = self.trip(lab_in);
        let first = delta_e_76(lab_in, lab_out);
        if !first.is_finite() {
            return u16::MAX;
        }
        let second = delta_e_76(lab_out, self.trip(lab_out));
        let miss = if first < GAMUT_THRESHOLD {
            0.0
        } else if second < GAMUT_THRESHOLD {
            first - GAMUT_THRESHOLD
        } else {
            let ratio = if second == 0.0 { first } else { first / second };
            if ratio > GAMUT_THRESHOLD { ratio - GAMUT_THRESHOLD } else { 0.0 }
        };
        (miss + 0.5).floor().clamp(0.0, 65535.0) as u16
    }

    /// The gamut table over the input's 0 to 1 (`_cmsCreateGamutCheckPipeline`). Little CMS sizes the table by the
    /// proof's four channels and reads only the input's three, so the fourth input is ignored.
    fn table(&self) -> Clut16 {
        let n = GAMUT_GRID;
        let node = |i: usize| f32::from(word(i as f64 / (n - 1) as f64)) / 65535.0;
        let mut nodes = Vec::with_capacity(n.pow(4));
        for r in 0..n {
            for g in 0..n {
                for b in 0..n {
                    nodes.extend(std::iter::repeat_n(self.miss([node(r), node(g), node(b)]), n));
                }
            }
        }
        Clut16::new(4, 1, n, nodes)
    }
}

fn delta_e_76(a: Lab, b: Lab) -> f64 {
    ((a.l - b.l).powi(2) + (a.a - b.a).powi(2) + (a.b - b.b).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RgbProfileSpec, assumed_srgb};

    fn tabled(transform: &Transform) -> bool {
        let mut out = [[0u16; 4]];
        transform.apply_rgba16(&[[1, 2, 3, 4]], &mut out).expect("RGB to RGB");
        transform.tables16.get().expect("built on the first call").is_some()
    }

    #[test]
    fn the_16_bit_path_is_tabled_for_matrix_shapers_and_nothing_else() {
        let (srgb, canvas) = (assumed_srgb(), Profile::display_p3_canvas());
        let display = Profile::matrix_shaper(&RgbProfileSpec::DISPLAY_RGB_P3).expect("the display");
        for options in [TransformOptions::default(), TransformOptions::new(Intent::Perceptual, false)] {
            assert!(tabled(&Transform::new(&srgb, &canvas, options).expect("sRGB to the canvas")));
            assert!(tabled(&Transform::new(&srgb, &srgb, options).expect("sRGB to itself")));
            assert!(tabled(&Transform::new(&display, &srgb, options).expect("the display to sRGB")));
        }
        let (working, press) = (Profile::working_linear_srgb(), Profile::synthetic_press());
        let print = TransformOptions::default();
        let proof = Transform::proofing(&working, &display, &press, print, Intent::RelativeColorimetric, None)
            .expect("the proof");
        assert!(!tabled(&proof), "a proof runs through the press's tables, not curves and matrices");
    }
}
