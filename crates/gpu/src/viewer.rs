//! A stack drawn on the device for a view: a cache of composited tiles at mip levels, invalidated by the regions changes
//! return, and only the tiles a view reaches made and drawn (card rocketfactory-37, decision 0010). The CPU oracle is
//! `rocketfactory_raster::view::render`, which this is held to.
//!
//! The cache is one storage buffer of slots, each a tile of 256 × 256 pixels as packed half floats (512 KiB), at most
//! [`MOST_SLOTS`] of them (128 MiB, WebGPU's default largest storage binding). A level-0 tile is the raster crate's plan
//! for its rect run on the device ([`CompositePass::run_on_device`]) and packed into a slot; a coarser tile is made from
//! its four children by a 2 × 2 mean. A frame makes the tiles its view reaches that are not cached, depth first, so a
//! tile's children may be let go once it is made, and then draws the view by looking each of its pixels up in them.
//!
//! Before anything is made, a frame is held to [`View::check`], to what the device binds, and to the slots it holds at
//! once ([`View::held_at_once`]): a view refused leaves the cache as it was. The cached tiles of the view's own level
//! are then held, so that making the others never lets go of them. The tiles below them that missing ones are made
//! from are held only once they are reached, so making one may let go of another the frame then makes again. A tile
//! with nothing in it is never cached: the stack's bounds say so each frame.

use std::collections::{HashMap, HashSet};

use rocketfactory_core::Rect;
use rocketfactory_raster::view::{TileKey, VIEW_TILE, View, content};
use rocketfactory_raster::{Stack, plan};
use wgpu::util::DeviceExt as _;

use crate::composite::CompositePass;
use crate::device::{Gpu, GpuError};
use crate::shaders::shader;

/// The tile cache's passes: packing a composite into a slot, a tile from its children, and drawing a view.
pub const VIEW_WGSL: &str = r"
// rocketfactory shader: gpu.view
const SIDE: u32 = 256u;
const PIXELS: u32 = 65536u;
const EMPTY: u32 = 0xffffffffu;

// A tile's work: the slot written; for a pack, where the composite's rect falls in the tile (a tile cut where the
// canvas ends is narrower), and for a downsample its four children.
struct Job { slot: u32, left: u32, top: u32, width: u32, children: vec4<u32>, height: u32, u0: u32, u1: u32, u2: u32 }
struct ViewOf { width: u32, height: u32, cols: u32, rows: u32, tx0: i32, ty0: i32, unused: vec2<u32> }

@group(0) @binding(0) var<storage, read_write> atlas: array<u32>;
@group(0) @binding(1) var<storage, read> composited: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> job: Job;
@group(0) @binding(3) var<uniform> view: ViewOf;
@group(0) @binding(4) var<storage, read> columns: array<i32>;
@group(0) @binding(5) var<storage, read> rows: array<i32>;
@group(0) @binding(6) var<storage, read> table: array<u32>;
@group(0) @binding(7) var<storage, read_write> frame: array<vec4<f32>>;

fn texel(slot: u32, i: u32) -> vec4<f32> {
    let at = (slot * PIXELS + i) * 2u;
    return vec4<f32>(unpack2x16float(atlas[at]), unpack2x16float(atlas[at + 1u]));
}

fn put(slot: u32, i: u32, c: vec4<f32>) {
    let at = (slot * PIXELS + i) * 2u;
    atlas[at] = pack2x16float(c.rg);
    atlas[at + 1u] = pack2x16float(c.ba);
}

@compute @workgroup_size(64)
fn pack(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + id.y * 64u * 32768u;
    if i >= PIXELS {
        return;
    }
    let x = i % SIDE;
    let y = i / SIDE;
    var c = vec4<f32>(0.0);
    if x >= job.left && x < job.left + job.width && y >= job.top && y < job.top + job.height {
        c = composited[(y - job.top) * job.width + x - job.left];
    }
    put(job.slot, i, c);
}

@compute @workgroup_size(64)
fn down(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + id.y * 64u * 32768u;
    if i >= PIXELS {
        return;
    }
    let x = i % SIDE;
    let y = i / SIDE;
    let child = job.children[(x >> 7u) + 2u * (y >> 7u)];
    var c = vec4<f32>(0.0);
    if child != EMPTY {
        let cx = (x & 127u) * 2u;
        let cy = (y & 127u) * 2u;
        let a = texel(child, cy * SIDE + cx);
        let b = texel(child, cy * SIDE + cx + 1u);
        let d = texel(child, (cy + 1u) * SIDE + cx);
        let e = texel(child, (cy + 1u) * SIDE + cx + 1u);
        c = ((a + b) + (d + e)) * 0.25;
    }
    put(job.slot, i, c);
}

@compute @workgroup_size(64)
fn draw(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + id.y * 64u * 32768u;
    if i >= view.width * view.height {
        return;
    }
    let lx = columns[i % view.width];
    let ly = rows[i / view.width];
    let tx = u32((lx >> 8u) - view.tx0);
    let ty = u32((ly >> 8u) - view.ty0);
    let slot = table[ty * view.cols + tx];
    var c = vec4<f32>(0.0);
    if slot != EMPTY {
        c = texel(slot, u32(ly & 255) * SIDE + u32(lx & 255));
    }
    frame[i] = c;
}
";

/// The most slots the cache holds: 128 MiB of tiles at 512 KiB each, WebGPU's default largest storage binding.
pub const MOST_SLOTS: u32 = 256;

const EMPTY: u32 = u32::MAX;
const TILE_PIXELS: u64 = (VIEW_TILE as u64) * (VIEW_TILE as u64);

/// One dispatch into a slot of the cache.
#[derive(Clone, Copy)]
enum Job {
    /// A composite packed into `slot`, its rect at `place` in the tile: left, top, width, height.
    Pack { slot: u32, place: [u32; 4] },
    /// A tile made in `slot` from its four children.
    Down { slot: u32, children: [u32; 4] },
}

/// What a frame did: tiles made, tiles found in the cache, and tiles drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Level-0 tiles composited for it.
    pub composited: usize,
    /// Coarser tiles made from their children for it.
    pub downsampled: usize,
    /// Tiles it reached that were cached already.
    pub reused: usize,
    /// Tiles it drew from (its view's, at its level), transparent ones included.
    pub drawn: usize,
}

/// A stack drawn for views on the device, through a cache of composited tiles.
#[derive(Debug)]
pub struct Viewer {
    composite: CompositePass,
    pack: wgpu::ComputePipeline,
    down: wgpu::ComputePipeline,
    draw: wgpu::ComputePipeline,
    atlas: wgpu::Buffer,
    /// The slot of each cached tile.
    cached: HashMap<TileKey, u32>,
    holder: Vec<Option<TileKey>>,
    used: Vec<u64>,
    tick: u64,
    pinned: HashSet<u32>,
    frame: Option<(wgpu::Buffer, u32, u32)>,
    dummy: wgpu::Buffer,
}

impl Viewer {
    /// A viewer with a cache of `slots` tiles (at most [`MOST_SLOTS`]).
    ///
    /// # Errors
    ///
    /// `too_large` past [`MOST_SLOTS`], and as [`CompositePass::new`] for the shaders and pipelines.
    pub async fn new(gpu: &Gpu, slots: u32) -> Result<Self, GpuError> {
        if slots == 0 || slots > MOST_SLOTS {
            return Err(GpuError::new(
                "too_large",
                format!("a tile cache holds 1 to {MOST_SLOTS} slots, and {slots} were asked"),
            ));
        }
        let composite = CompositePass::new(gpu).await?;
        let module = gpu.load(shader("gpu.view").expect("the viewer's shader is on the list")).await?;
        let mut pipelines = Vec::with_capacity(3);
        for entry in ["pack", "down", "draw"] {
            let what = format!("the viewer's {entry} pipeline");
            let made = gpu
                .validated("pass_refused", &what, |device| {
                    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                        label: Some(entry),
                        layout: None,
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        cache: None,
                    })
                })
                .await?;
            pipelines.push(made);
        }
        let draw = pipelines.pop().expect("three made");
        let down = pipelines.pop().expect("three made");
        let pack = pipelines.pop().expect("three made");
        let atlas = gpu
            .validated("pass_refused", "the tile cache", |device| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("tile cache"),
                    size: u64::from(slots) * TILE_PIXELS * 8,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                })
            })
            .await?;
        let dummy = gpu.device().create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("nothing"),
            contents: &[0; 32],
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::UNIFORM,
        });
        Ok(Self {
            composite,
            pack,
            down,
            draw,
            atlas,
            cached: HashMap::new(),
            holder: vec![None; slots as usize],
            used: vec![0; slots as usize],
            tick: 0,
            pinned: HashSet::new(),
            frame: None,
            dummy,
        })
    }

    /// Tiles cached, each in a slot. A tile with nothing in it is never cached: it is known by the stack's bounds.
    #[must_use]
    pub fn cached_tiles(&self) -> usize {
        self.cached.len()
    }

    /// Lets go of every cached tile, at every level, that covers any of `region`: what a change returned. The next
    /// frame makes those it reaches again, from the stack as it is then.
    pub fn invalidate(&mut self, region: Rect) {
        if region.is_empty() {
            return;
        }
        let gone: Vec<TileKey> =
            self.cached.keys().filter(|key| !key.rect().intersect(region).is_empty()).copied().collect();
        for key in gone {
            if let Some(slot) = self.cached.remove(&key) {
                self.holder[slot as usize] = None;
            }
        }
    }

    /// Draws `stack` for `view`: makes the tiles it reaches that are not cached, then the frame, and submits the
    /// work without waiting for it ([`Viewer::finish`] waits; [`Viewer::read_frame`] reads it back).
    ///
    /// # Errors
    ///
    /// `too_large` where the view is refused by [`View::check`], where its frame passes what the device binds at
    /// once, or where it needs more slots at once than the cache has ([`View::held_at_once`]): each refused before
    /// anything is made, the cache as it was. Then as [`CompositePass::run_on_device`] for each tile composited.
    pub async fn draw(&mut self, gpu: &Gpu, stack: &Stack, view: &View) -> Result<FrameStats, GpuError> {
        let mut stats = FrameStats::default();
        let bounds = content(stack);
        let keys = self.drawable(gpu, view, bounds)?;
        // A frame that failed may have left tiles held. What the frame reads that is cached is held before anything
        // is made, so that making the rest never lets go of it.
        self.pinned.clear();
        for key in &keys {
            if let Some(&slot) = self.cached.get(key) {
                self.pinned.insert(slot);
            }
        }
        stats.drawn = keys.len();
        for key in &keys {
            let slot = self.ensure(gpu, stack, bounds, *key, &mut stats).await?;
            if slot != EMPTY {
                self.pinned.insert(slot);
            }
        }
        let table: Vec<u32> = keys.iter().map(|key| self.cached.get(key).copied().unwrap_or(EMPTY)).collect();
        self.pinned.clear();
        let (tx0, ty0) = keys.first().map_or((0, 0), |key| (key.x, key.y));
        let cols = keys.iter().filter(|key| key.y == ty0).count() as u32;
        let rows = (keys.len() as u32).checked_div(cols).unwrap_or(0);
        self.draw_frame(gpu, view, &table, [tx0, ty0], [cols, rows]).await?;
        Ok(stats)
    }

    /// The view's tiles, once it is known it can be drawn: refused in a sentence where it cannot.
    fn drawable(&self, gpu: &Gpu, view: &View, bounds: Rect) -> Result<Vec<TileKey>, GpuError> {
        view.check().map_err(|e| GpuError::new("too_large", e.to_string()))?;
        let frame = u64::from(view.width) * u64::from(view.height) * 16;
        let binds = gpu.device().limits().max_storage_buffer_binding_size;
        if frame > binds {
            return Err(GpuError::new(
                "too_large",
                format!(
                    "a frame of {} × {} is {frame} bytes, more than {} binds at once ({binds})",
                    view.width,
                    view.height,
                    gpu.adapter()
                ),
            ));
        }
        let keys = view.tiles();
        let shown = keys.iter().filter(|key| !key.rect().intersect(bounds).is_empty()).count() as u64;
        let needed = View::held_at_once(shown, view.level());
        if needed > self.holder.len() as u64 {
            return Err(GpuError::new(
                "too_large",
                format!(
                    "the view needs {needed} slots of the tile cache at once ({shown} tiles at level {}), and it has {}: draw a smaller view or give the cache more",
                    view.level(),
                    self.holder.len()
                ),
            ));
        }
        Ok(keys)
    }

    /// Waits for the work submitted to finish: a frame's time ends here.
    ///
    /// # Errors
    ///
    /// `readback_failed` where the device cannot be waited for.
    pub fn finish(&self, gpu: &Gpu) -> Result<(), GpuError> {
        gpu.device()
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .map(|_| ())
            .map_err(|e| GpuError::new("readback_failed", format!("waiting for {} failed: {e}", gpu.adapter())))
    }

    /// The last frame drawn, read back: premultiplied, row by row.
    ///
    /// # Errors
    ///
    /// `readback_failed` where there is no frame or it cannot be read.
    pub async fn read_frame(&self, gpu: &Gpu) -> Result<Vec<[f32; 4]>, GpuError> {
        let Some((frame, _, _)) = &self.frame else {
            return Err(GpuError::new("readback_failed", "no frame has been drawn"));
        };
        let staging = gpu
            .validated("readback_failed", "the frame's readback", |device| {
                let staging = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("frame readback"),
                    size: frame.size(),
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                encoder.copy_buffer_to_buffer(frame, 0, &staging, 0, None);
                gpu.queue.submit([encoder.finish()]);
                staging
            })
            .await?;
        let bytes = gpu.read(&staging).await?;
        let (words, _) = bytes.as_chunks::<4>();
        let (pixels, _) = words.as_chunks::<4>();
        Ok(pixels.iter().map(|pixel| pixel.map(f32::from_le_bytes)).collect())
    }

    /// Tile `key` in the cache, made if it is not (and whatever it is made from), depth first; its slot, or `EMPTY`.
    async fn ensure(
        &mut self,
        gpu: &Gpu,
        stack: &Stack,
        bounds: Rect,
        key: TileKey,
        stats: &mut FrameStats,
    ) -> Result<u32, GpuError> {
        if let Some(slot) = self.cached.get(&key).copied() {
            stats.reused += 1;
            self.touch(slot);
            return Ok(slot);
        }
        // Each entry: a tile, and whether its children have been asked for. A tile with nothing in it is not made.
        let mut work = vec![(key, false)];
        while let Some((at, asked)) = work.pop() {
            if self.cached.contains_key(&at) || at.rect().intersect(bounds).is_empty() {
                continue;
            }
            match at.children() {
                None => {
                    let slot = self.composite_into(gpu, stack, at).await?;
                    self.keep(at, slot);
                    stats.composited += 1;
                }
                Some(children) if !asked => {
                    work.push((at, true));
                    for child in children {
                        match self.cached.get(&child).copied() {
                            Some(slot) => {
                                // Found now, held until its parent is made from it.
                                self.pinned.insert(slot);
                                self.touch(slot);
                                stats.reused += 1;
                            }
                            None => work.push((child, false)),
                        }
                    }
                }
                Some(children) => {
                    let slots = children.map(|child| self.cached.get(&child).copied().unwrap_or(EMPTY));
                    let slot = self.slot()?;
                    self.run(gpu, Job::Down { slot, children: slots }, None).await?;
                    for child in slots.into_iter().filter(|s| *s != EMPTY) {
                        self.pinned.remove(&child);
                    }
                    self.keep(at, slot);
                    stats.downsampled += 1;
                }
            }
        }
        Ok(self.cached.get(&key).copied().unwrap_or(EMPTY))
    }

    /// A level-0 tile composited on the device and packed into a new slot, each pixel at its place in the tile.
    async fn composite_into(&mut self, gpu: &Gpu, stack: &Stack, key: TileKey) -> Result<u32, GpuError> {
        let rect = key.rect();
        let plan = plan(stack, rect)
            .map_err(|e| GpuError::new("pass_refused", format!("the tile {key:?} could not be planned: {e}")))?;
        let result = self.composite.run_on_device(gpu, &plan).await?;
        let slot = self.slot()?;
        let (ox, oy) = key.origin();
        let place = [(i64::from(rect.x0) - ox) as u32, (i64::from(rect.y0) - oy) as u32, rect.width(), rect.height()];
        self.run(gpu, Job::Pack { slot, place }, result.as_ref()).await?;
        Ok(slot)
    }

    /// A free slot, or the one least lately used that no tile of this frame holds, its tile let go.
    fn slot(&mut self) -> Result<u32, GpuError> {
        let free = self.holder.iter().position(Option::is_none);
        let slot = match free {
            Some(slot) => slot,
            None => (0..self.holder.len())
                .filter(|s| !self.pinned.contains(&(*s as u32)))
                .min_by_key(|s| self.used[*s])
                .ok_or_else(|| {
                    GpuError::new(
                        "too_large",
                        format!("all {} slots of the tile cache hold tiles this frame needs: draw a smaller view or give the cache more", self.holder.len()),
                    )
                })?,
        };
        if let Some(old) = self.holder[slot].take() {
            self.cached.remove(&old);
        }
        // Held until the frame is drawn, or its parent made from it.
        self.pinned.insert(slot as u32);
        Ok(slot as u32)
    }

    fn keep(&mut self, key: TileKey, slot: u32) {
        self.holder[slot as usize] = Some(key);
        self.cached.insert(key, slot);
        self.touch(slot);
    }

    fn touch(&mut self, slot: u32) {
        self.tick += 1;
        self.used[slot as usize] = self.tick;
    }

    /// One pack (from `composited`) or downsample dispatch.
    async fn run(&self, gpu: &Gpu, job: Job, composited: Option<&wgpu::Buffer>) -> Result<(), GpuError> {
        let (packing, words) = match job {
            Job::Pack { slot, place: [left, top, width, height] } => {
                (true, [slot, left, top, width, EMPTY, EMPTY, EMPTY, EMPTY, height, 0, 0, 0])
            }
            Job::Down { slot, children: [a, b, c, d] } => (false, [slot, 0, 0, 0, a, b, c, d, 0, 0, 0, 0]),
        };
        let job: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        gpu.validated("pass_refused", "a tile of the cache", |device| {
            let job = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("job"),
                contents: &job,
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: self.atlas.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: job.as_entire_binding() },
            ];
            let pipeline = if packing { &self.pack } else { &self.down };
            if packing {
                entries.push(wgpu::BindGroupEntry {
                    binding: 1,
                    resource: composited.unwrap_or(&self.dummy).as_entire_binding(),
                });
            }
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tile"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups((TILE_PIXELS / 64) as u32, 1, 1);
            }
            gpu.queue.submit([encoder.finish()]);
        })
        .await
    }

    async fn draw_frame(
        &mut self,
        gpu: &Gpu,
        view: &View,
        table: &[u32],
        [tx0, ty0]: [i32; 2],
        [cols, rows]: [u32; 2],
    ) -> Result<(), GpuError> {
        let (width, height) = (view.width, view.height);
        let pixels = u64::from(width) * u64::from(height);
        if pixels == 0 {
            return Ok(());
        }
        if self.frame.as_ref().is_none_or(|(_, w, h)| (*w, *h) != (width, height)) {
            let frame = gpu
                .validated("too_large", "the frame", |device| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("frame"),
                        size: pixels * 16,
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                        mapped_at_creation: false,
                    })
                })
                .await?;
            self.frame = Some((frame, width, height));
        }
        let (frame, _, _) = self.frame.as_ref().expect("made above");
        let ints = |v: &[i32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let mut params = Vec::with_capacity(32);
        for v in [width, height, cols, rows] {
            params.extend(v.to_le_bytes());
        }
        params.extend(tx0.to_le_bytes());
        params.extend(ty0.to_le_bytes());
        params.extend([0u8; 8]);
        let (columns, rows_of) = (ints(&view.columns()), ints(&view.rows()));
        let table: Vec<u8> =
            if table.is_empty() { vec![0xff; 4] } else { table.iter().flat_map(|s| s.to_le_bytes()).collect() };
        gpu.validated("pass_refused", "the frame", |device| {
            let make = |label: &str, contents: &[u8], usage| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
            };
            let params = make("view", &params, wgpu::BufferUsages::UNIFORM);
            let columns = make("columns", &columns, wgpu::BufferUsages::STORAGE);
            let rows = make("rows", &rows_of, wgpu::BufferUsages::STORAGE);
            let table = make("tiles", &table, wgpu::BufferUsages::STORAGE);
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("draw"),
                layout: &self.draw.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.atlas.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: columns.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: rows.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: table.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 7, resource: frame.as_entire_binding() },
                ],
            });
            let groups = pixels.div_ceil(64) as u32;
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                pass.set_pipeline(&self.draw);
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups(groups.min(32768), groups.div_ceil(32768), 1);
            }
            gpu.queue.submit([encoder.finish()]);
        })
        .await
    }
}
