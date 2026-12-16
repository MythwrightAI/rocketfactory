//! A stack's composite on the device: the raster crate's [`Plan`] run there, the same arithmetic in WGSL, so that what
//! the GPU composites (groups, masks, clipping and every blend mode) is read back and held to the CPU's run of the same
//! plan (card rocketfactory-35).
//!
//! Raster 6 (decision 0013) made a run cheap. Raster 3's made a buffer, and filled it, for every source of every run,
//! and a dispatch for every operation. Now every operation of a plan is one dispatch, each invocation taking one pixel
//! through them all; the stack's stored tiles are sent a chunk at a time and kept on the device ([`kept`]), found again
//! while they are unchanged, so a run sends only what was not sent before; and the buffers a run works in, and its
//! program, are kept from one run to the next.

mod kept;

use std::collections::HashMap;

use rocketfactory_core::Rect;
use rocketfactory_raster::{Adjustment, Curves, Op, Plan, Spline, Stored, StoredMask};

use crate::device::{Gpu, GpuError};
use kept::Kept;

/// A plan's operations, every one, for each pixel of a part of its rect.
pub const COMPOSITE_WGSL: &str = r"
// rocketfactory shader: gpu.composite
const NONE: u32 = 0xffffffffu;
const SOLID: u32 = 0xfffffffeu;

// A program: a header, the operations (eight words each), then their tables and parameters. The header: 0 and 1 the
// part's width and height, 2 and 3 its place in the plan's rect, 4 the rect's width, 5 a buffer's pixels, 6 and 7 the
// part's place in its first chunk, 8 chunks a row of its tables, 9 a chunk's side, 10 the operations, 11 the buffers
// cleared first, 12 where the operations begin.
@group(0) @binding(0) var<storage, read> prog: array<u32>;
@group(0) @binding(1) var<storage, read> tiles: array<u32>;
@group(0) @binding(2) var<storage, read> masks: array<f32>;
@group(0) @binding(3) var<storage, read_write> work: array<vec4<f32>>;

fn number(at: u32) -> f32 {
    return bitcast<f32>(prog[at]);
}

fn levels_at(x: f32, o: u32) -> f32 {
    return rocketfactory_levels(x, number(o), number(o + 1u), number(o + 2u), number(o + 3u), number(o + 4u));
}

fn curve_at(x: f32, o: u32) -> f32 {
    let n = u32(number(o));
    let xs = o + 1u;
    let ys = o + 17u;
    let ms = o + 33u;
    if x <= number(xs) {
        return number(ys);
    }
    if x >= number(xs + n - 1u) {
        return number(ys + n - 1u);
    }
    // The identity curve, exactly (0, 0) to (1, 1) with slopes of 1, is x itself, as raster's Spline::is_identity
    // says: no span found. The slopes are checked as there, since two points with other slopes are another curve.
    if n == 2u && number(xs) == 0.0 && number(xs + 1u) == 1.0 && number(ys) == 0.0 && number(ys + 1u) == 1.0
        && number(ms) == 1.0 && number(ms + 1u) == 1.0 {
        return x;
    }
    var i = 0u;
    loop {
        if i + 1u < n - 1u && x >= number(xs + i + 1u) {
            i = i + 1u;
        } else {
            break;
        }
    }
    return rocketfactory_hermite(x, number(xs + i), number(xs + i + 1u), number(ys + i), number(ys + i + 1u),
        number(ms + i), number(ms + i + 1u));
}

fn adjusted(c: vec3<f32>, p: u32) -> vec3<f32> {
    let code = u32(number(p));
    if code == 0u {
        return vec3<f32>(levels_at(levels_at(c.r, p + 6u), p + 1u), levels_at(levels_at(c.g, p + 11u), p + 1u),
            levels_at(levels_at(c.b, p + 16u), p + 1u));
    }
    if code == 1u {
        return vec3<f32>(curve_at(curve_at(c.r, p + 50u), p + 1u), curve_at(curve_at(c.g, p + 99u), p + 1u),
            curve_at(curve_at(c.b, p + 148u), p + 1u));
    }
    return rocketfactory_hue_saturation(c, number(p + 1u), number(p + 2u), number(p + 3u));
}

// A source's pixel: its chunk's entry is a slot of the kept tiles, NONE (transparent) or SOLID and four halves.
fn source(table: u32, cell: u32, within: u32, area: u32) -> vec4<f32> {
    let at = table + cell * 3u;
    let slot = prog[at];
    if slot == NONE {
        return vec4<f32>(0.0);
    }
    if slot == SOLID {
        return vec4<f32>(unpack2x16float(prog[at + 1u]), unpack2x16float(prog[at + 2u]));
    }
    let t = (slot * area + within) * 2u;
    return vec4<f32>(unpack2x16float(tiles[t]), unpack2x16float(tiles[t + 1u]));
}

// A mask's value: its chunk's entry is a slot of the kept masks, or NONE and the value of every pixel.
fn shown(table: u32, cell: u32, within: u32, area: u32) -> f32 {
    let at = table + cell * 2u;
    let slot = prog[at];
    if slot == NONE {
        return number(at + 1u);
    }
    return masks[slot * area + within];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + id.y * 64u * 32768u;
    let width = prog[0];
    if i >= width * prog[1] {
        return;
    }
    let px = i % width;
    let py = i / width;
    let side = prog[9];
    let area = side * side;
    let lx = prog[6] + px;
    let ly = prog[7] + py;
    let cell = (ly / side) * prog[8] + lx / side;
    let within = (ly % side) * side + lx % side;
    let n = prog[5];
    let at = (prog[3] + py) * prog[4] + prog[2] + px;
    for (var b = 0u; b < prog[11]; b++) {
        work[b * n + at] = vec4<f32>(0.0);
    }
    for (var k = 0u; k < prog[10]; k++) {
        let o = prog[12] + k * 8u;
        let kind = prog[o];
        let d = prog[o + 1u] * n + at;
        let s = prog[o + 2u] * n + at;
        let mode = prog[o + 3u];
        let strength = number(o + 4u);
        let masked = prog[o + 6u] != NONE;
        var m = 1.0;
        if masked {
            m = shown(prog[o + 6u], cell, within, area);
        }
        switch kind {
            case 0u, 1u: {
                var p = source(prog[o + 5u], cell, within, area);
                if masked {
                    p.a = clamp(p.a, 0.0, 1.0) * m;
                }
                if kind == 0u {
                    work[d] = rocketfactory_blend_over(mode, work[d], p, strength);
                } else {
                    work[d] = rocketfactory_blend_atop(mode, work[d], p, strength);
                }
            }
            case 2u: {
                var p = rocketfactory_unpremultiply(work[s]);
                if masked {
                    p.a = clamp(p.a, 0.0, 1.0) * m;
                }
                work[d] = rocketfactory_blend_over(mode, work[d], p, strength);
            }
            case 3u: {
                let before = work[d];
                work[d] = before + (work[s] - before) * (strength * m);
            }
            case 4u: {
                let below = work[d];
                if below.a > 0.0 {
                    let c = clamp(below.rgb / below.a, vec3<f32>(0.0), vec3<f32>(1.0));
                    work[d] = rocketfactory_blend_atop(mode, below, vec4<f32>(adjusted(c, prog[o + 7u]), m),
                        strength);
                }
            }
            case 5u: {
                work[d] = work[s];
            }
            default: {
                work[d] = vec4<f32>(0.0);
            }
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

/// Bytes of the stack's tiles a pass keeps on the device unless it is given another figure
/// ([`CompositePass::keeping`]): 128 MiB of tiles as halves, and half that of masks.
pub const KEPT_BYTES: u64 = 128 << 20;

/// The widest chunk, in pixels: a slot of the kept tiles is a chunk of this side or of the stack's tiles, if less.
const CHUNK: u32 = 256;
const HEADER: usize = 16;
const OP_WORDS: usize = 8;
const NONE: u32 = u32::MAX;
const SOLID: u32 = u32::MAX - 1;

/// What running `plan` holds at once, at most, beyond what a pass keeps between runs ([`CompositePass::bytes_kept`]):
/// on the device its buffers and the readback, 16 bytes a pixel each, and its program, on the host too (each
/// operation eight words, a table of at most five words a chunk its rect reaches, and parameters under 200 words); and
/// on the host one chunk being made ready (eight bytes a pixel).
#[must_use]
pub fn bytes_held(plan: &Plan<'_>) -> u64 {
    let n = plan.pixels() as u64;
    let side = chunk_side(plan);
    let chunks = chunks_reached(plan.rect(), side);
    let program = (plan.ops().len() as u64).saturating_mul(4 * (OP_WORDS as u64 + 200 + 5 * chunks)) + 4 * 64;
    n.saturating_mul(16 * (plan.buffers() as u64 + 1))
        .saturating_add(program.saturating_mul(2))
        .saturating_add(u64::from(side) * u64::from(side) * 8)
}

/// What a pass has done since it was made: runs, dispatches and submissions, and chunks of tiles and masks sent to
/// the device and found kept there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Plans run.
    pub runs: u64,
    /// Dispatches: one a part of a plan's rect, or more where the kept tiles could not hold all its operations read.
    pub dispatches: u64,
    /// Submissions to the device.
    pub submits: u64,
    /// Chunks sent.
    pub sent: u64,
    /// Chunks found kept, not sent.
    pub found: u64,
}

/// The composite's operations as a compute pipeline, and what it keeps on the device between runs.
#[derive(Debug)]
pub struct CompositePass {
    pipeline: wgpu::ComputePipeline,
    tiles: Kept,
    masks: Kept,
    work: Option<wgpu::Buffer>,
    program: Option<wgpu::Buffer>,
    align: usize,
    counts: Counts,
}

/// Programs waiting to be submitted: their words, and each dispatch's first word, words and workgroups.
#[derive(Default)]
struct Batch {
    words: Vec<u32>,
    dispatches: Vec<(usize, usize, u32)>,
}

/// One dispatch's program being written: its header and operations, and its tables and parameters after them.
struct Segment {
    header: [u32; HEADER],
    ops: Vec<[u32; OP_WORDS]>,
    data: Vec<u32>,
    pixels: u64,
}

/// A part of a plan's rect: its chunks, `side` pixels square, from `(cx, cy)`, `cols` by `rows`, and its pixels.
#[derive(Clone, Copy)]
struct Part {
    side: u32,
    cx: i64,
    cy: i64,
    cols: u32,
    rows: u32,
    rect: Rect,
}

impl CompositePass {
    /// The pipeline, from the shader `gpu.composite` on the list, keeping [`KEPT_BYTES`] of tiles.
    ///
    /// # Errors
    ///
    /// As [`CompositePass::keeping`].
    pub async fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        Self::keeping(gpu, KEPT_BYTES).await
    }

    /// The pipeline, keeping `bytes` of the stack's tiles on the device (held to its largest storage binding), and half
    /// as many of masks.
    ///
    /// # Errors
    ///
    /// `too_large` where `bytes` is less than one chunk of 256 × 256 pixels as halves (512 KiB); `shader_refused` when
    /// the device will not compile the shader, `pass_refused` when it will not make the pipeline or its buffers.
    pub async fn keeping(gpu: &Gpu, bytes: u64) -> Result<Self, GpuError> {
        let limits = gpu.limits();
        let bytes = bytes.min(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        let least = u64::from(CHUNK) * u64::from(CHUNK) * 8;
        if bytes < least {
            return Err(GpuError::new(
                "too_large",
                format!("a composite keeps at least {least} bytes of tiles, one chunk, and {bytes} were given"),
            ));
        }
        let module =
            gpu.load(crate::shaders::shader("gpu.composite").expect("the pass's shader is on the list")).await?;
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
        let tiles = Kept::new(gpu, "kept tiles", bytes, 8).await?;
        let masks = Kept::new(gpu, "kept masks", bytes / 2, 4).await?;
        let align = (limits.min_storage_buffer_offset_alignment as usize / 4).max(1);
        Ok(Self { pipeline, tiles, masks, work: None, program: None, align, counts: Counts::default() })
    }

    /// What it has done since it was made.
    #[must_use]
    pub const fn counts(&self) -> Counts {
        self.counts
    }

    /// Bytes it keeps on the device between runs: the kept tiles and masks, and the buffers and program of the
    /// largest run so far.
    #[must_use]
    pub fn bytes_kept(&self) -> u64 {
        let size = |b: &Option<wgpu::Buffer>| b.as_ref().map_or(0, wgpu::Buffer::size);
        self.tiles.buffer.size() + self.masks.buffer.size() + size(&self.work) + size(&self.program)
    }

    /// `plan` run on the device: buffer 0 at the end, premultiplied, one pixel for each of the plan's.
    ///
    /// # Errors
    ///
    /// `too_large` past [`MOST_PIXELS`], where it would hold more than [`MOST_BYTES`] at once ([`bytes_held`]), or
    /// where its buffers together pass the device's largest storage binding, refused before anything is created;
    /// `pass_refused` when the device refuses the work, `out_of_memory` when it runs out, and `readback_failed` when
    /// its result cannot be read.
    pub async fn run(&mut self, gpu: &Gpu, plan: &Plan<'_>) -> Result<Vec<[f32; 4]>, GpuError> {
        let Some(result) = self.run_on_device(gpu, plan).await? else { return Ok(Vec::new()) };
        let size = plan.pixels() as u64 * 16;
        let staging = gpu
            .validated("pass_refused", "the composite's readback", |device| {
                let staging = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("readback"),
                    size,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                encoder.copy_buffer_to_buffer(&result, 0, &staging, 0, Some(size));
                gpu.queue.submit([encoder.finish()]);
                staging
            })
            .await?;
        let bytes = gpu.read(&staging).await?;
        let (words, _) = bytes.as_chunks::<4>();
        let (pixels, _) = words.as_chunks::<4>();
        Ok(pixels.iter().map(|pixel| pixel.map(f32::from_le_bytes)).collect())
    }

    /// `plan` run on the device and submitted, its result left there: the buffer's first pixels, the plan's, are
    /// buffer 0, premultiplied `vec4<f32>` row by row, for another pass to read (the tile cache packs it into a tile).
    /// The buffer is the pass's own, and the next run writes over it: what reads it is submitted first. `None` for a
    /// plan of no pixels.
    ///
    /// # Errors
    ///
    /// As [`CompositePass::run`], but for the readback.
    pub async fn run_on_device(&mut self, gpu: &Gpu, plan: &Plan<'_>) -> Result<Option<wgpu::Buffer>, GpuError> {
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
        let work = pixels as u64 * 16 * plan.buffers() as u64;
        let binding = gpu.limits().max_storage_buffer_binding_size;
        if work > binding {
            return Err(GpuError::new(
                "too_large",
                format!(
                    "the composite's {} buffers of {pixels} pixels are {work} bytes, more than {} binds at once ({binding}): composite a smaller region",
                    plan.buffers(),
                    gpu.adapter()
                ),
            ));
        }
        // Out of memory is a second line behind the bounds above: the device may have less than they allow.
        let memory = gpu.device().push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let result = gpu.validated("pass_refused", "the composite", |_| self.record(gpu, plan, work)).await;
        let failed = match memory.pop().await {
            Some(error) => Some(GpuError::new(
                "out_of_memory",
                format!("{} ran out of memory compositing: {error}", gpu.adapter()),
            )),
            None => result.as_ref().err().cloned(),
        };
        if let Some(error) = failed {
            // What the failed run made or sent may not be on the device: nothing of it is kept for the next.
            self.work = None;
            self.program = None;
            self.tiles.forget();
            self.masks.forget();
            return Err(error);
        }
        result.map(Some)
    }

    /// The plan's rect cut into parts as many chunks as the kept tiles and masks hold at once, each part's operations
    /// written into programs, its chunks sent where they are not kept, and all submitted.
    fn record(&mut self, gpu: &Gpu, plan: &Plan<'_>, work: u64) -> wgpu::Buffer {
        self.counts.runs += 1;
        if self.work.as_ref().is_none_or(|buffer| buffer.size() < work) {
            self.work = Some(gpu.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("composite buffers"),
                size: work,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }));
        }
        let side = chunk_side(plan);
        self.tiles.cut(side);
        self.masks.cut(side);
        let rect = plan.rect();
        let s = i64::from(side);
        let (cx0, cy0) = (i64::from(rect.x0).div_euclid(s), i64::from(rect.y0).div_euclid(s));
        let (cx1, cy1) = ((i64::from(rect.x1) - 1).div_euclid(s) + 1, (i64::from(rect.y1) - 1).div_euclid(s) + 1);
        let at_once = i64::from(self.tiles.slots().min(self.masks.slots()));
        let cols = (cx1 - cx0).min(at_once);
        let rows = (at_once / cols).max(1);
        let mut batch = Batch::default();
        for py in (cy0..cy1).step_by(rows as usize) {
            for px in (cx0..cx1).step_by(cols as usize) {
                let (pcols, prows) = ((cx1 - px).min(cols), (cy1 - py).min(rows));
                let clip = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                let whole = Rect::new(clip(px * s), clip(py * s), clip((px + pcols) * s), clip((py + prows) * s));
                let part =
                    Part { side, cx: px, cy: py, cols: pcols as u32, rows: prows as u32, rect: whole.intersect(rect) };
                self.part(gpu, plan, part, &mut batch);
            }
        }
        self.flush(gpu, &mut batch);
        self.work.clone().expect("made above")
    }

    /// One part's operations, as many dispatches as the kept chunks take: a dispatch ends where the next operation
    /// reads more chunks not kept than there are slots free.
    fn part(&mut self, gpu: &Gpu, plan: &Plan<'_>, part: Part, batch: &mut Batch) {
        let rect = plan.rect();
        let header = |clear: usize| {
            let mut h = [0u32; HEADER];
            h[0] = part.rect.width();
            h[1] = part.rect.height();
            h[2] = (i64::from(part.rect.x0) - i64::from(rect.x0)) as u32;
            h[3] = (i64::from(part.rect.y0) - i64::from(rect.y0)) as u32;
            h[4] = rect.width();
            h[5] = plan.pixels() as u32;
            h[6] = (i64::from(part.rect.x0) - part.cx * i64::from(part.side)) as u32;
            h[7] = (i64::from(part.rect.y0) - part.cy * i64::from(part.side)) as u32;
            h[8] = part.cols;
            h[9] = part.side;
            h[11] = clear as u32;
            h[12] = HEADER as u32;
            h
        };
        let pixels = u64::from(part.rect.width()) * u64::from(part.rect.height());
        let mut segment = Segment { header: header(plan.buffers()), ops: Vec::new(), data: Vec::new(), pixels };
        for op in plan.ops() {
            let (sources, masks) = self.wanted(plan, part, *op);
            if sources > self.tiles.free() || masks > self.masks.free() {
                // What this operation reads does not fit beside what is waiting: the waiting work is submitted.
                let next = Segment { header: header(0), ops: Vec::new(), data: Vec::new(), pixels };
                batch.add(std::mem::replace(&mut segment, next), self.align);
                self.flush(gpu, batch);
            }
            let mut words = [0u32; OP_WORDS];
            words[5] = NONE;
            words[6] = NONE;
            words[7] = NONE;
            let mut table = |pass: &mut Self, segment: &mut Segment, source: Option<usize>, mask: Option<usize>| {
                if let Some(source) = source {
                    words[5] = segment.data.len() as u32;
                    pass.source_table(gpu, plan, part, source, &mut segment.data);
                }
                if let Some(mask) = mask {
                    words[6] = segment.data.len() as u32;
                    pass.mask_table(gpu, plan, part, mask, &mut segment.data);
                }
            };
            let (kind, dst, src, mode, strength) = match *op {
                Op::Clear { dst } => (6, dst, 0, 0, 0.0),
                Op::Copy { dst, src } => (5, dst, src, 0, 0.0),
                Op::Over { dst, source, mask, mode, strength } => {
                    table(self, &mut segment, Some(source), mask);
                    (0, dst, 0, mode.code(), strength)
                }
                Op::Atop { dst, source, mask, mode, strength } => {
                    table(self, &mut segment, Some(source), mask);
                    (1, dst, 0, mode.code(), strength)
                }
                Op::OverBuffer { dst, src, mask, mode, strength } => {
                    table(self, &mut segment, None, mask);
                    (2, dst, src, mode.code(), strength)
                }
                Op::Mix { dst, src, mask, amount } => {
                    table(self, &mut segment, None, mask);
                    (3, dst, src, 0, amount)
                }
                Op::Adjust { dst, adjustment, mask, mode, strength } => {
                    table(self, &mut segment, None, mask);
                    words[7] = segment.data.len() as u32;
                    segment.data.extend(params_of(plan.adjustment(adjustment)).iter().map(|v| v.to_bits()));
                    (4, dst, 0, mode.code(), strength)
                }
            };
            words[..5].copy_from_slice(&[kind, dst as u32, src as u32, mode, strength.to_bits()]);
            segment.ops.push(words);
        }
        batch.add(segment, self.align);
    }

    /// How many slots `op` takes in `part` that are not already taken by what is waiting: the chunks it reads that are
    /// not kept, and those kept but not yet pinned, of its source and of its mask. Finding a kept chunk pins it, so it
    /// counts against the slots free as a chunk sent does.
    fn wanted(&self, plan: &Plan<'_>, part: Part, op: Op) -> (u32, u32) {
        let (source, mask) = match op {
            Op::Over { source, mask, .. } | Op::Atop { source, mask, .. } => (Some(source), mask),
            Op::OverBuffer { mask, .. } | Op::Mix { mask, .. } | Op::Adjust { mask, .. } => (None, mask),
            Op::Clear { .. } | Op::Copy { .. } => (None, None),
        };
        let k = i64::from(plan.tile_size().side() / part.side);
        let sources = source.map_or(0, |s| {
            let stored = plan.source(s).pixels().stored(part.rect);
            let places = stored.filter_map(|(at, tile)| match tile {
                Stored::Words(shared) => Some((at, shared.place())),
                Stored::Solid(_) => None,
            });
            places.map(|(at, place)| self.tiles.taking(part, at, k, place)).sum()
        });
        let masks = mask.map_or(0, |m| {
            let stored = plan.mask(m).stored(part.rect);
            let places = stored.filter_map(|(at, tile)| match tile {
                StoredMask::Bytes(shared) => Some((at, shared.place())),
                StoredMask::Words(shared) => Some((at, shared.place())),
                StoredMask::Solid(_) => None,
            });
            places.map(|(at, place)| self.masks.taking(part, at, k, place)).sum()
        });
        (sources, masks)
    }

    /// Source `source`'s table for `part`, three words a chunk, its chunks sent where they are not kept: those kept
    /// are found (and so held) first, so sending one never lets go of another the table names.
    fn source_table(&mut self, gpu: &Gpu, plan: &Plan<'_>, part: Part, source: usize, data: &mut Vec<u32>) {
        let tile_side = plan.tile_size().side() as usize;
        let k = i64::from(plan.tile_size().side() / part.side);
        let stored: HashMap<(i32, i32), Stored<'_>> = plan.source(source).pixels().stored(part.rect).collect();
        let first = data.len();
        let mut sending = Vec::new();
        for (cx, cy) in part.chunks() {
            let at = (cx.div_euclid(k) as i32, cy.div_euclid(k) as i32);
            let entry = match stored.get(&at) {
                None => [NONE, 0, 0],
                Some(Stored::Solid(w)) => {
                    [SOLID, u32::from(w[0]) | u32::from(w[1]) << 16, u32::from(w[2]) | u32::from(w[3]) << 16]
                }
                Some(Stored::Words(shared)) => {
                    let sub = (cy.rem_euclid(k) * k + cx.rem_euclid(k)) as u32;
                    match self.tiles.find((shared.place(), sub)) {
                        Some(slot) => {
                            self.counts.found += 1;
                            [slot, 0, 0]
                        }
                        None => {
                            sending.push((data.len(), *shared, sub));
                            [NONE, 0, 0]
                        }
                    }
                }
            };
            data.extend(entry);
        }
        let side = part.side as usize;
        let k = k as usize;
        for (entry, shared, sub) in sending {
            let slot = self.tiles.place((shared.place(), sub), shared.hold()).expect("room was made before");
            let (sx, sy) = (sub as usize % k, sub as usize / k);
            let values = shared.values();
            let mut bytes = Vec::with_capacity(side * side * 8);
            for y in 0..side {
                let from = ((sy * side + y) * tile_side + sx * side) * 4;
                bytes.extend(values[from..from + side * 4].iter().flat_map(|w| w.to_le_bytes()));
            }
            gpu.queue.write_buffer(&self.tiles.buffer, self.tiles.offset(slot), &bytes);
            self.counts.sent += 1;
            data[entry] = slot;
        }
        debug_assert_eq!(data.len() - first, part.chunks().count() * 3);
    }

    /// Mask `mask`'s table for `part`, two words a chunk, its chunks sent, as the values they decode to, where they
    /// are not kept; as [`CompositePass::source_table`].
    fn mask_table(&mut self, gpu: &Gpu, plan: &Plan<'_>, part: Part, mask: usize, data: &mut Vec<u32>) {
        let tile_side = plan.tile_size().side() as usize;
        let k = i64::from(plan.tile_size().side() / part.side);
        let mask = plan.mask(mask);
        let depth = mask.depth();
        let stored: HashMap<(i32, i32), StoredMask<'_>> = mask.stored(part.rect).collect();
        let mut sending = Vec::new();
        for (cx, cy) in part.chunks() {
            let at = (cx.div_euclid(k) as i32, cy.div_euclid(k) as i32);
            let sub = (cy.rem_euclid(k) * k + cx.rem_euclid(k)) as u32;
            let place = match stored.get(&at) {
                None => {
                    data.extend([NONE, mask.empty_value().to_bits()]);
                    continue;
                }
                Some(StoredMask::Solid(word)) => {
                    data.extend([NONE, depth.decode(*word).to_bits()]);
                    continue;
                }
                Some(StoredMask::Bytes(shared)) => shared.place(),
                Some(StoredMask::Words(shared)) => shared.place(),
            };
            match self.masks.find((place, sub)) {
                Some(slot) => {
                    self.counts.found += 1;
                    data.extend([slot, 0]);
                }
                None => {
                    sending.push((data.len(), at, sub));
                    data.extend([NONE, 0]);
                }
            }
        }
        let side = part.side as usize;
        let k = k as usize;
        for (entry, at, sub) in sending {
            let (place, held, words): (usize, _, Vec<u16>) = match stored[&at] {
                StoredMask::Bytes(shared) => {
                    (shared.place(), shared.hold(), shared.values().iter().map(|b| u16::from(*b)).collect())
                }
                StoredMask::Words(shared) => (shared.place(), shared.hold(), shared.values().to_vec()),
                StoredMask::Solid(_) => unreachable!("a solid tile is sent in its table"),
            };
            let slot = self.masks.place((place, sub), held).expect("room was made before");
            let (sx, sy) = (sub as usize % k, sub as usize / k);
            let mut bytes = Vec::with_capacity(side * side * 4);
            for y in 0..side {
                let from = (sy * side + y) * tile_side + sx * side;
                bytes.extend(words[from..from + side].iter().flat_map(|w| depth.decode(*w).to_le_bytes()));
            }
            gpu.queue.write_buffer(&self.masks.buffer, self.masks.offset(slot), &bytes);
            self.counts.sent += 1;
            data[entry] = slot;
        }
    }

    /// Every program waiting written to the device and dispatched, in one submission; every kept chunk free again.
    fn flush(&mut self, gpu: &Gpu, batch: &mut Batch) {
        if batch.dispatches.is_empty() {
            return;
        }
        let device = gpu.device();
        let bytes = batch.words.len() as u64 * 4;
        if self.program.as_ref().is_none_or(|program| program.size() < bytes) {
            self.program = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("composite program"),
                size: bytes.next_power_of_two().max(4096),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let program = self.program.as_ref().expect("made above");
        let work = self.work.as_ref().expect("made before any part");
        let words: Vec<u8> = batch.words.iter().flat_map(|w| w.to_le_bytes()).collect();
        gpu.queue.write_buffer(program, 0, &words);
        let layout = self.pipeline.get_bind_group_layout(0);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            for &(first, len, groups) in &batch.dispatches {
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("composite part"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: program,
                                offset: first as u64 * 4,
                                size: std::num::NonZeroU64::new(len as u64 * 4),
                            }),
                        },
                        wgpu::BindGroupEntry { binding: 1, resource: self.tiles.buffer.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 2, resource: self.masks.buffer.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: work.as_entire_binding() },
                    ],
                });
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups(groups.min(32768), groups.div_ceil(32768), 1);
                self.counts.dispatches += 1;
            }
        }
        gpu.queue.submit([encoder.finish()]);
        self.counts.submits += 1;
        batch.words.clear();
        batch.dispatches.clear();
        self.tiles.unpin();
        self.masks.unpin();
    }
}

impl Batch {
    /// `segment`'s program put after those waiting, where a binding may begin.
    fn add(&mut self, mut segment: Segment, align: usize) {
        let first = self.words.len().next_multiple_of(align);
        self.words.resize(first, 0);
        segment.header[10] = segment.ops.len() as u32;
        let data = (HEADER + OP_WORDS * segment.ops.len()) as u32;
        self.words.extend(segment.header);
        for mut op in segment.ops {
            for at in &mut op[5..8] {
                if *at != NONE {
                    *at += data;
                }
            }
            self.words.extend(op);
        }
        self.words.extend(segment.data);
        let groups = segment.pixels.div_ceil(64) as u32;
        self.dispatches.push((first, self.words.len() - first, groups));
    }
}

impl Part {
    /// Its chunks, row by row, as the shader numbers them.
    fn chunks(self) -> impl Iterator<Item = (i64, i64)> {
        (0..i64::from(self.rows)).flat_map(move |r| (0..i64::from(self.cols)).map(move |c| (self.cx + c, self.cy + r)))
    }
}

impl Kept {
    /// How many chunks of the tile at `(tx, ty)`, `k` chunks a side, that `part` reaches would take a slot not yet
    /// pinned: those not kept, and those kept but not pinned.
    fn taking(&self, part: Part, (tx, ty): (i32, i32), k: i64, place: usize) -> u32 {
        let (x0, y0) = (i64::from(tx) * k, i64::from(ty) * k);
        let xs = x0.max(part.cx)..(x0 + k).min(part.cx + i64::from(part.cols));
        let ys = y0.max(part.cy)..(y0 + k).min(part.cy + i64::from(part.rows));
        let mut missing = 0;
        for cy in ys {
            for cx in xs.clone() {
                missing += u32::from(!self.pins((place, ((cy - y0) * k + (cx - x0)) as u32)));
            }
        }
        missing
    }
}

/// The side of a plan's chunks: its tiles', or 256, whichever is less.
fn chunk_side(plan: &Plan<'_>) -> u32 {
    plan.tile_size().side().min(CHUNK)
}

/// How many chunks `side` pixels square `rect` reaches.
fn chunks_reached(rect: Rect, side: u32) -> u64 {
    if rect.is_empty() {
        return 0;
    }
    let s = i64::from(side);
    let span = |a: i32, b: i32| ((i64::from(b) - 1).div_euclid(s) - i64::from(a).div_euclid(s) + 1) as u64;
    span(rect.x0, rect.x1) * span(rect.y0, rect.y1)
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
