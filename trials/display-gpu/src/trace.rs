//! rocketfactory-24: where the RTX's difference from the oracle comes from, traced (`display-gpu trace`).
//!
//! rocketfactory-22 found the RTX 4070 Ti up to 2.17e-3 from `DisplayLut::sample`, and filter weights explained it
//! poorly. Two causes were left: the sampler (how it turns `uvw` into a texel and a fraction, and weighs the nodes),
//! or the shader's own arithmetic before it samples (`pow`, `sign`, the clamp to the box). This run tells them apart.
//! For each colour one invocation writes eight values:
//!
//! 0. `sampled`: the crate's `DisplayLut::WGSL`, as it stands, through the hardware's trilinear sampler;
//! 1. `by_position`: the eight nodes read with `textureLoad` and blended by hand in `f32`, at the position the shader
//!    computes as the oracle does, `(encoded - lo) / (hi - lo) * 44`;
//! 2. `by_uvw`: the same, at the coordinate the sampler is given, taken back to texels as a sampler does it,
//!    `uvw * 45 - 0.5`, in `f32`;
//! 3. `probe`: a second texture of the same size sampled with the same sampler at the same `uvw`, each texel holding
//!    its own x, y and z index (`rgba32float`), so its filtered value is the coordinate the sampler used, base and
//!    fraction, with whatever precision its weights have; its fourth channel is the weight of the corners whose x and
//!    y are both odd, to see whether the weights are separable;
//! 4. `position` and 5. `uvw`: the shader's own, as it computed them;
//! 6. and 7. two more probes, which read the weight the sampler gave each of the cell's eight corners by the parity of
//!    its indices, so that the sampler's output can be rebuilt from its own weights, separable or not.
//!
//! If the hand blends match the oracle and the sampler does not, the shader's arithmetic and the mapping are the
//! oracle's, and the sampler is the cause; the probes then say what in the sampler. If they do not match, the
//! shader's arithmetic or the mapping is. Every comparison is on the nodes as the texture holds them (halves for
//! `rgba16float`), so a half texture's own rounding is not counted against anything.

use std::process::ExitCode;

use rocketfactory_colour::{DISPLAY_LUT_SIZE, DisplayLut, Profile, TransformOptions};
use rocketfactory_core::linear_to_srgb;

use crate::gpu::{Gpu, Texels, half_bits};
use crate::{Weights, decode_half, sample_nodes, sets};

/// The trace's entry point: the crate's lookup, two hand blends, the probes, and the shader's position and `uvw`.
const ENTRY: &str = r"
struct Domain { lo: vec4<f32>, hi: vec4<f32> }

@group(0) @binding(0) var table: texture_3d<f32>;
@group(0) @binding(1) var lut_sampler: sampler;
@group(0) @binding(2) var<uniform> domain: Domain;
@group(0) @binding(3) var<storage, read> colours: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> traced: array<vec4<f32>>;
@group(0) @binding(5) var probe: texture_3d<f32>;
@group(0) @binding(6) var corners_even_z: texture_3d<f32>;
@group(0) @binding(7) var corners_odd_z: texture_3d<f32>;

// The eight nodes from `base`, weighed by `t` in f32 in the oracle's order (red's pick fastest), clipped as it clips.
fn blend(base: vec3<i32>, t: vec3<f32>) -> vec4<f32> {
    var out = vec4<f32>(0.0);
    for (var corner = 0u; corner < 8u; corner++) {
        let pick = vec3<u32>(corner & 1u, (corner >> 1u) & 1u, (corner >> 2u) & 1u);
        let w = select(vec3<f32>(1.0) - t, t, pick == vec3<u32>(1u));
        out += (w.x * w.y * w.z) * textureLoad(table, base + vec3<i32>(pick), 0);
    }
    return vec4<f32>(clamp(out.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), out.a);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + id.y * 64u * 32768u;
    if i >= arrayLength(&colours) {
        return;
    }
    let linear = colours[i].xyz;
    let lo = domain.lo.xyz;
    let hi = domain.hi.xyz;
    let sampled = rocketfactory_display_lut(table, lut_sampler, linear, lo, hi);
    // The crate's arithmetic, line for line, up to the sampler.
    let m = abs(linear);
    let shaped = select(1.055 * pow(m, vec3<f32>(1.0 / 2.4)) - 0.055, m * 12.92, m <= vec3<f32>(0.0031308));
    let encoded = clamp(sign(linear) * shaped, lo, hi);
    let position = (encoded - lo) / (hi - lo) * 44.0;
    let uvw = (position + 0.5) / 45.0;
    let base = min(vec3<i32>(floor(position)), vec3<i32>(43));
    let by_position = blend(base, position - vec3<f32>(base));
    let texel = uvw * 45.0 - 0.5;
    let base_uvw = clamp(vec3<i32>(floor(texel)), vec3<i32>(0), vec3<i32>(43));
    let by_uvw = blend(base_uvw, texel - vec3<f32>(base_uvw));
    let probed = textureSampleLevel(probe, lut_sampler, uvw, 0.0);
    let o = i * 8u;
    traced[o] = sampled;
    traced[o + 1u] = by_position;
    traced[o + 2u] = by_uvw;
    traced[o + 3u] = probed;
    traced[o + 4u] = vec4<f32>(position, 0.0);
    traced[o + 5u] = vec4<f32>(uvw, 0.0);
    traced[o + 6u] = textureSampleLevel(corners_even_z, lut_sampler, uvw, 0.0);
    traced[o + 7u] = textureSampleLevel(corners_odd_z, lut_sampler, uvw, 0.0);
}
";

const OUTPUTS: usize = 8;

/// Every colour rocketfactory-22 recorded as a worst, on any adapter, texel format, set and model
/// (`trials/results/gpu-2026-12-14/display-lut-*.jsonl`, `worst_at`): the RTX's first.
const RECORDED: &[[f32; 3]] = &[
    [-0.1970776, 0.9366763, -0.06888433],
    [-0.19355583, 0.9286014, 0.8350171],
    [0.7180085, -0.024652021, -0.011510709],
    [0.90495807, 0.90495807, 0.90495807],
    [0.18212634, 0.27964544, 0.9815457],
    [2.3338782e-07, 0.01814081, 0.070602275],
    [0.73909205, 0.69173086, 0.50403863],
    [0.6946144, 0.09306997, 0.35521144],
    [0.10892969, 0.98944616, 0.34044755],
    [0.39780104, 0.39780104, 0.39780104],
    [0.51922506, -0.017827014, -0.008323925],
    [0.9841385, 0.8042723, 0.64352113],
    [0.6696675, 0.9148413, 0.99985003],
    [1.06428125e-07, 0.013377675, 0.13800302],
    [0.69068754, 0.036574155, 0.28647918],
    [1.155108e-06, 0.012216333, 3.3439606e-05],
    [-0.1967146, 0.9139963, 0.105324335],
    [-0.073538594, 0.34706694, 0.338949],
    [-0.19204582, 0.8931954, 0.03412215],
    [-0.19483994, 0.929574, 0.7641106],
    [1.1999587, 0.06863619, 0.9203824],
    [1.1196184, 0.45456767, -0.049279183],
    [-0.19829878, 0.9291776, 0.8172269],
    [0.38422263, 0.38422263, 0.38422263],
    [0.8842462, 0.8842462, 0.8842462],
    [0.030534485, 0.06106897, 0.12213794],
    [0.5874572, 0.00029356286, 0.22745423],
    [4.2525185e-06, 0.01219293, 0.036966067],
    [0.13010597, 0.97235364, 0.9937886],
    [0.46594906, 0.5373059, 0.81952775],
    [0.0003362697, 0.012489679, 0.3060759],
    [-0.19130023, 1.0394804, 0.19465132],
    [-0.22349082, 1.0414305, 0.88642013],
    [-0.20026785, 0.9381623, 0.10208101],
    [0.2599586, 0.5199172, 1.0398344],
    [0.43565112, 0.16336918, 0.010891277],
    [0.9430349, 0.33327, 0.08498347],
];

/// The probe's texels: each holds its own x, y and z index, and in its fourth channel 1 where both its x and y index
/// are odd, 0 elsewhere. Filtered, that channel is the weight the sampler gave the cell's one pair of x and y corners
/// whose indices are both odd: under separable weights, the product of the two axes' weights, which the first three
/// channels give.
fn ramp() -> Vec<f32> {
    let n = DISPLAY_LUT_SIZE;
    let mut values = Vec::with_capacity(n * n * n * 4);
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                values.extend_from_slice(&[r as f32, g as f32, b as f32, ((r % 2) * (g % 2)) as f32]);
            }
        }
    }
    values
}

/// Where the oracle finds `linear` in the table, in texels from the first node, as `DisplayLut::sample` does.
fn cpu_position(domain: [[f32; 3]; 2], linear: [f32; 3]) -> [f32; 3] {
    let [lo, hi] = domain;
    std::array::from_fn(|k| {
        let x = linear[k];
        let encoded = if x < 0.0 { -linear_to_srgb(-x) } else { linear_to_srgb(x) };
        (encoded.clamp(lo[k], hi[k]) - lo[k]) / (hi[k] - lo[k]) * (DISPLAY_LUT_SIZE - 1) as f32
    })
}

/// The nodes blended in `f64` at a coordinate in texels: the base its floor (held to the last cell), the weights
/// what is left. With the probe's coordinate it is the sampler as its weights make it.
fn blend_at(nodes: &[[f32; 4]], coordinate: [f64; 3]) -> [f64; 4] {
    let n = DISPLAY_LUT_SIZE;
    let base: [usize; 3] = coordinate.map(|c| (c.floor().max(0.0) as usize).min(n - 2));
    let t: [f64; 3] = std::array::from_fn(|k| coordinate[k] - base[k] as f64);
    let mut out = [0.0f64; 4];
    for corner in 0..8 {
        let pick = |k: usize| (corner >> k) & 1;
        let weight: f64 = (0..3).map(|k| if pick(k) == 1 { t[k] } else { 1.0 - t[k] }).product();
        let node = nodes[(base[0] + pick(0)) + (base[1] + pick(1)) * n + (base[2] + pick(2)) * n * n];
        for c in 0..4 {
            out[c] += weight * f64::from(node[c]);
        }
    }
    for c in &mut out[..3] {
        *c = c.clamp(0.0, 1.0);
    }
    out
}

/// The second and third probes' texels, by the parity of their indices, each only where z's parity is `z_odd`: 1 in
/// red where x and y are odd, in green where x is odd and y even, in blue where x is even and y odd; and in alpha,
/// in both, 1 where z is odd. Filtered, they are the weights the sampler gave six of the cell's eight corners and its
/// odd z (the two even-x, even-y corners are what is left), whether or not those weights are separable.
fn corners(z_odd: bool) -> Vec<f32> {
    let n = DISPLAY_LUT_SIZE;
    let mut values = Vec::with_capacity(n * n * n * 4);
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                let (x, y, z) = (r % 2 == 1, g % 2 == 1, b % 2 == 1);
                let here = z == z_odd;
                values.extend_from_slice(
                    &[here && x && y, here && x && !y, here && !x && y, z].map(|on| if on { 1.0 } else { 0.0 }),
                );
            }
        }
    }
    values
}

/// The cell the first probe's coordinate falls in, and the eight weights the second and third probes read for its
/// corners (red's pick fastest, as the oracle orders them).
fn corner_weights(probe: [f64; 3], even_z: [f32; 4], odd_z: [f32; 4]) -> ([usize; 3], [f64; 8]) {
    let base: [usize; 3] = probe.map(|c| (c.floor().max(0.0) as usize).min(DISPLAY_LUT_SIZE - 2));
    let weights = std::array::from_fn(|corner| {
        let [x, y, z] = [0, 1, 2].map(|k| base[k] + ((corner >> k) & 1));
        let read = if z % 2 == 1 { odd_z } else { even_z };
        let [odd_odd, odd_even, even_odd, z_odd] = read.map(f64::from);
        let slab = if z % 2 == 1 { z_odd } else { 1.0 - z_odd };
        match (x % 2 == 1, y % 2 == 1) {
            (true, true) => odd_odd,
            (true, false) => odd_even,
            (false, true) => even_odd,
            (false, false) => slab - odd_odd - odd_even - even_odd,
        }
    });
    (base, weights)
}

/// The nodes blended in `f64` with the eight weights the probes read.
fn blend_corners(nodes: &[[f32; 4]], probe: [f64; 3], even_z: [f32; 4], odd_z: [f32; 4]) -> [f64; 4] {
    let n = DISPLAY_LUT_SIZE;
    let (base, weights) = corner_weights(probe, even_z, odd_z);
    let mut out = [0.0f64; 4];
    for (corner, w) in weights.iter().enumerate() {
        let at = [0, 1, 2].map(|k| base[k] + ((corner >> k) & 1));
        let node = nodes[at[0] + at[1] * n + at[2] * n * n];
        for c in 0..4 {
            out[c] += w * f64::from(node[c]);
        }
    }
    for c in &mut out[..3] {
        *c = c.clamp(0.0, 1.0);
    }
    out
}

/// How far the eight weights the probes read are from exact trilinear weights at `exact` (the coordinate in
/// texels): the largest difference over the corners, each corner's exact weight the product over the axes of
/// `1 - |exact - index|` (0 beyond one texel).
fn weight_error(exact: [f64; 3], probe: [f64; 3], even_z: [f32; 4], odd_z: [f32; 4]) -> f64 {
    let (base, weights) = corner_weights(probe, even_z, odd_z);
    let last = (DISPLAY_LUT_SIZE - 1) as f64;
    weights
        .iter()
        .enumerate()
        .map(|(corner, w)| {
            let want: f64 = (0..3)
                .map(|k| {
                    let index = (base[k] + ((corner >> k) & 1)) as f64;
                    (1.0 - (exact[k].clamp(0.0, last) - index).abs()).max(0.0)
                })
                .product();
            (w - want).abs()
        })
        .fold(0.0, f64::max)
}

/// `x` rounded to a half toward zero.
fn to_half_down(x: f64) -> f64 {
    let h = half_bits(x as f32);
    let near = f64::from(decode_half(h));
    if near.abs() > x.abs() { f64::from(decode_half(h - 1)) } else { near }
}

/// The weight separable weights would give the cell's corners whose x and y index are odd, from the probe's
/// coordinate: the product of the two axes' weights on their odd index.
fn odd_pair(probe: [f64; 3]) -> f64 {
    let odd = |c: f64| {
        let base = (c.floor().max(0.0) as usize).min(DISPLAY_LUT_SIZE - 2);
        let t = c - base as f64;
        if base % 2 == 1 { 1.0 - t } else { t }
    };
    odd(probe[0]) * odd(probe[1])
}

/// `x` rounded to the nearest half.
fn to_half(x: f64) -> f64 {
    f64::from(decode_half(half_bits(x as f32)))
}

/// The largest of a difference over a set, where it is, and how many colours are beyond 1e-5.
#[derive(Default, Clone, Copy)]
struct Largest {
    value: f64,
    at: usize,
    beyond: usize,
}

impl Largest {
    fn add(&mut self, value: f64, at: usize) {
        self.beyond += usize::from(value > 1e-5);
        if value > self.value || value.is_nan() {
            self.value = value;
            self.at = at;
        }
    }

    fn json(&self, colours: &[[f32; 3]]) -> String {
        format!(r#"{{"max":{:.3e},"beyond_1e-5":{},"at":{:?}}}"#, self.value, self.beyond, colours[self.at])
    }
}

fn largest_of(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
}

fn wide(v: [f32; 4]) -> [f64; 4] {
    v.map(f64::from)
}

fn xyz(v: [f32; 4]) -> [f64; 3] {
    [v[0], v[1], v[2]].map(f64::from)
}

/// The finest step, in bits, that every fraction of `fractions` sits on (within a hundredth of the step), up to 16.
fn bits_of(fractions: &[f64]) -> Option<u32> {
    (1..=16).find(|&bits| {
        let steps = f64::from(1u32 << bits);
        fractions.iter().all(|f| ((f * steps) - (f * steps).round()).abs() < 0.01)
    })
}

/// One colour's trace, read back.
struct Traced {
    sampled: [f32; 4],
    by_position: [f32; 4],
    by_uvw: [f32; 4],
    probe: [f64; 3],
    /// The probe's fourth channel: the weight of the corners whose x and y are odd.
    odd_pair: f64,
    /// The second and third probes: six corners' weights by parity, and odd z's.
    even_z: [f32; 4],
    odd_z: [f32; 4],
    position: [f64; 3],
    uvw: [f64; 3],
}

fn read(all: &[[f32; 4]], i: usize) -> Traced {
    let o = i * OUTPUTS;
    Traced {
        sampled: all[o],
        by_position: all[o + 1],
        by_uvw: all[o + 2],
        probe: xyz(all[o + 3]),
        odd_pair: f64::from(all[o + 3][3]),
        even_z: all[o + 6],
        odd_z: all[o + 7],
        position: xyz(all[o + 4]),
        uvw: xyz(all[o + 5]),
    }
}

/// A fixed permutation of `0..n` (Fisher-Yates on the trial's generator).
fn permutation(n: usize) -> Vec<usize> {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut order: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        order.swap(i, ((seed >> 33) % (i as u64 + 1)) as usize);
    }
    order
}

/// One colour's trace, as a JSON line: what each way gave, the oracle's position and the shader's, and the probe's.
fn point(
    format: &Texels,
    why: impl AsRef<str>,
    nodes: &[[f32; 4]],
    domain: [[f32; 3]; 2],
    t: &Traced,
    c: [f32; 3],
) -> String {
    format!(
        concat!(
            r#"{{"format":"{}","point":{:?},"why":"{}","oracle":{:?},"sampled":{:?},"by_position":{:?},"by_uvw":{:?},"#,
            r#""position_cpu":{:?},"position_gpu":{:?},"uvw_to_texels":{:?},"probe":{:?},"probe_weights":{:?}}}"#
        ),
        format.name(),
        c,
        why.as_ref(),
        sample_nodes(nodes, domain, c, Weights::Exact),
        t.sampled,
        t.by_position,
        t.by_uvw,
        cpu_position(domain, c),
        t.position.map(|v| v as f32),
        t.uvw.map(|u| (u * 45.0 - 0.5) as f32),
        t.probe.map(|v| v as f32),
        blend_at(nodes, t.probe).map(|v| v as f32),
    )
}

/// `display-gpu trace [--dump <path>]`: the trace, as JSON lines; with `--dump`, each texel format's `uvw` and probe
/// coordinates also written to `<path>-<format>.f32`.
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let (mut dump, mut shuffle) = (None, false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.clone().next()) {
            ("--dump", Some(path)) => {
                dump = Some(path.clone());
                args.next();
            }
            ("--shuffle", _) => shuffle = true,
            _ => {
                eprintln!("display-gpu trace: usage: display-gpu trace [--dump <path>] [--shuffle]");
                return ExitCode::FAILURE;
            }
        }
    }
    let gpu = match Gpu::new(DisplayLut::WGSL, ENTRY, OUTPUTS, true) {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("display-gpu trace: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("adapter: {}", gpu.adapter);
    println!(
        r#"{{"probe":"{}"}}"#,
        if gpu.full_filterable { "rgba32float" } else { "rgba16float: the adapter cannot filter rgba32float" }
    );
    let lut = DisplayLut::display_p3(&Profile::working_linear_srgb(), TransformOptions::default());
    let domain = lut.encoded_domain();
    let mut sets = sets();
    sets.insert(0, ("recorded", RECORDED.to_vec(), false));
    let all: Vec<[f32; 3]> = sets.iter().flat_map(|(_, colours, _)| colours.iter().copied()).collect();
    let half: Vec<u16> = lut.rgba16f();
    let full: Vec<f32> = lut.rgba32f();
    let mut formats = vec![(Texels::Half, bytemuck::cast_slice::<u16, u8>(&half).to_vec())];
    if gpu.full_filterable {
        formats.push((Texels::Full, bytemuck::cast_slice::<f32, u8>(&full).to_vec()));
    }
    let ramp = ramp();
    let (even_z, odd_z) = (corners(false), corners(true));
    for (format, bytes) in &formats {
        let nodes: Vec<[f32; 4]> = match format {
            Texels::Half => half.chunks(4).map(|t| [0, 1, 2, 3].map(|k| decode_half(t[k]))).collect(),
            Texels::Full => full.chunks(4).map(|t| [t[0], t[1], t[2], t[3]]).collect(),
        };
        // With `--shuffle` the colours go to the device in another order (a fixed permutation) and are put back in
        // theirs after, so each colour has other neighbours in its workgroup: whether what one colour gets depends on
        // its neighbours is then seen by comparing the two runs' dumps.
        let order = if shuffle { permutation(all.len()) } else { (0..all.len()).collect() };
        let sent: Vec<[f32; 3]> = order.iter().map(|&i| all[i]).collect();
        let traced = match gpu.sample(*format, bytes, DISPLAY_LUT_SIZE as u32, domain, &sent, &[&ramp, &even_z, &odd_z])
        {
            Ok(back) => {
                let mut traced = vec![[0.0f32; 4]; back.len()];
                for (at, &i) in order.iter().enumerate() {
                    traced[i * OUTPUTS..(i + 1) * OUTPUTS].copy_from_slice(&back[at * OUTPUTS..(at + 1) * OUTPUTS]);
                }
                traced
            }
            Err(e) => {
                eprintln!("display-gpu trace: {e}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(path) = &dump {
            // Each colour's `uvw` and the probe's coordinate, axis by axis, as little-endian f32 pairs.
            let mut bytes = Vec::with_capacity(all.len() * 24);
            for i in 0..all.len() {
                let t = read(&traced, i);
                for k in 0..3 {
                    bytes.extend_from_slice(&(t.uvw[k] as f32).to_le_bytes());
                    bytes.extend_from_slice(&(t.probe[k] as f32).to_le_bytes());
                }
            }
            let path = format!("{path}-{}.f32", format.name());
            if let Err(e) = std::fs::write(&path, bytes) {
                eprintln!("display-gpu trace: {path} could not be written: {e}");
                return ExitCode::FAILURE;
            }
        }
        let mut at = 0;
        let mut worst = Vec::new();
        for (name, colours, _) in &sets {
            let mut sampler = Largest::default();
            let mut by_position = Largest::default();
            let mut by_uvw = Largest::default();
            let mut sampler_vs_hand = Largest::default();
            let mut position = Largest::default();
            let mut mapping = Largest::default();
            let mut probe_off = Largest::default();
            let mut separable = Largest::default();
            let mut by_corners = Largest::default();
            let mut by_corners_half = Largest::default();
            let mut by_corners_half_down = Largest::default();
            let mut weights_off = Largest::default();
            let mut weight_values = Vec::with_capacity(colours.len() * 8);
            let mut model = Largest::default();
            let mut model_half = Largest::default();
            let mut fractions = Vec::with_capacity(colours.len() * 3);
            let (mut nearest8, mut down8, mut axes) = (0usize, 0usize, 0usize);
            // The colours whose probe coordinate is the exact one rounded to the nearest 1/256, axis by axis.
            let mut nearest8_by_axis = [0usize; 3];
            for (i, c) in colours.iter().enumerate() {
                let t = read(&traced, at + i);
                let oracle = wide(sample_nodes(&nodes, domain, *c, Weights::Exact));
                let sampled = wide(t.sampled);
                sampler.add(largest_of(&sampled, &oracle), i);
                by_position.add(largest_of(&wide(t.by_position), &oracle), i);
                by_uvw.add(largest_of(&wide(t.by_uvw), &oracle), i);
                sampler_vs_hand.add(largest_of(&sampled, &wide(t.by_position)), i);
                let cpu = cpu_position(domain, *c).map(f64::from);
                position.add(largest_of(&t.position, &cpu), i);
                let exact: [f64; 3] = t.uvw.map(|u| u * 45.0 - 0.5);
                mapping.add(largest_of(&exact, &t.position), i);
                probe_off.add(largest_of(&t.probe, &exact), i);
                separable.add((t.odd_pair - odd_pair(t.probe)).abs(), i);
                let from_corners = blend_corners(&nodes, t.probe, t.even_z, t.odd_z);
                by_corners.add(largest_of(&sampled, &from_corners), i);
                by_corners_half.add(largest_of(&sampled, &from_corners.map(to_half)), i);
                by_corners_half_down.add(largest_of(&sampled, &from_corners.map(to_half_down)), i);
                weights_off.add(weight_error(exact, t.probe, t.even_z, t.odd_z), i);
                weight_values.extend(corner_weights(t.probe, t.even_z, t.odd_z).1);
                let from_probe = blend_at(&nodes, t.probe);
                model.add(largest_of(&sampled, &from_probe), i);
                model_half.add(largest_of(&sampled, &from_probe.map(to_half)), i);
                for (k, (probe, exact)) in t.probe.iter().zip(exact).enumerate() {
                    fractions.push(probe - probe.floor());
                    let fraction = exact - exact.floor();
                    let probe_fraction = probe - exact.floor();
                    let nearest = ((fraction * 256.0).round() / 256.0 - probe_fraction).abs() < 1e-5;
                    nearest8 += usize::from(nearest);
                    nearest8_by_axis[k] += usize::from(nearest);
                    down8 += usize::from(((fraction * 256.0).floor() / 256.0 - probe_fraction).abs() < 1e-5);
                    axes += 1;
                }
            }
            worst.push((format!("{name}: sampler_vs_oracle"), at + sampler.at));
            worst.push((format!("{name}: probe_weights_vs_sampler"), at + model.at));
            at += colours.len();
            println!(
                concat!(
                    r#"{{"format":"{}","set":"{}","colours":{},"sampler_vs_oracle":{},"by_position_vs_oracle":{},"#,
                    r#""by_uvw_vs_oracle":{},"sampler_vs_by_position":{},"position_gpu_vs_cpu_texels":{},"#,
                    r#""uvw_back_to_texels_vs_position":{},"probe_vs_uvw_texels":{},"probe_fraction_bits":{},"#,
                    r#""probe_is_8bit_nearest":{:.4},"probe_is_8bit_nearest_by_axis":[{:.4},{:.4},{:.4}],"#,
                    r#""probe_is_8bit_down":{:.4},"probe_weights_vs_sampler":{},"#,
                    r#""probe_weights_halved_vs_sampler":{},"odd_pair_vs_separable":{},"corner_weights_vs_sampler":{},"#,
                    r#""corner_weights_halved_vs_sampler":{},"corner_weights_halved_down_vs_sampler":{},"#,
                    r#""corner_weights_vs_exact":{},"corner_weight_bits":{}}}"#
                ),
                format.name(),
                name,
                colours.len(),
                sampler.json(colours),
                by_position.json(colours),
                by_uvw.json(colours),
                sampler_vs_hand.json(colours),
                position.json(colours),
                mapping.json(colours),
                probe_off.json(colours),
                bits_of(&fractions).map_or("null".to_string(), |b| b.to_string()),
                nearest8 as f64 / axes as f64,
                nearest8_by_axis[0] as f64 / colours.len() as f64,
                nearest8_by_axis[1] as f64 / colours.len() as f64,
                nearest8_by_axis[2] as f64 / colours.len() as f64,
                down8 as f64 / axes as f64,
                model.json(colours),
                model_half.json(colours),
                separable.json(colours),
                by_corners.json(colours),
                by_corners_half.json(colours),
                by_corners_half_down.json(colours),
                weights_off.json(colours),
                bits_of(&weight_values).map_or("null".to_string(), |b| b.to_string()),
            );
        }
        // The recorded worst colours one by one, then each set's worst against the oracle and against the probe's
        // weights.
        for (i, c) in RECORDED.iter().enumerate() {
            println!("{}", point(format, "recorded", &nodes, domain, &read(&traced, i), *c));
        }
        for (why, i) in worst {
            println!("{}", point(format, why, &nodes, domain, &read(&traced, i), all[i]));
        }
    }
    ExitCode::SUCCESS
}
