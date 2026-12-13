//! rf-gpu: kernel 5 of the trials, the tiled composite of kernel 1 on the GPU.
//!
//!   rf-gpu composite --size S [--threads N] [--reps R] [--out FILE]
//!
//! Prints one line a rep, as the processor's runners do, with the upload and the readback beside the dispatch:
//! `{"lang":"rust","kernel":"gpu-composite","size":S,"threads":0,"rep":i,"ms":..,"upload_ms":..,"readback_ms":..,
//! "adapter":".."}`. `ms` is the dispatch, from encoding to completion. `--threads` is taken and ignored.

mod gpu;
mod layers;

use layers::{TILE, TILE_PIXELS};
use std::process::ExitCode;

struct Args {
    size: u32,
    reps: u32,
    out: Option<String>,
}

fn args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    match it.next().as_deref() {
        Some("composite") => {}
        Some(k) => return Err(format!("the GPU runner has only the composite, not `{k}`")),
        None => return Err("usage: rf-gpu composite --size S [--reps R] [--out FILE]".into()),
    }
    let mut a = Args { size: 1024, reps: 1, out: None };
    while let Some(flag) = it.next() {
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let number = || value.parse::<u32>().map_err(|_| format!("{flag} takes a whole number, not `{value}`"));
        match flag.as_str() {
            "--size" => a.size = number()?,
            "--reps" => a.reps = number()?.max(1),
            "--threads" => {
                number()?;
            }
            "--out" => a.out = Some(value),
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    if a.size < TILE || a.size % TILE != 0 {
        return Err(format!("the size must be a multiple of {TILE}"));
    }
    Ok(a)
}

fn json_string(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            '"' | '\\' => vec!['\\', c],
            c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32).chars().collect(),
            c => vec![c],
        })
        .collect()
}

/// The tiled result as the brief's file: row-major RGBA16, little-endian.
fn untile(size: u32, tiled: &[u16]) -> Vec<u8> {
    let (s, t, g) = (size as usize, TILE as usize, (size / TILE) as usize);
    let mut rows = vec![0u16; s * s * 4];
    for (k, tile) in tiled.chunks_exact(TILE_PIXELS * 4).enumerate() {
        let (tx, ty) = (k % g, k / g);
        for (r, line) in tile.chunks_exact(t * 4).enumerate() {
            rows[((ty * t + r) * s + tx * t) * 4..][..t * 4].copy_from_slice(line);
        }
    }
    rows.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn run() -> Result<(), String> {
    let a = args()?;
    let gpu = gpu::Gpu::new()?;
    let layers = layers::brief(a.size);
    let up = gpu.upload(a.size, &layers)?;
    drop(layers);
    eprintln!(
        "rf-gpu: {} MiB of layers and masks in {} chunk(s) of at most {} MiB on {}",
        up.bytes >> 20,
        gpu::Gpu::chunks(&up),
        gpu.chunk_cap >> 20,
        gpu.adapter
    );
    let mut tiled = vec![0u16; a.size as usize * a.size as usize * 4];
    for rep in 0..a.reps {
        let ms = gpu.composite(&up)?;
        let readback_ms = gpu.read_back(&up, &mut tiled)?;
        println!(
            "{{\"lang\":\"rust\",\"kernel\":\"gpu-composite\",\"size\":{},\"threads\":0,\"rep\":{rep},\"ms\":{ms:.3},\"upload_ms\":{:.3},\"readback_ms\":{readback_ms:.3},\"adapter\":\"{}\"}}",
            a.size,
            up.ms,
            json_string(&gpu.adapter)
        );
    }
    if let Some(path) = a.out {
        std::fs::write(&path, untile(a.size, &tiled)).map_err(|e| format!("could not write {path}: {e}"))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rf-gpu: {e}");
            ExitCode::FAILURE
        }
    }
}
