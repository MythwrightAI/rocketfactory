//! A desktop host, as moonglass's native side would be: makes the brief's test image, has the Mojo blur
//! (librocket.so, through its C ABI) blur it, and writes the raw output.
//!
//!   rocket-mojo-desktop SIZE THREADS OUT

use std::time::Instant;

extern "C" {
    /// Blurs `src` (RGBA16, row-major, size x size) into `dst` on `threads` threads; 0, or -1 for a bad size.
    fn rocket_blur(src: *const u16, dst: *mut u16, size: i64, threads: i64) -> i32;
}

fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    x
}

fn test_image(s: u32) -> Vec<u16> {
    let mut img = Vec::with_capacity((s * s * 4) as usize);
    for y in 0..s {
        for x in 0..s {
            img.push((x as u64 * 65535 / (s as u64 - 1)) as u16);
            img.push((y as u64 * 65535 / (s as u64 - 1)) as u16);
            img.push((hash32(y * s + x) & 0xFFFF) as u16);
            img.push(if (x / 64 + y / 64) % 2 == 0 { 65535 } else { 32768 });
        }
    }
    img
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: rocket-mojo-desktop SIZE THREADS OUT");
        std::process::exit(2);
    }
    let size: u32 = args[1].parse().expect("SIZE is a number");
    let threads: i64 = args[2].parse().expect("THREADS is a number");
    let src = test_image(size);
    let mut dst = vec![0u16; src.len()];
    let t0 = Instant::now();
    // SAFETY: both buffers hold size * size * 4 values and outlive the call; the library keeps no pointer after it.
    let rc = unsafe { rocket_blur(src.as_ptr(), dst.as_mut_ptr(), size as i64, threads) };
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    if rc != 0 {
        eprintln!("rocket-mojo-desktop: rocket_blur refused size {size}");
        std::process::exit(1);
    }
    let bytes: Vec<u8> = dst.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&args[3], bytes).expect("could not write the output");
    println!("{{\"host\":\"rust\",\"kernel\":\"blur\",\"size\":{size},\"threads\":{threads},\"ms\":{ms:.3}}}");
}
