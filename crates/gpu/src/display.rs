//! The display table on the device: [`DisplayLut::WGSL`] run over a list of colours in one compute dispatch, ported
//! from the trial `display-gpu` (card rocketfactory-22), so that what the GPU shows is read back and held to the
//! table's CPU oracle, [`DisplayLut::sample`]. The trial, as it was run:
//! <https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/display-gpu>.

use rocketfactory_colour::{DISPLAY_LUT_SIZE, DisplayLut};
use wgpu::util::DeviceExt as _;

use crate::device::{Gpu, GpuError};
use crate::shaders::shader;

/// The entry point around the table's lookup: one colour an invocation, the table's encoded box as a uniform.
pub const SAMPLE_WGSL: &str = r"
// rocketfactory shader: gpu.display-lut-sample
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Texels {
    /// `rgba16float` ([`DisplayLut::rgba16f`]): filterable in every WebGPU implementation.
    Half,
    /// `rgba32float` ([`DisplayLut::rgba32f`]): filterable only where the adapter offers `float32-filterable`.
    Full,
}

impl Texels {
    /// The format's WebGPU name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Half => "rgba16float",
            Self::Full => "rgba32float",
        }
    }
}

/// The most colours one [`DisplayLutPass::sample`] takes: 64 a workgroup, 32,768 workgroups a row, 32,768 rows, and
/// at most WebGPU's default largest storage binding (128 MiB) of them, 16 bytes each.
pub const MOST_COLOURS: usize = (128 << 20) / 16;

/// The display table's lookup as a compute pipeline.
#[derive(Debug)]
pub struct DisplayLutPass {
    pipeline: wgpu::ComputePipeline,
}

impl DisplayLutPass {
    /// The pipeline, from the shader `gpu.display-lut-sample` on the list.
    ///
    /// # Errors
    ///
    /// `shader_refused` when the device will not compile the shader, `pass_refused` when it will not make the
    /// pipeline.
    pub async fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        let module = gpu.load(shader("gpu.display-lut-sample").expect("the pass's shader is on the list")).await?;
        let pipeline = gpu
            .validated("pass_refused", "the display table's pipeline", |device| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("display lut"),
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

    /// Each of `colours` (linear working RGB) through `lut` on the device, its texels held as `texels`: what the
    /// shader wrote, the canvas's colour and the gamut flag, one for each colour.
    ///
    /// # Errors
    ///
    /// `not_filterable` for [`Texels::Full`] where the adapter cannot filter it, `too_large` past [`MOST_COLOURS`],
    /// `pass_refused` when the device refuses the work, and `readback_failed` when its result cannot be read.
    pub async fn sample(
        &self,
        gpu: &Gpu,
        lut: &DisplayLut,
        texels: Texels,
        colours: &[[f32; 3]],
    ) -> Result<Vec<[f32; 4]>, GpuError> {
        if texels == Texels::Full && !gpu.float32_filterable() {
            return Err(GpuError::new(
                "not_filterable",
                format!("{} cannot filter rgba32float textures (no float32-filterable)", gpu.adapter()),
            ));
        }
        if colours.is_empty() {
            return Ok(Vec::new());
        }
        if colours.len() > MOST_COLOURS {
            return Err(GpuError::new(
                "too_large",
                format!("{} colours are more than the {MOST_COLOURS} one pass takes", colours.len()),
            ));
        }
        let (format, bytes, texel_bytes) = match texels {
            Texels::Half => (wgpu::TextureFormat::Rgba16Float, le_bytes(&lut.rgba16f(), u16::to_le_bytes), 8),
            Texels::Full => (wgpu::TextureFormat::Rgba32Float, le_bytes(&lut.rgba32f(), f32::to_le_bytes), 16),
        };
        let size = DISPLAY_LUT_SIZE as u32;
        let [lo, hi] = lut.encoded_domain();
        let domain = le_bytes(&[lo[0], lo[1], lo[2], 0.0, hi[0], hi[1], hi[2], 0.0], f32::to_le_bytes);
        let input =
            le_bytes(&colours.iter().flat_map(|c| [c[0], c[1], c[2], 0.0]).collect::<Vec<_>>(), f32::to_le_bytes);
        let out_size = colours.len() as u64 * 16;
        let staging = gpu
            .validated("pass_refused", &format!("the display table's lookup ({})", texels.name()), |device| {
                let extent = wgpu::Extent3d { width: size, height: size, depth_or_array_layers: size };
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("display lut"),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D3,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                    texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D3),
                });
                gpu.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &bytes,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size * texel_bytes),
                        rows_per_image: Some(size),
                    },
                    extent,
                );
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                // Linear filtering and clamp to edge on every axis, as DisplayLut::WGSL asks of its sampler.
                let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("trilinear"),
                    mag_filter: wgpu::FilterMode::Linear,
                    min_filter: wgpu::FilterMode::Linear,
                    ..Default::default()
                });
                let filled = |label: &str, usage: wgpu::BufferUsages, contents: &[u8]| {
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
                };
                let domain = filled("domain", wgpu::BufferUsages::UNIFORM, &domain);
                let input = filled("colours", wgpu::BufferUsages::STORAGE, &input);
                let output = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("shown"),
                    size: out_size,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                });
                let staging = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("readback"),
                    size: out_size,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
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
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.dispatch_workgroups(groups.min(32768), groups.div_ceil(32768), 1);
                }
                encoder.copy_buffer_to_buffer(&output, 0, &staging, 0, None);
                gpu.queue.submit([encoder.finish()]);
                staging
            })
            .await?;
        let bytes = gpu.read(&staging).await?;
        let (words, _) = bytes.as_chunks::<4>();
        let (colours, _) = words.as_chunks::<4>();
        Ok(colours.iter().map(|colour| colour.map(f32::from_le_bytes)).collect())
    }
}

/// `values` as little-endian bytes, as the device takes them.
pub(crate) fn le_bytes<T: Copy, const N: usize>(values: &[T], each: fn(T) -> [u8; N]) -> Vec<u8> {
    values.iter().flat_map(|v| each(*v)).collect()
}
