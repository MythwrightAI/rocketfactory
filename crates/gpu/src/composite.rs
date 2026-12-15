//! A stack's composite on the device: the raster crate's [`Plan`] run there, each operation one compute dispatch of
//! the same arithmetic in WGSL, so that what the GPU composites (groups, masks, clipping and every blend mode) is
//! read back and held to the CPU's run of the same plan (card rocketfactory-35).

use rocketfactory_raster::{Adjustment, BlendMode, Curves, Op, Plan, Spline};
use wgpu::util::DeviceExt as _;

use crate::device::{Gpu, GpuError};
use crate::display::le_bytes;
use crate::shaders::shader;

/// One operation of a plan, on a buffer from a source or a buffer and a mask.
pub const COMPOSITE_WGSL: &str = r"
// rocketfactory shader: gpu.composite
struct Step { kind: u32, mode: u32, strength: f32, masked: u32 }

@group(0) @binding(0) var<uniform> step: Step;
@group(0) @binding(1) var<storage, read_write> dst: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> src: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> mask: array<f32>;
@group(0) @binding(4) var<storage, read> params: array<f32>;

fn levels_at(x: f32, o: u32) -> f32 {
    return rocketfactory_levels(x, params[o], params[o + 1u], params[o + 2u], params[o + 3u], params[o + 4u]);
}

fn curve_at(x: f32, o: u32) -> f32 {
    let n = u32(params[o]);
    let xs = o + 1u;
    let ys = o + 17u;
    let ms = o + 33u;
    if x <= params[xs] {
        return params[ys];
    }
    if x >= params[xs + n - 1u] {
        return params[ys + n - 1u];
    }
    var i = 0u;
    loop {
        if i + 1u < n - 1u && x >= params[xs + i + 1u] {
            i = i + 1u;
        } else {
            break;
        }
    }
    return rocketfactory_hermite(x, params[xs + i], params[xs + i + 1u], params[ys + i], params[ys + i + 1u],
        params[ms + i], params[ms + i + 1u]);
}

fn adjusted(c: vec3<f32>) -> vec3<f32> {
    let code = u32(params[0]);
    if code == 0u {
        return vec3<f32>(levels_at(levels_at(c.r, 6u), 1u), levels_at(levels_at(c.g, 11u), 1u),
            levels_at(levels_at(c.b, 16u), 1u));
    }
    if code == 1u {
        return vec3<f32>(curve_at(curve_at(c.r, 50u), 1u), curve_at(curve_at(c.g, 99u), 1u),
            curve_at(curve_at(c.b, 148u), 1u));
    }
    return rocketfactory_hue_saturation(c, params[1], params[2], params[3]);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + id.y * 64u * 32768u;
    if i >= arrayLength(&dst) {
        return;
    }
    var m = 1.0;
    if step.masked == 1u {
        m = mask[i];
    }
    switch step.kind {
        case 0u: {
            var p = src[i];
            if step.masked == 1u {
                p.a = clamp(p.a, 0.0, 1.0) * m;
            }
            dst[i] = rocketfactory_blend_over(step.mode, dst[i], p, step.strength);
        }
        case 1u: {
            var p = src[i];
            if step.masked == 1u {
                p.a = clamp(p.a, 0.0, 1.0) * m;
            }
            dst[i] = rocketfactory_blend_atop(step.mode, dst[i], p, step.strength);
        }
        case 2u: {
            var p = rocketfactory_unpremultiply(src[i]);
            if step.masked == 1u {
                p.a = clamp(p.a, 0.0, 1.0) * m;
            }
            dst[i] = rocketfactory_blend_over(step.mode, dst[i], p, step.strength);
        }
        case 4u: {
            let below = dst[i];
            if below.a > 0.0 {
                let c = clamp(below.rgb / below.a, vec3<f32>(0.0), vec3<f32>(1.0));
                dst[i] = rocketfactory_blend_atop(step.mode, below, vec4<f32>(adjusted(c), m), step.strength);
            }
        }
        default: {
            let before = dst[i];
            dst[i] = before + (src[i] - before) * (step.strength * m);
        }
    }
}
";

/// The most pixels one [`CompositePass::run`] takes: a buffer of them at most WebGPU's default largest storage
/// binding (128 MiB), 16 bytes each.
pub const MOST_PIXELS: usize = (128 << 20) / 16;

/// The most bytes one [`CompositePass::run`] holds at once, on the device and on the host together (1 GiB, as the
/// raster crate's decompressed bytes): checked, from the plan, before anything is created.
pub const MOST_BYTES: u64 = 1 << 30;

/// What running `plan` holds at once, at most: on the device its buffers, every source (16 bytes a pixel) and mask
/// (4) it reads, kept until the work is done, the readback, and each step's uniform and parameters (1 KiB a step at
/// most); on the host one source being made ready (its pixels, their floats and their bytes: 48 bytes a pixel) and one
/// mask (12).
#[must_use]
pub fn bytes_held(plan: &Plan<'_>) -> u64 {
    let n = plan.pixels() as u64;
    let device = 16 * (plan.buffers() as u64 + 1 + plan.sources() as u64) + 4 * plan.masks() as u64;
    let host = 48 + 12;
    // Each step's own small buffers besides: its uniform, and an adjustment's parameters (under 1 KiB).
    let steps = plan.ops().len() as u64 * 1024;
    n.saturating_mul(device + host).saturating_add(steps)
}

/// The composite's operations as a compute pipeline.
#[derive(Debug)]
pub struct CompositePass {
    pipeline: wgpu::ComputePipeline,
}

impl CompositePass {
    /// The pipeline, from the shader `gpu.composite` on the list.
    ///
    /// # Errors
    ///
    /// `shader_refused` when the device will not compile the shader, `pass_refused` when it will not make the
    /// pipeline.
    pub async fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        let module = gpu.load(shader("gpu.composite").expect("the pass's shader is on the list")).await?;
        let pipeline = gpu
            .validated("pass_refused", "the composite's pipeline", |device| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("composite"),
                    layout: None,
                    module: &module,
                    entry_point: Some("main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                })
            })
            .await?;
        Ok(Self { pipeline })
    }

    /// `plan` run on the device: buffer 0 at the end, premultiplied, one pixel for each of the plan's.
    ///
    /// # Errors
    ///
    /// `too_large` past [`MOST_PIXELS`] or where it would hold more than [`MOST_BYTES`] at once ([`bytes_held`]),
    /// refused before anything is created; `pass_refused` when the device refuses the work, `out_of_memory` when it
    /// runs out, and `readback_failed` when its result cannot be read.
    pub async fn run(&self, gpu: &Gpu, plan: &Plan<'_>) -> Result<Vec<[f32; 4]>, GpuError> {
        let Some(result) = self.run_on_device(gpu, plan).await? else { return Ok(Vec::new()) };
        let size = result.size();
        let staging = gpu
            .validated("pass_refused", "the composite's readback", |device| {
                let staging = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("readback"),
                    size,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                encoder.copy_buffer_to_buffer(&result, 0, &staging, 0, None);
                gpu.queue.submit([encoder.finish()]);
                staging
            })
            .await?;
        let bytes = gpu.read(&staging).await?;
        let (words, _) = bytes.as_chunks::<4>();
        let (pixels, _) = words.as_chunks::<4>();
        Ok(pixels.iter().map(|pixel| pixel.map(f32::from_le_bytes)).collect())
    }

    /// `plan` run on the device and submitted, its result left there: buffer 0, premultiplied `vec4<f32>` row by row,
    /// for another pass to read (the tile cache packs it into a tile). `None` for a plan of no pixels.
    ///
    /// # Errors
    ///
    /// As [`CompositePass::run`], but for the readback.
    pub async fn run_on_device(&self, gpu: &Gpu, plan: &Plan<'_>) -> Result<Option<wgpu::Buffer>, GpuError> {
        let pixels = plan.pixels();
        if pixels == 0 {
            return Ok(None);
        }
        if pixels > MOST_PIXELS {
            return Err(GpuError::new(
                "too_large",
                format!("{pixels} pixels are more than the {MOST_PIXELS} one composite takes"),
            ));
        }
        let held = bytes_held(plan);
        if held > MOST_BYTES {
            return Err(GpuError::new(
                "too_large",
                format!(
                    "the composite would hold {held} bytes at once, more than the {MOST_BYTES} one run takes: composite a smaller region"
                ),
            ));
        }
        let size = pixels as u64 * 16;
        // Out of memory is a second line behind the bound above: the device may have less than it.
        let memory = gpu.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let result = gpu
            .validated("pass_refused", "the composite", |device| {
                let storage = |label: &str, contents: &[u8]| {
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some(label),
                        contents,
                        usage: wgpu::BufferUsages::STORAGE,
                    })
                };
                let buffers: Vec<wgpu::Buffer> = (0..plan.buffers())
                    .map(|_| {
                        device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("composite buffer"),
                            size,
                            usage: wgpu::BufferUsages::STORAGE
                                | wgpu::BufferUsages::COPY_SRC
                                | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        })
                    })
                    .collect();
                // Each source and mask is read from the stack as the step that uses it is recorded, and lives on the
                // device until the work is done.
                let source = |i: usize| {
                    let flat: Vec<f32> = plan.source_pixels(i).iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect();
                    storage("source", &le_bytes(&flat, f32::to_le_bytes))
                };
                let mask_buffer = |i: usize| storage("mask", &le_bytes(&plan.mask_values(i), f32::to_le_bytes));
                let mut kept = Vec::new();
                // What a step that reads no source or no adjustment is given in their place.
                let (no_source, no_params) = (storage("no source", &[0; 16]), storage("no adjustment", &[0; 4]));
                let mut adjusting = None;
                let unmasked = storage("no mask", &[0; 4]);
                let groups = pixels.div_ceil(64) as u32;
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                for op in plan.ops() {
                    let (kind, dst, src, mask, mode, strength) = match *op {
                        Op::Clear { dst } => {
                            encoder.clear_buffer(&buffers[dst], 0, None);
                            continue;
                        }
                        Op::Copy { dst, src } => {
                            encoder.copy_buffer_to_buffer(&buffers[src], 0, &buffers[dst], 0, None);
                            continue;
                        }
                        Op::Over { dst, source: s, mask, mode, strength } => {
                            (0u32, dst, source(s), mask, mode, strength)
                        }
                        Op::Atop { dst, source: s, mask, mode, strength } => (1, dst, source(s), mask, mode, strength),
                        Op::OverBuffer { dst, src, mask, mode, strength } => {
                            (2, dst, buffers[src].clone(), mask, mode, strength)
                        }
                        Op::Mix { dst, src, mask, amount } => {
                            (3, dst, buffers[src].clone(), mask, BlendMode::Normal, amount)
                        }
                        Op::Adjust { dst, adjustment, mask, mode, strength } => {
                            let params = storage(
                                "adjustment",
                                &le_bytes(&params_of(plan.adjustment(adjustment)), f32::to_le_bytes),
                            );
                            adjusting = Some(params);
                            (4, dst, no_source.clone(), mask, mode, strength)
                        }
                    };
                    let params = adjusting.take().unwrap_or_else(|| no_params.clone());
                    let mut step = Vec::with_capacity(16);
                    step.extend(kind.to_le_bytes());
                    step.extend(mode.code().to_le_bytes());
                    step.extend(strength.to_le_bytes());
                    step.extend(u32::from(mask.is_some()).to_le_bytes());
                    let step = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("step"),
                        contents: &step,
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                    let mask = mask.map_or_else(|| unmasked.clone(), mask_buffer);
                    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("composite step"),
                        layout: &self.pipeline.get_bind_group_layout(0),
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: step.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 1, resource: buffers[dst].as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 2, resource: src.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 3, resource: mask.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 4, resource: params.as_entire_binding() },
                        ],
                    });
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.dispatch_workgroups(groups.min(32768), groups.div_ceil(32768), 1);
                    drop(pass);
                    kept.extend([src, mask, step, params]);
                }
                gpu.queue.submit([encoder.finish()]);
                buffers[0].clone()
            })
            .await;
        if let Some(error) = memory.pop().await {
            return Err(GpuError::new(
                "out_of_memory",
                format!("{} ran out of memory compositing: {error}", gpu.adapter()),
            ));
        }
        result.map(Some)
    }
}

/// An adjustment's parameters as the shader reads them: its code, then levels' four channels (master, red, green,
/// blue) of five each, or curves' four splines (master, red, green, blue) of 49 each (their number of points, then
/// sixteen x, sixteen y and sixteen slopes), or hue, saturation and lightness.
fn params_of(adjustment: &Adjustment) -> Vec<f32> {
    let mut params = vec![adjustment.code() as f32];
    match adjustment {
        Adjustment::Levels(levels) => {
            for c in levels.channels() {
                params.extend([c.input_black, c.input_white, c.gamma, c.output_black, c.output_white]);
            }
        }
        Adjustment::Curves(curves) => {
            for spline in curves.splines() {
                params.extend(packed(&spline));
            }
        }
        Adjustment::HueSaturation(hs) => params.extend([hs.hue, hs.saturation, hs.lightness]),
    }
    params
}

/// A spline as 49 numbers: its number of points, then its x, y and slopes, each padded to sixteen.
fn packed(spline: &Spline) -> Vec<f32> {
    let pad = |values: &[f32]| {
        let mut v = values.to_vec();
        v.resize(Curves::MOST_POINTS, 0.0);
        v
    };
    let mut out = vec![spline.x.len() as f32];
    out.extend(pad(&spline.x));
    out.extend(pad(&spline.y));
    out.extend(pad(&spline.m));
    out
}
