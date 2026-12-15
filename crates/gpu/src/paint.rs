//! A stroke's dabs on the device (card rocketfactory-43): the paint crate's arithmetic ([`Dab::WGSL`]) run over a
//! canvas kept on the device, a frame's dabs at a time, and held to the paint crate's CPU oracle ([`Painting`]).
//!
//! A [`PaintCanvas`] keeps a region of one layer on the device for the length of a stroke: the layer as it was before
//! the stroke (half floats, as the stack stores them), the stroke's coverage, the mask, the layer under the stroke
//! (half floats, what a view draws and what is written back), and for a smudge the layer as the smudge leaves it.
//! Its buffers and pipelines are made once, and each frame only its dabs are sent.
//!
//! - **Paint and erase: one dispatch a frame.** Every dab of the frame is binned on the processor by the squares of
//!   16 pixels it reaches, in order. One workgroup a square then takes each of its pixels through every dab in that
//!   square's list, in order, and writes the pixel under the stroke. It is raster 6's style: one dispatch for the
//!   batch, each invocation a pixel through every operation, and the work only where the dabs are.
//! - **Smudge: runs of small dabs in one workgroup, a large dab in two dispatches.** A smudge dab reads what the dab
//!   before left, so its dabs go one after another. Each gathers the pixels it reads into a scratch buffer and then
//!   moves its own pixels toward them. Consecutive small dabs go to one workgroup, which does each in turn with a
//!   barrier between; a large one is a gather and a move of its own across many workgroups. Each dispatch's place in
//!   the steps is a dynamic offset, and all of a frame's dabs go in one pass and one submission.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use rocketfactory_colour::half;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_paint::{Brush, Dab, Painting, Tool};
use rocketfactory_raster::{Document, LayerId, Mask, Stack};
use wgpu::util::DeviceExt as _;

use crate::composite::{MOST_BYTES, MOST_PIXELS};
use crate::device::{Gpu, GpuError};
use crate::shaders::shader;

/// A frame's dabs on a canvas: paint and erase built up a square at a time, smudge dragged a dab at a time.
pub const PAINT_WGSL: &str = r"
// rocketfactory shader: gpu.paint
struct Canvas {
    origin: vec2<i32>,
    size: vec2<u32>,
    tool: u32,
    masked: u32,
    pad: vec2<u32>,
    colour: vec4<f32>,
}

struct Step {
    dab: u32, p0: u32, p1: u32, p2: u32,
    area: vec4<i32>,
    gather: vec4<i32>,
}

@group(0) @binding(0) var<uniform> canvas: Canvas;
@group(0) @binding(1) var<storage, read> before: array<vec2<u32>>;
@group(0) @binding(2) var<storage, read_write> cover: array<f32>;
@group(0) @binding(3) var<storage, read_write> under: array<vec2<u32>>;
@group(0) @binding(4) var<storage, read> mask: array<f32>;
@group(0) @binding(5) var<storage, read> dabs: array<RocketfactoryDab>;
@group(0) @binding(6) var<storage, read> bins: array<vec4<u32>>;
@group(0) @binding(7) var<storage, read> list: array<u32>;
@group(0) @binding(8) var<storage, read_write> work: array<vec4<f32>>;
@group(0) @binding(9) var<storage, read_write> scratch: array<vec4<f32>>;
@group(0) @binding(10) var<uniform> step: Step;
@group(0) @binding(11) var<storage, read> runs: array<Step>;

fn load(i: u32) -> vec4<f32> {
    let w = before[i];
    return vec4<f32>(unpack2x16float(w.x), unpack2x16float(w.y));
}

// As the stack stores a pixel: alpha held to 0 to 1, a pixel with no alpha all zeros, colours held to a half's range.
fn store(p: vec4<f32>) -> vec2<u32> {
    let a = clamp(p.a, 0.0, 1.0);
    if (pack2x16float(vec2<f32>(a, 0.0)) & 0xffffu) == 0u {
        return vec2<u32>(0u, 0u);
    }
    let c = clamp(p.rgb, vec3<f32>(-65504.0), vec3<f32>(65504.0));
    return vec2<u32>(pack2x16float(c.rg), pack2x16float(vec2<f32>(c.b, a)));
}

fn masked_at(i: u32) -> f32 {
    if canvas.masked == 1u {
        return mask[i];
    }
    return 1.0;
}

fn centre(x: u32, y: u32) -> vec2<f32> {
    return vec2<f32>(f32(canvas.origin.x + i32(x)) + 0.5, f32(canvas.origin.y + i32(y)) + 0.5);
}

@compute @workgroup_size(16, 16)
fn build(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>) {
    let b = group.x + group.y * 65535u;
    if b >= arrayLength(&bins) {
        return;
    }
    let bin = bins[b];
    let x = bin.x + local.x;
    let y = bin.y + local.y;
    if x >= canvas.size.x || y >= canvas.size.y {
        return;
    }
    let i = y * canvas.size.x + x;
    let at = centre(x, y);
    var s = cover[i];
    for (var k = bin.z; k < bin.z + bin.w; k = k + 1u) {
        let d = dabs[list[k]];
        let c = rocketfactory_dab_coverage(d, at.x, at.y);
        if c > 0.0 {
            s = rocketfactory_dab_build(s, c, d.opacity, d.flow);
        }
    }
    cover[i] = s;
    let amount = s * masked_at(i);
    if canvas.tool == 0u {
        under[i] = store(rocketfactory_dab_painted(load(i), canvas.colour.rgb, amount));
    } else {
        under[i] = store(rocketfactory_dab_erased(load(i), amount));
    }
}

@compute @workgroup_size(256)
fn smudge_init(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + id.y * 256u * 65535u;
    if i >= canvas.size.x * canvas.size.y {
        return;
    }
    let p = load(i);
    work[i] = vec4<f32>(p.rgb * p.a, p.a);
}

@compute @workgroup_size(16, 16)
fn smudge_gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let g = step.gather;
    if i32(id.x) >= g.z || i32(id.y) >= g.w {
        return;
    }
    let x = u32(g.x) + id.x;
    let y = u32(g.y) + id.y;
    scratch[id.y * u32(g.z) + id.x] = work[y * canvas.size.x + x];
}

// A read at pixel (x, y), clamped into the canvas (the region) as the CPU clamps it. `Dab::smudge_source` makes the
// gather hold every pixel so clamped, so the second clamp, into the gather, changes nothing: it only keeps a read in
// the scratch buffer.
fn gathered(g: vec4<i32>, x: f32, y: f32) -> vec4<f32> {
    let last = vec2<i32>(i32(canvas.size.x) - 1, i32(canvas.size.y) - 1);
    let cx = clamp(clamp(i32(x) - canvas.origin.x, 0, last.x), g.x, g.x + g.z - 1);
    let cy = clamp(clamp(i32(y) - canvas.origin.y, 0, last.y), g.y, g.y + g.w - 1);
    return scratch[u32(cy - g.y) * u32(g.z) + u32(cx - g.x)];
}

// One pixel of a smudge dab, `(x, y)` from the canvas's origin, reading what `s.gather` holds in the scratch buffer.
fn smudge_pixel(s: Step, x: u32, y: u32) {
    let i = y * canvas.size.x + x;
    let d = dabs[s.dab];
    let at = centre(x, y);
    let c = rocketfactory_dab_coverage(d, at.x, at.y);
    if c <= 0.0 {
        return;
    }
    let k = d.flow * c * masked_at(i);
    if k <= 0.0 {
        return;
    }
    let sx = f32(canvas.origin.x + i32(x)) - d.dx;
    let sy = f32(canvas.origin.y + i32(y)) - d.dy;
    let x0 = floor(sx);
    let y0 = floor(sy);
    let fx = sx - x0;
    let fy = sy - y0;
    let a = gathered(s.gather, x0, y0);
    let b = gathered(s.gather, x0 + 1.0, y0);
    let e = gathered(s.gather, x0, y0 + 1.0);
    let f = gathered(s.gather, x0 + 1.0, y0 + 1.0);
    let top = a + (b - a) * fx;
    let bottom = e + (f - e) * fx;
    let moved = rocketfactory_dab_smudged(work[i], top + (bottom - top) * fy, k);
    work[i] = moved;
    cover[i] = 1.0;
    under[i] = store(rocketfactory_unpremultiply(moved));
}

@compute @workgroup_size(16, 16)
fn smudge_apply(@builtin(global_invocation_id) id: vec3<u32>) {
    let area = step.area;
    if i32(id.x) >= area.z || i32(id.y) >= area.w {
        return;
    }
    smudge_pixel(step, u32(area.x) + id.x, u32(area.y) + id.y);
}

// A run of small smudge dabs, `step.p0` of them from `runs[step.dab]`, in one workgroup: each gathered and then
// applied by all its invocations, a barrier between, so that a dab reads what the one before it left.
@compute @workgroup_size(256)
fn smudge_run(@builtin(local_invocation_index) lane: u32) {
    for (var n = step.dab; n < step.dab + step.p0; n = n + 1u) {
        let s = runs[n];
        let g = s.gather;
        let gathering = u32(g.z * g.w);
        for (var j = lane; j < gathering; j = j + 256u) {
            let x = u32(g.x) + j % u32(g.z);
            let y = u32(g.y) + j / u32(g.z);
            scratch[j] = work[y * canvas.size.x + x];
        }
        storageBarrier();
        workgroupBarrier();
        let area = s.area;
        let applying = u32(area.z * area.w);
        for (var j = lane; j < applying; j = j + 256u) {
            smudge_pixel(s, u32(area.x) + j % u32(area.z), u32(area.y) + j / u32(area.z));
        }
        storageBarrier();
        workgroupBarrier();
    }
}
";

/// The side of the squares a frame's dabs are binned by: one workgroup each.
const BIN: u32 = 16;
/// The stride of the smudge's steps, each at its own dynamic offset: WebGPU's least uniform offset alignment.
const STEP_STRIDE: u64 = 256;
/// A smudge dispatch's own large dab, its area and what it reads, or none for a run of small dabs.
type Large = Option<(Rect, Rect)>;

/// The most pixels a smudge dab reaches or reads and still goes in a run of dabs in one workgroup: a dab about 20
/// pixels across. A larger one is two dispatches of its own, gathering and then moving its pixels across workgroups.
const RUN_MOST: u64 = 48 * 48;
/// The side of the cells a stroke's touched pixels are kept by, for writing back: the paint crate's patches'.
const CELL: i32 = 64;

/// The most dabs one [`PaintCanvas::apply`] takes: as many as one sample may lay.
pub const MOST_DABS: usize = rocketfactory_paint::Stroke::MOST_DABS_A_SAMPLE as usize;

/// The pipelines of a stroke on the device, made once.
#[derive(Debug)]
pub struct DabPass {
    build: wgpu::ComputePipeline,
    init: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
    apply: wgpu::ComputePipeline,
    run: wgpu::ComputePipeline,
    build_layout: wgpu::BindGroupLayout,
    smudge_layout: wgpu::BindGroupLayout,
}

/// A bind group layout entry for a buffer at `binding`.
fn entry(binding: u32, ty: wgpu::BufferBindingType, dynamic: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: dynamic, min_binding_size: None },
        count: None,
    }
}

impl DabPass {
    /// The pipelines, from the shader `gpu.paint` on the list.
    ///
    /// # Errors
    ///
    /// `shader_refused` when the device will not compile the shader, `pass_refused` when it will not make a pipeline.
    pub async fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        let module = gpu.load(shader("gpu.paint").expect("the pass's shader is on the list")).await?;
        let (read, write) = (
            wgpu::BufferBindingType::Storage { read_only: true },
            wgpu::BufferBindingType::Storage { read_only: false },
        );
        let uniform = wgpu::BufferBindingType::Uniform;
        gpu.validated("pass_refused", "the brush's pipelines", |device| {
            let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
            };
            let common =
                [entry(0, uniform, false), entry(1, read, false), entry(2, write, false), entry(3, write, false)];
            let mut build_entries = common.to_vec();
            build_entries.extend([
                entry(4, read, false),
                entry(5, read, false),
                entry(6, read, false),
                entry(7, read, false),
            ]);
            let mut smudge_entries = common.to_vec();
            smudge_entries.extend([
                entry(4, read, false),
                entry(5, read, false),
                entry(8, write, false),
                entry(9, write, false),
                entry(10, uniform, true),
                entry(11, read, false),
            ]);
            let build_layout = layout("brush build", &build_entries);
            let smudge_layout = layout("brush smudge", &smudge_entries);
            let pipeline = |bind: &wgpu::BindGroupLayout, point: &str| {
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some(point),
                    bind_group_layouts: &[Some(bind)],
                    immediate_size: 0,
                });
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(point),
                    layout: Some(&layout),
                    module: &module,
                    entry_point: Some(point),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                })
            };
            Self {
                build: pipeline(&build_layout, "build"),
                init: pipeline(&smudge_layout, "smudge_init"),
                gather: pipeline(&smudge_layout, "smudge_gather"),
                apply: pipeline(&smudge_layout, "smudge_apply"),
                run: pipeline(&smudge_layout, "smudge_run"),
                build_layout,
                smudge_layout,
            }
        })
        .await
    }
}

/// A region of one layer on the device for the length of a stroke, and what the stroke has done to it.
#[derive(Debug)]
pub struct PaintCanvas {
    layer: LayerId,
    region: Rect,
    tool: Tool,
    canvas: wgpu::Buffer,
    before: wgpu::Buffer,
    cover: wgpu::Buffer,
    under: wgpu::Buffer,
    mask: wgpu::Buffer,
    work: wgpu::Buffer,
    dabs: wgpu::Buffer,
    bins: wgpu::Buffer,
    list: wgpu::Buffer,
    scratch: wgpu::Buffer,
    steps: wgpu::Buffer,
    runs: wgpu::Buffer,
    touched: BTreeSet<(i32, i32)>,
    bounds: Rect,
}

impl PaintCanvas {
    /// The bytes a canvas over `region` holds on the device: the layer before and under the stroke (8 a pixel each),
    /// the coverage (4), the mask (4) where there is one, and a smudge's layer (16).
    #[must_use]
    pub fn bytes(region: Rect, smudging: bool, masked: bool) -> u64 {
        let each = 20 + if masked { 4 } else { 0 } + if smudging { 16 } else { 0 };
        region.area().saturating_mul(each)
    }

    /// A canvas over `region` of layer `layer` of `stack`, for a stroke of `brush` scaled by `mask` where one is given:
    /// the same as [`Painting::begin`] is given, checked as it checks them.
    ///
    /// # Errors
    ///
    /// `paint_refused` with the paint crate's sentence where [`Painting::begin`] refuses; `too_large` past
    /// [`MOST_PIXELS`] or [`MOST_BYTES`], refused before anything is made on the device; `pass_refused` and
    /// `out_of_memory` where the device refuses.
    pub async fn new(
        gpu: &Gpu,
        pass: &DabPass,
        stack: &Stack,
        layer: LayerId,
        brush: &Brush,
        mask: Option<&Mask>,
        region: Rect,
    ) -> Result<Self, GpuError> {
        Painting::begin(stack, layer, brush, mask, region)
            .map_err(|e| GpuError::new("paint_refused", e.to_string()))?;
        let smudging = matches!(brush.tool, Tool::Smudge { .. });
        let pixels = region.area();
        let bytes = Self::bytes(region, smudging, mask.is_some());
        if pixels > MOST_PIXELS as u64 || bytes > MOST_BYTES {
            return Err(GpuError::new(
                "too_large",
                format!(
                    "a canvas of {pixels} pixels would hold {bytes} bytes on the device, past the {MOST_PIXELS} pixels \
                     or {MOST_BYTES} bytes one takes: paint a smaller region"
                ),
            ));
        }
        let before = stack.read(layer, region).map_err(|e| GpuError::new("paint_refused", e.to_string()))?;
        let words: Vec<u8> = before.iter().flat_map(|p| words_of(*p)).collect();
        let mask_values: Vec<u8> = match mask {
            Some(mask) => (region.y0..region.y1)
                .flat_map(|y| (region.x0..region.x1).map(move |x| (x, y)))
                .flat_map(|(x, y)| mask.get(x, y).to_le_bytes())
                .collect(),
            None => vec![0; 4],
        };
        let mut uniform = Vec::with_capacity(48);
        uniform.extend(region.x0.to_le_bytes());
        uniform.extend(region.y0.to_le_bytes());
        uniform.extend(region.width().to_le_bytes());
        uniform.extend(region.height().to_le_bytes());
        uniform.extend(brush.tool.code().to_le_bytes());
        uniform.extend(u32::from(mask.is_some()).to_le_bytes());
        uniform.extend([0; 8]);
        for c in [brush.colour[0], brush.colour[1], brush.colour[2], 1.0] {
            uniform.extend(c.to_le_bytes());
        }
        let memory = gpu.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let made = gpu
            .validated("pass_refused", "the brush's canvas", |device| {
                let init = |label: &str, contents: &[u8], usage| {
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
                };
                let storage = wgpu::BufferUsages::STORAGE;
                let empty = |label: &str, size: u64, usage| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some(label),
                        size: size.max(16),
                        usage,
                        mapped_at_creation: false,
                    })
                };
                let canvas = init("canvas", &uniform, wgpu::BufferUsages::UNIFORM);
                let before = init("before", &words, storage | wgpu::BufferUsages::COPY_SRC);
                let under =
                    empty("under", pixels * 8, storage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC);
                let cover = empty("cover", pixels * 4, storage);
                let mask = init("mask", &mask_values, storage);
                let work = empty("work", if smudging { pixels * 16 } else { 16 }, storage);
                let dst = storage | wgpu::BufferUsages::COPY_DST;
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                encoder.copy_buffer_to_buffer(&before, 0, &under, 0, None);
                gpu.queue.submit([encoder.finish()]);
                Self {
                    layer,
                    region,
                    tool: brush.tool,
                    canvas,
                    before,
                    cover,
                    under,
                    mask,
                    work,
                    dabs: empty("dabs", 48 * 64, dst),
                    bins: empty("bins", 16 * 256, dst),
                    list: empty("list", 4 * 1024, dst),
                    scratch: empty("scratch", 16 * 1024, storage),
                    steps: empty("steps", STEP_STRIDE * 64, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST),
                    runs: empty("runs", 48 * 64, dst),
                    touched: BTreeSet::new(),
                    bounds: Rect::EMPTY,
                }
            })
            .await;
        if let Some(error) = memory.pop().await {
            return Err(GpuError::new(
                "out_of_memory",
                format!("{} ran out of memory for a canvas: {error}", gpu.adapter()),
            ));
        }
        let canvas = made?;
        // Each pipeline the stroke uses is run once here, on nothing, so that a device that readies a pipeline on its
        // first dispatch (llvmpipe compiles it then) does so now and not in the stroke's first frame. The buffers of
        // steps and bins start as zeros: a run of no dabs, a gather and a move over no pixels, and one square of
        // pixels taken through no dabs, which writes each as it was, to the word.
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        if smudging {
            compute.set_bind_group(0, &canvas.smudge_group(gpu, pass), &[0]);
            compute.set_pipeline(&pass.init);
            let groups = pixels.div_ceil(256) as u32;
            compute.dispatch_workgroups(groups.min(65535), groups.div_ceil(65535), 1);
            for pipeline in [&pass.run, &pass.gather, &pass.apply] {
                compute.set_pipeline(pipeline);
                compute.dispatch_workgroups(1, 1, 1);
            }
        } else {
            compute.set_bind_group(0, &canvas.build_group(gpu, pass, 16), &[]);
            compute.set_pipeline(&pass.build);
            compute.dispatch_workgroups(1, 1, 1);
        }
        drop(compute);
        gpu.queue.submit([encoder.finish()]);
        Ok(canvas)
    }

    /// The region it holds.
    #[must_use]
    pub const fn region(&self) -> Rect {
        self.region
    }

    /// The pixels the stroke's dabs have reached so far, as one rect.
    #[must_use]
    pub const fn touched(&self) -> Rect {
        self.bounds
    }

    /// `dabs` laid on the device, in order, as one submission; returns the pixels that may look different. The work
    /// is submitted and not waited for: [`PaintCanvas::finish`] waits, and [`PaintCanvas::read`] reads after it.
    ///
    /// # Errors
    ///
    /// `too_large` past [`MOST_DABS`] dabs, or where the frame's lists would pass the device's largest storage
    /// binding, refused before anything is sent.
    pub fn apply(&mut self, gpu: &Gpu, pass: &DabPass, dabs: &[Dab]) -> Result<Rect, GpuError> {
        if dabs.len() > MOST_DABS {
            return Err(GpuError::new(
                "too_large",
                format!("{} dabs are more than the {MOST_DABS} one frame takes", dabs.len()),
            ));
        }
        let mut dirty = Rect::EMPTY;
        let areas: Vec<Rect> = dabs.iter().map(|d| d.bounds().intersect(self.region)).collect();
        for area in &areas {
            dirty = dirty.union(*area);
        }
        if dirty.is_empty() {
            return Ok(dirty);
        }
        let words: Vec<u8> = dabs.iter().flat_map(|d| d.words()).flat_map(f32::to_le_bytes).collect();
        let largest = gpu.device().limits().max_storage_buffer_binding_size;
        grow(gpu, &mut self.dabs, words.len() as u64, "dabs");
        gpu.queue.write_buffer(&self.dabs, 0, &words);
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        if matches!(self.tool, Tool::Smudge { .. }) {
            self.smudge(gpu, pass, dabs, &areas, &mut encoder, largest)?;
        } else {
            let (bins, list) = bins(&areas, self.region);
            if (list.len() as u64) * 4 > largest {
                return Err(GpuError::new(
                    "too_large",
                    format!(
                        "the frame's dabs reach {} squares, more than one dispatch is given: send fewer",
                        list.len()
                    ),
                ));
            }
            let bins: Vec<u8> = bins.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
            let list: Vec<u8> = list.iter().flat_map(|w| w.to_le_bytes()).collect();
            grow(gpu, &mut self.bins, bins.len() as u64, "bins");
            grow(gpu, &mut self.list, list.len() as u64, "list");
            gpu.queue.write_buffer(&self.bins, 0, &bins);
            gpu.queue.write_buffer(&self.list, 0, &list);
            let bind = self.build_group(gpu, pass, bins.len() as u64);
            let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            compute.set_pipeline(&pass.build);
            compute.set_bind_group(0, &bind, &[]);
            let count = (bins.len() / 16) as u32;
            compute.dispatch_workgroups(count.min(65535), count.div_ceil(65535), 1);
        }
        gpu.queue.submit([encoder.finish()]);
        for area in areas.iter().filter(|a| !a.is_empty()) {
            self.touched.extend(cells(*area));
        }
        self.bounds = self.bounds.union(dirty);
        Ok(dirty)
    }

    /// Waits until the device has done every frame applied so far.
    ///
    /// # Errors
    ///
    /// `readback_failed` when the device cannot be waited on.
    pub async fn finish(&self, gpu: &Gpu) -> Result<(), GpuError> {
        work_done(gpu).await
    }

    /// The layer under the stroke over `rect`, straight, row by row, read back once the device has done every frame
    /// applied so far. Only the region's pixels are on the device: `rect` is held to it.
    ///
    /// # Errors
    ///
    /// `too_large` for a rect not within the region; `readback_failed` when it cannot be read.
    pub async fn read(&self, gpu: &Gpu, rect: Rect) -> Result<Vec<Rgba>, GpuError> {
        if rect.intersect(self.region) != rect {
            return Err(GpuError::new("too_large", format!("{rect:?} is not within the canvas's {:?}", self.region)));
        }
        if rect.is_empty() {
            return Ok(Vec::new());
        }
        let (width, row) = (u64::from(self.region.width()), u64::from(rect.width()) * 8);
        let staging = gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("brush readback"),
            size: row * u64::from(rect.height()),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for (k, y) in (rect.y0..rect.y1).enumerate() {
            let (dy, dx) = (u64::from((y - self.region.y0) as u32), u64::from((rect.x0 - self.region.x0) as u32));
            encoder.copy_buffer_to_buffer(&self.under, (dy * width + dx) * 8, &staging, k as u64 * row, Some(row));
        }
        gpu.queue.submit([encoder.finish()]);
        let bytes = gpu.read(&staging).await?;
        let (halves, _) = bytes.as_chunks::<2>();
        let (pixels, _) = halves.as_chunks::<4>();
        Ok(pixels
            .iter()
            .map(|p| {
                let [r, g, b, a] = p.map(|h| half::decode(u16::from_le_bytes(h)));
                Rgba { r, g, b, a }
            })
            .collect())
    }

    /// Writes the stroke into `document`, the one it began on, as one step labelled `label`: each cell of 64 pixels a
    /// dab reached, read back and written through the stack's bounded writes. Returns the region that looks
    /// different. A refused write leaves the document as it was and adds no step.
    ///
    /// # Errors
    ///
    /// `readback_failed` when the canvas cannot be read; `paint_refused` with the stack's sentence when it refuses.
    pub async fn commit(&self, gpu: &Gpu, document: &mut Document, label: &str) -> Result<Rect, GpuError> {
        let painted = self.read(gpu, self.bounds).await?;
        let width = self.bounds.width() as usize;
        document
            .change(label, |stack| {
                let mut written = Rect::EMPTY;
                for key in &self.touched {
                    let part = cell_rect(*key).intersect(self.bounds);
                    let pixels: Vec<Rgba> = (part.y0..part.y1)
                        .flat_map(|y| (part.x0..part.x1).map(move |x| (x, y)))
                        .map(|(x, y)| painted[(y - self.bounds.y0) as usize * width + (x - self.bounds.x0) as usize])
                        .collect();
                    stack.write(self.layer, part, &pixels)?;
                    written = written.union(part);
                }
                Ok(written)
            })
            .map_err(|e| GpuError::new("paint_refused", e.to_string()))
    }

    /// The smudge's dispatches for `dabs`, two each, into `encoder`.
    fn smudge(
        &mut self,
        gpu: &Gpu,
        pass: &DabPass,
        dabs: &[Dab],
        areas: &[Rect],
        encoder: &mut wgpu::CommandEncoder,
        largest: u64,
    ) -> Result<(), GpuError> {
        let mut steps = Vec::new();
        let mut most = 0;
        for (k, (dab, area)) in dabs.iter().zip(areas).enumerate() {
            if area.is_empty() || dab.shift() == (0.0, 0.0) {
                continue;
            }
            let gather = dab.smudge_source(self.region);
            most = most.max(gather.area() * 16);
            steps.push((k as u32, *area, gather));
        }
        if most > largest {
            return Err(GpuError::new("too_large", "a smudge dab reads more than one binding holds"));
        }
        if steps.is_empty() {
            return Ok(());
        }
        let relative = |r: Rect| [r.x0 - self.region.x0, r.y0 - self.region.y0, r.width() as i32, r.height() as i32];
        let word = |dab: u32, count: u32, area: Rect, gather: Rect| {
            let mut bytes = Vec::with_capacity(48);
            bytes.extend(dab.to_le_bytes());
            bytes.extend(count.to_le_bytes());
            bytes.extend([0; 8]);
            for w in relative(area).into_iter().chain(relative(gather)) {
                bytes.extend(w.to_le_bytes());
            }
            bytes
        };
        // Every dab's step, for the runs, and a dispatch's own at its offset: a run of small dabs, or one large dab.
        let runs: Vec<u8> = steps.iter().flat_map(|(dab, area, gather)| word(*dab, 0, *area, *gather)).collect();
        let mut dispatches: Vec<(Vec<u8>, Large)> = Vec::new();
        let mut n = 0;
        while n < steps.len() {
            let small = |k: usize| steps[k].1.area().max(steps[k].2.area()) <= RUN_MOST;
            if small(n) {
                let first = n;
                while n < steps.len() && small(n) {
                    n += 1;
                }
                dispatches.push((word(first as u32, (n - first) as u32, Rect::EMPTY, Rect::EMPTY), None));
            } else {
                let (dab, area, gather) = steps[n];
                dispatches.push((word(dab, 0, area, gather), Some((area, gather))));
                n += 1;
            }
        }
        let mut bytes = vec![0u8; dispatches.len() * STEP_STRIDE as usize];
        for (k, (word, _)) in dispatches.iter().enumerate() {
            let at = k * STEP_STRIDE as usize;
            bytes[at..at + word.len()].copy_from_slice(word);
        }
        grow(gpu, &mut self.steps, bytes.len() as u64, "steps");
        grow(gpu, &mut self.runs, runs.len() as u64, "runs");
        grow(gpu, &mut self.scratch, most, "scratch");
        gpu.queue.write_buffer(&self.steps, 0, &bytes);
        gpu.queue.write_buffer(&self.runs, 0, &runs);
        let bind = self.smudge_group(gpu, pass);
        let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        for (k, (_, large)) in dispatches.iter().enumerate() {
            compute.set_bind_group(0, &bind, &[(k as u64 * STEP_STRIDE) as u32]);
            match large {
                None => {
                    compute.set_pipeline(&pass.run);
                    compute.dispatch_workgroups(1, 1, 1);
                }
                Some((area, gather)) => {
                    compute.set_pipeline(&pass.gather);
                    compute.dispatch_workgroups(gather.width().div_ceil(BIN), gather.height().div_ceil(BIN), 1);
                    compute.set_pipeline(&pass.apply);
                    compute.dispatch_workgroups(area.width().div_ceil(BIN), area.height().div_ceil(BIN), 1);
                }
            }
        }
        Ok(())
    }

    fn build_group(&self, gpu: &Gpu, pass: &DabPass, bins: u64) -> wgpu::BindGroup {
        gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("brush build"),
            layout: &pass.build_layout,
            entries: &[
                whole(0, &self.canvas),
                whole(1, &self.before),
                whole(2, &self.cover),
                whole(3, &self.under),
                whole(4, &self.mask),
                whole(5, &self.dabs),
                // Only this frame's bins: the shader counts them by the binding's length.
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.bins,
                        offset: 0,
                        size: wgpu::BufferSize::new(bins),
                    }),
                },
                whole(7, &self.list),
            ],
        })
    }

    fn smudge_group(&self, gpu: &Gpu, pass: &DabPass) -> wgpu::BindGroup {
        gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("brush smudge"),
            layout: &pass.smudge_layout,
            entries: &[
                whole(0, &self.canvas),
                whole(1, &self.before),
                whole(2, &self.cover),
                whole(3, &self.under),
                whole(4, &self.mask),
                whole(5, &self.dabs),
                whole(8, &self.work),
                whole(9, &self.scratch),
                whole(11, &self.runs),
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.steps,
                        offset: 0,
                        size: wgpu::BufferSize::new(48),
                    }),
                },
            ],
        })
    }
}

/// All of `buffer` at `binding`.
fn whole(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource: buffer.as_entire_binding() }
}

/// `buffer` made again, at least `size` bytes (doubled, so a growing stroke grows it rarely), where it is smaller.
fn grow(gpu: &Gpu, buffer: &mut wgpu::Buffer, size: u64, label: &str) {
    if buffer.size() >= size {
        return;
    }
    *buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.next_power_of_two().max(16),
        usage: buffer.usage(),
        mapped_at_creation: false,
    });
}

/// The squares of [`BIN`] pixels a frame's dabs reach, each `[x, y, first, count]` (canvas-relative, and where its
/// dabs start in the list and how many), in the order first reached, and the list of the dabs reaching each, in order.
fn bins(areas: &[Rect], region: Rect) -> (Vec<[u32; 4]>, Vec<u32>) {
    let mut lists: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    let mut order = Vec::new();
    for (k, area) in areas.iter().enumerate() {
        if area.is_empty() {
            continue;
        }
        let (x0, y0) = (((area.x0 - region.x0) as u32) / BIN, ((area.y0 - region.y0) as u32) / BIN);
        let (x1, y1) = (((area.x1 - 1 - region.x0) as u32) / BIN, ((area.y1 - 1 - region.y0) as u32) / BIN);
        for by in y0..=y1 {
            for bx in x0..=x1 {
                lists
                    .entry((bx, by))
                    .or_insert_with(|| {
                        order.push((bx, by));
                        Vec::new()
                    })
                    .push(k as u32);
            }
        }
    }
    let (mut bins, mut list) = (Vec::with_capacity(order.len()), Vec::new());
    for key in order {
        let dabs = &lists[&key];
        bins.push([key.0 * BIN, key.1 * BIN, list.len() as u32, dabs.len() as u32]);
        list.extend_from_slice(dabs);
    }
    (bins, list)
}

/// The cells of [`CELL`] pixels `area` reaches, `(row, column)`.
fn cells(area: Rect) -> impl Iterator<Item = (i32, i32)> {
    let (c0, c1) = (area.x0.div_euclid(CELL), (area.x1 - 1).div_euclid(CELL));
    (area.y0.div_euclid(CELL)..=(area.y1 - 1).div_euclid(CELL)).flat_map(move |row| (c0..=c1).map(move |c| (row, c)))
}

fn cell_rect((row, column): (i32, i32)) -> Rect {
    Rect::at((column * CELL, row * CELL), CELL as u32, CELL as u32)
}

/// A pixel's words as the stack stores them, little-endian.
fn words_of(pixel: Rgba) -> [u8; 8] {
    let w = rocketfactory_raster::Format::F16.store(pixel);
    let mut out = [0; 8];
    for (k, word) in w.iter().enumerate() {
        out[2 * k..2 * k + 2].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// The work submitted to `gpu` so far, done. Natively it is seen done when the device is polled. A browser's WebGPU
/// says so from its own loop and cannot be waited on (wgpu says so as an error, as the browser tests found), so there
/// it is only awaited.
///
/// # Errors
///
/// `readback_failed` when the device cannot be waited on.
pub(crate) async fn work_done(gpu: &Gpu) -> Result<(), GpuError> {
    let done = Done::default();
    let state = Arc::clone(&done.0);
    gpu.queue.on_submitted_work_done(move || {
        let mut state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.0 = true;
        if let Some(waker) = state.1.take() {
            waker.wake();
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    gpu.device()
        .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
        .map_err(|e| GpuError::new("readback_failed", format!("waiting for {} failed: {e}", gpu.adapter())))?;
    done.await;
    Ok(())
}

/// The device's word that the work submitted before has been done, awaited.
#[derive(Default)]
struct Done(Arc<Mutex<(bool, Option<Waker>)>>);

impl Future for Done {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.0 {
            Poll::Ready(())
        } else {
            state.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}
