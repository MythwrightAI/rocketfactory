//! Kernel 4: closed polygons filled onto an opaque white canvas, each pixel covered by the exact area of its
//! square inside the polygon, src-over in order. The canvas is worked a 256 × 256 tile at a time, the tiles in
//! parallel, each path drawn into the tiles its bounds touch, the tile kept in f32 and rounded once.
//!
//! Coverage is found as font rasterisers find it: each edge deposits, row by row, the signed area it leaves to its
//! right in the cells it crosses, and a running sum along the row gives each pixel's area. A tile keeps a cell for
//! everything left of it (whose sum carries into its first pixel) and drops what falls right of it.

use crate::numbers::unit_to_16;
use crate::{Exec, TILE, TILE_VALUES};

const PIXELS: usize = TILE * TILE;
/// A tile's row of cells: one for everything left of the tile, one a pixel, and one past the right edge.
const CELLS: usize = TILE + 2;

/// One closed polygon and its premultiplied colour.
pub struct Path {
    pub colour: [u16; 4],
    pub points: Vec<[f32; 2]>,
}

/// The paths to draw onto a canvas of `size` × `size`, bottom first.
pub struct Scene {
    pub size: usize,
    pub paths: Vec<Path>,
}

impl Scene {
    /// Reads the brief's scene file: little-endian `u32` magic, size and count, then each path's `u16` RGBA,
    /// `u32` point count and its points as `f32` x, y.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let mut at = 0;
        let mut take = |n: usize| -> Result<&[u8], String> {
            let part = bytes.get(at..at + n).ok_or("the scene ends early")?;
            at += n;
            Ok(part)
        };
        let mut u32_ = || -> Result<u32, String> { Ok(u32::from_le_bytes(take(4)?.try_into().unwrap())) };
        if u32_()? != 0x43534652 {
            return Err("this is not a scene file".into());
        }
        let (size, count) = (u32_()? as usize, u32_()?);
        let mut paths = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let c = take(8)?;
            let colour = std::array::from_fn(|i| u16::from_le_bytes([c[2 * i], c[2 * i + 1]]));
            let n = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
            let raw = take(n * 8)?;
            let f = |o: usize| f32::from_le_bytes(raw[o..o + 4].try_into().unwrap());
            paths.push(Path { colour, points: (0..n).map(|k| [f(8 * k), f(8 * k + 4)]).collect() });
        }
        Ok(Self { size, paths })
    }
}

/// A path's pixels: columns `x0 ..= x1`, rows `y0 ..= y1`, as the reference bounds it.
#[derive(Clone, Copy)]
struct Bounds {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

fn bounds(points: &[[f32; 2]]) -> Bounds {
    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for p in points {
        for a in 0..2 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    Bounds { x0: lo[0].floor() as i32, y0: lo[1].floor() as i32, x1: hi[0].ceil() as i32, y1: hi[1].ceil() as i32 }
}

/// Fills `scene` into `out`, tiled as the composite's document is: tile after tile, row-major, each `TILE_VALUES`
/// of RGBA16.
pub fn fill(exec: &Exec, scene: &Scene, out: &mut [u16]) {
    let g = scene.size / TILE;
    assert_eq!(out.len(), g * g * TILE_VALUES, "the output is the whole canvas");
    // Each tile's paths, in order.
    let bounds: Vec<Bounds> = scene.paths.iter().map(|p| bounds(&p.points)).collect();
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); g * g];
    let tiles = |lo: i32, hi: i32| (lo.max(0) as usize / TILE)..((hi.max(-1) + 1) as usize).div_ceil(TILE).min(g);
    for (j, b) in bounds.iter().enumerate() {
        for ty in tiles(b.y0, b.y1) {
            for tx in tiles(b.x0, b.x1) {
                bins[ty * g + tx].push(j as u32);
            }
        }
    }
    exec.for_each_chunk(out, TILE_VALUES, Tile::new, |tile, t, tile_out| {
        let origin = [((t % g) * TILE) as i32, ((t / g) * TILE) as i32];
        tile.canvas.fill(1.0);
        for &j in &bins[t] {
            tile.draw(&scene.paths[j as usize], bounds[j as usize], origin);
        }
        for (o, &v) in tile_out.iter_mut().zip(&tile.canvas) {
            *o = unit_to_16(v);
        }
    });
}

/// A thread's tile: its canvas in f32, interleaved RGBA, and its cells.
struct Tile {
    canvas: Vec<f32>,
    cells: Vec<f32>,
}

impl Tile {
    fn new() -> Self {
        Self { canvas: vec![1.0; PIXELS * 4], cells: vec![0.0; TILE * CELLS] }
    }

    /// One path, src-over, onto the tile at `origin`.
    fn draw(&mut self, path: &Path, b: Bounds, origin: [i32; 2]) {
        let n = path.points.len();
        // Tile-local coordinates: an integer taken from an f32 is exact, and leaves small numbers to work with.
        let local = |p: [f32; 2]| [p[0] - origin[0] as f32, p[1] - origin[1] as f32];
        for k in 0..n {
            draw_line(&mut self.cells, local(path.points[k]), local(path.points[(k + 1) % n]));
        }
        let rows = (b.y0 - origin[1]).max(0) as usize..((b.y1 - origin[1] + 1).min(TILE as i32)) as usize;
        let (x0, x1) = ((b.x0 - origin[0]).max(0) as usize, ((b.x1 - origin[0] + 1).min(TILE as i32)) as usize);
        let src = path.colour.map(|v| v as f32 / 65535.0);
        for y in rows {
            let cells = &mut self.cells[y * CELLS..][..CELLS];
            let canvas = &mut self.canvas[y * TILE * 4..][..TILE * 4];
            let mut sum = cells[0];
            for x in 0..x1 {
                sum += cells[x + 1];
                let cov = sum.abs().min(1.0);
                if x >= x0 && cov > 0.0 {
                    let keep = 1.0 - src[3] * cov;
                    let d = &mut canvas[x * 4..][..4];
                    for c in 0..4 {
                        d[c] = src[c] * cov + d[c] * keep;
                    }
                }
            }
            cells.fill(0.0);
        }
    }
}

/// Adds `v` to pixel column `x`'s cell of a row: left of the tile into its first cell, right of it into the last,
/// which no pixel reads.
#[inline(always)]
fn deposit(row: &mut [f32], x: i32, v: f32) {
    row[(x + 1).clamp(0, CELLS as i32 - 1) as usize] += v;
}

/// The reference's `draw_line`, in a tile's coordinates and for its rows only.
fn draw_line(cells: &mut [f32], a: [f32; 2], b: [f32; 2]) {
    if a[1] == b[1] {
        return;
    }
    let (dir, [px0, py0], [px1, py1]) = if a[1] > b[1] { (-1.0, b, a) } else { (1.0f32, a, b) };
    let dxdy = (px1 - px0) / (py1 - py0);
    let ystart = (py0.floor() as i32).max(0);
    let yend = (py1.ceil() as i32).min(TILE as i32);
    // Each row's ends are found from the line's start, not by stepping, so long lines gather no error.
    let x_at = |y: f32| {
        if y == py0 {
            px0
        } else if y == py1 {
            px1
        } else {
            px0 + dxdy * (y - py0)
        }
    };
    for y in ystart..yend {
        let row = &mut cells[y as usize * CELLS..][..CELLS];
        let (top, bottom) = ((y as f32).max(py0), (y as f32 + 1.0).min(py1));
        let (x, xnext) = (x_at(top), x_at(bottom));
        let d = (bottom - top) * dir;
        let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let xaf = xa.floor();
        let xai = xaf as i32;
        let xbi = xb.ceil() as i32;
        if xbi <= xai + 1 {
            let xmf = 0.5 * (x + xnext) - xaf;
            deposit(row, xai, d - d * xmf);
            deposit(row, xai + 1, d * xmf);
        } else {
            let s = 1.0 / (xb - xa);
            let xa_f = xa - xaf;
            let a0 = 0.5 * s * (1.0 - xa_f) * (1.0 - xa_f);
            let xb_f = xb - xbi as f32 + 1.0;
            let am = 0.5 * s * xb_f * xb_f;
            deposit(row, xai, d * a0);
            if xbi == xai + 2 {
                deposit(row, xai + 1, d * (1.0 - a0 - am));
            } else {
                let a1 = s * (1.5 - xa_f);
                deposit(row, xai + 1, d * (a1 - a0));
                // The run of whole cells between: those left of the tile carry as one, those right of it fall away.
                let (from, to) = (xai + 2, xbi - 1);
                let left = (to.min(0) - from).max(0);
                row[0] += left as f32 * d * s;
                for xi in from.max(0)..to.min(TILE as i32) {
                    row[xi as usize + 1] += d * s;
                }
                let a2 = a1 + (xbi - xai - 3) as f32 * s;
                deposit(row, xbi - 1, d * (1.0 - a2 - am));
            }
            deposit(row, xbi, d * am);
        }
    }
}
