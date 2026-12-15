//! A selection's feather on the device: the raster crate's laid-out [`Feather`] made there, a batch of tiles at a
//! time, read back to be put in place by `Selection::apply_feather`.
//!
//! The selection's tiles are sent once and kept on the device between calls, two words to a `u32`, found again by
//! their stored pixels, so a selection feathered again sends only the tiles that changed. A tile all one word is that
//! word alone in a table of each made tile's neighbours; no window is sent. Each tile's window is gathered there: a
//! workgroup a row loads the row's window from the tiles into workgroup memory and sums its taps from there, then a
//! workgroup a pair of columns does the same down them. Each sum runs over its taps in the CPU's order, from `−reach`,
//! and is rounded as the CPU rounds it, so the device is held to [`Feather::blur`], the CPU's oracle, within a word of
//! a sum fused differently.

use std::collections::{HashMap, HashSet};

use rocketfactory_core::parallel;
use rocketfactory_raster::{Feather, Held, Source};
use wgpu::util::DeviceExt as _;

use crate::composite::MOST_PIXELS;
use crate::device::{Gpu, GpuError};
use crate::display::le_bytes;
use crate::paint::work_done;
use crate::shaders::shader;

/// The feather's two passes: across each window's rows, then down the tile's columns, each from workgroup memory.
pub const FEATHER_WGSL: &str = r"
// rocketfactory shader: gpu.feather
struct Shape { side: u32, reach: u32, taps: u32, near: u32 }

@group(0) @binding(0) var<uniform> shape: Shape;
@group(0) @binding(1) var<storage, read> weights: array<f32>;
@group(0) @binding(2) var<storage, read> words: array<u32>;
@group(0) @binding(3) var<storage, read> table: array<u32>;
@group(0) @binding(4) var<storage, read_write> across: array<f32>;
@group(0) @binding(5) var<storage, read_write> down: array<u32>;

// A row or two columns of a window, and the taps: 14 KiB, within WebGPU's default 16.
var<workgroup> line: array<f32, 3072>;
var<workgroup> taps: array<f32, 512>;

const ONE_WORD: u32 = 0x80000000u;

fn tiles_down(v: i32, side: i32) -> i32 {
    return select(v / side, (v - side + 1) / side, v < 0);
}

// The word at (x, y) from made tile t's own corner, from the tiles about it: a tile kept as one word is that word in
// its entry; another is its slot among the words, two words to a u32, the first in the low half.
fn word_at(t: u32, x: i32, y: i32) -> f32 {
    let side = i32(shape.side);
    let n = i32(shape.near);
    let tx = tiles_down(x, side);
    let ty = tiles_down(y, side);
    let around = 2u * shape.near + 1u;
    let entry = table[t * around * around + u32(ty + n) * around + u32(tx + n)];
    if (entry & ONE_WORD) != 0u {
        return f32(entry & 0xffffu);
    }
    let i = u32(y - ty * side) * shape.side + u32(x - tx * side);
    let pair = words[entry * (shape.side * shape.side / 2u) + i / 2u];
    return f32((pair >> ((i % 2u) * 16u)) & 0xffffu);
}

fn load_taps(lid: u32) {
    for (var k = lid; k < shape.taps; k = k + 256u) {
        taps[k] = weights[k];
    }
}

// Workgroup (row of the window, made tile): the row's span from the tiles, then each column's sum across it.
@compute @workgroup_size(256)
fn blur_across(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let row = wg.x;
    let t = wg.y;
    let span = shape.side + 2u * shape.reach;
    let r = i32(shape.reach);
    for (var i = lid; i < span; i = i + 256u) {
        line[i] = word_at(t, i32(i) - r, i32(row) - r);
    }
    load_taps(lid);
    workgroupBarrier();
    for (var x = lid; x < shape.side; x = x + 256u) {
        var sum = 0.0;
        for (var k = 0u; k < shape.taps; k = k + 1u) {
            sum = sum + taps[k] * line[x + k];
        }
        across[(t * span + row) * shape.side + x] = sum;
    }
}

// Workgroup (pair of columns, made tile): both columns of the blur across, then each row's sum down them, rounded to
// the nearest word as the CPU rounds, the pair's two words to one u32.
@compute @workgroup_size(256)
fn blur_down(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let x = wg.x * 2u;
    let t = wg.y;
    let span = shape.side + 2u * shape.reach;
    for (var i = lid; i < 2u * span; i = i + 256u) {
        let row = i % span;
        line[i] = across[(t * span + row) * shape.side + x + i / span];
    }
    load_taps(lid);
    workgroupBarrier();
    for (var y = lid; y < shape.side; y = y + 256u) {
        var left = 0.0;
        var right = 0.0;
        for (var k = 0u; k < shape.taps; k = k + 1u) {
            left = left + taps[k] * line[y + k];
            right = right + taps[k] * line[span + y + k];
        }
        let a = u32(clamp(left + 0.5, 0.0, 65535.0));
        let b = u32(clamp(right + 0.5, 0.0, 65535.0));
        down[t * (shape.side * shape.side / 2u) + (y * shape.side + x) / 2u] = a | (b << 16u);
    }
}
";

/// The longest window row the shader's workgroup memory holds, two columns of it in the pass down.
const MOST_SPAN: u32 = 1536;
/// The most taps it holds.
const MOST_TAPS: usize = 512;
/// The largest storage binding a device gives by default: 128 MiB.
const BINDING: u64 = (MOST_PIXELS * 16) as u64;
/// A one-word tile's entry in the table: its word in the low half.
const ONE_WORD: u32 = 0x8000_0000;

/// The feather's passes as compute pipelines, and what it keeps on the device between calls: the tiles it was sent,
/// found again by their stored pixels ([`Held`]), and the buffers its work is done in.
///
/// A selection feathered again sends only the tiles that changed since, and a tile shared between selections, or
/// between places in one, is sent once. Up to 1,024 tiles of 256 are kept (128 MiB), fewer as
/// [`FeatherPass::keep_at_most`] says, the tile used longest ago giving way first; with the buffers, the device holds
/// at most 512 MiB between calls, and [`FeatherPass::forget`] lets it all go.
#[derive(Debug)]
pub struct FeatherPass {
    across: wgpu::ComputePipeline,
    down: wgpu::ComputePipeline,
    kept: Kept,
}

/// What a feather keeps on the device between calls.
#[derive(Debug, Default)]
struct Kept {
    /// The side of the tiles kept: tiles of another side let every one go.
    side: u32,
    /// The tiles, a slot each, two words to a `u32`.
    tiles: Option<wgpu::Buffer>,
    /// What each slot holds and when it was last read; `None` where it is free.
    slots: Vec<Option<(Held, u64)>>,
    /// The slot of each tile kept.
    found: HashMap<Held, u32>,
    /// The most slots, where fewer than the binding takes are wanted.
    most: Option<usize>,
    /// Counts the groups run, for which tile was read longest ago.
    group: u64,
    /// The blur across of a batch, the words made by a group and where they are read back from.
    across: Option<wgpu::Buffer>,
    down: Option<wgpu::Buffer>,
    staging: Option<wgpu::Buffer>,
}

/// What one made tile holds at most while it is made: on the device its blur across (four bytes a value), its words
/// made and their readback (two bytes a word each) and its row of the table; on the host its read-back words, as bytes
/// and as words. The tiles it reads are kept apart ([`FeatherPass`]).
#[must_use]
pub fn feather_bytes_a_tile(feather: &Feather) -> u64 {
    let (span, side) = (u64::from(feather.span()), u64::from(feather.side()));
    let around = u64::from(2 * feather.near() + 1).pow(2);
    span * side * 4 + side * side * (2 + 2) + around * 4 + side * side * (2 + 2)
}

/// A group of made tiles run together: every tile they read is kept at once, and their words are read back at once.
#[derive(Default)]
struct Group {
    /// The made tiles, by their index in the feather.
    made: Vec<usize>,
    /// Each made tile's neighbours, a row of the table each.
    table: Vec<u32>,
    /// The tiles to send before the group runs: the slot and the tile's words.
    sends: Vec<(u32, Vec<u16>)>,
    /// The kept tiles the group reads.
    reads: HashSet<Held>,
}

impl FeatherPass {
    /// The pipelines, from the shader `gpu.feather` on the list, with nothing kept yet.
    ///
    /// # Errors
    ///
    /// `shader_refused` when the device will not compile the shader, `pass_refused` when it will not make a pipeline.
    pub async fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        let module = gpu.load(shader("gpu.feather").expect("the pass's shader is on the list")).await?;
        let pipeline = |entry: &'static str| {
            gpu.validated("pass_refused", "the feather's pipeline", |device| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                })
            })
        };
        Ok(Self { across: pipeline("blur_across").await?, down: pipeline("blur_down").await?, kept: Kept::default() })
    }

    /// Keeps at most `tiles` of the selection's tiles on the device from now on, letting go what it keeps now. A
    /// feather reads up to 49 tiles for one it makes, so fewer than that is refused when it runs.
    pub fn keep_at_most(&mut self, tiles: usize) {
        self.forget();
        self.kept.most = Some(tiles);
    }

    /// Lets go every tile and buffer kept on the device: the next feather sends every tile it reads again.
    pub fn forget(&mut self) {
        let most = self.kept.most;
        self.kept = Kept { most, ..Kept::default() };
    }

    /// The bytes held on the device between calls: the tiles kept and the buffers kept for the work.
    #[must_use]
    pub fn kept_bytes(&self) -> u64 {
        let kept = &self.kept;
        [&kept.tiles, &kept.across, &kept.down, &kept.staging].into_iter().flatten().map(wgpu::Buffer::size).sum()
    }

    /// Every tile of `feather` made on the device, in its order, each [`Feather::side`] squared words, for
    /// `Selection::apply_feather`. The tiles it reads are sent once and kept ([`FeatherPass`]); as many tiles are made
    /// at once as the largest storage binding (128 MiB) holds the words of and the tiles kept hold the reads of.
    ///
    /// # Errors
    ///
    /// `too_large` where a window is longer than the shader holds, or the tiles kept are too few for the tiles one
    /// made tile reads, refused before anything is created; `pass_refused` when the device refuses the work,
    /// `out_of_memory` when it runs out, and `readback_failed` when a result cannot be read. After any of the last
    /// three, nothing is kept.
    ///
    /// Dropped before it ends, as where a radius is dragged on and the answer is no longer wanted, it leaves the pass
    /// as ready as it was: the tiles it sent are kept, and the next call reads back through the same buffer.
    pub async fn run(&mut self, gpu: &Gpu, feather: &Feather) -> Result<Vec<Vec<u16>>, GpuError> {
        self.made(gpu, feather, None).await
    }

    /// As [`FeatherPass::run`], with how long each part took ([`FeatherTimes`]): the device is waited for between
    /// the parts, so the whole may take a little longer.
    ///
    /// # Errors
    ///
    /// As [`FeatherPass::run`].
    pub async fn run_timed(&mut self, gpu: &Gpu, feather: &Feather) -> Result<(Vec<Vec<u16>>, FeatherTimes), GpuError> {
        let mut times = FeatherTimes::default();
        let made = self.made(gpu, feather, Some(&mut times)).await?;
        Ok((made, times))
    }

    async fn made(
        &mut self,
        gpu: &Gpu,
        feather: &Feather,
        mut times: Option<&mut FeatherTimes>,
    ) -> Result<Vec<Vec<u16>>, GpuError> {
        if feather.span() > MOST_SPAN || feather.weights().len() > MOST_TAPS {
            return Err(GpuError::new(
                "too_large",
                format!("a window of {} pixels is longer than the feather's pass holds ({MOST_SPAN})", feather.span()),
            ));
        }
        let tile_bytes = u64::from(feather.side()).pow(2) * 2;
        let around = (2 * feather.near() as usize + 1).pow(2);
        let slots = self.kept.most.unwrap_or(usize::MAX).min((BINDING / tile_bytes) as usize);
        if slots < around {
            return Err(GpuError::new(
                "too_large",
                format!("a made tile reads up to {around} tiles, more than the {slots} kept on the device: keep more"),
            ));
        }
        if self.kept.side != feather.side() {
            self.forget();
            self.kept.side = feather.side();
        }
        // A group's words are bound at once in the pass down; a batch's blur across is, and a dispatch takes at
        // most 65,535 tiles along a side.
        let group_most = (BINDING / tile_bytes) as usize;
        let span_bytes = u64::from(feather.span()) * u64::from(feather.side()) * 4;
        let batch = ((BINDING / span_bytes) as usize).min(group_most).min(65_535);
        let mut made = Vec::with_capacity(feather.tiles());
        let mut group = Group::default();
        let mut started = Stopwatch::start();
        for i in 0..feather.tiles() {
            let reads = self.reads(feather, i);
            let more = reads.iter().filter(|held| !group.reads.contains(*held)).count();
            if group.made.len() == group_most || group.reads.len() + more > slots {
                add(&mut times, |t| t.gather += started.seconds());
                let result = self.group(gpu, feather, &group, batch, &mut times).await;
                made.extend(self.unless_failed(result)?);
                group = Group::default();
                started = Stopwatch::start();
            }
            if group.made.is_empty() {
                self.kept.group += 1;
            }
            self.gather(feather, i, &mut group, slots, &mut times);
        }
        if !group.made.is_empty() {
            add(&mut times, |t| t.gather += started.seconds());
            let result = self.group(gpu, feather, &group, batch, &mut times).await;
            made.extend(self.unless_failed(result)?);
        }
        Ok(made)
    }

    /// Whatever failed, nothing is kept after it: what the device holds can no longer be known.
    fn unless_failed<T>(&mut self, result: Result<T, GpuError>) -> Result<T, GpuError> {
        if result.is_err() {
            self.forget();
        }
        result
    }

    /// The tiles kept on the device that made tile `i` reads.
    fn reads(&self, feather: &Feather, i: usize) -> Vec<Held> {
        let near = feather.near() as i32;
        let (ty, tx) = feather.key(i);
        let mut reads = Vec::new();
        for dy in -near..=near {
            for dx in -near..=near {
                if let Some(held) = feather.held((ty + dy, tx + dx)) {
                    reads.push(held);
                }
            }
        }
        reads
    }

    /// Made tile `i` into `group`: its row of the table, each tile it reads found among those kept or given a slot
    /// and sent.
    fn gather(
        &mut self,
        feather: &Feather,
        i: usize,
        group: &mut Group,
        slots: usize,
        times: &mut Option<&mut FeatherTimes>,
    ) {
        let near = feather.near() as i32;
        let (ty, tx) = feather.key(i);
        let (mut sent, mut kept) = (0, 0);
        for dy in -near..=near {
            for dx in -near..=near {
                let key = (ty + dy, tx + dx);
                let entry = match feather.held(key) {
                    None => match feather.source(key) {
                        Source::One(word) => ONE_WORD | u32::from(word),
                        Source::Each(_) => unreachable!("a tile with each pixel's word is held"),
                    },
                    Some(held) => {
                        let fresh = group.reads.insert(held.clone());
                        let group_now = self.kept.group;
                        match self.kept.found.get(&held) {
                            Some(slot) => {
                                self.kept.slots[*slot as usize].as_mut().expect("a slot found holds a tile").1 =
                                    group_now;
                                kept += usize::from(fresh);
                                *slot
                            }
                            None => {
                                let slot = self.free_slot(slots);
                                let Source::Each(words) = feather.source(key) else {
                                    unreachable!("a held tile has each pixel's word")
                                };
                                self.kept.slots[slot as usize] = Some((held.clone(), group_now));
                                self.kept.found.insert(held, slot);
                                group.sends.push((slot, words));
                                sent += 1;
                                slot
                            }
                        }
                    }
                };
                group.table.push(entry);
            }
        }
        group.made.push(i);
        add(times, |t| {
            t.tiles_sent += sent;
            t.tiles_kept += kept;
        });
    }

    /// A slot for a tile not kept: a free one, or the one of a tile no selection has any more, or the one read longest
    /// ago by a group before this one.
    fn free_slot(&mut self, slots: usize) -> u32 {
        let kept = &mut self.kept;
        let now = kept.group;
        let slot = if let Some(free) = kept.slots.iter().position(Option::is_none) {
            free
        } else if kept.slots.len() < slots {
            kept.slots.push(None);
            kept.slots.len() - 1
        } else {
            let gone = kept.slots.iter().position(|s| s.as_ref().is_some_and(|(held, _)| !held.alive()));
            gone.unwrap_or_else(|| {
                let (oldest, _) = kept
                    .slots
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| s.as_ref().map(|(_, used)| (i, *used)))
                    .filter(|(_, used)| *used < now)
                    .min_by_key(|(_, used)| *used)
                    .expect("a group reads no more tiles than are kept");
                oldest
            })
        };
        if let Some((held, _)) = kept.slots[slot].take() {
            kept.found.remove(&held);
        }
        slot as u32
    }

    /// One group made on the device and read back: its tiles sent, its batches run, its words read.
    async fn group(
        &mut self,
        gpu: &Gpu,
        feather: &Feather,
        group: &Group,
        batch: usize,
        times: &mut Option<&mut FeatherTimes>,
    ) -> Result<Vec<Vec<u16>>, GpuError> {
        let side = feather.side() as usize;
        let tile_bytes = (side * side * 2) as u64;
        let span = feather.span() as usize;
        let count = group.made.len();
        let around = (2 * feather.near() as usize + 1).pow(2);
        let device = gpu.device();
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);

        // The upload: room for the tiles kept and the work, and the tiles not kept yet sent.
        let started = Stopwatch::start();
        let slots = self.kept.slots.len().max(1) as u64;
        gpu.validated("pass_refused", "the feather's buffers", |device| {
            let kept = &mut self.kept;
            let held = kept.tiles.as_ref().map_or(0, wgpu::Buffer::size);
            if held < slots * tile_bytes {
                let grown =
                    blank(device, "feather tiles kept", slots * tile_bytes, STORAGE | wgpu::BufferUsages::COPY_SRC);
                if let Some(old) = &kept.tiles {
                    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                    encoder.copy_buffer_to_buffer(old, 0, &grown, 0, None);
                    gpu.queue.submit([encoder.finish()]);
                }
                kept.tiles = Some(grown);
            }
            room(device, &mut kept.across, "feather across", (batch.min(count) * span * side * 4) as u64, STORAGE);
            room(
                device,
                &mut kept.down,
                "feather down",
                count as u64 * tile_bytes,
                STORAGE | wgpu::BufferUsages::COPY_SRC,
            );
            let readback = wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST;
            room(device, &mut kept.staging, "feather readback", count as u64 * tile_bytes, readback);
            let tiles = kept.tiles.as_ref().expect("made above");
            for (slot, words) in &group.sends {
                let pairs = words.as_chunks::<2>().0.iter().map(|[a, b]| u32::from(*a) | (u32::from(*b) << 16));
                gpu.queue.write_buffer(
                    tiles,
                    u64::from(*slot) * tile_bytes,
                    &le_bytes(&pairs.collect::<Vec<_>>(), u32::to_le_bytes),
                );
            }
        })
        .await?;
        if times.is_some() {
            gpu.queue.submit([]);
            work_done(gpu).await?;
        }
        add(times, |t| t.upload += started.seconds());

        // The passes, a batch at a time, the device's own time between their timestamps where it has them.
        let started = Stopwatch::start();
        let batches: Vec<&[usize]> = group.made.chunks(batch).collect();
        let stamps = (times.is_some() && gpu.timestamps()).then(|| {
            let queries = 2 * batches.len() as u32;
            let set = device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("feather times"),
                ty: wgpu::QueryType::Timestamp,
                count: queries,
            });
            let size = u64::from(queries) * 8;
            let resolved =
                blank(device, "feather times", size, wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
            let read =
                blank(device, "feather times read", size, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
            (set, resolved, read)
        });
        let kept = &self.kept;
        let (tiles, across, down, staging) = (
            kept.tiles.as_ref().expect("made with the group"),
            kept.across.as_ref().expect("made with the group"),
            kept.down.as_ref().expect("made with the group"),
            kept.staging.as_ref().expect("made with the group"),
        );
        let made_bytes = count as u64 * tile_bytes;
        gpu.validated("pass_refused", "the feather", |device| {
            let shape = [feather.side(), feather.reach(), feather.weights().len() as u32, feather.near()];
            let shape = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("feather shape"),
                contents: &le_bytes(&shape, u32::to_le_bytes),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let weights = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("feather weights"),
                contents: &le_bytes(feather.weights(), f32::to_le_bytes),
                usage: STORAGE,
            });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            let mut first = 0;
            for (b, made) in batches.iter().enumerate() {
                let rows = &group.table[first * around..(first + made.len()) * around];
                let table = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("feather table"),
                    contents: &le_bytes(rows, u32::to_le_bytes),
                    usage: STORAGE,
                });
                let words = wgpu::BufferBinding {
                    buffer: down,
                    offset: first as u64 * tile_bytes,
                    size: wgpu::BufferSize::new(made.len() as u64 * tile_bytes),
                };
                let passes = [
                    (
                        &self.across,
                        vec![
                            (0, shape.as_entire_binding()),
                            (1, weights.as_entire_binding()),
                            (2, tiles.as_entire_binding()),
                            (3, table.as_entire_binding()),
                            (4, across.as_entire_binding()),
                        ],
                        span,
                        0,
                    ),
                    (
                        &self.down,
                        vec![
                            (0, shape.as_entire_binding()),
                            (1, weights.as_entire_binding()),
                            (4, across.as_entire_binding()),
                            (5, wgpu::BindingResource::Buffer(words)),
                        ],
                        side / 2,
                        1,
                    ),
                ];
                for (pipeline, bound, groups, end) in passes {
                    let entries: Vec<wgpu::BindGroupEntry<'_>> = bound
                        .into_iter()
                        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                        .collect();
                    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("feather"),
                        layout: &pipeline.get_bind_group_layout(0),
                        entries: &entries,
                    });
                    let index = 2 * b as u32 + end;
                    let timestamp_writes = stamps.as_ref().map(|(set, _, _)| wgpu::ComputePassTimestampWrites {
                        query_set: set,
                        beginning_of_pass_write_index: (end == 0).then_some(index),
                        end_of_pass_write_index: (end == 1).then_some(index),
                    });
                    let mut pass = encoder
                        .begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("feather"), timestamp_writes });
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.dispatch_workgroups(groups as u32, made.len() as u32, 1);
                }
                first += made.len();
            }
            if let Some((set, resolved, read)) = &stamps {
                encoder.resolve_query_set(set, 0..2 * batches.len() as u32, resolved, 0);
                encoder.copy_buffer_to_buffer(resolved, 0, read, 0, None);
            }
            if times.is_none() {
                encoder.copy_buffer_to_buffer(down, 0, staging, 0, made_bytes);
            }
            gpu.queue.submit([encoder.finish()]);
        })
        .await?;
        if times.is_some() {
            work_done(gpu).await?;
        }
        add(times, |t| t.passes += started.seconds());
        if let Some((_, _, read)) = &stamps {
            let bytes = gpu.read(read).await?;
            let ticks: Vec<u64> = bytes.as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b)).collect();
            let period = f64::from(gpu.queue.get_timestamp_period()) * 1e-9;
            let seconds: f64 = ticks.as_chunks::<2>().0.iter().map(|[a, b]| b.saturating_sub(*a) as f64 * period).sum();
            add(times, |t| *t.passes_on_device.get_or_insert(0.0) += seconds);
        }

        // The readback: the made words copied to where the host maps them, and read.
        let started = Stopwatch::start();
        if times.is_some() {
            gpu.validated("pass_refused", "the feather's readback", |device| {
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                encoder.copy_buffer_to_buffer(down, 0, staging, 0, made_bytes);
                gpu.queue.submit([encoder.finish()]);
            })
            .await?;
        }
        if let Some(error) = memory.pop().await {
            return Err(GpuError::new(
                "out_of_memory",
                format!("{} ran out of memory feathering: {error}", gpu.adapter()),
            ));
        }
        // Each tile's words straight from where the readback is mapped, one copy on the host, on the machine's threads.
        let made = gpu
            .read_with(staging, made_bytes, |bytes| {
                let tiles: Vec<&[u8]> = bytes.chunks_exact(tile_bytes as usize).collect();
                parallel::map(&tiles, parallel::workers(), |tile| {
                    tile.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect::<Vec<u16>>()
                })
            })
            .await?;
        add(times, |t| {
            t.readback += started.seconds();
            t.batches += batches.len();
            t.groups += 1;
        });
        Ok(made)
    }
}

const STORAGE: wgpu::BufferUsages = wgpu::BufferUsages::STORAGE.union(wgpu::BufferUsages::COPY_DST);

/// A buffer of `bytes`, its contents whatever the device gives.
fn blank(device: &wgpu::Device, label: &str, bytes: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: bytes, usage, mapped_at_creation: false })
}

/// `kept` made to hold at least `bytes`, made again larger where it holds fewer.
fn room(device: &wgpu::Device, kept: &mut Option<wgpu::Buffer>, label: &str, bytes: u64, usage: wgpu::BufferUsages) {
    if kept.as_ref().is_none_or(|b| b.size() < bytes) {
        *kept = Some(blank(device, label, bytes, usage));
    }
}

/// Adds to the times where they are kept.
fn add(times: &mut Option<&mut FeatherTimes>, f: impl FnOnce(&mut FeatherTimes)) {
    if let Some(times) = times.as_deref_mut() {
        f(times);
    }
}

/// How long each part of a feather on the device took, in seconds, summed over its groups. Timed natively; in
/// WebAssembly, where the host has no clock to read here, every host part is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FeatherTimes {
    /// Groups run: each sends what it reads, runs its batches and is read back.
    pub groups: usize,
    /// Batches run: each a dispatch across and one down.
    pub batches: usize,
    /// Tiles sent, those read that were not kept on the device already; a tile all one word is never sent.
    pub tiles_sent: usize,
    /// Tiles read that were kept on the device from before, and not sent.
    pub tiles_kept: usize,
    /// On the host, finding the tiles a group reads, among those kept or not, and the table of their places.
    pub gather: f64,
    /// Making room on the device and sending the tiles not kept, until the device has them.
    pub upload: f64,
    /// Every batch's passes, from their submission to the device having done them.
    pub passes: f64,
    /// Every batch's passes on the device alone, between their timestamps, where the adapter has them.
    pub passes_on_device: Option<f64>,
    /// The made words copied out, mapped and read on the host.
    pub readback: f64,
}

/// A stopwatch on the host, natively; in WebAssembly it reads nothing and says 0.
#[derive(Clone, Copy)]
struct Stopwatch(#[cfg(not(target_arch = "wasm32"))] std::time::Instant);

impl Stopwatch {
    fn start() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        return Self(std::time::Instant::now());
        #[cfg(target_arch = "wasm32")]
        return Self();
    }

    fn seconds(self) -> f64 {
        #[cfg(not(target_arch = "wasm32"))]
        return self.0.elapsed().as_secs_f64();
        #[cfg(target_arch = "wasm32")]
        return 0.0;
    }
}
