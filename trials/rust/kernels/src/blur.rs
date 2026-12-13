//! Kernel 2: a separable Gaussian blur of radius 20 on RGBA16, each channel on its own, edges clamped. The
//! horizontal pass is rounded to 16 bits before the vertical pass reads it.
//!
//! The image is worked in bands of rows (what the threads share) and, inside a band, blocks of 64 columns: a
//! block's horizontal pass, with the 20 rows above and below that the vertical pass reaches, goes into a buffer
//! that stays in the cache, and its vertical pass reads from there. The intermediate image is never written out
//! whole; the price is the horizontal pass done again for those 40 rows of each band.

use crate::Exec;
use crate::numbers::mul_add;

pub const RADIUS: usize = 20;
pub const TAPS: usize = 2 * RADIUS + 1;
/// The width of a block, in pixels.
const BLOCK: usize = 64;
/// A block's row, in values.
const WIDE: usize = BLOCK * 4;
/// The values each step works on at once: four AVX2 registers (eight SIMD128 ones).
const LANES: usize = 32;

/// A blur's weights, made once and used for every image.
pub struct Blur {
    weights: [f32; TAPS],
}

impl Default for Blur {
    fn default() -> Self {
        Self::new()
    }
}

impl Blur {
    /// The brief's weights: sigma = radius / 3, normalised to sum 1 in f64, kept in f32.
    pub fn new() -> Self {
        let sigma = RADIUS as f64 / 3.0;
        let raw: [f64; TAPS] = std::array::from_fn(|i| {
            let k = i as f64 - RADIUS as f64;
            (-(k * k) / (2.0 * sigma * sigma)).exp()
        });
        let sum: f64 = raw.iter().sum();
        Self { weights: raw.map(|w| (w / sum) as f32) }
    }

    /// Blurs `src` (S × S RGBA16, row-major) into `out`, the same shape. S is a multiple of 64.
    pub fn run(&self, exec: &Exec, size: usize, src: &[u16], out: &mut [u16]) {
        let row = size * 4;
        assert!(size.is_multiple_of(BLOCK), "the size must be a multiple of {BLOCK}");
        assert!(src.len() == size * row && out.len() == size * row, "the images are S × S × 4 values");
        // At least four bands a thread where the image allows, none taller than 256 rows so a block's buffer stays
        // in the second cache, and a multiple of 32 rows so every band has an even number for `vertical`.
        let band = (size / (4 * exec.threads())).clamp(32, 256) / 32 * 32;
        exec.for_each_chunk(
            out,
            band * row,
            || Scratch::new(band),
            |scratch, b, out_band| self.band(size, src, b * band, out_band, scratch),
        );
    }

    fn band(&self, size: usize, src: &[u16], y0: usize, out: &mut [u16], scratch: &mut Scratch) {
        let row = size * 4;
        let rows = out.len() / row;
        for x0 in (0..size).step_by(BLOCK) {
            for r in 0..rows + 2 * RADIUS {
                let sy = (y0 + r).saturating_sub(RADIUS).min(size - 1);
                pad_row(&src[sy * row..][..row], x0, &mut scratch.padded);
                horizontal(&scratch.padded, &self.weights, &mut scratch.across[r * WIDE..][..WIDE]);
            }
            vertical(&scratch.across, rows, &self.weights, &mut out[x0 * 4..], row);
        }
    }
}

/// A thread's buffers: one row of a block with its margins, and a block's horizontal pass.
struct Scratch {
    padded: Vec<f32>,
    across: Vec<f32>,
}

impl Scratch {
    fn new(band: usize) -> Self {
        Self { padded: vec![0.0; (BLOCK + 2 * RADIUS) * 4], across: vec![0.0; (band + 2 * RADIUS) * WIDE] }
    }
}

/// Pixels `x0 - RADIUS .. x0 + BLOCK + RADIUS` of `row` in f32, the edges clamped.
fn pad_row(row: &[u16], x0: usize, padded: &mut [f32]) {
    let size = row.len() / 4;
    let first = x0.saturating_sub(RADIUS);
    let end = (x0 + BLOCK + RADIUS).min(size);
    let (head, rest) = padded.split_at_mut((RADIUS - (x0 - first)) * 4);
    let (body, tail) = rest.split_at_mut((end - first) * 4);
    let widen = |dst: &mut [f32], src: &[u16]| dst.iter_mut().zip(src).for_each(|(d, &s)| *d = s as f32);
    head.as_chunks_mut::<4>().0.iter_mut().for_each(|px| widen(px, &row[..4]));
    widen(body, &row[first * 4..end * 4]);
    tail.as_chunks_mut::<4>().0.iter_mut().for_each(|px| widen(px, &row[row.len() - 4..]));
}

/// The horizontal pass over one row of a block: `out[j] = round(sum over k of w[k] * padded[j + 4k])`.
///
/// The weights are symmetric, so the two taps either side of the centre are added first and multiplied once:
/// half the multiplies, and half as long a chain through each accumulator. It is rounded to 16 bits and kept
/// in f32 for the vertical pass.
fn horizontal(padded: &[f32], w: &[f32; TAPS], out: &mut [f32]) {
    assert!(padded.len() >= out.len() + (TAPS - 1) * 4);
    for (j, o) in out.as_chunks_mut::<LANES>().0.iter_mut().enumerate() {
        let at = |k: usize| -> &[f32; LANES] { padded[j * LANES + k * 4..][..LANES].try_into().unwrap() };
        let mut acc = at(RADIUS).map(|v| v * w[RADIUS]);
        for (k, &wk) in w[..RADIUS].iter().enumerate() {
            let (near, far) = (at(k), at(TAPS - 1 - k));
            for l in 0..LANES {
                acc[l] = mul_add(near[l] + far[l], wk, acc[l]);
            }
        }
        *o = acc.map(|v| (v + 0.5).floor());
    }
}

/// The vertical pass over a block: `out` row r (rows `out_row` apart) from `across` rows r .. r + 40.
///
/// It goes down a strip `LANES` values wide at a time, so the 41 rows it reads stay in the first cache, and makes
/// two rows at once, so each row it loads serves both.
fn vertical(across: &[f32], rows: usize, w: &[f32; TAPS], out: &mut [u16], out_row: usize) {
    assert!(rows.is_multiple_of(2) && across.len() >= (rows + TAPS - 1) * WIDE);
    let fma = |acc: &mut [f32; LANES], s: &[f32; LANES], wk: f32| {
        for l in 0..LANES {
            acc[l] = mul_add(s[l], wk, acc[l]);
        }
    };
    let store = |acc: [f32; LANES], out: &mut [u16]| {
        out.iter_mut().zip(acc).for_each(|(o, v)| *o = (v + 0.5) as u16);
    };
    for c in (0..WIDE).step_by(LANES) {
        let at = |i: usize| -> &[f32; LANES] { across[i * WIDE + c..][..LANES].try_into().unwrap() };
        for r in (0..rows).step_by(2) {
            let (mut upper, mut lower) = ([0.0f32; LANES], [0.0f32; LANES]);
            fma(&mut upper, at(r), w[0]);
            for k in 1..TAPS {
                let s = at(r + k);
                fma(&mut upper, s, w[k]);
                fma(&mut lower, s, w[k - 1]);
            }
            fma(&mut lower, at(r + TAPS), w[TAPS - 1]);
            store(upper, &mut out[r * out_row + c..][..LANES]);
            store(lower, &mut out[(r + 1) * out_row + c..][..LANES]);
        }
    }
}
