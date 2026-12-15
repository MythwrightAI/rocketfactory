//! Every shader the crates ship, on one list, each loaded as a module the same way.
//!
//! A shader is WGSL in a crate's sources whose first line names it: `// rocketfactory shader: <name>`, the name a
//! crate's word and the shader's joined by a dot (`colour.display-lut`). [`SHADERS`] lists every one. `./check` holds
//! the list to the sources: every name a shader there gives is on the list and every name on the list is a shader
//! there, and WGSL anywhere else in a crate's sources (outside a named shader) is refused. This crate's tests load
//! each shader on the list on a device and run it against its CPU oracle, so a shader that does not compile, or one
//! that computes other than its oracle, fails `./check`, and a shader left off the list cannot be shipped.

use rocketfactory_colour::DisplayLut;
use rocketfactory_paint::Dab;
use rocketfactory_raster::{Adjustment, BlendMode};

use crate::device::{Gpu, GpuError};

/// One shader: its name, its WGSL, and the shaders whose functions it calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shader {
    /// Its name, as its first line gives it.
    pub name: &'static str,
    /// Its WGSL, its name on the first line.
    pub source: &'static str,
    /// The shaders put before it, in this order, to make a module of it: those whose functions it calls.
    pub uses: &'static [&'static str],
}

/// Every shader the crates ship.
pub const SHADERS: &[Shader] = &[
    Shader { name: "colour.display-lut", source: DisplayLut::WGSL, uses: &[] },
    Shader { name: "gpu.display-lut-sample", source: crate::display::SAMPLE_WGSL, uses: &["colour.display-lut"] },
    Shader { name: "raster.blend", source: BlendMode::WGSL, uses: &[] },
    Shader { name: "gpu.blend-sample", source: crate::blend::BLEND_SAMPLE_WGSL, uses: &["raster.blend"] },
    Shader { name: "raster.adjust", source: Adjustment::WGSL, uses: &[] },
    Shader { name: "gpu.view", source: crate::viewer::VIEW_WGSL, uses: &[] },
    Shader { name: "gpu.feather", source: crate::feather::FEATHER_WGSL, uses: &[] },
    Shader {
        name: "gpu.composite",
        source: crate::composite::COMPOSITE_WGSL,
        uses: &["raster.blend", "raster.adjust"],
    },
    Shader { name: "paint.dab", source: Dab::WGSL, uses: &["raster.blend"] },
    Shader { name: "gpu.paint", source: crate::paint::PAINT_WGSL, uses: &["raster.blend", "paint.dab"] },
];

/// The line that names a shader, its first.
#[must_use]
pub fn marker(name: &str) -> String {
    format!("// rocketfactory shader: {name}")
}

/// The shader named `name` on the list.
#[must_use]
pub fn shader(name: &str) -> Option<&'static Shader> {
    SHADERS.iter().find(|shader| shader.name == name)
}

impl Shader {
    /// The module's WGSL: each shader it uses, in order, then its own.
    ///
    /// # Panics
    ///
    /// If it uses a shader that is not on the list, which the crate's tests hold never happens.
    #[must_use]
    pub fn module_source(&self) -> String {
        let mut wgsl = String::new();
        for name in self.uses {
            let used = shader(name).unwrap_or_else(|| panic!("{} uses {name}, which is not on the list", self.name));
            wgsl.push_str(used.source);
            wgsl.push('\n');
        }
        wgsl.push_str(self.source);
        wgsl
    }
}

impl Gpu {
    /// `shader` made a module on the device: its uses, then itself, compiled and validated.
    ///
    /// # Errors
    ///
    /// `shader_refused`, with the compiler's diagnostic, when the device will not take it.
    pub async fn load(&self, shader: &Shader) -> Result<wgpu::ShaderModule, GpuError> {
        let source = shader.module_source();
        let scope = self.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let module = self.device().create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(shader.name),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let info = module.get_compilation_info().await;
        if scope.pop().await.is_none() {
            return Ok(module);
        }
        // The compiler's own words, each at its line of the module (the shaders it uses come first).
        let said: Vec<String> = info
            .messages
            .iter()
            .map(|m| match &m.location {
                Some(at) => format!("line {} of the module: {}", at.line_number, m.message.trim()),
                None => m.message.trim().to_string(),
            })
            .collect();
        Err(GpuError::new(
            "shader_refused",
            format!("the shader {} was refused on {}: {}", shader.name, self.adapter(), said.join("; ")),
        ))
    }
}
