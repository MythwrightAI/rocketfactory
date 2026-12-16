//! The test picture a session opens, and how a tile's half floats are shown on an 8-bit sRGB canvas.

use std::sync::OnceLock;

use rocketfactory_colour::{TransferFunction, half};
use rocketfactory_core::{Rect, Rgba};

/// The test picture's pixels in `rect`, row by row, of a picture `width` by `height` made from `seed`: soft gradients
/// in the working space, rings round its middle, and fine noise, so every zoom has something to show and no two
/// tiles are alike. Opaque, and the same on every machine.
#[must_use]
pub fn test_picture(rect: Rect, width: u32, height: u32, seed: u64) -> Vec<Rgba> {
    let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let mut out = Vec::with_capacity(usize::try_from(rect.area()).unwrap_or(0));
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let (u, v) = (f64::from(x) / w, f64::from(y) / h);
            let (dx, dy) = (u - 0.5, v - 0.5);
            let ring = (0.5 + 0.5 * ((dx * dx + dy * dy).sqrt() * 96.0).cos()) * 0.35;
            let mut state = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (y as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
                ^ seed.wrapping_mul(0x1656_67b1_9e37_79f9);
            state ^= state >> 29;
            state = state.wrapping_mul(0xbf58_476d_1ce4_e5b9);
            state ^= state >> 32;
            let noise = (state & 0xffff) as f64 / 65_535.0 * 0.06;
            let r = 0.05 + 0.75 * u + ring * 0.6 + noise;
            let g = 0.08 + 0.55 * v + ring * 0.4 + noise;
            let b = 0.25 + 0.5 * (1.0 - u) * (1.0 - v) + ring + noise;
            out.push(Rgba { r: (r * r) as f32, g: (g * g) as f32, b: (b * b).min(1.0) as f32, a: 1.0 });
        }
    }
    out
}

/// A tile's pixel, premultiplied half floats in the linear working space, as a canvas shows it: 8-bit sRGB, straight
/// alpha, each channel held to 0 to 1 and rounded to nearest.
#[must_use]
pub fn display_word(words: [u16; 4]) -> [u8; 4] {
    const OPAQUE: u16 = 0x3c00;
    let table = table();
    if words[3] == OPAQUE {
        return [table[words[0] as usize], table[words[1] as usize], table[words[2] as usize], 255];
    }
    let a = half::decode(words[3]).clamp(0.0, 1.0);
    if a <= 0.0 {
        return [0, 0, 0, 0];
    }
    let encode = |word: u16| {
        let straight = (half::decode(word) / a).clamp(0.0, 1.0);
        (TransferFunction::Srgb.from_linear(straight) * 255.0 + 0.5) as u8
    };
    [encode(words[0]), encode(words[1]), encode(words[2]), (a * 255.0 + 0.5) as u8]
}

/// Every half's value, held to 0 to 1, as 8-bit sRGB.
fn table() -> &'static [u8] {
    static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..=u16::MAX)
            .map(|word| {
                let linear = half::decode(word);
                let linear = if linear.is_nan() { 0.0 } else { linear.clamp(0.0, 1.0) };
                (TransferFunction::Srgb.from_linear(linear) * 255.0 + 0.5) as u8
            })
            .collect()
    })
}

/// A colour written `#rrggbb` (or `#rrggbbaa`), 8-bit sRGB as a page's colour picker gives it, as a linear,
/// straight-alpha colour in the working space; `None` where it is not one.
#[must_use]
pub(crate) fn colour(text: &str) -> Option<Rgba> {
    let hex = text.strip_prefix('#')?;
    if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok().map(|v| f32::from(v) / 255.0);
    let a = if hex.len() == 8 { byte(6)? } else { 1.0 };
    let linear = |v: f32| TransferFunction::Srgb.to_linear(v);
    Some(Rgba { r: linear(byte(0)?), g: linear(byte(2)?), b: linear(byte(4)?), a })
}
