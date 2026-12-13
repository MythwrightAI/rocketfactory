//! Kernel 3: sRGB to Display P3 on RGBA16, as an ICC engine does it (`Colour`: curves as tables, a matrix), and
//! through a 33³ 3D LUT with tetrahedral interpolation (`ColourLut`). Alpha passes through both.

use crate::Exec;
use crate::numbers::{mul_add, unit};

/// Linear sRGB to linear Display P3.
const M: [[f64; 3]; 3] =
    [[0.8224621, 0.1775380, 0.0000000], [0.0331941, 0.9668058, 0.0000000], [0.0170827, 0.0723974, 0.9105199]];
/// Intervals of the output curve's table, linearly interpolated; the brief asks for at least 4,096.
const ENC_STEPS: usize = 4096;
/// Rows each piece of work the threads share covers.
const ROWS: usize = 16;

fn lin(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn enc(v: f64) -> f64 {
    if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// The whole transform of one colour in f64, unrounded: what the LUT is built from.
fn transform(rgb: [f64; 3]) -> [f64; 3] {
    let l = rgb.map(lin);
    M.map(|m| enc((m[0] * l[0] + m[1] * l[1] + m[2] * l[2]).clamp(0.0, 1.0)))
}

/// The transform with its curves as tables, made once.
pub struct Colour {
    /// The input curve for every 16-bit value: exact.
    lin: Vec<f32>,
    /// The output curve over [0, 1] in `ENC_STEPS` intervals, in 16-bit units: each interval's start and its rise,
    /// so one load serves a linear interpolation. One more for v = 1 exactly.
    enc: Vec<[f32; 2]>,
    matrix: [[f32; 3]; 3],
}

impl Default for Colour {
    fn default() -> Self {
        Self::new()
    }
}

impl Colour {
    pub fn new() -> Self {
        let lin = (0..65536).map(|v| lin(v as f64 / 65535.0) as f32).collect();
        let at = |i: usize| (enc(i as f64 / ENC_STEPS as f64) * 65535.0) as f32;
        let enc = (0..=ENC_STEPS).map(|i| [at(i), at((i + 1).min(ENC_STEPS)) - at(i)]).collect();
        Self { lin, enc, matrix: M.map(|r| r.map(|v| v as f32)) }
    }

    /// Transforms `src` (S × S RGBA16, row-major) into `out`.
    pub fn run(&self, exec: &Exec, size: usize, src: &[u16], out: &mut [u16]) {
        assert!(src.len() == size * size * 4 && out.len() == src.len(), "the images are S × S × 4 values");
        let (lin, enc, m) = (&self.lin[..65536], &self.enc[..ENC_STEPS + 1], &self.matrix);
        exec.for_each_chunk(
            out,
            ROWS * size * 4,
            || (),
            |_, i, piece| {
                let src = &src[i * ROWS * size * 4..][..piece.len()];
                for (d, s) in piece.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                    let l = [lin[s[0] as usize], lin[s[1] as usize], lin[s[2] as usize]];
                    for (c, m) in m.iter().enumerate() {
                        let v = unit(mul_add(m[0], l[0], mul_add(m[1], l[1], m[2] * l[2])));
                        let t = v * ENC_STEPS as f32;
                        let k = (t as i32).clamp(0, ENC_STEPS as i32) as usize;
                        let [at, rise] = enc[k];
                        d[c] = (mul_add(t - k as f32, rise, at) + 0.5) as u16;
                    }
                    d[3] = s[3];
                }
            },
        );
    }
}

/// Points of the LUT along each axis.
pub const N3: usize = 33;

/// The transform with a saturation boost, baked into a 33³ LUT and read back by tetrahedral interpolation.
pub struct ColourLut {
    /// `((r * 33 + g) * 33 + b) * 3 + c`.
    lut: Vec<f32>,
}

impl Default for ColourLut {
    fn default() -> Self {
        Self::new()
    }
}

impl ColourLut {
    /// The brief's LUT, built in f64 and kept in f32.
    pub fn new() -> Self {
        let mut lut = Vec::with_capacity(N3 * N3 * N3 * 3);
        for r in 0..N3 {
            for g in 0..N3 {
                for b in 0..N3 {
                    let o = transform([r, g, b].map(|v| v as f64 / 32.0));
                    let l = 0.2126 * o[0] + 0.7152 * o[1] + 0.0722 * o[2];
                    lut.extend(o.map(|o| (l + 1.25 * (o - l)).clamp(0.0, 1.0) as f32));
                }
            }
        }
        Self { lut }
    }

    /// Transforms `src` (S × S RGBA16, row-major) into `out`.
    pub fn run(&self, exec: &Exec, size: usize, src: &[u16], out: &mut [u16]) {
        assert!(src.len() == size * size * 4 && out.len() == src.len(), "the images are S × S × 4 values");
        const R: usize = N3 * N3 * 3;
        const G: usize = N3 * 3;
        const B: usize = 3;
        // For each case: the offsets of the two corners between (r, g, b) and (r+1, g+1, b+1) on the
        // tetrahedron's path, and the fractions (r, g, b as 0, 1, 2) largest first.
        const CASES: [(usize, usize, [usize; 3]); 6] = [
            (R, R + G, [0, 1, 2]),
            (R, R + B, [0, 2, 1]),
            (B, R + B, [2, 0, 1]),
            (B, G + B, [2, 1, 0]),
            (G, G + B, [1, 2, 0]),
            (G, R + G, [1, 0, 2]),
        ];
        // The case for each set of comparisons, as the reference's branches decide it.
        const WHICH: [usize; 32] = {
            let mut which = [0; 32];
            let mut bits = 0;
            while bits < 32 {
                let (rg, gb, rb, bg, br) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0, bits & 16 != 0);
                which[bits] = if rg {
                    if gb {
                        0
                    } else if rb {
                        1
                    } else {
                        2
                    }
                } else if bg {
                    3
                } else if br {
                    4
                } else {
                    5
                };
                bits += 1;
            }
            which
        };
        let lut = &self.lut[..N3 * N3 * N3 * 3];
        exec.for_each_chunk(
            out,
            ROWS * size * 4,
            || (),
            |_, i, piece| {
                let src = &src[i * ROWS * size * 4..][..piece.len()];
                for (d, s) in piece.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                    // The cell's index is found in integers (floor(v * 32 / 65535) exactly); the fraction in f32.
                    let cell = |v: u16| {
                        let i = ((v as u32 * 32) / 65535).min(N3 as u32 - 2);
                        (i as usize, v as f32 * (32.0 / 65535.0) - i as f32)
                    };
                    let ((r, fr), (g, fg), (b, fb)) = (cell(s[0]), cell(s[1]), cell(s[2]));
                    // The six cases and their ties as the reference has them, chosen by the comparisons as bits
                    // rather than by branches: the fractions come from a hashed channel, so branches on their
                    // order would be mispredicted half the time.
                    let bits = (fr > fg) as usize
                        | ((fg > fb) as usize) << 1
                        | ((fr > fb) as usize) << 2
                        | ((fb > fg) as usize) << 3
                        | ((fb > fr) as usize) << 4;
                    let case = WHICH[bits];
                    let (c1, c2, order) = CASES[case];
                    let f = [fr, fg, fb];
                    let (f1, f2, f3) = (f[order[0]], f[order[1]], f[order[2]]);
                    let at = r * R + g * G + b * B;
                    let (p0, p1, p2, p3) =
                        (&lut[at..at + 3], &lut[at + c1..][..3], &lut[at + c2..][..3], &lut[at + R + G + B..][..3]);
                    for c in 0..3 {
                        let v =
                            mul_add(f3, p3[c] - p2[c], mul_add(f2, p2[c] - p1[c], mul_add(f1, p1[c] - p0[c], p0[c])));
                        d[c] = (unit(v) * 65535.0 + 0.5) as u16;
                    }
                    d[3] = s[3];
                }
            },
        );
    }
}
