//! Every shader on the list, loaded on the software device and run against its CPU oracle (card rocketfactory-31).
//!
//! The device is a software adapter's (Mesa's llvmpipe here), which filters with exact weights, so a shader's output
//! is held to its oracle at the tolerance the trial `display-gpu` found there: 1e-5 in the canvas's encoding (llvmpipe
//! came within 1.7e-6 of it), and a soft proof's gamut flag to 1e-4. The trial, as it was run:
//! <https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/display-gpu>. A machine with no software
//! adapter fails every test here, saying so: none is skipped.
//!
//! The same tests run in a browser, through wgpu's WebGPU backend (card rocketfactory-32): built for WebAssembly, each
//! is an async function exported to the page (`browser/mod.rs`), which `./check`'s browser step calls in headless
//! Chromium, on its software WebGPU (SwiftShader), and counts. There the software adapter is the browser's fallback
//! one, and the same bounds hold.

pub mod browser;

#[path = "brush/strokes.rs"]
pub mod brush;

#[path = "dropped/waits.rs"]
pub mod dropped;

use rocketfactory_colour::Premultiplied;
use rocketfactory_colour::{DISPLAY_LUT_SIZE, DisplayLut, Profile, Transform, TransformOptions, WorkingSpace};
use rocketfactory_core::Rect;
use rocketfactory_core::Rgba;
use rocketfactory_gpu::{
    BlendCase, BlendPass, CompositePass, DisplayLutPass, FeatherPass, FeatherTimes, Gpu, MOST_BYTES, SHADERS, Texels,
    bytes_held,
};
use rocketfactory_raster::{
    Adjustment, BlendMode, Combine, Curves, F16_TOLERANCE, Feather, Format, HueSaturation, LayerId, Levels,
    LevelsChannel, MaskDepth, MemoryDisk, Selection, Shape, Spill, Stack, TileSize, composite, plan,
};

/// The trial's tolerance between a table on the GPU and its oracle, in the canvas's encoding.
const TOLERANCE: f32 = 1e-5;
/// The gamut flag's: its nodes step from 0 to 1, a jump that magnifies the filter's own error in where between two
/// nodes a colour falls (llvmpipe: 1.1e-5 at most), and only which side of one half it falls on means anything.
const FLAG_TOLERANCE: f32 = 1e-4;

/// The software device, made once for every test.
#[cfg(not(target_arch = "wasm32"))]
async fn gpu() -> &'static Gpu {
    use std::sync::OnceLock;
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    let made = GPU.get_or_init(|| {
        rocketfactory_gpu::block_on(Gpu::new(rocketfactory_gpu::Adapter::Software)).map_err(|e| e.to_string())
    });
    match made {
        Ok(gpu) => gpu,
        Err(e) => panic!("{e}"),
    }
}

/// The browser's device: its software one, or in a trial its fastest. Each test runs in a page of its own, so each
/// makes it once.
#[cfg(target_arch = "wasm32")]
async fn gpu() -> &'static Gpu {
    match Gpu::new(browser::adapter()).await {
        Ok(gpu) => Box::leak(Box::new(gpu)),
        Err(e) => panic!("{e}"),
    }
}

/// Whether the bounds are held: always, but in a browser trial on a hardware adapter, which measures how far each
/// shader is from its oracle there and fails none (`Adapter::Fastest`'s documentation says why).
fn held() -> bool {
    #[cfg(target_arch = "wasm32")]
    return !browser::trial();
    #[cfg(not(target_arch = "wasm32"))]
    true
}

browser::tests! {
    /// The adapter asked for gives a device, and in the gate it is a software one.
    async fn the_software_adapter_gives_a_device() {
        let gpu = gpu().await;
        assert!(!held() || gpu.software(), "{} is not a software adapter", gpu.adapter());
        format!("adapter: {} (float32-filterable: {})", gpu.adapter(), gpu.float32_filterable())
    }

    /// Every shader on the list is compiled and validated by the device.
    async fn every_shader_on_the_list_compiles_on_the_device() {
        let gpu = gpu().await;
        let mut refused = Vec::new();
        for shader in SHADERS {
            if let Err(e) = gpu.load(shader).await {
                refused.push(e.to_string());
            }
        }
        assert!(refused.is_empty(), "{}", refused.join("\n"));
        format!("{} shaders compiled: {}", SHADERS.len(), SHADERS.iter().map(|s| s.name).collect::<Vec<_>>().join(", "))
    }

    /// Every shader on the list is run on the device and held to its CPU oracle.
    async fn every_shader_on_the_list_runs_against_its_oracle() {
        let gpu = gpu().await;
        let mut runs: Vec<&str> = Vec::new();
        for shader in SHADERS {
            let run = run_for(shader.name)
                .unwrap_or_else(|| panic!("nothing runs the shader {} against its oracle; add its run", shader.name));
            if !runs.contains(&run) {
                runs.push(run);
            }
        }
        let (mut found, mut failed) = (Vec::new(), Vec::new());
        for name in runs {
            match run(name, gpu).await {
                Ok(said) => found.push(format!("{name}: {said}")),
                Err(why) => failed.push(format!("{name}: {why}")),
            }
        }
        assert!(failed.is_empty(), "{}", failed.join("\n"));
        found.join("\n")
    }
}

/// A trial's timing of the display table's pass alone (card rocketfactory-32), for the page to time with its own
/// clock, since WebAssembly here has none: `rf_time_prepare()` makes the device, the pass, both tables and the
/// colours, and each `rf_time_pass()` then runs the four lookups the oracle test runs (two tables, each with its
/// texels as floats and as halves), each with its upload, dispatch and readback. The gate never calls them.
#[cfg(target_arch = "wasm32")]
pub mod timing {
    use std::cell::RefCell;

    use rocketfactory_colour::{DisplayLut, Profile, TransformOptions};
    use rocketfactory_gpu::{DisplayLutPass, Gpu, Texels};
    use wasm_bindgen::prelude::wasm_bindgen;

    /// What `rf_time_prepare` made.
    struct Prepared {
        gpu: &'static Gpu,
        pass: DisplayLutPass,
        tables: Vec<DisplayLut>,
        colours: Vec<[f32; 3]>,
    }

    thread_local! {
        static PREPARED: RefCell<Option<&'static Prepared>> = const { RefCell::new(None) };
    }

    /// Makes what the pass is timed on; says the adapter and how many colours.
    #[wasm_bindgen]
    pub async fn rf_time_prepare() -> String {
        crate::browser::began();
        let gpu = super::gpu().await;
        let working = Profile::working_linear_srgb();
        let options = TransformOptions::default();
        let proof = DisplayLut::soft_proof(&working, &Profile::synthetic_press(), options).expect("the soft proof");
        let pass = DisplayLutPass::new(gpu).await.expect("the pass");
        let prepared: &'static Prepared = Box::leak(Box::new(Prepared {
            gpu,
            pass,
            tables: vec![DisplayLut::display_p3(&working, options), proof],
            colours: super::colours(),
        }));
        PREPARED.with(|p| *p.borrow_mut() = Some(prepared));
        format!("{} colours on {}", prepared.colours.len(), gpu.adapter())
    }

    /// The four lookups, once each.
    #[wasm_bindgen]
    pub async fn rf_time_pass() {
        let prepared = PREPARED.with(|p| *p.borrow()).expect("rf_time_prepare first");
        for lut in &prepared.tables {
            for texels in [Texels::Full, Texels::Half] {
                prepared.pass.sample(prepared.gpu, lut, texels, &prepared.colours).await.expect("the lookup");
            }
        }
    }
}

/// The run that holds the shader named `name` to its oracle, by the run's name.
fn run_for(name: &str) -> Option<&'static str> {
    match name {
        // The table's lookup is a function; the sample pass is the entry point that runs it over a list of colours.
        "colour.display-lut" | "gpu.display-lut-sample" => Some("the display table"),
        "raster.blend" | "gpu.blend-sample" => Some("the blend modes"),
        "raster.adjust" | "gpu.composite" => Some("the composite"),
        // The viewer's passes are held to the raster crate's view oracle by the tests in tests/viewer.rs.
        "gpu.view" => Some("the viewer (tests/viewer.rs)"),
        "paint.dab" | "gpu.paint" => Some("the brush's dabs"),
        "gpu.feather" => Some("the feather (its own test)"),
        _ => None,
    }
}

/// The run named `name`: what it found, or why it is not its oracle.
async fn run(name: &str, gpu: &Gpu) -> Result<String, String> {
    match name {
        "the display table" => display_tables(gpu).await,
        "the blend modes" => blend_modes(gpu).await,
        "the composite" => composites(gpu).await,
        "the viewer (tests/viewer.rs)" => Ok("held by tests/viewer.rs".to_owned()),
        "the brush's dabs" => brush::strokes(gpu).await,
        // A test of its own, below, since it takes as long in a browser as every other run together.
        "the feather (its own test)" => {
            Ok("held by the_feather_on_the_software_device_is_the_cpus_to_the_word".to_owned())
        }
        _ => Err(format!("no run is named {name}")),
    }
}

/// The display table and a soft proof's (whose fourth channel is the gamut flag), each with its texels as halves and
/// as floats, over the trial's colours.
async fn display_tables(gpu: &Gpu) -> Result<String, String> {
    let working = Profile::working_linear_srgb();
    let options = TransformOptions::default();
    let colours = colours();
    let pass = DisplayLutPass::new(gpu).await.map_err(|e| e.to_string())?;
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
            let shown = pass.sample(gpu, &lut, texels, &colours).await.map_err(|e| e.to_string())?;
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
                if held() && (off.is_nan() || off > bound) {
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

/// The trial `display-gpu`'s colours, fewer of the first two: 50,000 of the working cube, 50,000 of the canvas's gamut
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
async fn blend_modes(gpu: &Gpu) -> Result<String, String> {
    let colours: Vec<[f32; 3]> =
        LEVELS.iter().flat_map(|&r| LEVELS.iter().flat_map(move |&g| LEVELS.iter().map(move |&b| [r, g, b]))).collect();
    let pass = BlendPass::new(gpu).await.map_err(|e| e.to_string())?;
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
        let shown = pass.blend(gpu, &cases).await.map_err(|e| e.to_string())?;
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

/// How far the composite on the software device may be from the CPU. llvmpipe computes in IEEE single precision as
/// the CPU does, and came within 0 of it for blending alone; levels' `exp2` and `log2` are its own, and came within
/// 5e-7 (raster 4). Set at eight times that, and still far below F16, so a fault of a part in a thousand is seen.
const SOFTWARE_TOLERANCE: f32 = 4e-6;

browser::tests! {
    /// A composite past its bytes is refused before anything is created.
    async fn a_composite_past_its_bytes_is_refused_before_anything_is_created() {
        let gpu = gpu().await;
        let mut pass = CompositePass::new(gpu).await.expect("the pass");
        let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, rocketfactory_colour::WorkingSpace::LinearSrgb);
        // Seven isolated groups, one in another, each with a layer: eight buffers at once, 128 bytes a pixel on the device.
        let mut parent = None;
        for _ in 0..7 {
            let group = stack.insert_group(parent, 0, "group").expect("inserted");
            stack.set_pass_through(group, false).expect("set");
            let id = stack.insert_layer(Some(group), 0, "layer").expect("inserted");
            let grey = rocketfactory_core::Rgba { r: 0.5, g: 0.5, b: 0.5, a: 0.5 };
            stack.fill_region(id, Rect::new(0, 0, 8, 8), grey).expect("filled");
            parent = Some(group);
        }
        let plan = plan(&stack, Rect::new(0, 0, 2000, 4000)).expect("within the CPU's bound: 132 bytes a pixel");
        assert_eq!(plan.buffers(), 8);
        assert!(bytes_held(&plan) > MOST_BYTES, "{}", bytes_held(&plan));
        let refused = pass.run(gpu, &plan).await.expect_err("past the bytes");
        assert_eq!(refused.code(), "too_large", "{refused}");
        // Within the bytes, but past what one binding takes on a device that binds 128 MiB at most.
        let wide = plan_of(&stack, Rect::new(0, 0, 1000, 1500));
        assert!(bytes_held(&wide) <= MOST_BYTES);
        let binds = gpu.limits().max_storage_buffer_binding_size;
        match pass.run(gpu, &wide).await {
            Ok(pixels) => assert!(8 * 16 * 1_500_000 <= binds && pixels.len() == 1_500_000),
            Err(refused) => assert!(8 * 16 * 1_500_000 > binds && refused.code() == "too_large", "{refused}"),
        }
        // A smaller region of the same stack runs.
        let small = plan_of(&stack, Rect::new(0, 0, 64, 64));
        assert!(bytes_held(&small) <= MOST_BYTES);
        assert_eq!(pass.run(gpu, &small).await.expect("within").len(), 64 * 64);
        String::new()
    }

    /// A composite keeping few tiles works in parts and dispatches and comes to the same pixels.
    async fn a_composite_keeping_few_tiles_works_in_parts_and_dispatches_and_comes_to_the_same_pixels() {
        let gpu = gpu().await;
        // One chunk of 256 pixels square as halves: 64 chunks of these documents' 32-pixel tiles, and 64 of their masks.
        let mut pass = CompositePass::keeping(gpu, 512 << 10).await.expect("the pass");
        // 12 by 11 chunks: three parts of at most 64 chunks each. The documents read few chunks of each part; the wide
        // one reads up to 35 of a part for every layer and mask, so a part takes a dispatch for every few layers, each
        // submitted before the chunks of the next are sent.
        let rect = Rect::new(-40, -40, 300, 260);
        for (i, stack) in [document(0), document(1), wide()].iter().enumerate() {
            let before = pass.counts();
            let shown = pass.run(gpu, &plan_of(stack, rect)).await.expect("composited");
            held_to_the_cpu(stack, rect, &shown);
            let counts = pass.counts();
            assert!(counts.dispatches - before.dispatches >= 3, "{counts:?}");
            if i == 2 {
                assert!(counts.submits - before.submits >= 5, "{counts:?}");
            }
        }
        String::new()
    }

    /// A tile written between composites is sent again and the rest are found kept.
    async fn a_tile_written_between_composites_is_sent_again_and_the_rest_are_found_kept() {
        let gpu = gpu().await;
        let mut pass = CompositePass::new(gpu).await.expect("the pass");
        let mut stack = document(4);
        let rect = Rect::new(-20, -12, 76, 68);
        let first = pass.run(gpu, &plan_of(&stack, rect)).await.expect("composited");
        held_to_the_cpu(&stack, rect, &first);
        let sent = pass.counts().sent;
        assert!(sent > 0);
        // The same again sends nothing.
        pass.run(gpu, &plan_of(&stack, rect)).await.expect("composited");
        assert_eq!(pass.counts().sent, sent);
        // A stroke on the background, the only holder of its tiles, writes one tile in place: it moves, and only it is
        // sent again.
        let background = stack.entries()[0].id();
        let red = Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };
        stack.write(background, Rect::new(3, 3, 9, 9), &[red; 36]).expect("painted");
        let again = pass.run(gpu, &plan_of(&stack, rect)).await.expect("composited");
        held_to_the_cpu(&stack, rect, &again);
        assert_eq!(pass.counts().sent, sent + 1, "{:?}", pass.counts());
        assert_ne!(first, again);
        String::new()
    }

    /// The same plan run again with more chunks than are kept finds some sends the rest and comes to the same pixels.
    async fn the_same_plan_run_again_with_more_chunks_than_are_kept_finds_some_sends_the_rest_and_comes_to_the_same_pixels() {
        let gpu = gpu().await;
        // 64 chunks of 32-pixel tiles kept, and 64 of masks. Two layers, one over 50 chunks and one over 20 inside it,
        // painted (their tiles kept) or filled and masked (their masks kept). The first run sends all 70, the second
        // finds 44 of the first layer's and 14 of the second's: the second layer's 14 found and 6 sent are 20 slots
        // where 14 are free beside the first's 50, so it waits for the first to be submitted. Raster 6 at first counted
        // only the 6 to send, and found no room for them.
        let area = Rect::new(0, 0, 320, 160);
        let inner = Rect::new(32, 0, 192, 128);
        for masked in [false, true] {
            let mut pass = CompositePass::keeping(gpu, 512 << 10).await.expect("the pass");
            let mut stack =
                Stack::new(Format::F16, TileSize::new(32).expect("32"), rocketfactory_colour::WorkingSpace::LinearSrgb);
            let mut state = 71u64;
            let mut next = move || {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                (state >> 40) as f32 / (1u64 << 24) as f32
            };
            for (i, rect) in [area, inner].into_iter().enumerate() {
                let id = stack.insert(i, "layer").expect("inserted");
                if masked {
                    stack.fill_region(id, rect, Rgba { r: 0.2, g: 0.5, b: 0.9, a: 0.8 }).expect("filled");
                    stack.add_mask(id, MaskDepth::U8, true).expect("a mask");
                    let values: Vec<f32> = (0..rect.area()).map(|_| next()).collect();
                    stack.write_mask(id, rect, &values).expect("masked");
                } else {
                    let pixels: Vec<Rgba> =
                        (0..rect.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: next() }).collect();
                    stack.write(id, rect, &pixels).expect("painted");
                }
            }
            for run in 0..3 {
                let shown = pass.run(gpu, &plan_of(&stack, area)).await.expect("composited");
                held_to_the_cpu(&stack, area, &shown);
                let counts = pass.counts();
                assert!(run == 0 || counts.found > 0, "masked {masked}, run {run}: {counts:?}");
            }
        }
        String::new()
    }

    /// A stack's tiles spilled to a disk and read back: each is sent to the device once, and the composite run again
    /// finds it kept there with nothing read from the disk.
    async fn a_spilled_tile_is_known_by_its_cell_so_it_is_sent_once_and_found_kept_with_nothing_read_from_the_disk() {
        let gpu = gpu().await;
        // Eight 32-pixel tiles kept in memory, of the 147 three layers of noise over 224 square hold: the rest spilled.
        let spill = Spill::new(MemoryDisk::default(), 8 * 32 * 32 * 8);
        let mut stack =
            Stack::new(Format::F16, TileSize::new(32).expect("32"), rocketfactory_colour::WorkingSpace::LinearSrgb)
                .with_spill(std::sync::Arc::clone(&spill));
        let mut state = 11u64;
        let mut next = move || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        let area = Rect::new(0, 0, 224, 224);
        for i in 0..3 {
            let id = stack.insert(i, "layer").expect("inserted");
            let pixels: Vec<Rgba> = (0..area.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: next() }).collect();
            stack.write(id, area, &pixels).expect("written");
        }
        assert!(spill.counts().spilled > 100, "{:?}", spill.counts());
        let mut pass = CompositePass::new(gpu).await.expect("the pass");
        let rect = Rect::new(0, 0, 224, 224);
        let before = spill.counts().read;
        let first = pass.run(gpu, &plan_of(&stack, rect)).await.expect("composited");
        let (sent, read) = (pass.counts().sent, spill.counts().read);
        assert!(read > before, "the spilled tiles were read back to be sent");
        // Again: every chunk is kept on the device under its cell, so none is sent and nothing is read from the disk,
        // though the tiles read back for the first run have been spilled again since. (The CPU's oracle, after, reads
        // every tile, so it is asked last.)
        let again = pass.run(gpu, &plan_of(&stack, rect)).await.expect("composited");
        assert_eq!(pass.counts().sent, sent, "a tile spilled and read back is sent no second time");
        assert_eq!(spill.counts().read, read, "finding a tile kept on the device reads nothing from the disk");
        held_to_the_cpu(&stack, rect, &first);
        held_to_the_cpu(&stack, rect, &again);
        String::new()
    }
}

/// The pixels of `shown` held to the CPU's composite of `stack` over `rect`, within the software device's tolerance.
fn held_to_the_cpu(stack: &Stack, rect: Rect, shown: &[[f32; 4]]) -> f32 {
    let cpu = composite(stack, rect).expect("composited");
    assert_eq!(cpu.len(), shown.len());
    let mut worst = 0.0f32;
    for (i, (c, g)) in cpu.iter().zip(shown).enumerate() {
        let c = c.to_array();
        let off = (0..4).map(|k| (g[k] - c[k]).abs()).fold(0.0, f32::max);
        assert!(off <= SOFTWARE_TOLERANCE, "pixel {i} is {off:e} from the CPU: the device {g:?}, the CPU {c:?}");
        worst = worst.max(off);
    }
    worst
}

/// Eight layers of noise over 224 pixels square, in 32-pixel tiles, every other one masked.
fn wide() -> Stack {
    let mut stack =
        Stack::new(Format::F16, TileSize::new(32).expect("32"), rocketfactory_colour::WorkingSpace::LinearSrgb);
    let mut state = 7u64;
    let mut next = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    };
    let area = Rect::new(0, 0, 224, 224);
    for i in 0..8 {
        let id = stack.insert(i, "layer").expect("inserted");
        let pixels: Vec<Rgba> = (0..area.area()).map(|_| Rgba { r: next(), g: next(), b: next(), a: next() }).collect();
        stack.write(id, area, &pixels).expect("painted");
        stack.set_blend(id, BlendMode::ALL[i * 2]).expect("set");
        if i % 2 == 1 {
            stack.add_mask(id, MaskDepth::U16, true).expect("a mask");
            let values: Vec<f32> = (0..area.area()).map(|_| next()).collect();
            stack.write_mask(id, area, &values).expect("masked");
        }
    }
    stack
}

fn plan_of(stack: &Stack, rect: Rect) -> rocketfactory_raster::Plan<'_> {
    plan(stack, rect).expect("a plan")
}

/// Documents with everything raster 3 composites: nested groups pass-through and isolated, with opacity and masks
/// of both depths; layers with masks; clipping sets; every blend mode, on layers, clipped layers and groups; colours
/// beyond 0 to 1. Each composited on the device by its plan and held to the CPU's run of the same plan within
/// `F16_TOLERANCE`.
async fn composites(gpu: &Gpu) -> Result<String, String> {
    let mut pass = CompositePass::new(gpu).await.map_err(|e| e.to_string())?;
    let rect = Rect::new(-20, -12, 76, 68);
    let mut worst = 0.0f32;
    let mut ops = 0;
    let mut kinds = std::collections::BTreeSet::new();
    for seed in 0..6u64 {
        let stack = document(seed);
        let plan = plan(&stack, rect).map_err(|e| e.to_string())?;
        ops += plan.ops().len();
        kinds.extend(plan.ops().iter().map(|op| format!("{op:?}").split([' ', '{']).next().unwrap_or("").to_owned()));
        let cpu = composite(&stack, rect).map_err(|e| e.to_string())?;
        let shown = pass.run(gpu, &plan).await.map_err(|e| e.to_string())?;
        for (i, (c, g)) in cpu.iter().zip(&shown).enumerate() {
            let c = c.to_array();
            let off = (0..4).map(|k| (g[k] - c[k]).abs()).fold(0.0, f32::max);
            if off.is_nan() || off > F16_TOLERANCE {
                return Err(format!(
                    "document {seed}: pixel {i} is {off:e} from the oracle: the device {g:?}, the CPU {c:?}"
                ));
            }
            worst = worst.max(off);
        }
    }
    // On the software device, which rounds as the CPU does, a far tighter bound holds than F16's, so a fault of less
    // than F16 (a mix off by a part in a thousand) is still seen here.
    if gpu.software() && worst > SOFTWARE_TOLERANCE {
        return Err(format!("the software device is {worst:e} from the CPU, beyond {SOFTWARE_TOLERANCE:e}"));
    }
    let every = ["Adjust", "Atop", "Clear", "Copy", "Mix", "Over", "OverBuffer"];
    if !every.iter().all(|kind| kinds.contains(*kind)) {
        return Err(format!("the documents ran only {kinds:?} of the operations {every:?}"));
    }
    Ok(format!(
        "6 documents, {ops} operations of every kind, {} pixels each, within {worst:.2e} of the CPU",
        rect.area()
    ))
}

/// A document of `seed`: the same on every run.
fn document(seed: u64) -> Stack {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1);
    let mut next = move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 40) as f32 / (1u64 << 24) as f32
    };
    let mut stack =
        Stack::new(Format::F16, TileSize::new(32).expect("32"), rocketfactory_colour::WorkingSpace::LinearSrgb);
    let mut modes = BlendMode::ALL.into_iter().cycle().skip(seed as usize * 3);
    let paint = |stack: &mut Stack, id: LayerId, next: &mut dyn FnMut() -> f32| {
        let (x, y) = ((next() * 40.0) as i32 - 16, (next() * 40.0) as i32 - 8);
        let rect = Rect::at((x, y), 24 + (next() * 40.0) as u32, 24 + (next() * 40.0) as u32);
        let pixels: Vec<_> = (0..rect.area())
            .map(|_| rocketfactory_core::Rgba { r: next() * 1.3 - 0.1, g: next(), b: next(), a: next() })
            .collect();
        stack.write(id, rect, &pixels).expect("painted");
    };
    let background = stack.insert(0, "background").expect("inserted");
    paint(&mut stack, background, &mut next);
    let outer = stack.insert_group(None, 1, "outer").expect("inserted");
    let inner = stack.insert_group(Some(outer), 0, "inner").expect("inserted");
    stack.set_pass_through(inner, seed.is_multiple_of(2)).expect("set");
    stack.set_pass_through(outer, seed.is_multiple_of(3)).expect("set");
    for (parent, count) in [(Some(inner), 3), (Some(outer), 3), (None, 2)] {
        for i in 0..count {
            let place = match parent {
                Some(group) => stack.group(group).expect("a group").children().len(),
                None => stack.entries().len(),
            };
            let id = stack.insert_layer(parent, place, "layer").expect("inserted");
            paint(&mut stack, id, &mut next);
            stack.set_blend(id, modes.next().expect("cycles")).expect("set");
            stack.set_opacity(id, 0.4 + 0.6 * next()).expect("set");
            stack.set_fill(id, 0.5 + 0.5 * next()).expect("set");
            if i > 0 && next() < 0.5 {
                stack.set_clipped(id, true).expect("clipped");
            }
            if next() < 0.4 {
                let depth = if next() < 0.5 { MaskDepth::U8 } else { MaskDepth::U16 };
                stack.add_mask(id, depth, true).expect("a mask");
                let values: Vec<f32> = (0..40 * 40).map(|_| next()).collect();
                stack.write_mask(id, Rect::at((0, 0), 40, 40), &values).expect("masked");
            }
        }
    }
    // An adjustment layer of each kind: levels in the inner group, curves clipped to the outer group's last layer,
    // hue and saturation over everything; some masked.
    let levels = Adjustment::Levels(Levels {
        master: LevelsChannel {
            input_black: 0.1,
            input_white: 0.9,
            gamma: 0.7 + next(),
            output_black: 0.05,
            output_white: 0.95,
        },
        green: LevelsChannel { gamma: 1.6, ..LevelsChannel::IDENTITY },
        ..Levels::IDENTITY
    });
    let curve: Vec<(f32, f32)> = (0..=(4 + seed as usize)).map(|i| (i as f32 / (4 + seed) as f32, next())).collect();
    let curves = Adjustment::Curves(Curves {
        master: vec![(0.0, 0.1), (0.4, 0.6), (1.0, 0.9)],
        red: curve,
        ..Curves::identity()
    });
    let hue = Adjustment::HueSaturation(HueSaturation {
        hue: 90.0 - 60.0 * next(),
        saturation: next() - 0.5,
        lightness: 0.4 * next() - 0.2,
    });
    let places = [
        (Some(inner), stack.group(inner).expect("a group").children().len(), levels, false),
        (Some(outer), stack.group(outer).expect("a group").children().len(), curves, true),
        (None, stack.entries().len(), hue, false),
    ];
    for (parent, place, adjustment, clipped) in places {
        let id = stack.insert_adjustment(parent, place, "adjust", adjustment).expect("inserted");
        stack.set_clipped(id, clipped).expect("set");
        stack.set_opacity(id, 0.5 + 0.5 * next()).expect("set");
        stack.set_blend(id, modes.next().expect("cycles")).expect("set");
        if next() < 0.5 {
            stack.add_mask(id, MaskDepth::U16, true).expect("a mask");
            stack.fill_mask(id, Rect::new(-4, -4, 30, 50), next()).expect("masked");
        }
    }
    for group in [inner, outer] {
        stack.set_opacity(group, 0.5 + 0.5 * next()).expect("set");
        stack.set_blend(group, modes.next().expect("cycles")).expect("set");
        let depth = if seed.is_multiple_of(2) { MaskDepth::U8 } else { MaskDepth::U16 };
        stack.add_mask(group, depth, seed % 4 != 1).expect("a mask");
        stack.fill_mask(group, Rect::new(10, 10, 50, 40), 0.3 + 0.7 * next()).expect("masked");
    }
    stack
}

/// A soft selection over several tiles of `side`: a star lassoed, a hard rectangle added and a wedge cut out, so its
/// words take many values and its tiles many kinds.
fn soft_selection(side: u32) -> Selection {
    let mut s =
        Selection::new(MaskDepth::U16, TileSize::new(side).expect("a size"), rocketfactory_core::Limits::DEFAULT);
    let points: Vec<(f64, f64)> = (0..23)
        .map(|i| {
            let angle = std::f64::consts::TAU * f64::from(i) / 23.0;
            let r = if i % 2 == 0 { 70.0 } else { 34.5 };
            (90.3 + r * angle.cos(), 80.7 + r * angle.sin())
        })
        .collect();
    s.select(&Shape::Polygon { points, anti_alias: true }, Combine::Replace).expect("selected");
    s.select(&Shape::Rectangle(Rect::new(140, 10, 200, 40)), Combine::Add).expect("added");
    let wedge = vec![(60.0, 60.0), (120.25, 75.5), (70.0, 130.0)];
    s.select(&Shape::Polygon { points: wedge, anti_alias: false }, Combine::Subtract).expect("cut");
    s
}

/// Every tile of a feather made on the device against the CPU's [`Feather::blur`]: the most any word differs.
async fn feather_difference(gpu: &Gpu, selection: &Selection, radius: f32) -> Result<(i32, usize), String> {
    let feather = selection.plan_feather(radius).map_err(|e| e.to_string())?.ok_or("nothing to feather")?;
    let mut pass = FeatherPass::new(gpu).await.map_err(|e| e.to_string())?;
    let made = pass.run(gpu, &feather).await.map_err(|e| e.to_string())?;
    let most = apart(&feather, &made);
    // Put in place, the device's tiles are the CPU's feather within the same word.
    let (mut on_device, mut on_cpu) = (selection.clone(), selection.clone());
    on_device.apply_feather(&feather, made).map_err(|e| e.to_string())?;
    on_cpu.feather(radius).map_err(|e| e.to_string())?;
    let region = Rect::new(-260, -260, 520, 520);
    let (a, b) = (on_device.read(region).map_err(|e| e.to_string())?, on_cpu.read(region).map_err(|e| e.to_string())?);
    let step = 1.0 / f32::from(u16::MAX);
    if a.iter().zip(&b).any(|(x, y)| (x - y).abs() > most as f32 * step + step / 2.0) {
        return Err(format!(
            "radius {radius}: put in place, the device's feather is not the CPU's within {most} words"
        ));
    }
    Ok((most, feather.tiles()))
}

/// The most any word of the tiles made differs from the CPU's [`Feather::blur`].
fn apart(feather: &Feather, made: &[Vec<u16>]) -> i32 {
    assert_eq!(made.len(), feather.tiles(), "a tile made for each the feather lists");
    let mut most = 0;
    for (i, tile) in made.iter().enumerate() {
        for (a, b) in tile.iter().zip(&feather.blur(i)) {
            most = most.max((i32::from(*a) - i32::from(*b)).abs());
        }
    }
    most
}

/// The words a feather on llvmpipe may be from the CPU's: none, since it sums as the CPU does. Held to none, a fault
/// that moves a word by one (a rounding of +0.49 for +0.5) is refused, as one planted was. A hardware device may fuse
/// a sum's multiply and add, and round it otherwise (the RTX 4070 Ti was one word from the CPU's).
const LLVMPIPE_FEATHER_WORDS: i32 = 0;
/// The same on SwiftShader, the browser's software device: none either, measured there at every radius below.
const SWIFTSHADER_FEATHER_WORDS: i32 = 0;
/// The bound where these tests run: natively llvmpipe's, in the browser SwiftShader's.
const FEATHER_WORDS: i32 =
    if cfg!(target_arch = "wasm32") { SWIFTSHADER_FEATHER_WORDS } else { LLVMPIPE_FEATHER_WORDS };

/// How far the tiles made are from the CPU's, at most [`FEATHER_WORDS`] wherever the bounds are held ([`held`]).
fn feather_held(gpu: &Gpu, feather: &Feather, made: &[Vec<u16>], what: &str) -> i32 {
    let most = apart(feather, made);
    assert!(
        !held() || most <= FEATHER_WORDS,
        "{what}: a word {most} from the CPU's, past {FEATHER_WORDS} on {}",
        gpu.adapter()
    );
    most
}

/// The feather's run: radii from a pixel to 250, over tiles of 32 and 64.
async fn feathers(gpu: &Gpu) -> Result<String, String> {
    let mut said = Vec::new();
    for (radius, side) in [(1.0, 32), (5.3, 32), (12.0, 64), (40.0, 32), (250.0, 64)] {
        let (most, tiles) = feather_difference(gpu, &soft_selection(side), radius).await?;
        if held() && most > FEATHER_WORDS {
            return Err(format!(
                "radius {radius} on tiles of {side}: a word {most} from the CPU's, past {FEATHER_WORDS} on {}",
                gpu.adapter()
            ));
        }
        said.push(format!("{radius} px: {tiles} tiles, within {most}"));
    }
    Ok(said.join("; "))
}

/// A feather planned from `selection`, made on the device by `pass`, with how it went.
async fn feather_on(
    gpu: &Gpu,
    pass: &mut FeatherPass,
    selection: &Selection,
    radius: f32,
) -> (Feather, Vec<Vec<u16>>, FeatherTimes) {
    let feather = selection.plan_feather(radius).expect("laid out").expect("a radius past half a pixel");
    let (made, times) = pass.run_timed(gpu, &feather).await.unwrap_or_else(|e| panic!("{e}"));
    (feather, made, times)
}

browser::tests! {
    /// The feather on the software device is the CPU's, to the word on llvmpipe, within SwiftShader's bound on it.
    async fn the_feather_on_the_software_device_is_the_cpus_to_the_word() {
        let gpu = gpu().await;
        let said = feathers(gpu).await.unwrap_or_else(|why| panic!("{why}"));
        format!("feather on {}: {said}", gpu.adapter())
    }

    /// A selection feathered again sends no tile, and one changed sends only what changed.
    async fn a_selection_feathered_again_sends_no_tile_and_a_changed_one_sends_only_what_changed() {
        let gpu = gpu().await;
        let mut pass = FeatherPass::new(gpu).await.expect("the pass");
        let selection = soft_selection(32);
        let (feather, made, first) = feather_on(gpu, &mut pass, &selection, 12.0).await;
        let mut most = feather_held(gpu, &feather, &made, "first");
        assert!(first.tiles_sent > 0 && first.tiles_kept == 0, "{first:?}");
        assert!(pass.kept_bytes() >= first.tiles_sent as u64 * 32 * 32 * 2);
        // Where the device has timestamps, the passes' own time comes back with the rest.
        assert_eq!(first.passes_on_device.is_some(), gpu.timestamps(), "{first:?}");

        // Again, and at another radius: every tile it reads is on the device already.
        for radius in [12.0, 5.3] {
            let (feather, made, again) = feather_on(gpu, &mut pass, &selection, radius).await;
            most = most.max(feather_held(gpu, &feather, &made, &format!("again at radius {radius}")));
            assert_eq!(again.tiles_sent, 0, "radius {radius}: {again:?}");
            assert!(again.tiles_kept > 0, "{again:?}");
        }

        // A rectangle added within one tile: that tile is new pixels, sent; no other is.
        let mut changed = selection.clone();
        changed.select(&Shape::Rectangle(Rect::new(70, 70, 74, 74)), Combine::Add).expect("added");
        let (feather, made, after) = feather_on(gpu, &mut pass, &changed, 12.0).await;
        most = most.max(feather_held(gpu, &feather, &made, "with one tile changed"));
        assert_eq!(after.tiles_sent, 1, "{after:?}");

        // Forgotten, every tile is sent again.
        pass.forget();
        assert_eq!(pass.kept_bytes(), 0);
        let (_, _, forgotten) = feather_on(gpu, &mut pass, &changed, 12.0).await;
        assert_eq!(forgotten.tiles_sent, first.tiles_sent, "{forgotten:?}");
        format!("within {most} words of the CPU's; the first call's passes on the device: {:?} s", first.passes_on_device)
    }

    /// With few tiles kept the feather runs in groups, and is still the CPU's.
    async fn with_few_tiles_kept_the_feather_runs_in_groups_and_is_still_the_cpus() {
        let gpu = gpu().await;
        let mut pass = FeatherPass::new(gpu).await.expect("the pass");
        let selection = soft_selection(32);
        let (_, _, whole) = feather_on(gpu, &mut pass, &selection, 12.0).await;
        assert_eq!(whole.groups, 1, "{whole:?}");
        // At 12 pixels a made tile reads one tile each way of 32: 9 tiles at most, of the selection's 25.
        pass.keep_at_most(9);
        let (feather, made, grouped) = feather_on(gpu, &mut pass, &selection, 12.0).await;
        let most = feather_held(gpu, &feather, &made, "in groups");
        assert!(grouped.groups > 1, "{grouped:?}");
        assert!(grouped.tiles_sent > whole.tiles_sent, "the tiles let go are sent again: {grouped:?}");

        pass.keep_at_most(8);
        let refused = pass.run(gpu, &feather).await.expect_err("too few kept");
        assert_eq!(refused.code(), "too_large", "{refused}");
        assert!(refused.to_string().contains("9 tiles"), "{refused}");
        format!("{} groups, within {most} words of the CPU's", grouped.groups)
    }
}
