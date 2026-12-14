//! The device, the table as a 3D texture, and one compute dispatch that runs `DisplayLut::WGSL` over every colour.

use std::sync::mpsc;

/// The entry point around the crate's lookup: one colour an invocation, the table's box as a uniform.
const ENTRY: &str = r"
struct Domain { lo: vec4<f32>, hi: vec4<f32> }

@group(0) @binding(0) var table: texture_3d<f32>;
@group(0) @binding(1) var lut_sampler: sampler;
@group(0) @binding(2) var<uniform> domain: Domain;
@group(0) @binding(3) var<storage, read> colours: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> shown: array<vec4<f32>>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + id.y * 64u * 32768u;
    if i >= arrayLength(&colours) {
        return;
    }
    shown[i] = rocketfactory_display_lut(table, lut_sampler, colours[i].xyz, domain.lo.xyz, domain.hi.xyz);
}
";

/// How the table's texels are held on the device.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Texels {
    /// `rgba16float`: filterable in every WebGPU implementation, the crate's default.
    Half,
    /// `rgba32float`: filterable only where the adapter offers `float32-filterable`.
    Full,
}

impl Texels {
    pub fn name(self) -> &'static str {
        match self {
            Texels::Half => "rgba16float",
            Texels::Full => "rgba32float",
        }
    }
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    /// The adapter as the first line names it: its name, backend, kind and driver.
    pub adapter: String,
    /// Whether `rgba32float` may be filtered here.
    pub full_filterable: bool,
}

async fn adapter(instance: &wgpu::Instance, list: bool) -> Result<wgpu::Adapter, String> {
    let all = instance.enumerate_adapters(wgpu::Backends::all()).await;
    let names: Vec<String> = all
        .iter()
        .map(|a| {
            let i = a.get_info();
            format!("{} ({:?}, {:?})", i.name, i.backend, i.device_type)
        })
        .collect();
    if list {
        eprintln!("display-gpu: adapters found: {}", if names.is_empty() { "none".into() } else { names.join("; ") });
    }
    if let Ok(wanted) = std::env::var("WGPU_ADAPTER_NAME") {
        return all
            .into_iter()
            .find(|a| a.get_info().name.to_lowercase().contains(&wanted.to_lowercase()))
            .ok_or_else(|| format!("no adapter's name has `{wanted}` in it (WGPU_ADAPTER_NAME)"));
    }
    instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await
        .map_err(|e| format!("no graphics adapter was found ({e})"))
}

impl Gpu {
    /// The device and the pipeline for `shader`; `list` says the adapters found on standard error.
    pub fn new(shader: &str, list: bool) -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(adapter(&instance, list))?;
        let info = adapter.get_info();
        let name = format!(
            "{} ({:?}, {:?}), driver {} {}",
            info.name, info.backend, info.device_type, info.driver, info.driver_info
        );
        let full_filterable = adapter.features().contains(wgpu::Features::FLOAT32_FILTERABLE);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("display-gpu"),
            required_features: if full_filterable {
                wgpu::Features::FLOAT32_FILTERABLE
            } else {
                wgpu::Features::empty()
            },
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| format!("{name} would not give a device: {e}"))?;
        let valid = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("display lut"),
            source: wgpu::ShaderSource::Wgsl(format!("{shader}\n{ENTRY}").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("display lut"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(e) = pollster::block_on(valid.pop()) {
            return Err(format!("the crate's WGSL did not make a pipeline on {name}: {e}"));
        }
        Ok(Gpu { device, queue, pipeline, adapter: name, full_filterable })
    }

    fn wait(&self) -> Result<(), String> {
        self.device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .map(|_| ())
            .map_err(|e| format!("waiting for the GPU failed: {e:?}"))
    }

    /// Every colour of `colours` (linear working RGB) through the shader, with the table's `texels` (45³ RGBA, red
    /// fastest) held as `format`, and `domain` its encoded box. Returns what the shader wrote, a colour each.
    pub fn sample(
        &self,
        format: Texels,
        texels: &[u8],
        size: u32,
        domain: [[f32; 3]; 2],
        colours: &[[f32; 3]],
    ) -> Result<Vec<[f32; 4]>, String> {
        let valid = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let extent = wgpu::Extent3d { width: size, height: size, depth_or_array_layers: size };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("display lut"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: match format {
                Texels::Half => wgpu::TextureFormat::Rgba16Float,
                Texels::Full => wgpu::TextureFormat::Rgba32Float,
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let texel_bytes = match format {
            Texels::Half => 8,
            Texels::Full => 16,
        };
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size * texel_bytes),
                rows_per_image: Some(size),
            },
            extent,
        );
        let view = texture.create_view(&Default::default());
        // Linear filtering and clamp to edge on every axis, as DisplayLut::WGSL asks of its sampler.
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("trilinear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let mut uniform = [0.0f32; 8];
        uniform[..3].copy_from_slice(&domain[0]);
        uniform[4..7].copy_from_slice(&domain[1]);
        let mut input = Vec::with_capacity(colours.len() * 4);
        for c in colours {
            input.extend_from_slice(&[c[0], c[1], c[2], 0.0]);
        }
        let filled = |label: &str, usage: wgpu::BufferUsages, bytes: &[u8]| {
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.len() as u64,
                usage,
                mapped_at_creation: true,
            });
            buffer
                .slice(..)
                .get_mapped_range_mut()
                .expect("a buffer mapped at creation can be written")
                .copy_from_slice(bytes);
            buffer.unmap();
            buffer
        };
        let domain = filled("domain", wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&uniform));
        let input = filled("colours", wgpu::BufferUsages::STORAGE, bytemuck::cast_slice(&input));
        let out_size = colours.len() as u64 * 16;
        let output = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shown"),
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
            label: Some("display lut"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: domain.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: input.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: output.as_entire_binding() },
            ],
        });
        let groups = colours.len().div_ceil(64) as u32;
        let (x, y) = (groups.min(32768), groups.div_ceil(32768));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, None);
        self.queue.submit([encoder.finish()]);
        let (send, receive) = mpsc::channel();
        staging.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = send.send(r);
        });
        self.wait()?;
        if let Some(e) = pollster::block_on(valid.pop()) {
            return Err(format!("the device refused the {} lookup: {e}", format.name()));
        }
        receive
            .recv()
            .map_err(|_| "the readback never answered".to_string())?
            .map_err(|e| format!("the result could not be read back: {e:?}"))?;
        let shown = {
            let view = staging.slice(..).get_mapped_range().map_err(|e| format!("the readback did not map: {e:?}"))?;
            bytemuck::cast_slice::<u8, [f32; 4]>(&view).to_vec()
        };
        staging.unmap();
        Ok(shown)
    }
}
