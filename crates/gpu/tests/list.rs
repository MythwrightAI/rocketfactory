//! The list of shaders, well formed: each named by its first line, the names unique, and each module put together
//! from shaders listed before it. Whether the list holds every shader in the sources is `./check`'s to say.
//!
//! In WebAssembly no test of this crate runs: a test binary that links it links wgpu's WebGPU backend, which imports
//! from the browser, and the runner gives a test nothing to import.
#![cfg(not(target_arch = "wasm32"))]

use rocketfactory_colour::DisplayLut;
use rocketfactory_gpu::{SHADERS, marker, shader};

#[test]
fn each_shader_is_named_by_its_first_line_and_nowhere_else() {
    for shader in SHADERS {
        let first = shader.source.lines().find(|line| !line.trim().is_empty());
        assert_eq!(first, Some(marker(shader.name).as_str()), "{}'s first line does not name it", shader.name);
        assert_eq!(shader.source.matches("// rocketfactory shader:").count(), 1, "{} names two shaders", shader.name);
    }
}

#[test]
fn names_are_unique_and_formed_as_a_crate_and_a_shader() {
    for (i, shader) in SHADERS.iter().enumerate() {
        assert!(SHADERS[..i].iter().all(|other| other.name != shader.name), "{} is listed twice", shader.name);
        let (krate, rest) = shader.name.split_once('.').unwrap_or_else(|| panic!("{} has no dot", shader.name));
        let word = |w: &str| {
            w.starts_with(|c: char| c.is_ascii_lowercase())
                && !w.ends_with('-')
                && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        };
        assert!(word(krate) && word(rest), "{} is not <crate>.<shader> in lowercase words", shader.name);
    }
}

#[test]
fn a_shader_uses_only_shaders_listed_before_it() {
    for (i, shader) in SHADERS.iter().enumerate() {
        for name in shader.uses {
            assert!(SHADERS[..i].iter().any(|s| s.name == *name), "{} uses {name}, not listed before it", shader.name);
        }
    }
    let sample = shader("gpu.display-lut-sample").expect("listed");
    let module = sample.module_source();
    assert!(module.starts_with(DisplayLut::WGSL) && module.ends_with(sample.source));
}
