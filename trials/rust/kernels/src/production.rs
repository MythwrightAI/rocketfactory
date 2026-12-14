//! The trial re-run on rocketfactory's first production kernels (card rocketfactory-2): the colour work done with
//! `rocketfactory-colour`'s public API, as an engine calling it would, and nothing of the trial's own colour code.
//!
//! - `crate-colour`: the brief's kernel 3 (sRGB-encoded RGBA16 to Display P3, sRGB-encoded), made of the crate's
//!   transfer function ([`TransferFunction::Srgb`]) and its working-space conversion
//!   ([`WorkingSpace::LinearSrgb`] to [`WorkingSpace::DisplayP3`]), clamped and rounded as the brief says. It is held
//!   to the reference's golden output, so its time stands beside the C++ trial's `colour`.
//! - `crate-icc`: the same colours through the crate's ICC [`Transform`] from the assumed sRGB profile to the
//!   display-p3 canvas: the path a tagged import takes. Held to the same golden output.
//! - `crate-colour16` and `crate-icc16`: the same two through the crate's 16-bit image path (card rocketfactory-18),
//!   [`Convert16`] and [`Transform::apply_rgba16`]: the curves as tables, 65,536 values going in and 4,096
//!   intervals coming out, as the trial's own `colour` does. The tables are built before the clock.
//! - `hdr`: the PQ and HLG transfer functions: each channel read as a PQ signal, decoded, scaled so 1,000 cd/m² is
//!   HLG's 1.0, and encoded as HLG. The C++ trial has its twin (`trials/cpp/src/twins.cpp`), the same f64 arithmetic.
//! - `delta-e`: ΔE2000 ([`delta_e_2000`]) on pairs of Lab colours made from the brief's hash, written as a grey
//!   image of ΔE / 10. Its C++ twin is the crate's function written out line for line.

use rocketfactory_colour::{
    Conversion, Convert16, Intent, Lab, Profile, TransferFunction, Transform, TransformOptions, WorkingSpace,
    assumed_srgb, delta_e_2000, linear_to_hlg, pq_to_linear,
};
use rocketfactory_core::Rgba;

use crate::Exec;
use crate::numbers::{hash32, unit, unit_to_16};

/// Rows each piece of work the threads share covers, as the trial's own colour kernels.
const ROWS: usize = 16;

fn check_sizes(size: usize, src: &[u16], out: &[u16]) {
    assert!(src.len() == size * size * 4 && out.len() == src.len(), "the images are S × S × 4 values");
}

/// The brief's colour transform through the crate's transfer function and conversion.
pub struct CrateColour {
    conversion: Conversion,
}

impl Default for CrateColour {
    fn default() -> Self {
        Self::new()
    }
}

impl CrateColour {
    pub fn new() -> Self {
        Self { conversion: WorkingSpace::LinearSrgb.conversion_to(WorkingSpace::DisplayP3) }
    }

    /// Transforms `src` (S × S RGBA16, row-major) into `out`; alpha passes through.
    pub fn run(&self, exec: &Exec, size: usize, src: &[u16], out: &mut [u16]) {
        check_sizes(size, src, out);
        let conversion = &self.conversion;
        exec.for_each_chunk(
            out,
            ROWS * size * 4,
            || (),
            |_, i, piece| {
                let src = &src[i * ROWS * size * 4..][..piece.len()];
                for (d, s) in piece.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                    let [r, g, b] = [s[0], s[1], s[2]].map(|v| f32::from(v) / 65535.0);
                    let linear = TransferFunction::Srgb.decode(Rgba::new(r, g, b, 1.0));
                    let p3 = conversion.apply(linear);
                    let clamped = Rgba::new(unit(p3.r), unit(p3.g), unit(p3.b), p3.a);
                    let encoded = TransferFunction::Srgb.encode(clamped);
                    d[0] = unit_to_16(encoded.r);
                    d[1] = unit_to_16(encoded.g);
                    d[2] = unit_to_16(encoded.b);
                    d[3] = s[3];
                }
            },
        );
    }
}

/// The same colours through the crate's ICC transform, sRGB-encoded in and display-p3 canvas out.
pub struct CrateIcc {
    transform: Transform,
}

impl Default for CrateIcc {
    fn default() -> Self {
        Self::new()
    }
}

impl CrateIcc {
    pub fn new() -> Self {
        let options = TransformOptions::new(Intent::RelativeColorimetric, false);
        let transform = Transform::new(&assumed_srgb(), &Profile::display_p3_canvas(), options)
            .expect("an RGB profile onto an RGB profile makes a transform");
        Self { transform }
    }

    /// Transforms `src` (S × S RGBA16, row-major) into `out`; alpha passes through.
    pub fn run(&self, exec: &Exec, size: usize, src: &[u16], out: &mut [u16]) {
        check_sizes(size, src, out);
        let transform = &self.transform;
        exec.for_each_chunk(
            out,
            ROWS * size * 4,
            || (vec![[0.0f32; 3]; ROWS * size], vec![[0.0f32; 3]; ROWS * size]),
            |(rgb_in, rgb_out), i, piece| {
                let src = &src[i * ROWS * size * 4..][..piece.len()];
                let pixels = piece.len() / 4;
                let (rgb_in, rgb_out) = (&mut rgb_in[..pixels], &mut rgb_out[..pixels]);
                for (rgb, s) in rgb_in.iter_mut().zip(src.as_chunks::<4>().0) {
                    *rgb = [s[0], s[1], s[2]].map(|v| f32::from(v) / 65535.0);
                }
                transform.apply_rgb_f32(rgb_in, rgb_out).expect("RGB to RGB, buffers as long");
                for ((d, s), rgb) in piece.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0).zip(&*rgb_out)
                {
                    d[0] = unit_to_16(rgb[0]);
                    d[1] = unit_to_16(rgb[1]);
                    d[2] = unit_to_16(rgb[2]);
                    d[3] = s[3];
                }
            },
        );
    }
}

/// The brief's colour transform through the crate's 16-bit image path between working spaces.
pub struct CrateColour16 {
    convert: Convert16,
}

impl Default for CrateColour16 {
    fn default() -> Self {
        Self::new()
    }
}

impl CrateColour16 {
    pub fn new() -> Self {
        let convert = Convert16::new(
            TransferFunction::Srgb,
            WorkingSpace::LinearSrgb,
            WorkingSpace::DisplayP3,
            TransferFunction::Srgb,
        );
        Self { convert }
    }

    /// Transforms `src` (S × S RGBA16, row-major) into `out`; alpha passes through.
    pub fn run(&self, exec: &Exec, size: usize, src: &[u16], out: &mut [u16]) {
        check_sizes(size, src, out);
        let convert = &self.convert;
        exec.for_each_chunk(
            out,
            ROWS * size * 4,
            || (),
            |_, i, piece| {
                let src = &src[i * ROWS * size * 4..][..piece.len()];
                convert.apply_rgba16(src.as_chunks::<4>().0, piece.as_chunks_mut::<4>().0).expect("as many pixels");
            },
        );
    }
}

/// The ICC transform's 16-bit image path, sRGB-encoded in and display-p3 canvas out.
pub struct CrateIcc16 {
    transform: Transform,
}

impl Default for CrateIcc16 {
    fn default() -> Self {
        Self::new()
    }
}

impl CrateIcc16 {
    pub fn new() -> Self {
        let icc = CrateIcc::new();
        // The tables are built on the first call: made here, before the clock, as the brief allows.
        icc.transform.apply_rgba16(&[[0; 4]], &mut [[0; 4]]).expect("RGB to RGB");
        Self { transform: icc.transform }
    }

    /// Transforms `src` (S × S RGBA16, row-major) into `out`; alpha passes through.
    pub fn run(&self, exec: &Exec, size: usize, src: &[u16], out: &mut [u16]) {
        check_sizes(size, src, out);
        let transform = &self.transform;
        exec.for_each_chunk(
            out,
            ROWS * size * 4,
            || (),
            |_, i, piece| {
                let src = &src[i * ROWS * size * 4..][..piece.len()];
                transform.apply_rgba16(src.as_chunks::<4>().0, piece.as_chunks_mut::<4>().0).expect("RGB to RGB");
            },
        );
    }
}

/// `floor(clamp(v, 0, 1) * 65535 + 0.5)` in f64, as the twin rounds.
fn round16_f64(v: f64) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

/// The HDR transfer functions: PQ decoded, 1,000 cd/m² scaled to 1.0, HLG encoded.
pub fn hdr(exec: &Exec, size: usize, src: &[u16], out: &mut [u16]) {
    check_sizes(size, src, out);
    exec.for_each_chunk(
        out,
        ROWS * size * 4,
        || (),
        |_, i, piece| {
            let src = &src[i * ROWS * size * 4..][..piece.len()];
            for (d, s) in piece.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                for c in 0..3 {
                    let signal = f64::from(s[c]) / 65535.0;
                    d[c] = round16_f64(linear_to_hlg(pq_to_linear(signal) * 10.0));
                }
                d[3] = s[3];
            }
        },
    );
}

/// The pair of Lab colours the `delta-e` kernel compares at pixel `i`: one spread over Lab from `hash32(2i)`, the
/// other a step of up to 4 from it in each axis, from `hash32(2i + 1)`. Every value is exact in f64.
#[inline(always)]
pub fn lab_pair(i: u32) -> (Lab, Lab) {
    let (h1, h2) = (hash32(i.wrapping_mul(2)), hash32(i.wrapping_mul(2).wrapping_add(1)));
    let l = f64::from(h1 & 0x3FF) * 100.0 / 1023.0;
    let a = f64::from((h1 >> 10) & 0x7FF) / 8.0 - 128.0;
    let b = f64::from((h1 >> 21) & 0x7FF) / 8.0 - 128.0;
    let step = |shift: u32| (f64::from((h2 >> shift) & 0xFF) - 128.0) / 32.0;
    (Lab::new(l, a, b), Lab::new(l + step(0), a + step(8), b + step(16)))
}

/// ΔE2000 of every pixel's pair, written as grey RGBA16: `round16(ΔE / 10)`, alpha opaque.
pub fn delta_e(exec: &Exec, size: usize, out: &mut [u16]) {
    assert!(out.len() == size * size * 4, "the image is S × S × 4 values");
    exec.for_each_chunk(
        out,
        ROWS * size * 4,
        || (),
        |_, i, piece| {
            let first = (i * ROWS * size) as u32;
            for (k, d) in piece.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (left, right) = lab_pair(first + k as u32);
                let v = round16_f64(delta_e_2000(left, right) / 10.0);
                *d = [v, v, v, 65535];
            }
        },
    );
}
