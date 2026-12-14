//! rocketfactory's image kernels, written once for every target: plain loops over fixed-size chunks that the
//! compiler turns into the target's vectors (AVX2 and FMA on x86-64-v3, SIMD128 on WebAssembly), and threads
//! through [`Exec`], which is one thread and no pool when asked for one.
//!
//! Images are RGBA with 16 bits a channel, interleaved. Each kernel takes its inputs made beforehand and writes
//! into an output the caller owns, so a caller that runs a kernel again reuses its memory.

#![cfg_attr(feature = "portable-simd", feature(portable_simd))]

pub mod blur;
pub mod colour;
pub mod composite;
pub mod composite_rows;
mod exec;
pub mod numbers;
pub mod path;
pub mod production;
pub mod test_image;

pub use exec::Exec;

/// The side of a tile, in pixels: documents and layers are stored a tile at a time.
pub const TILE: usize = 256;
/// The values in one tile of RGBA.
pub const TILE_VALUES: usize = TILE * TILE * 4;
