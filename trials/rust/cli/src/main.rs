//! The trials' runner:
//!   rf-trial <composite|composite-rows|blur|colour|colour-lut|path|crate-colour|crate-icc|crate-colour16|crate-icc16|hdr|delta-e> --size S --threads N [--reps R] [--out FILE] [--scene FILE]
//! Makes the kernel's inputs, runs it R times timing only the kernel, prints one JSON line a run, and writes the
//! last run's output as raw RGBA16, little-endian and row-major.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::process::ExitCode;
use std::time::Instant;

use rf_kernels::{Exec, TILE, blur, colour, composite, composite_rows, path, production, test_image};

struct Args {
    kernel: String,
    size: usize,
    threads: usize,
    reps: usize,
    out: Option<String>,
    scene: Option<String>,
}

fn parse() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let kernel = it.next().ok_or("usage: run <kernel> --size S --threads N [--reps R] [--out FILE] [--scene FILE]")?;
    let (mut size, mut threads, mut reps, mut out, mut scene) = (None, None, 1, None, None);
    while let Some(flag) = it.next() {
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let number = || value.parse::<usize>().map_err(|_| format!("{flag} takes a whole number, not {value}"));
        match flag.as_str() {
            "--size" => size = Some(number()?),
            "--threads" => threads = Some(number()?),
            "--reps" => reps = number()?,
            "--out" => out = Some(value),
            "--scene" => scene = Some(value),
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    let size = size.ok_or("--size is needed")?;
    if size < TILE || size % TILE != 0 {
        return Err(format!("the size must be a multiple of {TILE}, not {size}"));
    }
    Ok(Args { kernel, size, threads: threads.ok_or("--threads is needed")?, reps: reps.max(1), out, scene })
}

/// Runs `kernel` `reps` times, printing each run's time.
fn timed(args: &Args, mut kernel: impl FnMut()) {
    for rep in 0..args.reps {
        let began = Instant::now();
        kernel();
        let ms = began.elapsed().as_secs_f64() * 1e3;
        println!(
            r#"{{"lang":"rust","kernel":"{}","size":{},"threads":{},"rep":{rep},"ms":{ms:.3}}}"#,
            args.kernel, args.size, args.threads
        );
    }
}

/// Writes rows of RGBA16 as little-endian bytes; `row(y, buf)` fills row y.
fn write_rows(path: &str, size: usize, mut row: impl FnMut(usize, &mut [u16])) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("could not write {path}: {e}");
    let mut file = BufWriter::with_capacity(1 << 20, File::create(path).map_err(fail)?);
    let (mut values, mut bytes) = (vec![0u16; size * 4], Vec::with_capacity(size * 8));
    for y in 0..size {
        row(y, &mut values);
        bytes.clear();
        bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        file.write_all(&bytes).map_err(fail)?;
    }
    file.flush().map_err(fail)
}

fn run(args: &Args) -> Result<(), String> {
    let exec = Exec::new(args.threads)?;
    let size = args.size;
    let mut out = vec![0u16; size * size * 4];
    let row_major = match args.kernel.as_str() {
        "composite" => {
            let doc = composite::Document::brief(&exec, size);
            timed(args, || composite::composite(&exec, &doc, &mut out));
            false
        }
        // The C++ trial's design of the composite (a row at a time through every layer), to tell design from language.
        "composite-rows" => {
            let doc = composite::Document::brief(&exec, size);
            timed(args, || composite_rows::composite_rows(&exec, &doc, &mut out));
            false
        }
        "blur" => {
            let mut src = vec![0u16; size * size * 4];
            test_image::make(&exec, size, &mut src);
            let blur = blur::Blur::new();
            timed(args, || blur.run(&exec, size, &src, &mut out));
            true
        }
        "colour" | "colour-lut" => {
            let mut src = vec![0u16; size * size * 4];
            test_image::make(&exec, size, &mut src);
            if args.kernel == "colour" {
                let colour = colour::Colour::new();
                timed(args, || colour.run(&exec, size, &src, &mut out));
            } else {
                let lut = colour::ColourLut::new();
                timed(args, || lut.run(&exec, size, &src, &mut out));
            }
            true
        }
        // The re-run on rocketfactory-colour (card rocketfactory-2): see production.rs.
        "crate-colour" | "crate-icc" | "crate-colour16" | "crate-icc16" | "hdr" => {
            let mut src = vec![0u16; size * size * 4];
            test_image::make(&exec, size, &mut src);
            match args.kernel.as_str() {
                "crate-colour" => {
                    let colour = production::CrateColour::new();
                    timed(args, || colour.run(&exec, size, &src, &mut out));
                }
                "crate-icc" => {
                    let icc = production::CrateIcc::new();
                    timed(args, || icc.run(&exec, size, &src, &mut out));
                }
                // The crate's 16-bit image path (card rocketfactory-18).
                "crate-colour16" => {
                    let colour = production::CrateColour16::new();
                    timed(args, || colour.run(&exec, size, &src, &mut out));
                }
                "crate-icc16" => {
                    let icc = production::CrateIcc16::new();
                    timed(args, || icc.run(&exec, size, &src, &mut out));
                }
                _ => timed(args, || production::hdr(&exec, size, &src, &mut out)),
            }
            true
        }
        "delta-e" => {
            timed(args, || production::delta_e(&exec, size, &mut out));
            true
        }
        "path" => {
            let file = args.scene.as_deref().ok_or("the path kernel needs --scene")?;
            let bytes = std::fs::read(file).map_err(|e| format!("could not read {file}: {e}"))?;
            let scene = path::Scene::parse(&bytes)?;
            if scene.size != size {
                return Err(format!("the scene was made for {}, not {size}", scene.size));
            }
            timed(args, || path::fill(&exec, &scene, &mut out));
            false
        }
        other => return Err(format!("unknown kernel {other}")),
    };
    if let Some(path) = &args.out {
        if row_major {
            write_rows(path, size, |y, row| row.copy_from_slice(&out[y * size * 4..][..size * 4]))?;
        } else {
            write_rows(path, size, |y, row| composite::untile_row(size, &out, y, row))?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match parse().and_then(|args| run(&args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rf-trial: {e}");
            ExitCode::from(2)
        }
    }
}
