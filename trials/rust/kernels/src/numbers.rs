//! The numbers every kernel shares.

/// The brief's integer hash; every multiplication wraps.
#[inline(always)]
pub fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    x
}

/// `H(a, b) = hash32(a * 16 + b)`.
#[inline(always)]
pub fn h(a: u32, b: u32) -> u32 {
    hash32(a.wrapping_mul(16).wrapping_add(b))
}

/// `v` clamped to [0, 1]. The kernels' values are never NaN, so this is two plain comparisons (`f32::clamp`
/// and `min` also look after NaN, which costs instructions in every vector).
#[inline(always)]
pub fn unit(v: f32) -> f32 {
    let v = if v > 0.0 { v } else { 0.0 };
    if v < 1.0 { v } else { 1.0 }
}

/// A value in [0, 1] rounded to 16 bits; outside it, clamped first.
#[cfg(not(feature = "vector-round"))]
#[inline(always)]
pub fn unit_to_16(v: f32) -> u16 {
    (unit(v) * 65535.0 + 0.5) as u16
}

/// The same with no float-to-integer conversion, for the experiment that separates design from language: Rust's
/// conversions saturate, which x86 before AVX-512 has no vector instruction for, so `as u16` stays scalar in every
/// kernel's last step. The rounded value is a whole number below 2^23, so adding 2^23 puts it in the low bits
/// exactly, and the result is the same to the bit.
#[cfg(feature = "vector-round")]
#[inline(always)]
pub fn unit_to_16(v: f32) -> u16 {
    let y = (unit(v) * 65535.0 + 0.5).floor();
    ((y + 8_388_608.0).to_bits() - 0x4B00_0000) as u16
}

/// Multiply and add, fused where the target has it and plain where it does not (a fused multiply-add
/// with no instruction for it is a call into the C library).
#[inline(always)]
pub fn mul_add(a: f32, b: f32, c: f32) -> f32 {
    #[cfg(target_feature = "fma")]
    {
        a.mul_add(b, c)
    }
    #[cfg(not(target_feature = "fma"))]
    {
        a * b + c
    }
}
