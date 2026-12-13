//! Kernel 1 in the C++ trial's design, ported to separate the design from the language: inside a tile, each row of
//! 256 pixels is carried through every layer that covers the tile in f32 (four planes of 256, 4 KB, so it stays in
//! the first-level cache) and rounded once after the last; a layer's blend is chosen once a tile, as a function made
//! for its mode and for whether it has a mask. The arithmetic is the C++ kernel's, written as plain loops over
//! fixed-size arrays for the compiler to vectorise, as the rest of these kernels are.

use crate::composite::{Document, LAYERS, Mode};
#[cfg(doc)]
use crate::numbers::unit_to_16;
use crate::numbers::{mul_add, unit};
use crate::{Exec, TILE, TILE_VALUES};

const NO_MASK: [u16; TILE] = [0; TILE];

/// One row of a tile, premultiplied colour and alpha, a plane each, aligned as C++'s `alignas(32)` row is, so no
/// vector load of it straddles two cache lines.
#[repr(C, align(64))]
struct Row {
    r: [f32; TILE],
    g: [f32; TILE],
    b: [f32; TILE],
    a: [f32; TILE],
}

/// Blends one row of a layer onto the row's backdrop. `scale` is opacity / 65535, and with a mask also divided by
/// 65535 again, so that the factor of a value is one multiply.
type BlendRow = fn(&mut Row, &[u16; TILE * 4], &[u16; TILE], f32);

/// One layer as it covers one tile.
struct Cover<'a> {
    blend: BlendRow,
    px: &'a [u16],
    mask: Option<&'a [u16]>,
    scale: f32,
}

#[inline(always)]
fn below_one(v: f32) -> f32 {
    if v < 1.0 { v } else { 1.0 }
}

/// The separable blend function B(Cb, Cs) of each mode but normal (0).
#[inline(always)]
fn mode_fn<const MODE: u8>(cb: f32, cs: f32) -> f32 {
    match MODE {
        1 => cb * cs,
        2 => cb + cs - cb * cs,
        3 => {
            if cb <= 0.5 {
                2.0 * cb * cs
            } else {
                1.0 - 2.0 * (1.0 - cb) * (1.0 - cs)
            }
        }
        4 => {
            if cb < cs {
                cb
            } else {
                cs
            }
        }
        5 => {
            if cb > cs {
                cb
            } else {
                cs
            }
        }
        6 => (cb - cs).abs(),
        _ => below_one(cb + cs),
    }
}

fn blend_row<const MODE: u8, const MASKED: bool>(row: &mut Row, px: &[u16; TILE * 4], mask: &[u16; TILE], scale: f32) {
    let (r, g, b, a) = (&mut row.r, &mut row.g, &mut row.b, &mut row.a);
    for (block, p) in px.as_chunks::<32>().0.iter().enumerate() {
        let [pr8, pg8, pb8, pa8] = deinterleave(p);
        for i in 0..8 {
            let x = block * 8 + i;
            let s = if MASKED { scale * mask[x] as f32 } else { scale };
            let (pr, pg, pb, pa) = (pr8[i], pg8[i], pb8[i], pa8[i]);
            let src_a = pa * s;
            let ab = a[x];
            let keep = 1.0 - src_a;
            if MODE == 0 {
                r[x] = mul_add(r[x], keep, pr * s);
                g[x] = mul_add(g[x], keep, pg * s);
                b[x] = mul_add(b[x], keep, pb * s);
            } else {
                let inv_as = if src_a > 0.0 { 1.0 / src_a } else { 0.0 };
                let inv_ab = if ab > 0.0 { 1.0 / ab } else { 0.0 };
                let (under, both) = (1.0 - ab, src_a * ab);
                let channel = |cs: f32, cb: f32| {
                    let (s, d) = (below_one(cs * inv_as), below_one(cb * inv_ab));
                    mul_add(both, mode_fn::<MODE>(d, s), mul_add(cb, keep, cs * under))
                };
                r[x] = channel(pr * s, r[x]);
                g[x] = channel(pg * s, g[x]);
                b[x] = channel(pb * s, b[x]);
            }
            a[x] = mul_add(ab, keep, src_a);
        }
    }
}

/// A value in [0, 1] rounded to 16 bits, as [`unit_to_16`] does, with no float-to-integer conversion: Rust's
/// conversions saturate, which x86 has no vector instruction for, so `as u16` and `as i32` stay scalar. The rounded
/// value is a whole number below 2^23, so adding 2^23 puts it in the float's low bits exactly.
#[inline(always)]
fn round16(v: f32) -> u32 {
    let y = (unit(v) * 65535.0 + 0.5).floor();
    (y + 8_388_608.0).to_bits() - 0x4B00_0000
}

/// The row rounded to 16 bits and interleaved into `dst`.
fn write_row(row: &Row, dst: &mut [u16; TILE * 4]) {
    for (x, p) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *p = [round16(row.r[x]) as u16, round16(row.g[x]) as u16, round16(row.b[x]) as u16, round16(row.a[x]) as u16];
    }
}

/// The same with std::simd's swizzles, the C++ kernel's shuffles written in Rust (unstable).
#[cfg(feature = "portable-simd")]
#[inline(always)]
fn deinterleave(p: &[u16; 32]) -> [[f32; 8]; 4] {
    use std::simd::{num::SimdUint, simd_swizzle, u16x32};
    let v = u16x32::from_array(*p);
    let r = simd_swizzle!(v, [0, 4, 8, 12, 16, 20, 24, 28]);
    let g = simd_swizzle!(v, [1, 5, 9, 13, 17, 21, 25, 29]);
    let b = simd_swizzle!(v, [2, 6, 10, 14, 18, 22, 26, 30]);
    let a = simd_swizzle!(v, [3, 7, 11, 15, 19, 23, 27, 31]);
    [r.cast::<f32>().to_array(), g.cast::<f32>().to_array(), b.cast::<f32>().to_array(), a.cast::<f32>().to_array()]
}

/// Eight pixels of interleaved RGBA16 as four planes of f32, read as pairs of channels (32 bits each) and split by
/// masks and shifts. Stable Rust has no way to ask for a shuffle without `unsafe`, and the compiler makes this into
/// element inserts where the C++ kernel's two loads and two shuffles are; it is still the cheapest form tried.
#[cfg(not(feature = "portable-simd"))]
#[inline(always)]
fn deinterleave(p: &[u16; 32]) -> [[f32; 8]; 4] {
    let mut pairs = [0u32; 16];
    for (w, two) in pairs.iter_mut().zip(p.as_chunks::<2>().0) {
        *w = two[0] as u32 | (two[1] as u32) << 16;
    }
    let mut out = [[0.0; 8]; 4];
    for i in 0..8 {
        let (rg, ba) = (pairs[2 * i], pairs[2 * i + 1]);
        out[0][i] = (rg & 0xFFFF) as f32;
        out[1][i] = (rg >> 16) as f32;
        out[2][i] = (ba & 0xFFFF) as f32;
        out[3][i] = (ba >> 16) as f32;
    }
    out
}

fn pick(mode: Mode, masked: bool) -> BlendRow {
    macro_rules! both {
        ($m:literal) => {
            if masked { blend_row::<$m, true> } else { blend_row::<$m, false> }
        };
    }
    match mode {
        Mode::Normal => both!(0),
        Mode::Multiply => both!(1),
        Mode::Screen => both!(2),
        Mode::Overlay => both!(3),
        Mode::Darken => both!(4),
        Mode::Lighten => both!(5),
        Mode::Difference => both!(6),
        Mode::Add => both!(7),
    }
}

/// Composites `doc` into `out`, tiled as [`crate::composite::composite`] writes it, a row of a tile at a time.
pub fn composite_rows<'d>(exec: &Exec, doc: &'d Document, out: &mut [u16]) {
    let g = doc.size / TILE;
    assert_eq!(out.len(), g * g * TILE_VALUES, "the output is the whole document");
    let scratch = || -> (Vec<Cover<'d>>, Box<Row>) {
        (
            Vec::with_capacity(LAYERS as usize),
            Box::new(Row { r: [0.0; TILE], g: [0.0; TILE], b: [0.0; TILE], a: [0.0; TILE] }),
        )
    };
    exec.for_each_chunk(out, TILE_VALUES, scratch, |(covers, row), t, tile_out| {
        let (tx, ty) = (t % g, t / g);
        covers.clear();
        for l in &doc.layers {
            if let Some((px, mask)) = l.tile(tx, ty) {
                let scale = if mask.is_some() { l.opacity / (65535.0 * 65535.0) } else { l.opacity / 65535.0 };
                covers.push(Cover { blend: pick(l.mode, mask.is_some()), px, mask, scale });
            }
        }
        for (y, dst) in tile_out.as_chunks_mut::<{ TILE * 4 }>().0.iter_mut().enumerate() {
            row.r.fill(0.0);
            row.g.fill(0.0);
            row.b.fill(0.0);
            row.a.fill(0.0);
            for c in covers.iter() {
                let px = &c.px[y * TILE * 4..][..TILE * 4].as_chunks::<{ TILE * 4 }>().0[0];
                let mask = match c.mask {
                    Some(m) => &m[y * TILE..][..TILE].as_chunks::<TILE>().0[0],
                    None => &NO_MASK,
                };
                (c.blend)(row, px, mask, c.scale);
            }
            write_row(row, dst);
        }
    });
}
