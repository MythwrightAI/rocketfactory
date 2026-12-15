//! IEEE 754 half-precision floats (binary16) as their bits, for what is stored or uploaded as `f16`: the display's
//! `rgba16float` table and the raster crate's tiles. Stable Rust has no `f16` yet, so the bits are worked by hand.

/// `x` as an IEEE 754 half's bits, rounded to nearest, ties to even: a NaN stays a NaN (quiet), and a value past the
/// largest half (65504, and half a step more) becomes an infinity of its sign.
#[must_use]
pub fn encode(x: f32) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x7f_ffff;
    if exponent == 0xff {
        return sign | 0x7c00 | if mantissa == 0 { 0 } else { 0x200 };
    }
    let e = exponent - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    let round = |value: u32, shift: u32| {
        let (q, rest, half) = (value >> shift, value & ((1 << shift) - 1), 1 << (shift - 1));
        if rest > half || (rest == half && q & 1 == 1) { q + 1 } else { q }
    };
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        return sign | round(mantissa | 0x80_0000, (14 - e) as u32) as u16;
    }
    sign | round(((e as u32) << 23) | mantissa, 13) as u16
}

/// The value of the half whose bits are `bits`, exactly: every half is an `f32`.
#[must_use]
pub fn decode(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = u32::from(bits >> 10) & 0x1f;
    let mantissa = u32::from(bits & 0x3ff);
    let magnitude = match exponent {
        // Zero and the subnormals: the mantissa in units of 2^-24, which f32 holds exactly.
        0 => {
            let value = mantissa as f32 * 2f32.powi(-24);
            return if sign == 0 { value } else { -value };
        }
        0x1f => 0x7f80_0000 | (mantissa << 13),
        _ => ((exponent + 127 - 15) << 23) | (mantissa << 13),
    };
    f32::from_bits(sign | magnitude)
}

#[cfg(test)]
mod tests {
    use super::encode as half;

    #[test]
    fn halves_round_to_nearest_even_through_the_subnormals() {
        assert_eq!(half(0.0), 0);
        assert_eq!(half(-0.0), 0x8000);
        assert_eq!(half(1.0), 0x3c00);
        assert_eq!(half(0.5), 0x3800);
        assert_eq!(half(65504.0), 0x7bff);
        assert_eq!(half(65520.0), 0x7c00);
        assert_eq!(half(f32::INFINITY), 0x7c00);
        assert_eq!(half(f32::NAN) & 0x7e00, 0x7e00);
        assert_eq!(half(1.0 + 1.0 / 2048.0), 0x3c00); // a tie, to even
        assert_eq!(half(1.0 + 3.0 / 2048.0), 0x3c02); // a tie, to even
        assert_eq!(half(2.0f32.powi(-24)), 1); // the smallest subnormal
        assert_eq!(half(2.0f32.powi(-25)), 0); // half of it: a tie, to even
        assert_eq!(half(1e-7), 2);
        assert_eq!(half(2.0f32.powi(-14)), 0x0400); // the smallest normal
    }
}
