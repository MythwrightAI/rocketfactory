//! A desktop host calling the kernels as a library, as moonglass's Rust window would: no glue, no copies.
//!   rf-desktop-join <out.raw> [threads]

use rf_kernels::{Exec, blur::Blur, test_image};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let out = args.next().ok_or("usage: rf-desktop-join <out.raw> [threads]")?;
    let threads = args.next().map_or(Ok(1), |t| t.parse().map_err(|_| format!("{t} is not a number of threads")))?;
    let (size, exec) = (1024, Exec::new(threads)?);
    let mut image = vec![0u16; size * size * 4];
    test_image::make(&exec, size, &mut image);
    let mut blurred = vec![0u16; image.len()];
    // Five runs and their median, as the other languages' hosts report.
    let blur = Blur::new();
    let mut ms: Vec<f64> = (0..5)
        .map(|_| {
            let began = std::time::Instant::now();
            blur.run(&exec, size, &image, &mut blurred);
            began.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    ms.sort_by(f64::total_cmp);
    println!(r#"{{"host":"rust desktop","threads":{threads},"ms":{:.3},"runs_ms":{ms:?}}}"#, ms[2]);
    let bytes: Vec<u8> = blurred.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&out, bytes).map_err(|e| format!("could not write {out}: {e}"))
}
