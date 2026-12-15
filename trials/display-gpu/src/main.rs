//! rocketfactory-22: the display table on a real GPU, held value for value to its CPU oracle.
//!
//! Builds `DisplayLut::display_p3` (the 45³ table over the canvas's reach, as rocketfactory-16 makes it), uploads its
//! texels as a 3D texture, and runs `DisplayLut::WGSL` itself in a compute shader over the colours
//! `trials/display-range` measures: 200,000 of the working cube, 200,000 of the canvas's gamut, and its two test
//! images (`sweep` and `exposure`, 480 by 240). Each colour the GPU shows is compared with:
//!
//! - `oracle`: `DisplayLut::sample`, exact weights on the `f32` nodes;
//! - `oracle8`: `DisplayLut::sample_with_weight_bits(_, 8)`, the coarsest filter weights WebGPU allows;
//! - `texels`, `texels8` and `texels8_down`: the same lookup on the nodes as the texture holds them (halves for
//!   `rgba16float`), with exact weights and with 8-bit ones rounded to nearest or down, to say how much of what is
//!   left is the texture's precision and how much the filter's;
//! - `transform`: the exact transform the table samples (for the cube and the canvas's gamut), against the bounds the
//!   crate's tests hold the oracle to: ΔE2000 0.25 inside the working cube, 0.5 beyond it.
//!
//! Each comparison gives the largest difference in the canvas's encoding (0 to 1, in 16-bit words, and how many colours
//! an 8-bit canvas would show differently) and in ΔE2000, and how many colours differ beyond the trial's tolerance:
//! 1e-5 in the encoding, the bound the trial holds the crate's table to its own (`trials/display-range`). One JSON line
//! per texel format and set, after a first line naming the adapter. It runs headless: compute only, no window, no
//! surface.
//!
//! `display-gpu trace` is card rocketfactory-24's run instead (`trace.rs`): the same table and colours, each also
//! blended by hand from nodes read with `textureLoad`, and the sampler's own coordinates and weights read through
//! probe textures. `WGPU_ADAPTER_NAME` picks an adapter by part of its name; otherwise the most powerful one is taken.

mod gpu;
mod trace;

use std::fmt::Write as _;
use std::process::ExitCode;

use gpu::{Gpu, Texels};
use rocketfactory_colour::{
    DISPLAY_LUT_SIZE, DisplayLut, Lab, Profile, Transform, TransformOptions, WorkingSpace, delta_e_2000,
};
use rocketfactory_core::{linear_to_srgb, srgb_to_linear};

const WIDTH: usize = 480;
const HEIGHT: usize = 240;
/// The trial's tolerance for one table against another, in the canvas's encoding (`trials/display-range`).
const TOLERANCE: f32 = 1e-5;
/// The crate's tests' bounds against the transform, in ΔE2000: inside the working cube, and beyond it.
const WORST: f64 = 0.25;
const REACH_WORST: f64 = 0.5;

fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h6 = (h / 60.0).rem_euclid(6.0);
    let c = v * s;
    let x = c * (1.0 - ((h6 % 2.0) - 1.0).abs());
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

/// The trial's two test images, as working (linear sRGB) colours: `trials/display-range`'s, line for line.
fn images() -> Vec<(&'static str, Vec<[f32; 3]>)> {
    let to_working = WorkingSpace::Rec2020.conversion_to(WorkingSpace::LinearSrgb);
    let mut sweep = Vec::with_capacity(WIDTH * HEIGHT);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let hue = 360.0 * x as f32 / WIDTH as f32;
            let saturation = y as f32 / (HEIGHT - 1) as f32;
            sweep.push(to_working.rgb(hsv(hue, saturation, 0.85)));
        }
    }
    let p3_red = WorkingSpace::DisplayP3.conversion_to(WorkingSpace::LinearSrgb).rgb([0.55, 0.0, 0.0]);
    let bands: [[f32; 3]; 8] = [
        [0.18, 0.18, 0.18],
        [0.45, 0.28, 0.2],
        [0.15, 0.3, 0.6],
        [0.8, 0.3, 0.02],
        [0.1, 0.4, 0.05],
        [0.6, 0.02, 0.02],
        p3_red,
        [0.02, 0.4, 0.5],
    ];
    let mut ramp = Vec::with_capacity(WIDTH * HEIGHT);
    for y in 0..HEIGHT {
        let band = bands[y * bands.len() / HEIGHT];
        for x in 0..WIDTH {
            let stops = -4.0 + 8.0 * x as f32 / (WIDTH - 1) as f32;
            ramp.push(band.map(|c| c * stops.exp2()));
        }
    }
    vec![("sweep", sweep), ("exposure", ramp)]
}

/// The trial's spread of colours: uniform, and cubed for the shadows.
fn cube_samples(count: usize) -> Vec<[f32; 3]> {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    (0..count)
        .map(|i| {
            let rgb = [next(), next(), next()];
            if i % 2 == 0 { rgb.map(|x| x * x * x) } else { rgb }
        })
        .collect()
}

fn run(transform: &Transform, colours: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0; 3]; colours.len()];
    transform.apply_rgb_f32(colours, &mut out).expect("the transform runs");
    out
}

/// What the canvas shows of an encoded value, as the trial measures it.
fn shown_lab(encoded: [f32; 3]) -> Lab {
    let linear = encoded.map(|c| f64::from(srgb_to_linear(c.clamp(0.0, 1.0))));
    WorkingSpace::DisplayP3.lab_f64(linear)
}

fn word(v: f32) -> i32 {
    (v.clamp(0.0, 1.0) * 65535.0).round() as i32
}

fn decode_half(h: u16) -> f32 {
    let (e, m) = (i32::from((h >> 10) & 0x1f), f32::from(h & 0x3ff));
    let magnitude = if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
    if h & 0x8000 == 0 { magnitude } else { -magnitude }
}

/// How a filter's weights are taken: exact, or held to some bits, rounded to nearest or down.
#[derive(Clone, Copy)]
enum Weights {
    Exact,
    Nearest(u32),
    Down(u32),
}

/// The lookup as `DisplayLut::sample_with` makes it, on nodes given here (those the texture holds), with `weights`.
fn sample_nodes(nodes: &[[f32; 4]], domain: [[f32; 3]; 2], linear: [f32; 3], weights: Weights) -> [f32; 4] {
    let n = DISPLAY_LUT_SIZE;
    let last = (n - 1) as f32;
    let [lo, hi] = domain;
    let (mut base, mut t) = ([0usize; 3], [0.0f32; 3]);
    for k in 0..3 {
        let encoded = linear[k].signum() * linear_to_srgb(linear[k].abs());
        let position = (encoded.clamp(lo[k], hi[k]) - lo[k]) / (hi[k] - lo[k]) * last;
        let i = (position.floor() as usize).min(n - 2);
        let w = position - i as f32;
        base[k] = i;
        t[k] = match weights {
            Weights::Exact => w,
            Weights::Nearest(bits) => (w * (1u32 << bits) as f32).round() / (1u32 << bits) as f32,
            Weights::Down(bits) => (w * (1u32 << bits) as f32).floor() / (1u32 << bits) as f32,
        };
    }
    let mut out = [0.0f32; 4];
    for corner in 0..8 {
        let pick = |k: usize| (corner >> k) & 1;
        let weight: f32 = (0..3).map(|k| if pick(k) == 1 { t[k] } else { 1.0 - t[k] }).product();
        let node = nodes[(base[0] + pick(0)) + (base[1] + pick(1)) * n + (base[2] + pick(2)) * n * n];
        for c in 0..4 {
            out[c] += weight * node[c];
        }
    }
    for c in &mut out[..3] {
        *c = c.clamp(0.0, 1.0);
    }
    out
}

/// One comparison of the GPU's colours with another's.
#[derive(Default)]
struct Against {
    count: usize,
    max_encoded: f32,
    sum_encoded: f64,
    max_words: i32,
    words_differ: usize,
    bytes_differ: usize,
    beyond_tolerance: usize,
    max_delta_e: f64,
    sum_delta_e: f64,
    worst_at: [f32; 3],
    worst_pair: ([f32; 3], [f32; 3]),
}

impl Against {
    fn add(&mut self, colour: [f32; 3], gpu: [f32; 4], other: [f32; 4]) {
        let (g, o) = ([gpu[0], gpu[1], gpu[2]], [other[0], other[1], other[2]]);
        let encoded = (0..4).map(|k| (gpu[k] - other[k]).abs()).fold(0.0f32, f32::max);
        let words = (0..3).map(|k| (word(g[k]) - word(o[k])).abs()).max().unwrap_or(0);
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as i32;
        let bytes = (0..3).any(|k| byte(g[k]) != byte(o[k]));
        let delta_e = delta_e_2000(shown_lab(g), shown_lab(o));
        self.count += 1;
        self.sum_encoded += f64::from(encoded);
        self.sum_delta_e += delta_e;
        self.words_differ += usize::from(words > 0);
        self.bytes_differ += usize::from(bytes);
        self.beyond_tolerance += usize::from(encoded > TOLERANCE);
        self.max_words = self.max_words.max(words);
        self.max_delta_e = self.max_delta_e.max(delta_e);
        if encoded > self.max_encoded {
            self.max_encoded = encoded;
            self.worst_at = colour;
            self.worst_pair = (g, o);
        }
    }

    fn json(&self) -> String {
        let n = self.count.max(1) as f64;
        format!(
            concat!(
                r#"{{"max_encoded":{:.3e},"mean_encoded":{:.3e},"max_words16":{},"words_differ":{},"bytes_differ":{},"#,
                r#""beyond_1e-5":{},"max_delta_e":{:.5},"mean_delta_e":{:.6},"worst_at":{:?},"gpu":{:?},"other":{:?}}}"#
            ),
            self.max_encoded,
            self.sum_encoded / n,
            self.max_words,
            self.words_differ,
            self.bytes_differ,
            self.beyond_tolerance,
            self.max_delta_e,
            self.sum_delta_e / n,
            self.worst_at,
            self.worst_pair.0,
            self.worst_pair.1
        )
    }
}

/// The GPU's colours and the oracle's against the transform, in ΔE2000, and how many pass the tests' bound.
#[derive(Default)]
struct ToTransform {
    gpu_worst: f64,
    gpu_sum: f64,
    oracle_worst: f64,
    oracle_sum: f64,
    count: usize,
    gpu_over: usize,
    oracle_over: usize,
}

fn inside_cube(colour: [f32; 3]) -> bool {
    colour.iter().all(|c| (0.0..=1.0).contains(c))
}

/// The trial's sets of colours: the working cube's, the canvas's gamut's (beyond the cube) and the two images, each
/// with whether it is held to the transform.
fn sets() -> Vec<(&'static str, Vec<[f32; 3]>, bool)> {
    let working = Profile::working_linear_srgb();
    let canvas = Profile::display_p3_canvas();
    let back = Transform::new(&canvas, &working, TransformOptions::default()).expect("canvas to working");
    let mut sets: Vec<(&str, Vec<[f32; 3]>, bool)> =
        vec![("cube", cube_samples(200_000), true), ("canvas_gamut", run(&back, &cube_samples(200_000)), true)];
    sets.extend(images().into_iter().map(|(name, colours)| (name, colours, false)));
    sets
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("trace") {
        return trace::main();
    }
    let working = Profile::working_linear_srgb();
    let canvas = Profile::display_p3_canvas();
    let options = TransformOptions::default();
    // The crate's WGSL names its sampler `filter`, a word WGSL reserves, so no conforming compiler takes it as it
    // stands. It is tried first, as it is; if it is refused, the one word is renamed and nothing else is changed.
    let renamed =
        DisplayLut::WGSL.replace("filter: sampler", "trilinear: sampler").replace("lut, filter,", "lut, trilinear,");
    let (gpu, refused) = match Gpu::new(DisplayLut::WGSL, gpu::ENTRY, 1, true) {
        Ok(gpu) => (gpu, None),
        Err(e) => match Gpu::new(&renamed, gpu::ENTRY, 1, false) {
            Ok(gpu) => (gpu, Some(e)),
            Err(again) => {
                eprintln!("display-gpu: {e}\nand with the sampler renamed: {again}");
                return ExitCode::FAILURE;
            }
        },
    };
    println!("adapter: {}", gpu.adapter);
    match refused {
        None => println!(r#"{{"wgsl":"the crate's, as it stands"}}"#),
        Some(e) => {
            let reason = e.lines().find(|l| l.contains("error")).unwrap_or("refused").trim().replace('"', "'");
            println!(
                r#"{{"wgsl":"the crate's with its sampler parameter renamed from filter to trilinear","as_it_stands":"{reason}"}}"#
            );
        }
    }

    let lut = DisplayLut::display_p3(&working, options);
    let domain = lut.encoded_domain();
    let forward = Transform::new(&working, &canvas, options).expect("working to canvas");
    let sets = sets();
    let all: Vec<[f32; 3]> = sets.iter().flat_map(|(_, colours, _)| colours.iter().copied()).collect();

    let half: Vec<u16> = lut.rgba16f();
    let full: Vec<f32> = lut.rgba32f();
    let mut formats = vec![(Texels::Half, bytemuck::cast_slice::<u16, u8>(&half).to_vec())];
    if gpu.full_filterable {
        formats.push((Texels::Full, bytemuck::cast_slice::<f32, u8>(&full).to_vec()));
    } else {
        println!(r#"{{"note":"rgba32float is not filterable on this adapter; only rgba16float was run"}}"#);
    }
    let mut verdict = true;
    for (format, bytes) in &formats {
        let nodes: Vec<[f32; 4]> = match format {
            Texels::Half => half.chunks(4).map(|t| [0, 1, 2, 3].map(|k| decode_half(t[k]))).collect(),
            Texels::Full => full.chunks(4).map(|t| [t[0], t[1], t[2], t[3]]).collect(),
        };
        let shown = match gpu.sample(*format, bytes, DISPLAY_LUT_SIZE as u32, domain, &all, &[]) {
            Ok(shown) => shown,
            Err(e) => {
                eprintln!("display-gpu: {e}");
                return ExitCode::FAILURE;
            }
        };
        let mut at = 0;
        for (name, colours, measured) in &sets {
            let gpu_shown = &shown[at..at + colours.len()];
            at += colours.len();
            let (mut oracle, mut oracle8) = (Against::default(), Against::default());
            let (mut texels, mut texels8, mut texels8_down) =
                (Against::default(), Against::default(), Against::default());
            let mut flag_max = 0.0f32;
            for (c, g) in colours.iter().zip(gpu_shown) {
                oracle.add(*c, *g, lut.sample(*c));
                oracle8.add(*c, *g, lut.sample_with_weight_bits(*c, 8));
                texels.add(*c, *g, sample_nodes(&nodes, domain, *c, Weights::Exact));
                texels8.add(*c, *g, sample_nodes(&nodes, domain, *c, Weights::Nearest(8)));
                texels8_down.add(*c, *g, sample_nodes(&nodes, domain, *c, Weights::Down(8)));
                flag_max = flag_max.max(g[3].abs());
            }
            let mut line = format!(
                r#"{{"format":"{}","set":"{name}","colours":{},"flag_max":{flag_max},"oracle":{},"oracle8":{},"texels":{},"texels8":{},"texels8_down":{}"#,
                format.name(),
                colours.len(),
                oracle.json(),
                oracle8.json(),
                texels.json(),
                texels8.json(),
                texels8_down.json()
            );
            if *measured {
                let exact = run(&forward, colours);
                let mut t = ToTransform::default();
                for ((c, g), e) in colours.iter().zip(gpu_shown).zip(&exact) {
                    let want = shown_lab(*e);
                    let bound = if inside_cube(*c) { WORST } else { REACH_WORST };
                    let from_gpu = delta_e_2000(shown_lab([g[0], g[1], g[2]]), want);
                    let o = lut.sample(*c);
                    let from_oracle = delta_e_2000(shown_lab([o[0], o[1], o[2]]), want);
                    t.count += 1;
                    t.gpu_worst = t.gpu_worst.max(from_gpu);
                    t.gpu_sum += from_gpu;
                    t.oracle_worst = t.oracle_worst.max(from_oracle);
                    t.oracle_sum += from_oracle;
                    t.gpu_over += usize::from(from_gpu > bound);
                    t.oracle_over += usize::from(from_oracle > bound);
                }
                verdict &= t.gpu_over == 0;
                let n = t.count as f64;
                write!(
                    line,
                    r#","transform":{{"gpu_worst":{:.4},"gpu_mean":{:.5},"gpu_over_bound":{},"oracle_worst":{:.4},"oracle_mean":{:.5},"oracle_over_bound":{}}}"#,
                    t.gpu_worst,
                    t.gpu_sum / n,
                    t.gpu_over,
                    t.oracle_worst,
                    t.oracle_sum / n,
                    t.oracle_over
                )
                .expect("a string takes it");
            }
            line.push('}');
            println!("{line}");
        }
    }
    println!(r#"{{"within_the_tests_bounds":{verdict}}}"#);
    if verdict { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
