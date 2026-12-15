//! Every shader on the list, loaded on the software device and run against its CPU oracle (card rocketfactory-31).
//!
//! The device is a software adapter's (Mesa's llvmpipe here), which filters with exact weights, so a shader's output
//! is held to its oracle at the tolerance `trials/display-gpu` found there: 1e-5 in the canvas's encoding (llvmpipe
//! came within 1.7e-6 of it), and a soft proof's gamut flag to 1e-4. A machine with no software adapter fails every test here, saying so: none is skipped.
//!
//! In WebAssembly these are left out: the tests run under node, which has no WebGPU, given nothing to import.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::OnceLock;

use rocketfactory_colour::Premultiplied;
use rocketfactory_colour::{DISPLAY_LUT_SIZE, DisplayLut, Profile, Transform, TransformOptions, WorkingSpace};
use rocketfactory_core::Rgba;
use rocketfactory_gpu::{Adapter, BlendCase, BlendPass, DisplayLutPass, Gpu, SHADERS, Texels, block_on};
use rocketfactory_raster::{BlendMode, F16_TOLERANCE};

/// The trial's tolerance between a table on the GPU and its oracle, in the canvas's encoding.
const TOLERANCE: f32 = 1e-5;
/// The gamut flag's: its nodes step from 0 to 1, a jump that magnifies the filter's own error in where between two
/// nodes a colour falls (llvmpipe: 1.1e-5 at most), and only which side of one half it falls on means anything.
const FLAG_TOLERANCE: f32 = 1e-4;

/// The software device, made once for every test.
fn gpu() -> &'static Gpu {
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    match GPU.get_or_init(|| block_on(Gpu::new(Adapter::Software)).map_err(|e| e.to_string())) {
        Ok(gpu) => gpu,
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn the_software_adapter_gives_a_device() {
    let gpu = gpu();
    assert!(gpu.software(), "{} is not a software adapter", gpu.adapter());
    eprintln!("adapter: {} (float32-filterable: {})", gpu.adapter(), gpu.float32_filterable());
}

#[test]
fn every_shader_on_the_list_compiles_on_the_device() {
    let gpu = gpu();
    let refused: Vec<String> =
        SHADERS.iter().filter_map(|s| block_on(gpu.load(s)).err().map(|e| e.to_string())).collect();
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

/// A shader's run against its oracle: what it found, or why it is not its oracle.
type Run = fn(&Gpu) -> Result<String, String>;

/// The run that holds the shader named `name` to its oracle.
fn run_for(name: &str) -> Option<(&'static str, Run)> {
    match name {
        // The table's lookup is a function; the sample pass is the entry point that runs it over a list of colours.
        "colour.display-lut" | "gpu.display-lut-sample" => Some(("the display table", display_tables)),
        "raster.blend" | "gpu.blend-sample" => Some(("the blend modes", blend_modes)),
        _ => None,
    }
}

#[test]
fn every_shader_on_the_list_runs_against_its_oracle() {
    let gpu = gpu();
    let mut runs: Vec<(&str, Run)> = Vec::new();
    for shader in SHADERS {
        let run = run_for(shader.name)
            .unwrap_or_else(|| panic!("nothing runs the shader {} against its oracle; add its run", shader.name));
        if !runs.iter().any(|(name, _)| *name == run.0) {
            runs.push(run);
        }
    }
    let mut failed = Vec::new();
    for (name, run) in runs {
        match run(gpu) {
            Ok(found) => eprintln!("{name}: {found}"),
            Err(why) => failed.push(format!("{name}: {why}")),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The display table and a soft proof's (whose fourth channel is the gamut flag), each with its texels as halves and
/// as floats, over the trial's colours.
fn display_tables(gpu: &Gpu) -> Result<String, String> {
    let working = Profile::working_linear_srgb();
    let options = TransformOptions::default();
    let colours = colours();
    let pass = block_on(DisplayLutPass::new(gpu)).map_err(|e| e.to_string())?;
    let proof = DisplayLut::soft_proof(&working, &Profile::synthetic_press(), options).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for (name, lut) in [("display-p3", DisplayLut::display_p3(&working, options)), ("soft proof", proof)] {
        let nodes: Vec<[f32; 4]> = lut.rgba32f().as_chunks::<4>().0.to_vec();
        let halves: Vec<[f32; 4]> = lut.rgba16f().as_chunks::<4>().0.iter().map(|t| t.map(decode_half)).collect();
        // The oracle's arithmetic, run here on nodes given to it, is the oracle's to the bit on the table's own nodes:
        // so on the nodes as a half texture holds them it is the oracle for that texture.
        for c in &colours {
            if sample_nodes(&nodes, lut.encoded_domain(), *c) != lut.sample(*c) {
                return Err(format!("{name}: the oracle's arithmetic here differs from DisplayLut::sample at {c:?}"));
            }
        }
        let mut flagged = 0;
        for texels in [Texels::Full, Texels::Half] {
            let shown = block_on(pass.sample(gpu, &lut, texels, &colours)).map_err(|e| e.to_string())?;
            let oracle = |c: [f32; 3]| match texels {
                Texels::Full => lut.sample(c),
                Texels::Half => sample_nodes(&halves, lut.encoded_domain(), c),
            };
            // The worst colour channel and the worst flag, each with where it is.
            let (mut worst, mut flag) = ((0.0f32, 0), (0.0f32, 0));
            for (i, (c, g)) in colours.iter().zip(&shown).enumerate() {
                let o = oracle(*c);
                let off = (0..3).map(|k| (g[k] - o[k]).abs()).fold(0.0, f32::max);
                if off > worst.0 || off.is_nan() {
                    worst = (off, i);
                }
                let off = (g[3] - o[3]).abs();
                if off > flag.0 || off.is_nan() {
                    flag = (off, i);
                }
            }
            for ((off, at), bound, what) in [(worst, TOLERANCE, "colour"), (flag, FLAG_TOLERANCE, "gamut flag")] {
                if off.is_nan() || off > bound {
                    let c = colours[at];
                    return Err(format!(
                        "{name} ({}): its {what} is {off:e} from the oracle at working {c:?}, beyond {bound:e}: the \
                         device shows {:?}, the oracle {:?}",
                        texels.name(),
                        shown[at],
                        oracle(c)
                    ));
                }
            }
            flagged = shown.iter().filter(|g| g[3] > 0.5).count();
            found.push(format!("{name} {}: colour within {:.2e}, flag within {:.2e}", texels.name(), worst.0, flag.0));
        }
        if name == "soft proof" && flagged == 0 {
            return Err("the soft proof flagged no colour out of the press's gamut on the device".to_string());
        }
    }
    Ok(format!("{} colours each; {}", colours.len(), found.join(", ")))
}

/// The lookup as `DisplayLut::sample` makes it, on the nodes given (red fastest): the shaper made odd, the colour
/// held to the box, trilinear with exact weights, and the colour held to 0 to 1.
fn sample_nodes(nodes: &[[f32; 4]], encoded: [[f32; 3]; 2], linear: [f32; 3]) -> [f32; 4] {
    let n = DISPLAY_LUT_SIZE;
    let last = (n - 1) as f32;
    let [lo, hi] = encoded;
    let (mut base, mut t) = ([0usize; 3], [0.0f32; 3]);
    for k in 0..3 {
        let x = linear[k];
        let shaped =
            if x < 0.0 { -rocketfactory_core::linear_to_srgb(-x) } else { rocketfactory_core::linear_to_srgb(x) };
        let position = (shaped.clamp(lo[k], hi[k]) - lo[k]) / (hi[k] - lo[k]) * last;
        base[k] = (position.floor() as usize).min(n - 2);
        t[k] = position - base[k] as f32;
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

fn decode_half(h: u16) -> f32 {
    let (e, m) = (i32::from((h >> 10) & 0x1f), f32::from(h & 0x3ff));
    let magnitude = if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
    if h & 0x8000 == 0 { magnitude } else { -magnitude }
}

/// `trials/display-gpu`'s colours, fewer of the first two: 50,000 of the working cube, 50,000 of the canvas's gamut
/// (beyond the cube), and its two images, `sweep` and `exposure` (480 by 240, both reaching beyond the cube).
fn colours() -> Vec<[f32; 3]> {
    let working = Profile::working_linear_srgb();
    let back = Transform::new(&Profile::display_p3_canvas(), &working, TransformOptions::default())
        .expect("the canvas to the working space");
    let mut gamut = vec![[0.0; 3]; 50_000];
    back.apply_rgb_f32(&cube_samples(50_000), &mut gamut).expect("the transform runs");
    let mut all = cube_samples(50_000);
    all.extend(gamut);
    all.extend(images());
    all
}

/// The trial's spread of colours: uniform, and every other one cubed for the shadows.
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

/// The trial's two images, as working (linear sRGB) colours: a Rec.2020 hue sweep, and exposure ramps of eight
/// colours over eight stops.
fn images() -> Vec<[f32; 3]> {
    const WIDTH: usize = 480;
    const HEIGHT: usize = 240;
    let to_working = WorkingSpace::Rec2020.conversion_to(WorkingSpace::LinearSrgb);
    let mut out = Vec::with_capacity(2 * WIDTH * HEIGHT);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let hue = 360.0 * x as f32 / WIDTH as f32;
            out.push(to_working.rgb(hsv(hue, y as f32 / (HEIGHT - 1) as f32, 0.85)));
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
    for y in 0..HEIGHT {
        let band = bands[y * bands.len() / HEIGHT];
        for x in 0..WIDTH {
            let stops = -4.0 + 8.0 * x as f32 / (WIDTH - 1) as f32;
            out.push(band.map(|c| c * stops.exp2()));
        }
    }
    out
}

/// The values each channel of the grid takes: the branch points of the modes (0, a quarter, a half, 1), points
/// between them, and values below 0 and above 1, which a 16-bit float layer holds.
const LEVELS: [f32; 7] = [-0.25, 0.0, 0.25, 0.5, 0.8, 1.0, 1.5];
/// The alphas: none, some and all, of the pixel and of what is below.
const ALPHAS: [f32; 3] = [0.0, 0.4, 1.0];

/// Every mode, over every pair of colours of the grid (7³ each) with each pair of alphas taken in turn, held to
/// `BlendMode::over` within `F16_TOLERANCE`.
fn blend_modes(gpu: &Gpu) -> Result<String, String> {
    let colours: Vec<[f32; 3]> =
        LEVELS.iter().flat_map(|&r| LEVELS.iter().flat_map(move |&g| LEVELS.iter().map(move |&b| [r, g, b]))).collect();
    let pass = block_on(BlendPass::new(gpu)).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    let mut overall = 0.0f32;
    for mode in BlendMode::ALL {
        let mut cases = Vec::with_capacity(colours.len() * colours.len());
        for (i, below) in colours.iter().enumerate() {
            for (j, pixel) in colours.iter().enumerate() {
                let (ab, a) = (ALPHAS[i % 3], ALPHAS[(i / 3 + j) % 3]);
                let strength = if (i + j) % 4 == 0 { 0.5 } else { 1.0 };
                cases.push(BlendCase {
                    below: [below[0] * ab, below[1] * ab, below[2] * ab, ab],
                    pixel: [pixel[0], pixel[1], pixel[2], a],
                    mode,
                    strength,
                });
            }
        }
        let shown = block_on(pass.blend(gpu, &cases)).map_err(|e| e.to_string())?;
        let mut worst = (0.0f32, 0);
        for (i, (case, got)) in cases.iter().zip(&shown).enumerate() {
            let [r, g, b, a] = case.below;
            let below = Premultiplied { r, g, b, a };
            let [r, g, b, a] = case.pixel;
            let want = mode.over(below, Rgba { r, g, b, a }, case.strength).to_array();
            let off = (0..4).map(|k| (got[k] - want[k]).abs()).fold(0.0, f32::max);
            if off > worst.0 || off.is_nan() {
                worst = (off, i);
            }
        }
        let (off, at) = worst;
        if off.is_nan() || off > F16_TOLERANCE {
            let case = cases[at];
            return Err(format!(
                "{}: {off:e} from the oracle, beyond {F16_TOLERANCE:e}, for {case:?}: the device gives {:?}",
                mode.name(),
                shown[at]
            ));
        }
        overall = overall.max(off);
        found.push(format!("{} {off:.1e}", mode.name()));
    }
    Ok(format!(
        "17 modes, {} cases each, all within {overall:.2e} of the oracle ({F16_TOLERANCE:e} allowed): {}",
        colours.len() * colours.len(),
        found.join(", ")
    ))
}
