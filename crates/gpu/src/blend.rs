//! The blend modes on the device: [`BlendMode::WGSL`] run over a list of cases in one compute dispatch, so that what
//! the GPU blends is read back and held to its CPU oracle, [`BlendMode::over`] (card rocketfactory-34).

use rocketfactory_raster::BlendMode;
use wgpu::util::DeviceExt as _;

use crate::device::{Gpu, GpuError};
use crate::display::le_bytes;
use crate::shaders::shader;

/// The entry point around the blend: one case an invocation.
pub const BLEND_SAMPLE_WGSL: &str = r"
// rocketfactory shader: gpu.blend-sample
struct Case { below: vec4<f32>, pixel: vec4<f32>, mode: u32, strength: f32, unused: vec2<u32> }

@group(0) @binding(0) var<storage, read> cases: array<Case>;
@group(0) @binding(1) var<storage, read_write> blended: array<vec4<f32>>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + id.y * 64u * 32768u;
    if i >= arrayLength(&cases) {
        return;
    }
    let c = cases[i];
    blended[i] = rocketfactory_blend_over(c.mode, c.below, c.pixel, c.strength);
}
";

/// One blend to make: a pixel (straight alpha) in a mode over what is below it (premultiplied), with its layer's
/// opacity times fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlendCase {
    /// What is below, premultiplied: red, green, blue, alpha.
    pub below: [f32; 4],
    /// The layer's pixel, straight alpha.
    pub pixel: [f32; 4],
    /// The layer's mode.
    pub mode: BlendMode,
    /// The layer's opacity times its fill.
    pub strength: f32,
}

/// Bytes a case takes on the device: two `vec4<f32>`, the mode and the strength, and two words to a 16-byte edge.
const CASE_BYTES: usize = 48;

/// The most cases one [`BlendPass::blend`] takes: at most WebGPU's default largest storage binding (128 MiB).
pub const MOST_CASES: usize = (128 << 20) / CASE_BYTES;

/// The blend modes as a compute pipeline.
#[derive(Debug)]
pub struct BlendPass {
    pipeline: wgpu::ComputePipeline,
}

impl BlendPass {
    /// The pipeline, from the shader `gpu.blend-sample` on the list.
    ///
    /// # Errors
    ///
    /// `shader_refused` when the device will not compile the shader, `pass_refused` when it will not make the
    /// pipeline.
    pub async fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        let module = gpu.load(shader("gpu.blend-sample").expect("the pass's shader is on the list")).await?;
        let pipeline = gpu
            .validated("pass_refused", "the blend modes' pipeline", |device| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("blend"),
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

    /// Each case blended on the device: what the shader wrote, premultiplied, one for each case.
    ///
    /// # Errors
    ///
    /// `too_large` past [`MOST_CASES`], `pass_refused` when the device refuses the work, and `readback_failed` when
    /// its result cannot be read.
    pub async fn blend(&self, gpu: &Gpu, cases: &[BlendCase]) -> Result<Vec<[f32; 4]>, GpuError> {
        if cases.is_empty() {
            return Ok(Vec::new());
        }
        if cases.len() > MOST_CASES {
            return Err(GpuError::new(
                "too_large",
                format!("{} cases are more than the {MOST_CASES} one pass takes", cases.len()),
            ));
        }
        let mut input = Vec::with_capacity(cases.len() * CASE_BYTES);
        for case in cases {
            input.extend(le_bytes(&case.below, f32::to_le_bytes));
            input.extend(le_bytes(&case.pixel, f32::to_le_bytes));
            input.extend(case.mode.code().to_le_bytes());
            input.extend(case.strength.to_le_bytes());
            input.extend([0u8; 8]);
        }
        let out_size = cases.len() as u64 * 16;
        let staging = gpu
            .validated("pass_refused", "the blend modes", |device| {
                let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("cases"),
                    contents: &input,
                    usage: wgpu::BufferUsages::STORAGE,
                });
                let output = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("blended"),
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
                    label: Some("blend"),
                    layout: &self.pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: input.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: output.as_entire_binding() },
                    ],
                });
                let groups = cases.len().div_ceil(64) as u32;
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
        let (pixels, _) = words.as_chunks::<4>();
        Ok(pixels.iter().map(|pixel| pixel.map(f32::from_le_bytes)).collect())
    }
}
