//! The brief's twenty layers, made on the processor as kernel 1 stores them: 16-bit premultiplied RGBA in tiles of
//! 256 × 256, only where each layer is, with a 16-bit mask in tiles for every layer above the first.

pub const TILE: u32 = 256;
pub const TILE_PIXELS: usize = (TILE * TILE) as usize;
pub const LAYERS: u32 = 20;

pub fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    x
}

pub fn h(a: u32, b: u32) -> u32 {
    hash32(a.wrapping_mul(16).wrapping_add(b))
}

/// One layer: a rectangle of whole tiles, its pixels and mask stored tile by tile, the tiles row-major.
pub struct Layer {
    pub xt: u32,
    pub yt: u32,
    pub wt: u32,
    pub ht: u32,
    pub mode: u32,
    pub opacity: f32,
    /// `wt * ht` tiles of RGBA16, each `TILE_PIXELS * 4` values, rows inside a tile one after another.
    pub pixels: Vec<u16>,
    /// `wt * ht` tiles of the mask, each `TILE_PIXELS` values; none for layer 0, whose mask is 65535.
    pub mask: Option<Vec<u16>>,
}

impl Layer {
    /// The index, inside this layer, of the document's tile (tx, ty), if the layer reaches there.
    pub fn tile_at(&self, tx: u32, ty: u32) -> Option<usize> {
        let (lx, ly) = (tx.wrapping_sub(self.xt), ty.wrapping_sub(self.yt));
        (lx < self.wt && ly < self.ht).then(|| (ly * self.wt + lx) as usize)
    }
}

/// The twenty layers of a document of `size` × `size`, made on the processor's threads.
pub fn brief(size: u32) -> Vec<Layer> {
    (0..LAYERS).map(|i| layer(size, i)).collect()
}

fn layer(size: u32, i: u32) -> Layer {
    let g = size / TILE;
    let (xt, yt, wt, ht, a, mode, opacity) = if i == 0 {
        (0, 0, g, g, 65535, 0, 1.0)
    } else {
        let wt = (g * (8 + h(i, 2) % 17) / 32).max(1);
        let ht = (g * (8 + h(i, 3) % 17) / 32).max(1);
        let xt = h(i, 0) % (g - wt + 1);
        let yt = h(i, 1) % (g - ht + 1);
        let op = (32768 + h(i, 8) % 32768) as f32 / 65535.0;
        (xt, yt, wt, ht, 16384 + h(i, 7) % 49152, i % 8, op)
    };
    let base = [h(i, 4) & 0xFFFF, h(i, 5) & 0xFFFF, h(i, 6) & 0xFFFF];
    let (x0, y0, w, hgt) = (xt * TILE, yt * TILE, wt * TILE, ht * TILE);
    let tiles = (wt * ht) as usize;

    let mut pixels = vec![0u16; tiles * TILE_PIXELS * 4];
    on_threads(&mut pixels, TILE_PIXELS * 4, |t, tile| {
        let (tx, ty) = (xt + t as u32 % wt, yt + t as u32 / wt);
        for (p, px) in tile.chunks_exact_mut(4).enumerate() {
            let x = tx * TILE + p as u32 % TILE;
            let y = ty * TILE + p as u32 / TILE;
            let q = hash32((x >> 3).wrapping_add((y >> 3).wrapping_mul(1024)).wrapping_add(i.wrapping_mul(1048576)));
            let apx = if i == 0 { 65535 } else { a * (128 + ((q >> 24) & 127)) / 255 };
            for c in 0..3 {
                let u = (base[c] + ((q >> (8 * c)) & 0xFF) * 97) & 0xFFFF;
                px[c] = ((u as u64 * apx as u64 + 32767) / 65535) as u16;
            }
            px[3] = apx as u16;
        }
    });

    let mask = (i > 0).then(|| {
        let mut mask = vec![0u16; tiles * TILE_PIXELS];
        on_threads(&mut mask, TILE_PIXELS, |t, tile| {
            let (tx, ty) = (xt + t as u32 % wt, yt + t as u32 / wt);
            for (p, m) in tile.iter_mut().enumerate() {
                let x = tx * TILE + p as u32 % TILE;
                let y = ty * TILE + p as u32 / TILE;
                *m = if i % 2 == 1 {
                    ((x - x0) as u64 * 65535 / (w - 1) as u64) as u16
                } else {
                    ((y - y0) as u64 * 65535 / (hgt - 1) as u64) as u16
                };
            }
        });
        mask
    });
    Layer { xt, yt, wt, ht, mode, opacity, pixels, mask }
}

/// `work(tile index, tile)` for every tile of `data`, the tiles shared among the processor's threads.
fn on_threads<F: Fn(usize, &mut [u16]) + Sync>(data: &mut [u16], tile_len: usize, work: F) {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let tiles = data.len() / tile_len;
    let per = tiles.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (k, part) in data.chunks_mut(per * tile_len).enumerate() {
            let work = &work;
            s.spawn(move || {
                for (j, tile) in part.chunks_exact_mut(tile_len).enumerate() {
                    work(k * per + j, tile);
                }
            });
        }
    });
}
