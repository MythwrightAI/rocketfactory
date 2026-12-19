//! A stack drawn on the device for a view: a cache of composited tiles at mip levels, invalidated by the regions changes
//! return, and only the tiles a view reaches made and drawn (card rocketfactory-37, decision 0010). The CPU oracle is
//! `rocketfactory_raster::view::render`, which this is held to.
//!
//! The cache is one storage buffer of slots, each a tile of 256 × 256 pixels as packed half floats (512 KiB), as many
//! as the device's largest storage binding takes ([`Viewer::slots_for`]; WebGPU's default, 128 MiB, is 256), at most
//! [`MOST_SLOTS`]. A level-0 tile is the raster crate's plan for its rect run on the device
//! ([`CompositePass::run_on_device`]) and packed into a slot; a coarser tile is made from its four children by a 2 × 2
//! mean.
//!
//! Before anything is made, a frame is held to [`View::check`], to what the device binds, and to the slots it holds at
//! once ([`View::held_at_once`]): a view refused leaves the cache as it was. The cached tiles of the view's own level
//! are then held, so that making the others never lets go of them. The tiles below them that missing ones are made
//! from are held only once they are reached, until their parent is made, so making one may let go of another the frame
//! then makes again, but never of a child its parent is yet to be made from. Children made into their parent are let
//! go before any other tile (raster 7, decision 0014), so the cache keeps the coarser levels a zoom passes through over
//! level-0 tiles their parents stand for. A tile with nothing in it is never cached: the stack's bounds say so each
//! frame. A tile cut where the canvas ends is 256 pixels a side, transparent past the canvas; the canvas begins at a
//! tile's edge at every level.
//!
//! [`Viewer::draw`] makes every tile its view reaches that is not cached, depth first, then draws: the frame is the
//! oracle's, however long it takes. [`Viewer::draw_within`] (raster 6, decision 0013) makes only what a budget
//! allows, a level-0 tile a strip at a time, and draws each tile not yet made from the nearest coarser level made.

use std::collections::{HashMap, HashSet};

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::Rect;
use rocketfactory_raster::view::{TileKey, VIEW_TILE, View, content};
use rocketfactory_raster::{Format, Stack, TileSize, plan};
use wgpu::util::DeviceExt as _;

#[cfg(not(target_arch = "wasm32"))]
mod budget;
mod cost;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod timing;

pub use cost::StripCost;

use crate::composite::CompositePass;
use crate::device::{Gpu, GpuError};
use crate::shaders::shader;

/// The tile cache's passes: packing a composite into a slot, a tile from its children, and drawing a view.
pub const VIEW_WGSL: &str = r"
// rocketfactory shader: gpu.view
const SIDE: u32 = 256u;
const PIXELS: u32 = 65536u;
const EMPTY: u32 = 0xffffffffu;

// A tile's work: the slot written; for a pack, its rows, where they are in the composite (its column and the
// composite's width) and how much of them the composite covers (less where the canvas ends: transparent past it); for
// a downsample, the four children's slots.
struct Job {
    slot: u32, row0: u32, rows: u32, column: u32, stride: u32, c0: u32, c1: u32, c2: u32, c3: u32, width: u32,
    height: u32,
}
struct ViewOf { width: u32, height: u32, cols: u32, rows: u32, tx0: i32, ty0: i32, unused: vec2<u32> }

@group(0) @binding(0) var<storage, read_write> atlas: array<u32>;
@group(0) @binding(1) var<storage, read> composited: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> jobs: array<Job>;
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

// One job a workgroup layer: `id.z` is the job.
@compute @workgroup_size(64)
fn pack(@builtin(global_invocation_id) id: vec3<u32>) {
    let job = jobs[id.z];
    let i = id.x;
    if i >= job.rows * SIDE {
        return;
    }
    let x = i % SIDE;
    let y = i / SIDE;
    var c = vec4<f32>(0.0);
    if x < job.width && y < job.height {
        c = composited[y * job.stride + job.column + x];
    }
    put(job.slot, job.row0 * SIDE + i, c);
}

@compute @workgroup_size(64)
fn down(@builtin(global_invocation_id) id: vec3<u32>) {
    let job = jobs[id.z];
    let i = id.x;
    if i >= PIXELS {
        return;
    }
    let x = i % SIDE;
    let y = i / SIDE;
    let children = array<u32, 4>(job.c0, job.c1, job.c2, job.c3);
    let child = children[(x >> 7u) + 2u * (y >> 7u)];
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
    let at = (ty * view.cols + tx) * 2u;
    let slot = table[at];
    let coarser = table[at + 1u];
    var c = vec4<f32>(0.0);
    if slot != EMPTY {
        c = texel(slot, u32((ly >> coarser) & 255) * SIDE + u32((lx >> coarser) & 255));
    }
    frame[i] = c;
}
";

/// The most slots a cache holds: 2 GiB of tiles at 512 KiB each. How many a device takes is its own largest storage
/// binding ([`Viewer::slots_for`]); WebGPU's default, 128 MiB, is 256.
pub const MOST_SLOTS: u32 = 4096;

/// Bytes a slot takes: a tile of 256 × 256 pixels, eight bytes each.
pub const SLOT_BYTES: u64 = TILE_PIXELS * 8;

const EMPTY: u32 = u32::MAX;
/// The most level-0 tiles side by side composited in one run.
pub(crate) const MOST_BATCH: usize = 8;
const TILE_PIXELS: u64 = (VIEW_TILE as u64) * (VIEW_TILE as u64);

/// What a frame did: tiles made, tiles found in the cache, and tiles drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// Level-0 tiles composited for it.
    pub composited: usize,
    /// Coarser tiles made from their children for it.
    pub downsampled: usize,
    /// Tiles it reached that were cached already.
    pub reused: usize,
    /// Tiles it drew from (its view's, at its level), transparent ones included.
    pub drawn: usize,
    /// Strips of level-0 tiles composited for it (a budgeted frame composites a tile a strip at a time).
    pub strips: usize,
    /// Tiles of its view drawn from a coarser level standing in, theirs not yet made.
    pub stood_in: usize,
    /// Tiles of its view drawn as nothing, neither they nor a coarser one made yet.
    pub blank: usize,
    /// Whether every tile of its view was its own: the frame is the oracle's.
    pub sharp: bool,
    /// Milliseconds the frame spent making tiles, waited for.
    pub work_ms: f64,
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
    /// Level-0 tiles being composited a strip at a time: their slot, and the rows done.
    building: HashMap<TileKey, (u32, u32)>,
    /// What strips and a downsample have cost, lately, the second in milliseconds: for drawing within a budget, which
    /// is native alone (a browser here has no clock to budget by).
    #[cfg(not(target_arch = "wasm32"))]
    strips: StripCost,
    #[cfg(not(target_arch = "wasm32"))]
    down_ms: Option<f64>,
    /// The view drawn last, for the direction of a pan, which a budgeted frame makes tiles ahead of.
    #[cfg(not(target_arch = "wasm32"))]
    last: Option<View>,
    /// The level-0 tiles under the frame being drawn, columns then rows, end not included: a tile composited takes
    /// with it the tiles to its right among them.
    span: [i32; 4],
    /// The level of the frame being drawn.
    level: u32,
    /// Jobs of packs and downsamples, kept from one to the next.
    jobs: Option<wgpu::Buffer>,
}

// The atlas belongs to this viewer alone. WebGPU otherwise waits for garbage collection
// to release the cache (128 MiB for 256 slots). All commands using it have already been submitted.
#[cfg(target_arch = "wasm32")]
impl Drop for Viewer {
    fn drop(&mut self) {
        self.atlas.destroy();
    }
}

impl Viewer {
    /// A viewer with a cache of `slots` tiles: at most [`MOST_SLOTS`], and at most what the device's largest storage
    /// binding takes ([`Viewer::slots_for`]).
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
        let allowed = Self::slots_for(gpu, u64::MAX);
        if slots > allowed {
            return Err(GpuError::new(
                "too_large",
                format!(
                    "{} takes a tile cache of at most {allowed} slots (its largest storage binding), and {slots} were asked",
                    gpu.adapter()
                ),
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
        let mut viewer = Self {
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
            building: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            strips: StripCost::default(),
            #[cfg(not(target_arch = "wasm32"))]
            down_ms: None,
            #[cfg(not(target_arch = "wasm32"))]
            last: None,
            span: [0; 4],
            level: 0,
            jobs: None,
        };
        viewer.warm(gpu).await?;
        Ok(viewer)
    }

    /// Each pass run once on nothing and waited for: a device may compile a pipeline only when it is first
    /// dispatched (llvmpipe took 270 ms for the composite's), and that is paid here, not in the first frame.
    async fn warm(&mut self, gpu: &Gpu) -> Result<(), GpuError> {
        let stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
        let plan = plan(&stack, Rect::new(0, 0, 1, 1)).expect("one pixel of nothing is within every limit");
        let composited = self.composite.run_on_device(gpu, &plan).await?;
        self.run(gpu, true, &[[0, 0, 1, 0, 1, EMPTY, EMPTY, EMPTY, EMPTY, 1, 1]], composited.as_ref()).await?;
        self.run(gpu, false, &[down_job(0, [EMPTY; 4])?], None).await?;
        let view = View { x: 0.0, y: 0.0, scale: 1.0, width: 1, height: 1 };
        self.draw_frame(gpu, &view, &[EMPTY, 0], [0, 0], [1, 1]).await?;
        crate::paint::work_done(gpu).await?;
        self.frame = None;
        Ok(())
    }

    /// How many slots a cache on `gpu` may have within `bytes`: as many as its largest storage binding and buffer
    /// take, and `bytes`, allow, at most [`MOST_SLOTS`].
    #[must_use]
    pub fn slots_for(gpu: &Gpu, bytes: u64) -> u32 {
        let limits = gpu.limits();
        let most = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size).min(bytes);
        (most / SLOT_BYTES).min(u64::from(MOST_SLOTS)) as u32
    }

    /// Slots the cache has.
    #[must_use]
    pub fn slots(&self) -> u32 {
        self.holder.len() as u32
    }

    /// Tiles cached, each in a slot. A tile with nothing in it is never cached: it is known by the stack's bounds.
    #[must_use]
    pub fn cached_tiles(&self) -> usize {
        self.cached.len()
    }

    /// Whether tile `key` is cached.
    #[must_use]
    pub fn holds(&self, key: TileKey) -> bool {
        self.cached.contains_key(&key)
    }

    /// Lets go of tile `key` alone, if it is cached: the next frame that wants it makes it again.
    pub fn forget(&mut self, key: TileKey) {
        if let Some(slot) = self.cached.remove(&key) {
            self.holder[slot as usize] = None;
        }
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
        // A tile being composited a strip at a time, under the change, starts again.
        let stale: Vec<TileKey> =
            self.building.keys().filter(|key| !key.rect().intersect(region).is_empty()).copied().collect();
        for key in stale {
            if let Some((slot, _)) = self.building.remove(&key) {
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
        self.reclaim(keys.iter().fold(Rect::EMPTY, |area, key| area.union(key.rect())));
        self.hold(&keys);
        stats.drawn = keys.len();
        for key in &keys {
            let slot = self.ensure(gpu, stack, bounds, *key, &mut stats).await?;
            if slot != EMPTY {
                self.pinned.insert(slot);
            }
        }
        let table: Vec<u32> = keys.iter().flat_map(|key| [self.cached.get(key).copied().unwrap_or(EMPTY), 0]).collect();
        stats.sharp = true;
        self.pinned.clear();
        let (tx0, ty0) = keys.first().map_or((0, 0), |key| (key.x, key.y));
        let cols = keys.iter().filter(|key| key.y == ty0).count() as u32;
        let rows = (keys.len() as u32).checked_div(cols).unwrap_or(0);
        self.draw_frame(gpu, view, &table, [tx0, ty0], [cols, rows]).await?;
        Ok(stats)
    }

    /// Lets go of every tile being made a strip at a time outside `area`, its slot given back at once rather than in
    /// its turn: a strip begun for a view the person has since left.
    pub(crate) fn reclaim(&mut self, area: Rect) {
        let left: Vec<TileKey> =
            self.building.keys().filter(|key| key.rect().intersect(area).is_empty()).copied().collect();
        for key in left {
            if let Some((slot, _)) = self.building.remove(&key) {
                self.holder[slot as usize] = None;
            }
        }
    }

    /// The view's tiles, once it is known it can be drawn: refused in a sentence where it cannot.
    pub(crate) fn drawable(&self, gpu: &Gpu, view: &View, bounds: Rect) -> Result<Vec<TileKey>, GpuError> {
        view.check().map_err(|e| GpuError::new("too_large", e.to_string()))?;
        let frame = u64::from(view.width) * u64::from(view.height) * 16;
        let binds = gpu.limits().max_storage_buffer_binding_size;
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

    /// Holds every cached tile of `keys` before anything is made, so that making the others never lets go of one,
    /// and notes the frame's tiles for batching. What a frame that failed held is let go first.
    pub(crate) fn hold(&mut self, keys: &[TileKey]) {
        self.pinned.clear();
        for key in keys {
            if let Some(&slot) = self.cached.get(key) {
                self.pinned.insert(slot);
            }
        }
        self.span = span(keys);
        self.level = keys.first().map_or(0, |key| key.level);
    }

    /// Children made into their parent are let go before any other tile: nothing reads them again until a view at
    /// their level does, and their parent stands for them meanwhile.
    pub(crate) fn let_go_first(&mut self, children: [u32; 4]) {
        for child in children.into_iter().filter(|slot| *slot != EMPTY) {
            self.used[child as usize] = 0;
        }
    }

    /// Waits for the work submitted to finish: a frame's time ends here. Native alone: a browser's WebGPU cannot be
    /// waited on (a frame there awaits its readback).
    ///
    /// # Errors
    ///
    /// `readback_failed` where the device cannot be waited for.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn finish(&self, gpu: &Gpu) -> Result<(), GpuError> {
        #[cfg(test)]
        timing::device_wait();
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
                    let batch = self.batch(at, bounds);
                    let made = self.composite_into(gpu, stack, &batch, [0, VIEW_TILE]).await?;
                    stats.composited += made.len();
                    for (key, slot) in made {
                        self.keep(key, slot);
                    }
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
                    self.run(gpu, false, &[down_job(slot, slots)?], None).await?;
                    for child in slots.into_iter().filter(|s| *s != EMPTY) {
                        self.pinned.remove(&child);
                    }
                    self.keep(at, slot);
                    self.let_go_first(slots);
                    stats.downsampled += 1;
                }
            }
        }
        Ok(self.cached.get(&key).copied().unwrap_or(EMPTY))
    }

    /// Level-0 tile `first` and the tiles to its right that this frame will want and that are not made or being
    /// made, together: what one run composites. Zoomed in or at actual size they are the view's own tiles of its row,
    /// up to [`MOST_BATCH`], which the frame holds anyway; zoomed out, `first`'s sibling to its right, which its parent
    /// is made from next. So a batch holds no slot that making the frame depth first would not
    /// ([`View::held_at_once`]).
    pub(crate) fn batch(&self, first: TileKey, bounds: Rect) -> Vec<TileKey> {
        let [x0, y0, x1, y1] = self.span;
        let mut batch = vec![first];
        let (last, most) = if self.level == 0 {
            if !(y0..y1).contains(&first.y) || !(x0..x1).contains(&first.x) {
                return batch;
            }
            (x1, MOST_BATCH)
        } else {
            if first.x.rem_euclid(2) != 0 {
                return batch;
            }
            (first.x.saturating_add(2), 2)
        };
        for x in first.x.saturating_add(1)..last {
            let key = TileKey { level: 0, x, y: first.y };
            if batch.len() == most
                || self.cached.contains_key(&key)
                || self.building.contains_key(&key)
                || key.rect().intersect(bounds).is_empty()
            {
                break;
            }
            batch.push(key);
        }
        batch
    }

    /// Rows `row0..row0 + rows` of level-0 tiles `keys`, side by side, composited on the device in one run and
    /// packed into slots: those they are being made in, or new ones.
    pub(crate) async fn composite_into(
        &mut self,
        gpu: &Gpu,
        stack: &Stack,
        keys: &[TileKey],
        [row0, rows]: [u32; 2],
    ) -> Result<Vec<(TileKey, u32)>, GpuError> {
        let planned = |keys: &[TileKey]| {
            let (first, last) = (keys[0].rect(), keys[keys.len() - 1].rect());
            let top = first.y0.saturating_add(row0 as i32);
            let rect = Rect::new(first.x0, top, last.x1, top.saturating_add(rows as i32).min(first.y1));
            let plan = plan(stack, rect).map_err(|e| {
                GpuError::new("pass_refused", format!("the tiles from {:?} could not be planned: {e}", keys[0]))
            })?;
            Ok::<_, GpuError>((rect, plan))
        };
        // The run's buffers share one binding: a run of tiles too wide for it is cut to as many as fit, one at least,
        // and the rest are left for a later run.
        let mut keys = keys;
        let (mut rect, mut plan) = planned(keys)?;
        let binds = gpu.limits().max_storage_buffer_binding_size;
        let bytes = |plan: &rocketfactory_raster::Plan<'_>| plan.pixels() as u64 * 16 * plan.buffers() as u64;
        if keys.len() > 1 && bytes(&plan) > binds {
            let per_tile = bytes(&plan) / keys.len() as u64;
            keys = &keys[..(binds / per_tile).clamp(1, keys.len() as u64) as usize];
            (rect, plan) = planned(keys)?;
        }
        let result = self.composite.run_on_device(gpu, &plan).await?;
        let mut slots = Vec::with_capacity(keys.len());
        for key in keys {
            let slot = match self.building.get(key) {
                // A strip begun in an earlier frame goes on in its slot, held from now as a new slot is, so nothing
                // this frame makes is given it.
                Some(&(slot, _)) => {
                    self.pinned.insert(slot);
                    self.touch(slot);
                    slot
                }
                None => {
                    let slot = self.slot()?;
                    // Taken now, so the next tile of the run is given another.
                    self.holder[slot as usize] = Some(*key);
                    slot
                }
            };
            slots.push(slot);
        }
        // Each tile's rows, of which the composite covers as many as the canvas has; past it, transparent.
        let (stride, height) = (rect.width(), rect.height());
        let jobs: Vec<[u32; JOB_WORDS]> = keys
            .iter()
            .zip(&slots)
            .enumerate()
            .map(|(j, (key, slot))| {
                let width = key.rect().width();
                [*slot, row0, rows, j as u32 * VIEW_TILE, stride, EMPTY, EMPTY, EMPTY, EMPTY, width, height]
            })
            .collect();
        self.run(gpu, true, &jobs, result.as_ref()).await?;
        Ok(keys.iter().copied().zip(slots).collect())
    }

    /// A free slot, or the one least lately used that no tile of this frame holds, its tile let go: a cached tile or a
    /// tile being made a strip at a time alike, in one order, so a strip a frame left behind goes before a tile made
    /// lately.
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
            // A strip whose slot is taken starts again, so its next rows are never written into another tile.
            if self.building.get(&old).is_some_and(|(building, _)| *building == slot as u32) {
                self.building.remove(&old);
            }
        }
        // Held until the frame is drawn, or its parent made from it.
        self.pinned.insert(slot as u32);
        Ok(slot as u32)
    }

    fn keep(&mut self, key: TileKey, slot: u32) {
        // A tile made whole another way is no longer being made a strip at a time.
        if let Some((building, _)) = self.building.remove(&key)
            && building != slot
        {
            self.holder[building as usize] = None;
        }
        self.holder[slot as usize] = Some(key);
        self.cached.insert(key, slot);
        self.touch(slot);
    }

    fn touch(&mut self, slot: u32) {
        self.tick += 1;
        self.used[slot as usize] = self.tick;
    }

    /// Packs (`packing`, from `composited`) or downsamples, one a job, in one dispatch, submitted.
    pub(crate) async fn run(
        &mut self,
        gpu: &Gpu,
        packing: bool,
        jobs: &[[u32; JOB_WORDS]],
        composited: Option<&wgpu::Buffer>,
    ) -> Result<(), GpuError> {
        let words: Vec<u8> = jobs.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
        let bytes = words.len() as u64;
        if self.jobs.as_ref().is_none_or(|b| b.size() < bytes) {
            self.jobs = Some(gpu.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("jobs"),
                size: bytes.next_power_of_two().max(1024),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let buffer = self.jobs.as_ref().expect("made above");
        gpu.queue.write_buffer(buffer, 0, &words);
        gpu.validated("pass_refused", "a tile of the cache", |device| {
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: self.atlas.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: buffer.as_entire_binding() },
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
                pass.dispatch_workgroups((TILE_PIXELS / 64) as u32, 1, jobs.len() as u32);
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

/// Words of a job, as the shader's `Job`.
pub(crate) const JOB_WORDS: usize = 11;

/// A downsample into `slot` from `children`.
///
/// # Errors
///
/// `pass_refused` where `slot` is one of the slots it reads: the parent would be written over a child as the child is
/// read, and drawn wrong as though it were right. The cache never builds one; this says so loudly if it ever does.
pub(crate) fn down_job(slot: u32, children: [u32; 4]) -> Result<[u32; JOB_WORDS], GpuError> {
    if children.contains(&slot) {
        return Err(GpuError::new(
            "pass_refused",
            format!(
                "a coarser tile was to be made in slot {slot}, which one of its children {children:?} is read from"
            ),
        ));
    }
    let [c0, c1, c2, c3] = children;
    Ok([slot, 0, 0, 0, 0, c0, c1, c2, c3, 0, 0])
}

/// The level-0 tiles under `keys`, one level's tiles row by row: columns then rows, the end not included.
pub(crate) fn span(keys: &[TileKey]) -> [i32; 4] {
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else { return [0; 4] };
    let level = first.level.min(30);
    let edge = |v: i32| (i64::from(v) << level).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    [edge(first.x), edge(first.y), edge(last.x.saturating_add(1)), edge(last.y.saturating_add(1))]
}
