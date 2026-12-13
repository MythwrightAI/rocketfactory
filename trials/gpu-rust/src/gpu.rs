//! The composite on the GPU: the device, the layers packed into chunks of tiles that each fit one binding, one
//! dispatch a chunk, and the result read back.
//!
//! At 8192 the layers are about 3.5 GB, more than one binding may hold (WebGPU's default is 128 MiB; drivers allow
//! 2 to 4 GiB). So the document's tiles, in order, are cut into chunks: as many tiles as keep each chunk's packed
//! layers, masks and output under the adapter's largest binding and buffer. Each chunk's layers are uploaded once into
//! buffers of its own, every chunk stays resident, and one submission dispatches them all. A chunk's tiles are
//! contiguous in the document's tile order, so its output is one contiguous run of the tiled image.

use crate::layers::{LAYERS, Layer, TILE, TILE_PIXELS};
use std::sync::mpsc;
use std::time::Instant;

const PIXEL_BYTES: u64 = TILE_PIXELS as u64 * 8;
const MASK_BYTES: u64 = TILE_PIXELS as u64 * 2;
const NO_MASK: u32 = u32::MAX;
/// Bindings the shader needs: pixels, masks, spans, entries and the output.
const BINDINGS: u32 = 5;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Entry {
    pixels: u32,
    mask: u32,
    mode: u32,
    opacity: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Span {
    first: u32,
    count: u32,
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    pub adapter: String,
    /// The largest chunk's buffers may be, in bytes: the adapter's binding and buffer limits, at most 1 GiB.
    pub chunk_cap: u64,
    max_workgroups: u32,
}

struct Chunk {
    /// The document's tiles this chunk holds: `first .. first + tiles`, in tile order.
    first: usize,
    tiles: u32,
    bind: wgpu::BindGroup,
    out: wgpu::Buffer,
    staging: wgpu::Buffer,
}

pub struct Uploaded {
    chunks: Vec<Chunk>,
    pub ms: f64,
    /// Bytes of layers and masks resident on the device.
    pub bytes: u64,
}

async fn adapter(instance: &wgpu::Instance) -> Result<wgpu::Adapter, String> {
    if let Ok(wanted) = std::env::var("WGPU_ADAPTER_NAME") {
        let mut seen = Vec::new();
        for adapter in instance.enumerate_adapters(wgpu::Backends::all()).await {
            let name = adapter.get_info().name;
            if name.to_lowercase().contains(&wanted.to_lowercase()) {
                return Ok(adapter);
            }
            seen.push(name);
        }
        return Err(format!(
            "no adapter's name has `{wanted}` in it (WGPU_ADAPTER_NAME); there are: {}",
            seen.join(", ")
        ));
    }
    instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await
        .map_err(|e| {
            format!("no graphics adapter was found ({e}); on Linux with no GPU, Mesa's lavapipe is the one expected")
        })
}

impl Gpu {
    pub fn new() -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(adapter(&instance))?;
        let info = adapter.get_info();
        let name = format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type);
        let limits = adapter.limits();
        let one_tile = LAYERS as u64 * PIXEL_BYTES;
        if limits.max_storage_buffers_per_shader_stage < BINDINGS {
            return Err(format!(
                "{name} allows {} storage buffers in a compute shader, and the composite needs {BINDINGS}",
                limits.max_storage_buffers_per_shader_stage
            ));
        }
        if limits.max_compute_invocations_per_workgroup < TILE || limits.max_compute_workgroup_size_x < TILE {
            return Err(format!("{name} does not allow workgroups of {TILE} invocations, one row of a tile"));
        }
        let chunk_cap = limits.max_storage_buffer_binding_size.min(limits.max_buffer_size).min(1 << 30) & !3;
        let chunk_cap = match std::env::var("RF_GPU_CHUNK_MB").ok().and_then(|v| v.parse::<u64>().ok()) {
            Some(mb) => chunk_cap.min(mb << 20),
            None => chunk_cap,
        };
        if chunk_cap < one_tile {
            return Err(format!(
                "{name} binds at most {} MiB of storage at once, and one tile under all {LAYERS} layers needs {} MiB",
                chunk_cap >> 20,
                one_tile.div_ceil(1 << 20)
            ));
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("rf-gpu"),
            required_limits: limits.clone(),
            ..Default::default()
        }))
        .map_err(|e| format!("{name} would not give a device with its own limits: {e}"))?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("composite.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("composite"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Ok(Gpu {
            device,
            queue,
            pipeline,
            adapter: name,
            chunk_cap,
            max_workgroups: limits.max_compute_workgroups_per_dimension,
        })
    }

    fn wait(&self) -> Result<(), String> {
        self.device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .map(|_| ())
            .map_err(|e| format!("waiting for the GPU failed: {e:?}"))
    }

    fn storage(&self, label: &str, contents: impl FnOnce(&mut wgpu::BufferViewMut), size: u64) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size.max(4),
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: true,
        });
        {
            let mut view = buffer.slice(..).get_mapped_range_mut().expect("a buffer mapped at creation can be written");
            contents(&mut view);
        }
        buffer.unmap();
        buffer
    }

    /// Packs and uploads the layers of a document of `size`, chunk by chunk; the time is creating the buffers,
    /// copying the tiles in and waiting until the device has them.
    pub fn upload(&self, size: u32, layers: &[Layer]) -> Result<Uploaded, String> {
        let g = size / TILE;
        // Each document tile's layers, bottom first: (layer, its tile inside the layer).
        let tiles: Vec<Vec<(usize, usize)>> = (0..g * g)
            .map(|t| layers.iter().enumerate().filter_map(|(i, l)| l.tile_at(t % g, t / g).map(|k| (i, k))).collect())
            .collect();
        let cost = |t: &[(usize, usize)]| {
            let masked = t.iter().filter(|(i, _)| layers[*i].mask.is_some()).count() as u64;
            (t.len() as u64 * PIXEL_BYTES, masked * MASK_BYTES)
        };

        let oom = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let valid = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let began = Instant::now();
        let mut chunks = Vec::new();
        let mut bytes = 0;
        let mut first = 0;
        while first < tiles.len() {
            let (mut px, mut mk, mut end) = (0, 0, first);
            while end < tiles.len() && end - first < self.max_workgroups as usize {
                let (p, m) = cost(&tiles[end]);
                let out = (end - first + 1) as u64 * PIXEL_BYTES;
                if end > first && (px + p > self.chunk_cap || mk + m > self.chunk_cap || out > self.chunk_cap) {
                    break;
                }
                (px, mk, end) = (px + p, mk + m, end + 1);
            }
            chunks.push(self.chunk(layers, &tiles[first..end], first, px, mk)?);
            bytes += px + mk;
            first = end;
        }
        self.queue.submit([]);
        self.wait()?;
        let ms = began.elapsed().as_secs_f64() * 1e3;
        if let Some(e) = pollster::block_on(valid.pop()) {
            return Err(format!("the device refused the layers' buffers: {e}"));
        }
        if let Some(e) = pollster::block_on(oom.pop()) {
            return Err(format!(
                "the device ran out of memory holding {} MiB of layers and masks; try a smaller --size: {e}",
                bytes >> 20
            ));
        }
        Ok(Uploaded { chunks, ms, bytes })
    }

    fn chunk(
        &self,
        layers: &[Layer],
        tiles: &[Vec<(usize, usize)>],
        first: usize,
        px: u64,
        mk: u64,
    ) -> Result<Chunk, String> {
        let mut spans = Vec::with_capacity(tiles.len());
        let mut entries = Vec::new();
        let (mut at_px, mut at_mk) = (0u64, 0u64);
        for t in tiles {
            spans.push(Span { first: entries.len() as u32, count: t.len() as u32 });
            for &(i, _) in t {
                let l = &layers[i];
                let mask = if l.mask.is_some() {
                    at_mk += MASK_BYTES;
                    ((at_mk - MASK_BYTES) / 4) as u32
                } else {
                    NO_MASK
                };
                entries.push(Entry { pixels: (at_px / 8) as u32, mask, mode: l.mode, opacity: l.opacity });
                at_px += PIXEL_BYTES;
            }
        }
        let each = |dst: &mut wgpu::BufferViewMut, unit: usize, pick: &dyn Fn(&Layer, usize) -> Option<&[u16]>| {
            let mut at = 0;
            for &(i, k) in tiles.iter().flatten() {
                if let Some(src) = pick(&layers[i], k) {
                    dst.slice(at..at + unit).copy_from_slice(bytemuck::cast_slice(src));
                    at += unit;
                }
            }
        };
        let pixels = self.storage(
            "pixels",
            |d| each(d, PIXEL_BYTES as usize, &|l, k| Some(&l.pixels[k * TILE_PIXELS * 4..][..TILE_PIXELS * 4])),
            px,
        );
        let masks = self.storage(
            "masks",
            |d| each(d, MASK_BYTES as usize, &|l, k| l.mask.as_deref().map(|m| &m[k * TILE_PIXELS..][..TILE_PIXELS])),
            mk,
        );
        let span_bytes: &[u8] = bytemuck::cast_slice(&spans);
        let entry_bytes: &[u8] = bytemuck::cast_slice(&entries);
        let spans =
            self.storage("spans", |d| d.slice(..span_bytes.len()).copy_from_slice(span_bytes), span_bytes.len() as u64);
        let entries = self.storage(
            "entries",
            |d| d.slice(..entry_bytes.len()).copy_from_slice(entry_bytes),
            entry_bytes.len() as u64,
        );
        let out_size = tiles.len() as u64 * PIXEL_BYTES;
        let out = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("out"),
            size: out_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: out_size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("chunk"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[&pixels, &masks, &spans, &entries, &out]
                .iter()
                .enumerate()
                .map(|(k, b)| wgpu::BindGroupEntry { binding: k as u32, resource: b.as_entire_binding() })
                .collect::<Vec<_>>(),
        });
        Ok(Chunk { first, tiles: tiles.len() as u32, bind, out, staging })
    }

    /// Every chunk dispatched in one submission, timed to completion, in milliseconds.
    pub fn composite(&self, up: &Uploaded) -> Result<f64, String> {
        let began = Instant::now();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            for c in &up.chunks {
                pass.set_bind_group(0, &c.bind, &[]);
                pass.dispatch_workgroups(TILE, c.tiles, 1);
            }
        }
        self.queue.submit([encoder.finish()]);
        self.wait()?;
        Ok(began.elapsed().as_secs_f64() * 1e3)
    }

    /// The result copied to mappable buffers and read into `tiled` (the document's tiles in order, RGBA16), in
    /// milliseconds.
    pub fn read_back(&self, up: &Uploaded, tiled: &mut [u16]) -> Result<f64, String> {
        let began = Instant::now();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for c in &up.chunks {
            encoder.copy_buffer_to_buffer(&c.out, 0, &c.staging, 0, None);
        }
        self.queue.submit([encoder.finish()]);
        let (send, receive) = mpsc::channel();
        for c in &up.chunks {
            let send = send.clone();
            c.staging.map_async(wgpu::MapMode::Read, .., move |r| {
                let _ = send.send(r);
            });
        }
        self.wait()?;
        for _ in &up.chunks {
            receive
                .recv()
                .map_err(|_| "a readback never answered".to_string())?
                .map_err(|e| format!("the result could not be read back: {e:?}"))?;
        }
        let tile_values = TILE_PIXELS * 4;
        for c in &up.chunks {
            {
                let view = c
                    .staging
                    .slice(..)
                    .get_mapped_range()
                    .map_err(|e| format!("a readback could not be mapped: {e:?}"))?;
                let dst = &mut tiled[c.first * tile_values..][..c.tiles as usize * tile_values];
                bytemuck::cast_slice_mut::<u16, u8>(dst).copy_from_slice(&view);
            }
            c.staging.unmap();
        }
        Ok(began.elapsed().as_secs_f64() * 1e3)
    }

    pub fn chunks(up: &Uploaded) -> usize {
        up.chunks.len()
    }
}
