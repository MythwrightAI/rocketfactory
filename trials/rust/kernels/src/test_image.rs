//! The test image the blur and colour kernels take: straight RGBA16, row-major.

use crate::Exec;
use crate::numbers::hash32;

/// Fills `out` (S × S × 4 values) with the brief's test image.
pub fn make(exec: &Exec, size: usize, out: &mut [u16]) {
    assert_eq!(out.len(), size * size * 4, "the test image is S × S × 4 values");
    let s = size as u64;
    exec.for_each_chunk(
        out,
        size * 4,
        || (),
        |_, y, row| {
            let g = (y as u64 * 65535 / (s - 1)) as u16;
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                px[0] = (x as u64 * 65535 / (s - 1)) as u16;
                px[1] = g;
                px[2] = hash32((y * size + x) as u32) as u16;
                px[3] = if (x / 64 + y / 64) % 2 == 0 { 65535 } else { 32768 };
            }
        },
    );
}
