//! Colour lookup tables of 16-bit nodes, and how a value between the nodes is found.
//!
//! A CLUT is a grid of nodes over its inputs; a value between nodes is interpolated, and how it is interpolated
//! changes the number that comes out. These are Little CMS's interpolations, in its integer arithmetic, to its last
//! rounding: tetrahedral over three inputs (`TetrahedralInterp16`), trilinear over three where the table is read
//! from Lab (`TrilinearInterp16`; Little CMS switches an output table on a Lab connection space to it), and over four
//! inputs a tetrahedral interpolation over the last three at the two nearest nodes of the first, with a line between
//! them (`Eval4Inputs`). A table whose values are found as Little CMS finds them gives Argo's numbers, which is what
//! Argo's fixtures hold. Little CMS is MIT licensed; its notice is in this crate's `LICENSE-LITTLE-CMS`.
//!
//! A table is evaluated from `f32` as a float pipeline evaluates it: the inputs are saturated to 16-bit words, the
//! table is interpolated in words, and the words are read back as `f32`.

use super::fixed::{unit_of_word, word};

/// How the values between the nodes of a three-input table are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Interpolation {
    /// Six tetrahedra to a cube: the default.
    Tetrahedral,
    /// Eight corners of the cube: what Little CMS uses for a table read from Lab.
    Trilinear,
}

/// A colour lookup table of 16-bit nodes: `inputs` (3 or 4) in, `outputs` out, `grid` nodes along every input. The
/// first input varies slowest and the outputs of a node are together, as ICC stores a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Clut16 {
    inputs: usize,
    outputs: usize,
    grid: usize,
    nodes: Vec<u16>,
}

/// The fixed-point domain: a word times the grid's last index, as 16.16 (`_cmsToFixedDomain`).
fn to_fixed_domain(a: i32) -> i32 {
    a.wrapping_add(a.wrapping_add(0x7fff) / 0xffff)
}

/// 16.16 rounded to an integer (`ROUND_FIXED_TO_INT`).
fn round_fixed_to_int(x: i32) -> i32 {
    x.wrapping_add(0x8000) >> 16
}

/// Where along one input a word lands: the index of the node below and the 16-bit fraction past it.
fn locate(input: u16, last: i32) -> (usize, i32) {
    let fixed = to_fixed_domain(i32::from(input) * last);
    ((fixed >> 16) as usize, fixed & 0xffff)
}

impl Clut16 {
    /// A table of `grid` nodes along each of `inputs` inputs, `outputs` values a node.
    ///
    /// # Panics
    ///
    /// If `nodes` is not `grid^inputs × outputs` long, or the shape is not one this crate interpolates.
    pub(crate) fn new(inputs: usize, outputs: usize, grid: usize, nodes: Vec<u16>) -> Self {
        assert!((3..=4).contains(&inputs) && (1..=4).contains(&outputs) && grid >= 2, "a CLUT shape this crate has");
        assert_eq!(nodes.len(), grid.pow(inputs as u32) * outputs, "a CLUT's node count");
        Self { inputs, outputs, grid, nodes }
    }

    /// Its inputs.
    pub(crate) const fn inputs(&self) -> usize {
        self.inputs
    }

    /// Its outputs.
    pub(crate) const fn outputs(&self) -> usize {
        self.outputs
    }

    /// Its nodes along each input.
    pub(crate) const fn grid(&self) -> usize {
        self.grid
    }

    /// Its nodes, in ICC order.
    pub(crate) fn nodes(&self) -> &[u16] {
        &self.nodes
    }

    /// The offset of one step along input `i` (`opta`).
    fn stride(&self, i: usize) -> usize {
        self.outputs * self.grid.pow((self.inputs - 1 - i) as u32)
    }

    /// The table from `f32`, as a float pipeline evaluates a 16-bit table.
    pub(crate) fn eval_float(&self, interpolation: Interpolation, input: &[f32], output: &mut [f32]) {
        let mut words = [0u16; 4];
        for (w, x) in words.iter_mut().zip(input) {
            *w = word(f64::from(*x));
        }
        let mut out = [0u16; 4];
        self.eval16(interpolation, &words[..self.inputs], &mut out[..self.outputs]);
        for (o, w) in output.iter_mut().zip(&out[..self.outputs]) {
            *o = unit_of_word(*w);
        }
    }

    /// The table at 16-bit `input`.
    pub(crate) fn eval16(&self, interpolation: Interpolation, input: &[u16], output: &mut [u16]) {
        match (self.inputs, interpolation) {
            (3, Interpolation::Tetrahedral) => self.tetrahedral(input, 0, output),
            (3, Interpolation::Trilinear) => self.trilinear(input, output),
            _ => self.four(input, output),
        }
    }

    /// `TetrahedralInterp16`, over the last three inputs of `input` from node offset `base`.
    fn tetrahedral(&self, input: &[u16], base: usize, output: &mut [u16]) {
        let last = (self.grid - 1) as i32;
        let n = self.inputs;
        let (x0, rx) = locate(input[0], last);
        let (y0, ry) = locate(input[1], last);
        let (z0, rz) = locate(input[2], last);
        let (sx, sy, sz) = (self.stride(n - 3), self.stride(n - 2), self.stride(n - 1));
        let step = |w: u16, s: usize| if w == u16::MAX { 0 } else { s };
        let (mut x1, mut y1, mut z1) = (step(input[0], sx), step(input[1], sy), step(input[2], sz));
        let origin = base + sx * x0 + sy * y0 + sz * z0;
        // The three corners after the origin, in the order the tetrahedron visits them, and which fraction weighs
        // each difference.
        let order: [(usize, i32); 3];
        if rx >= ry {
            if ry >= rz {
                y1 += x1;
                z1 += y1;
                order = [(x1, rx), (y1, ry), (z1, rz)];
            } else if rz >= rx {
                x1 += z1;
                y1 += x1;
                order = [(z1, rz), (x1, rx), (y1, ry)];
            } else {
                z1 += x1;
                y1 += z1;
                order = [(x1, rx), (z1, rz), (y1, ry)];
            }
        } else if rx >= rz {
            x1 += y1;
            z1 += x1;
            order = [(y1, ry), (x1, rx), (z1, rz)];
        } else if ry >= rz {
            z1 += y1;
            x1 += z1;
            order = [(y1, ry), (z1, rz), (x1, rx)];
        } else {
            y1 += z1;
            x1 += y1;
            order = [(z1, rz), (y1, ry), (x1, rx)];
        }
        for (k, out) in output.iter_mut().enumerate().take(self.outputs) {
            let at = |offset: usize| i32::from(self.nodes[origin + offset + k]);
            let c0 = at(0);
            let (a, b, c) = (at(order[0].0), at(order[1].0), at(order[2].0));
            let rest = (a - c0)
                .wrapping_mul(order[0].1)
                .wrapping_add((b - a).wrapping_mul(order[1].1))
                .wrapping_add((c - b).wrapping_mul(order[2].1))
                .wrapping_add(0x8001);
            *out = (c0 + (rest.wrapping_add(rest >> 16) >> 16)) as u16;
        }
    }

    /// `TrilinearInterp16`.
    fn trilinear(&self, input: &[u16], output: &mut [u16]) {
        let last = (self.grid - 1) as i32;
        let (x0, rx) = locate(input[0], last);
        let (y0, ry) = locate(input[1], last);
        let (z0, rz) = locate(input[2], last);
        let (sx, sy, sz) = (self.stride(0), self.stride(1), self.stride(2));
        let (x0, y0, z0) = (sx * x0, sy * y0, sz * z0);
        let x1 = x0 + if input[0] == u16::MAX { 0 } else { sx };
        let y1 = y0 + if input[1] == u16::MAX { 0 } else { sy };
        let z1 = z0 + if input[2] == u16::MAX { 0 } else { sz };
        let lerp = |a: i32, l: i32, h: i32| i32::from((l + round_fixed_to_int((h - l).wrapping_mul(a))) as u16);
        for (k, out) in output.iter_mut().enumerate().take(self.outputs) {
            let d = |x: usize, y: usize, z: usize| i32::from(self.nodes[x + y + z + k]);
            let dx00 = lerp(rx, d(x0, y0, z0), d(x1, y0, z0));
            let dx01 = lerp(rx, d(x0, y0, z1), d(x1, y0, z1));
            let dx10 = lerp(rx, d(x0, y1, z0), d(x1, y1, z0));
            let dx11 = lerp(rx, d(x0, y1, z1), d(x1, y1, z1));
            let dxy0 = lerp(ry, dx00, dx10);
            let dxy1 = lerp(ry, dx01, dx11);
            *out = lerp(rz, dxy0, dxy1) as u16;
        }
    }

    /// `Eval4Inputs`: the last three inputs tetrahedrally at the two nodes of the first either side, then a line.
    fn four(&self, input: &[u16], output: &mut [u16]) {
        let last = (self.grid - 1) as i32;
        let (k0, rk) = locate(input[0], last);
        let sk = self.stride(0);
        let below = sk * k0;
        let above = below + if input[0] == u16::MAX { 0 } else { sk };
        let mut low = [0u16; 4];
        let mut high = [0u16; 4];
        self.tetrahedral_of_four(&input[1..], below, &mut low);
        self.tetrahedral_of_four(&input[1..], above, &mut high);
        for k in 0..self.outputs {
            // `LinearInterp`, in its unsigned arithmetic.
            let (l, h) = (i32::from(low[k]), i32::from(high[k]));
            let dif = ((h - l) as u32).wrapping_mul(rk as u32).wrapping_add(0x8000);
            output[k] = (dif >> 16).wrapping_add(l as u32) as u16;
        }
    }

    /// The tetrahedral step of `Eval4Inputs`, which rounds as `TetrahedralInterp16` does not.
    fn tetrahedral_of_four(&self, input: &[u16], base: usize, output: &mut [u16]) {
        let last = (self.grid - 1) as i32;
        let (x0, rx) = locate(input[0], last);
        let (y0, ry) = locate(input[1], last);
        let (z0, rz) = locate(input[2], last);
        let (sx, sy, sz) = (self.stride(1), self.stride(2), self.stride(3));
        let (x0, y0, z0) = (sx * x0, sy * y0, sz * z0);
        let x1 = x0 + if input[0] == u16::MAX { 0 } else { sx };
        let y1 = y0 + if input[1] == u16::MAX { 0 } else { sy };
        let z1 = z0 + if input[2] == u16::MAX { 0 } else { sz };
        for (k, out) in output.iter_mut().enumerate().take(self.outputs) {
            let d = |x: usize, y: usize, z: usize| i32::from(self.nodes[base + x + y + z + k]);
            let c0 = d(x0, y0, z0);
            let (c1, c2, c3) = if rx >= ry && ry >= rz {
                (d(x1, y0, z0) - c0, d(x1, y1, z0) - d(x1, y0, z0), d(x1, y1, z1) - d(x1, y1, z0))
            } else if rx >= rz && rz >= ry {
                (d(x1, y0, z0) - c0, d(x1, y1, z1) - d(x1, y0, z1), d(x1, y0, z1) - d(x1, y0, z0))
            } else if rz >= rx && rx >= ry {
                (d(x1, y0, z1) - d(x0, y0, z1), d(x1, y1, z1) - d(x1, y0, z1), d(x0, y0, z1) - c0)
            } else if ry >= rx && rx >= rz {
                (d(x1, y1, z0) - d(x0, y1, z0), d(x0, y1, z0) - c0, d(x1, y1, z1) - d(x1, y1, z0))
            } else if ry >= rz && rz >= rx {
                (d(x1, y1, z1) - d(x0, y1, z1), d(x0, y1, z0) - c0, d(x0, y1, z1) - d(x0, y1, z0))
            } else {
                (d(x1, y1, z1) - d(x0, y1, z1), d(x0, y1, z1) - d(x0, y0, z1), d(x0, y0, z1) - c0)
            };
            let rest = c1.wrapping_mul(rx).wrapping_add(c2.wrapping_mul(ry)).wrapping_add(c3.wrapping_mul(rz));
            *out = (c0 + round_fixed_to_int(to_fixed_domain(rest))) as u16;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table holding a linear function of its inputs, which every interpolation must reproduce.
    fn linear(inputs: usize, grid: usize) -> Clut16 {
        let mut nodes = Vec::new();
        let count = grid.pow(inputs as u32);
        for index in 0..count {
            let mut rest = index;
            let mut coords = vec![0usize; inputs];
            for coord in coords.iter_mut().rev() {
                *coord = rest % grid;
                rest /= grid;
            }
            let unit = |i: usize| coords[i] as f64 / (grid - 1) as f64;
            let sum: f64 = (0..inputs).map(unit).sum::<f64>() / inputs as f64;
            nodes.push(word(unit(0)));
            nodes.push(word(sum));
            nodes.push(word(1.0 - unit(inputs - 1)));
        }
        Clut16::new(inputs, 3, grid, nodes)
    }

    #[test]
    fn every_interpolation_reproduces_a_linear_table() {
        let mut seed = 0x2545_f491_u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 16) as u16
        };
        for (inputs, interpolations) in
            [(3, &[Interpolation::Tetrahedral, Interpolation::Trilinear][..]), (4, &[Interpolation::Tetrahedral][..])]
        {
            let table = linear(inputs, 9);
            for &interpolation in interpolations {
                for _ in 0..2000 {
                    let input: Vec<u16> = (0..inputs).map(|_| next()).collect();
                    let mut out = [0u16; 3];
                    table.eval16(interpolation, &input, &mut out);
                    let unit = |w: u16| f64::from(w) / 65535.0;
                    let sum = input.iter().map(|w| unit(*w)).sum::<f64>() / inputs as f64;
                    let want = [unit(input[0]), sum, 1.0 - unit(input[inputs - 1])];
                    for (got, want) in out.iter().zip(want) {
                        assert!((unit(*got) - want).abs() <= 2.5 / 65535.0, "{inputs} {interpolation:?} {input:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_table_lands_on_its_nodes_exactly() {
        let table = linear(3, 17);
        for (i, w) in [0u16, 4096, 8192, 65535].into_iter().enumerate() {
            let mut out = [0u16; 3];
            table.eval16(Interpolation::Tetrahedral, &[w, w, w], &mut out);
            let node = [0, 1, 2, 16][i] * (table.stride(0) + table.stride(1) + table.stride(2));
            assert_eq!(out, [table.nodes[node], table.nodes[node + 1], table.nodes[node + 2]]);
        }
        assert_eq!((table.inputs(), table.outputs(), table.grid()), (3, 3, 17));
    }
}
