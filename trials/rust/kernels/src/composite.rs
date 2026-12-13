//! Kernel 1: layers of 16-bit premultiplied RGBA, stored a tile at a time and only where they are, composited
//! onto transparent a tile at a time, layer by layer, in f32 kept for the whole tile and rounded once.

use crate::numbers::{h, hash32, mul_add, unit, unit_to_16};
use crate::{Exec, TILE, TILE_VALUES};

/// The layers of the brief's document.
pub const LAYERS: u32 = 20;
const PIXELS: usize = TILE * TILE;
const INV16: f32 = 1.0 / 65535.0;

/// How a layer is blended onto what is below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Difference,
    Add,
}

impl Mode {
    pub fn from_index(i: u32) -> Self {
        use Mode::*;
        [Normal, Multiply, Screen, Overlay, Darken, Lighten, Difference, Add][(i % 8) as usize]
    }
}

/// One layer: a rectangle of whole tiles, its pixels and its mask stored tile by tile, row-major.
pub struct Layer {
    /// The first tile across and down, and the rectangle's width and height in tiles.
    pub xt: usize,
    pub yt: usize,
    pub wt: usize,
    pub ht: usize,
    pub mode: Mode,
    pub opacity: f32,
    /// `wt * ht` tiles of premultiplied RGBA16, each `TILE_VALUES` long and row-major inside.
    pub pixels: Vec<u16>,
    /// `wt * ht` tiles of 16-bit coverage, each `TILE * TILE` long; none is a mask of 65535 everywhere.
    pub mask: Option<Vec<u16>>,
}

impl Layer {
    /// The layer's pixels and mask at document tile (tx, ty), if it reaches there.
    pub(crate) fn tile(&self, tx: usize, ty: usize) -> Option<(&[u16], Option<&[u16]>)> {
        let (lx, ly) = (tx.wrapping_sub(self.xt), ty.wrapping_sub(self.yt));
        if lx >= self.wt || ly >= self.ht {
            return None;
        }
        let t = ly * self.wt + lx;
        let mask = self.mask.as_deref().map(|m| &m[t * PIXELS..][..PIXELS]);
        Some((&self.pixels[t * TILE_VALUES..][..TILE_VALUES], mask))
    }
}

/// A document of `size` × `size` pixels and its layers, the first at the bottom.
pub struct Document {
    pub size: usize,
    pub layers: Vec<Layer>,
}

impl Document {
    /// The brief's twenty layers at `size` (a multiple of the tile), made on `exec`'s threads.
    pub fn brief(exec: &Exec, size: usize) -> Self {
        assert!(size >= TILE && size.is_multiple_of(TILE), "the size must be a multiple of {TILE}");
        let layers = (0..LAYERS).map(|i| brief_layer(exec, size, i)).collect();
        Self { size, layers }
    }
}

fn brief_layer(exec: &Exec, size: usize, i: u32) -> Layer {
    let g = (size / TILE) as u32;
    let (xt, yt, wt, ht, a, mode, opacity) = if i == 0 {
        (0, 0, g, g, 65535, Mode::Normal, 1.0)
    } else {
        let wt = (g * (8 + h(i, 2) % 17) / 32).max(1);
        let ht = (g * (8 + h(i, 3) % 17) / 32).max(1);
        let xt = h(i, 0) % (g - wt + 1);
        let yt = h(i, 1) % (g - ht + 1);
        let opacity = ((32768 + h(i, 8) % 32768) as f64 / 65535.0) as f32;
        (xt, yt, wt, ht, 16384 + h(i, 7) % 49152, Mode::from_index(i), opacity)
    };
    let base = [0, 1, 2].map(|c| h(i, 4 + c) & 0xFFFF);
    let (xt, yt, wt, ht) = (xt as usize, yt as usize, wt as usize, ht as usize);
    let (x0, y0, w, hgt) = (xt * TILE, yt * TILE, (wt * TILE) as u64, (ht * TILE) as u64);
    let origin = |t: usize| ((xt + t % wt) * TILE, (yt + t / wt) * TILE);

    let mut pixels = vec![0u16; wt * ht * TILE_VALUES];
    exec.for_each_chunk(
        &mut pixels,
        TILE_VALUES,
        || (),
        |_, t, tile| {
            let (ox, oy) = origin(t);
            for (j, px) in tile.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = ((ox + j % TILE) as u32, (oy + j / TILE) as u32);
                let p =
                    hash32((x >> 3).wrapping_add((y >> 3).wrapping_mul(1024)).wrapping_add(i.wrapping_mul(1 << 20)));
                let apx = if i == 0 { 65535 } else { a * (128 + ((p >> 24) & 127)) / 255 };
                for c in 0..3 {
                    let u = (base[c] + ((p >> (8 * c)) & 0xFF) * 97) & 0xFFFF;
                    px[c] = ((u as u64 * apx as u64 + 32767) / 65535) as u16;
                }
                px[3] = apx as u16;
            }
        },
    );

    let mask = (i > 0).then(|| {
        let mut mask = vec![0u16; wt * ht * PIXELS];
        exec.for_each_chunk(
            &mut mask,
            PIXELS,
            || (),
            |_, t, tile| {
                let (ox, oy) = origin(t);
                for (j, m) in tile.iter_mut().enumerate() {
                    let (x, y) = ((ox + j % TILE - x0) as u64, (oy + j / TILE - y0) as u64);
                    *m = if i % 2 == 1 { x * 65535 / (w - 1) } else { y * 65535 / (hgt - 1) } as u16;
                }
            },
        );
        mask
    });
    Layer { xt, yt, wt, ht, mode, opacity, pixels, mask }
}

/// Composites `doc` into `out`, which is tiled as the document is: tile after tile, row-major, each
/// `TILE_VALUES` of premultiplied RGBA16.
pub fn composite(exec: &Exec, doc: &Document, out: &mut [u16]) {
    let g = doc.size / TILE;
    assert_eq!(out.len(), g * g * TILE_VALUES, "the output is the whole document");
    exec.for_each_chunk(out, TILE_VALUES, Accumulator::new, |acc, t, tile_out| {
        let (tx, ty) = (t % g, t / g);
        let mut layers = doc.layers.iter().filter_map(|l| l.tile(tx, ty).map(|(px, m)| (l, px, m)));
        let Some((first, px, mask)) = layers.next() else {
            tile_out.fill(0);
            return;
        };
        // Onto transparent every mode gives the source itself.
        match mask {
            Some(m) => acc.start::<true>(px, m, first.opacity),
            None => acc.start::<false>(px, &[], first.opacity),
        }
        for (layer, px, mask) in layers {
            match mask {
                Some(m) => acc.blend::<true>(layer.mode, px, m, layer.opacity),
                None => acc.blend::<false>(layer.mode, px, &[], layer.opacity),
            }
        }
        acc.finish(tile_out);
    });
}

/// Writes row `y` of a tiled document of `size` into `row` (`size * 4` values), row-major.
pub fn untile_row(size: usize, tiled: &[u16], y: usize, row: &mut [u16]) {
    let g = size / TILE;
    let (ty, py) = (y / TILE, y % TILE);
    for (tx, dst) in row.as_chunks_mut::<{ TILE * 4 }>().0.iter_mut().enumerate() {
        dst.copy_from_slice(&tiled[(ty * g + tx) * TILE_VALUES + py * TILE * 4..][..TILE * 4]);
    }
}

/// One tile's premultiplied colour and alpha in f32, a plane each.
struct Accumulator {
    r: Vec<f32>,
    g: Vec<f32>,
    b: Vec<f32>,
    a: Vec<f32>,
}

/// The factor that takes a 16-bit value of a layer to its contribution, with its mask and opacity:
/// `value / 65535 * mask / 65535 * opacity`.
#[inline(always)]
fn factor<const MASKED: bool>(mask: &[u16], i: usize, opacity: f32) -> f32 {
    if MASKED { mask[i] as f32 * (opacity * INV16 * INV16) } else { opacity * INV16 }
}

impl Accumulator {
    fn new() -> Self {
        let plane = || vec![0.0; PIXELS];
        Self { r: plane(), g: plane(), b: plane(), a: plane() }
    }

    fn start<const MASKED: bool>(&mut self, px: &[u16], mask: &[u16], opacity: f32) {
        let px = &px[..PIXELS * 4];
        let mask = if MASKED { &mask[..PIXELS] } else { mask };
        let (r, g, b, a) = (&mut self.r[..PIXELS], &mut self.g[..PIXELS], &mut self.b[..PIXELS], &mut self.a[..PIXELS]);
        for i in 0..PIXELS {
            let k = factor::<MASKED>(mask, i, opacity);
            r[i] = px[4 * i] as f32 * k;
            g[i] = px[4 * i + 1] as f32 * k;
            b[i] = px[4 * i + 2] as f32 * k;
            a[i] = px[4 * i + 3] as f32 * k;
        }
    }

    fn blend<const MASKED: bool>(&mut self, mode: Mode, px: &[u16], mask: &[u16], opacity: f32) {
        // Each mode is its own loop, so no pixel asks which mode it is in.
        match mode {
            Mode::Normal => self.normal::<MASKED>(px, mask, opacity),
            Mode::Multiply => self.separable::<MASKED>(px, mask, opacity, |b, s| b * s),
            Mode::Screen => self.separable::<MASKED>(px, mask, opacity, |b, s| b + s - b * s),
            Mode::Overlay => self.separable::<MASKED>(px, mask, opacity, |b, s| {
                if b <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }
            }),
            Mode::Darken => self.separable::<MASKED>(px, mask, opacity, |b, s| if b < s { b } else { s }),
            Mode::Lighten => self.separable::<MASKED>(px, mask, opacity, |b, s| if b > s { b } else { s }),
            Mode::Difference => self.separable::<MASKED>(px, mask, opacity, |b, s| (b - s).abs()),
            Mode::Add => self.separable::<MASKED>(px, mask, opacity, |b, s| unit(b + s)),
        }
    }

    fn normal<const MASKED: bool>(&mut self, px: &[u16], mask: &[u16], opacity: f32) {
        let px = &px[..PIXELS * 4];
        let mask = if MASKED { &mask[..PIXELS] } else { mask };
        let (r, g, b, a) = (&mut self.r[..PIXELS], &mut self.g[..PIXELS], &mut self.b[..PIXELS], &mut self.a[..PIXELS]);
        for i in 0..PIXELS {
            let k = factor::<MASKED>(mask, i, opacity);
            let src_a = px[4 * i + 3] as f32 * k;
            let keep = 1.0 - src_a;
            r[i] = mul_add(r[i], keep, px[4 * i] as f32 * k);
            g[i] = mul_add(g[i], keep, px[4 * i + 1] as f32 * k);
            b[i] = mul_add(b[i], keep, px[4 * i + 2] as f32 * k);
            a[i] = mul_add(a[i], keep, src_a);
        }
    }

    /// The separable modes: `co = cs (1 - ab) + cb (1 - as) + as ab B(Cb, Cs)` on unpremultiplied colours.
    #[inline(always)]
    fn separable<const MASKED: bool>(
        &mut self,
        px: &[u16],
        mask: &[u16],
        opacity: f32,
        mode: impl Fn(f32, f32) -> f32,
    ) {
        let px = &px[..PIXELS * 4];
        let mask = if MASKED { &mask[..PIXELS] } else { mask };
        let (r, g, b, a) = (&mut self.r[..PIXELS], &mut self.g[..PIXELS], &mut self.b[..PIXELS], &mut self.a[..PIXELS]);
        for i in 0..PIXELS {
            let k = factor::<MASKED>(mask, i, opacity);
            let pa = px[4 * i + 3] as f32;
            let (src_a, dst_a) = (pa * k, a[i]);
            // cs / as is the layer's own colour over its alpha, whatever its mask and opacity; where as is 0
            // the term it is in is 0 too.
            let src_un = if pa > 0.0 { 1.0 / pa } else { 0.0 };
            let dst_un = if dst_a > 0.0 { 1.0 / dst_a } else { 0.0 };
            let (keep_dst, keep_src, both) = (1.0 - src_a, 1.0 - dst_a, src_a * dst_a);
            let mix = |cb: f32, pc: f32| {
                let src = pc * k;
                let s = unit(pc * src_un);
                let d = unit(cb * dst_un);
                mul_add(both, mode(d, s), mul_add(cb, keep_dst, src * keep_src))
            };
            r[i] = mix(r[i], px[4 * i] as f32);
            g[i] = mix(g[i], px[4 * i + 1] as f32);
            b[i] = mix(b[i], px[4 * i + 2] as f32);
            a[i] = mul_add(dst_a, keep_dst, src_a);
        }
    }

    fn finish(&self, out: &mut [u16]) {
        for (i, px) in out[..PIXELS * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px[0] = unit_to_16(self.r[i]);
            px[1] = unit_to_16(self.g[i]);
            px[2] = unit_to_16(self.b[i]);
            px[3] = unit_to_16(self.a[i]);
        }
    }
}
