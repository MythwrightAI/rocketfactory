//! Calls rocketfactory's blur through its C ABI (include/rocketfactory/rf.h), declared here by hand.
//!
//!     rf-desktop-host --size S --threads N --out FILE
//!
//! Prints one JSON line with the median of five runs.

use std::ffi::{CStr, c_char};
use std::time::Instant;

#[repr(C)]
struct RfPool {
    _opaque: [u8; 0],
}

type RfStatus = i32; // rf_status: RF_OK is 0

unsafe extern "C" {
    fn rf_status_text(status: RfStatus) -> *const c_char;
    fn rf_pool_create(threads: u32) -> *mut RfPool;
    fn rf_pool_destroy(pool: *mut RfPool);
    fn rf_gaussian_weights(radius: u32, sigma: f64, weights: *mut f32) -> RfStatus;
    fn rf_blur(pool: *mut RfPool, width: u32, height: u32, input: *const u16, output: *mut u16, weights: *const f32, radius: u32) -> RfStatus;
}

/// The library's threads, alive as long as this is.
struct Pool(*mut RfPool);

impl Pool {
    fn new(threads: u32) -> Result<Self, String> {
        let p = unsafe { rf_pool_create(threads) };
        if p.is_null() { Err("could not start the threads".into()) } else { Ok(Pool(p)) }
    }

    fn blur(&self, width: u32, height: u32, input: &[u16], output: &mut [u16], weights: &[f32]) -> Result<(), String> {
        let n = width as usize * height as usize * 4;
        if input.len() != n || output.len() != n || weights.len() % 2 == 0 {
            return Err("the buffers do not fit the image".into());
        }
        let radius = (weights.len() / 2) as u32;
        let s = unsafe { rf_blur(self.0, width, height, input.as_ptr(), output.as_mut_ptr(), weights.as_ptr(), radius) };
        check(s)
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        unsafe { rf_pool_destroy(self.0) }
    }
}

fn check(s: RfStatus) -> Result<(), String> {
    if s == 0 { Ok(()) } else { Err(unsafe { CStr::from_ptr(rf_status_text(s)) }.to_string_lossy().into_owned()) }
}

fn gaussian(radius: u32) -> Result<Vec<f32>, String> {
    let mut w = vec![0f32; 2 * radius as usize + 1];
    check(unsafe { rf_gaussian_weights(radius, radius as f64 / 3.0, w.as_mut_ptr()) })?;
    Ok(w)
}

fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^ (x >> 16)
}

fn test_image(s: u32) -> Vec<u16> {
    let mut img = Vec::with_capacity(s as usize * s as usize * 4);
    for y in 0..s {
        for x in 0..s {
            img.push((x as u64 * 65535 / (s as u64 - 1)) as u16);
            img.push((y as u64 * 65535 / (s as u64 - 1)) as u16);
            img.push((hash32(y.wrapping_mul(s).wrapping_add(x)) & 0xFFFF) as u16);
            img.push(if (x / 64 + y / 64) % 2 == 0 { 65535 } else { 32768 });
        }
    }
    img
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let size: u32 = value("--size").unwrap_or("1024".into()).parse().map_err(|_| "--size takes a number")?;
    let threads: u32 = value("--threads").unwrap_or("1".into()).parse().map_err(|_| "--threads takes a number")?;
    if size < 2 {
        return Err("--size must be at least 2".into());
    }
    let pool = Pool::new(threads)?;
    let weights = gaussian(20)?;
    let input = test_image(size);
    let mut output = vec![0u16; input.len()];
    let mut times = Vec::new();
    for _ in 0..5 {
        let t0 = Instant::now();
        pool.blur(size, size, &input, &mut output, &weights)?;
        times.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    if let Some(path) = value("--out") {
        let bytes: Vec<u8> = output.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(&path, bytes).map_err(|e| format!("could not write {path}: {e}"))?;
    }
    println!(r#"{{"lang":"cpp","host":"rust","kernel":"blur","size":{size},"threads":{threads},"ms":{:.3}}}"#, times[2]);
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("rf-desktop-host: {e}");
        std::process::exit(2);
    }
}
