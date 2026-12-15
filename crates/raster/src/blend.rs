//! The blend modes: how a layer's colour mixes with what is below it, on the CPU (the oracle) and as WGSL.
//!
//! Each mode is the blend function `B(Cb, Cs)` of the W3C's Compositing and Blending Level 1, applied by its general
//! formula for blending and then composited source-over, on premultiplied values:
//!
//! `Cs' = (1 − αb) × Cs + αb × B(Cb, Cs)`, `co = Cs' × αs + cb × (1 − αs)`, `αo = αs + αb × (1 − αs)`.
//!
//! `Cb` is the backdrop's colour unpremultiplied, `Cs` the layer's (stored straight), and `αs` the layer pixel's alpha
//! times its opacity times its fill. The specification's sixteen modes are here with its formulas (its `HardLight`,
//! `SoftLight`, `ColorDodge`, `ColorBurn`, `Lum`, `Sat`, `SetSat`, `SetLum` and `ClipColor` named as it names them),
//! and a seventeenth, add, the sum Level 2 calls `plus-lighter`, taken as a blend function and not clamped. The order
//! and the names are Argo's (`argo-raster`'s `blend.rs`), taken as a contract: a document keeps a mode's name, never
//! its place.
//!
//! The working space is linear, and a 16-bit float layer holds values below 0 and above 1, where the specification
//! defines nothing. There each formula is evaluated as written, with three guards (decision 0007):
//!
//! - colour dodge and colour burn compare with `≤ 0` and `≥ 1` where it says `= 0` and `= 1`, and, as written,
//!   return within 0 to 1 whatever they are given;
//! - `ClipColor` holds a colour not to 0 to 1 but to 0 to 1 widened to take in both colours blended (`min(0, …)`
//!   and `max(1, …)` of their channels), its factor held to 0 to 1: within 0 to 1 that is W3C's formula, it has no
//!   step where a luminosity crosses 0 or 1, and a luminosity past white is held to the brightest channel given (a
//!   colour taken to luminosity 2 by a grey of 2 becomes that grey);
//! - a colour that is all one value is never divided by its zero range.
//!
//! On colours within 0 to 1 the modes are W3C's: the crate's tests hold the four non-separable ones to W3C's
//! formulas written with no guard, over a grid with black and white and values a float inside them.
//!
//! [`BlendMode::WGSL`] is the same, a function each, for the GPU; `rocketfactory-gpu`'s tests hold it to
//! [`BlendMode::over`] over a grid of colours, alphas and modes, within [`F16_TOLERANCE`].

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::Rgba;

/// How far a pass on the GPU may be from its CPU oracle where the difference is explained by storage in half floats:
/// a half near 1 steps by about 0.0005, and twice that leaves room for a rounding on the way in and one on the way
/// out. Argo's `F16_TOLERANCE`, per channel, absolute, in linear values.
pub const F16_TOLERANCE: f32 = 2e-3;

/// A layer's blend mode. Its number ([`BlendMode::code`]) is what the GPU is given; a document keeps its name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum BlendMode {
    /// `B = Cs`: the layer covers what is below by its alpha.
    #[default]
    Normal = 0,
    /// `B = Cb × Cs`: darkens; white leaves the backdrop as it is.
    Multiply = 1,
    /// `B = Cb + Cs − Cb × Cs`: lightens; black leaves it as it is.
    Screen = 2,
    /// Hard light with the two swapped: multiplies or screens by the backdrop.
    Overlay = 3,
    /// Multiplies where the layer is darker than one half, screens where lighter.
    HardLight = 4,
    /// A softer hard light, by W3C's formula.
    SoftLight = 5,
    /// `B = min(Cb, Cs)`.
    Darken = 6,
    /// `B = max(Cb, Cs)`.
    Lighten = 7,
    /// Darkens the backdrop to the layer: `1 − min(1, (1 − Cb) / Cs)`.
    ColourBurn = 8,
    /// Brightens the backdrop to the layer: `min(1, Cb / (1 − Cs))`.
    ColourDodge = 9,
    /// `B = |Cb − Cs|`.
    Difference = 10,
    /// `B = Cb + Cs − 2 × Cb × Cs`: difference, softer in the middle.
    Exclusion = 11,
    /// The layer's hue, with the backdrop's saturation and luminosity.
    Hue = 12,
    /// The layer's saturation, with the backdrop's hue and luminosity.
    Saturation = 13,
    /// The layer's hue and saturation, with the backdrop's luminosity.
    Colour = 14,
    /// The layer's luminosity, with the backdrop's hue and saturation.
    Luminosity = 15,
    /// `B = Cb + Cs`: the sum, not clamped (linear dodge).
    Add = 16,
}

impl BlendMode {
    /// Every mode, in the order a picker shows them.
    pub const ALL: [Self; 17] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::HardLight,
        Self::SoftLight,
        Self::Darken,
        Self::Lighten,
        Self::ColourBurn,
        Self::ColourDodge,
        Self::Difference,
        Self::Exclusion,
        Self::Hue,
        Self::Saturation,
        Self::Colour,
        Self::Luminosity,
        Self::Add,
    ];

    /// Its name, as a document keeps it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Multiply => "multiply",
            Self::Screen => "screen",
            Self::Overlay => "overlay",
            Self::HardLight => "hard-light",
            Self::SoftLight => "soft-light",
            Self::Darken => "darken",
            Self::Lighten => "lighten",
            Self::ColourBurn => "colour-burn",
            Self::ColourDodge => "colour-dodge",
            Self::Difference => "difference",
            Self::Exclusion => "exclusion",
            Self::Hue => "hue",
            Self::Saturation => "saturation",
            Self::Colour => "colour",
            Self::Luminosity => "luminosity",
            Self::Add => "add",
        }
    }

    /// The mode named `name`, as [`BlendMode::name`] gives it; `None` for any other word, never a guess.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    /// Its number, as [`BlendMode::WGSL`]'s `rocketfactory_blend` takes it.
    #[must_use]
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// Whether each channel is blended alone (all but hue, saturation, colour and luminosity).
    #[must_use]
    pub const fn separable(self) -> bool {
        !matches!(self, Self::Hue | Self::Saturation | Self::Colour | Self::Luminosity)
    }

    /// The blend function `B(Cb, Cs)`: `backdrop` and `source` straight, linear.
    #[must_use]
    pub fn blend(self, backdrop: [f32; 3], source: [f32; 3]) -> [f32; 3] {
        let (cb, cs) = (backdrop, source);
        let each = |f: fn(f32, f32) -> f32| [f(cb[0], cs[0]), f(cb[1], cs[1]), f(cb[2], cs[2])];
        match self {
            Self::Normal => cs,
            Self::Multiply => each(|b, s| b * s),
            Self::Screen => each(|b, s| b + s - b * s),
            Self::Overlay => each(|b, s| hard_light(s, b)),
            Self::HardLight => each(hard_light),
            Self::SoftLight => each(soft_light),
            Self::Darken => each(f32::min),
            Self::Lighten => each(f32::max),
            Self::ColourBurn => each(colour_burn),
            Self::ColourDodge => each(colour_dodge),
            Self::Difference => each(|b, s| (b - s).abs()),
            Self::Exclusion => each(|b, s| b + s - 2.0 * b * s),
            Self::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb), limits(cb, cs)),
            Self::Saturation => set_lum(set_sat(cb, sat(cs)), lum(cb), limits(cb, cs)),
            Self::Colour => set_lum(cs, lum(cb), limits(cb, cs)),
            Self::Luminosity => set_lum(cb, lum(cs), limits(cb, cs)),
            Self::Add => each(|b, s| b + s),
        }
    }

    /// `pixel` (straight alpha) blended in this mode over `below` (premultiplied), `strength` its layer's opacity
    /// times fill: the general formula and source-over, as the module says. A pixel that covers nothing leaves
    /// `below` as it is.
    #[must_use]
    pub fn over(self, below: Premultiplied, pixel: Rgba, strength: f32) -> Premultiplied {
        let a = pixel.a.clamp(0.0, 1.0) * strength;
        if a == 0.0 {
            return below;
        }
        let source = [pixel.r, pixel.g, pixel.b];
        let mixed = if self == Self::Normal {
            source
        } else {
            let ab = below.a;
            let cb = if ab > 0.0 { [below.r / ab, below.g / ab, below.b / ab] } else { [0.0; 3] };
            let blended = self.blend(cb, source);
            [0, 1, 2].map(|k| (1.0 - ab) * source[k] + ab * blended[k])
        };
        let rest = 1.0 - a;
        Premultiplied {
            r: mixed[0] * a + below.r * rest,
            g: mixed[1] * a + below.g * rest,
            b: mixed[2] * a + below.b * rest,
            a: a + below.a * rest,
        }
    }

    /// `pixel` (straight alpha) blended in this mode onto `below` (premultiplied) only where `below` is: how a layer
    /// clipped to the one below it is drawn onto that layer (W3C's `source-atop` with the general formula, decision
    /// 0010). `co = Cs' × αs × αb + cb × (1 − αs)`, and the alpha stays `below`'s.
    #[must_use]
    pub fn atop(self, below: Premultiplied, pixel: Rgba, strength: f32) -> Premultiplied {
        let a = pixel.a.clamp(0.0, 1.0) * strength;
        let ab = below.a;
        if a == 0.0 || ab <= 0.0 {
            return below;
        }
        let source = [pixel.r, pixel.g, pixel.b];
        let mixed = if self == Self::Normal {
            source
        } else {
            let blended = self.blend([below.r / ab, below.g / ab, below.b / ab], source);
            [0, 1, 2].map(|k| (1.0 - ab) * source[k] + ab * blended[k])
        };
        let (rest, covers) = (1.0 - a, a * ab);
        Premultiplied {
            r: mixed[0] * covers + below.r * rest,
            g: mixed[1] * covers + below.g * rest,
            b: mixed[2] * covers + below.b * rest,
            a: ab,
        }
    }

    /// The modes as WGSL: `rocketfactory_blend(mode, cb, cs)` is [`BlendMode::blend`] for the mode numbered `mode`
    /// ([`BlendMode::code`]), `rocketfactory_blend_over(mode, below, pixel, strength)` is [`BlendMode::over`],
    /// `rocketfactory_blend_atop` is [`BlendMode::atop`], and `rocketfactory_unpremultiply` takes a premultiplied
    /// colour to its straight one (transparent to all zeros). A number that is no mode blends as normal.
    pub const WGSL: &str = r"
// rocketfactory shader: raster.blend
fn rocketfactory_hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        return 2.0 * b * s;
    }
    return 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
}

fn rocketfactory_soft_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        return b - (1.0 - 2.0 * s) * b * (1.0 - b);
    }
    var d = 0.0;
    if b <= 0.25 {
        d = ((16.0 * b - 12.0) * b + 4.0) * b;
    } else {
        d = sqrt(b);
    }
    return b + (2.0 * s - 1.0) * (d - b);
}

fn rocketfactory_colour_burn(b: f32, s: f32) -> f32 {
    if b >= 1.0 {
        return 1.0;
    }
    if s <= 0.0 {
        return 0.0;
    }
    return 1.0 - min(1.0, (1.0 - b) / s);
}

fn rocketfactory_colour_dodge(b: f32, s: f32) -> f32 {
    if b <= 0.0 {
        return 0.0;
    }
    if s >= 1.0 {
        return 1.0;
    }
    return min(1.0, b / (1.0 - s));
}

fn rocketfactory_lum(c: vec3<f32>) -> f32 {
    return 0.3 * c.r + 0.59 * c.g + 0.11 * c.b;
}

fn rocketfactory_sat(c: vec3<f32>) -> f32 {
    return max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b);
}

fn rocketfactory_set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let n = min(min(c.r, c.g), c.b);
    let x = max(max(c.r, c.g), c.b);
    if x <= n {
        return vec3<f32>(0.0);
    }
    return (c - vec3<f32>(n)) * s / (x - n);
}

fn rocketfactory_clip_colour(c: vec3<f32>, lo: f32, hi: f32) -> vec3<f32> {
    let l = rocketfactory_lum(c);
    let n = min(min(c.r, c.g), c.b);
    let x = max(max(c.r, c.g), c.b);
    var out = c;
    if n < lo && l > n {
        let k = clamp((l - lo) / (l - n), 0.0, 1.0);
        out = vec3<f32>(l) + (out - vec3<f32>(l)) * k;
    }
    if x > hi && x > l {
        let k = clamp((hi - l) / (x - l), 0.0, 1.0);
        out = vec3<f32>(l) + (out - vec3<f32>(l)) * k;
    }
    return out;
}

fn rocketfactory_set_lum(c: vec3<f32>, l: f32, cb: vec3<f32>, cs: vec3<f32>) -> vec3<f32> {
    let lo = min(min(min(min(min(min(0.0, cb.r), cb.g), cb.b), cs.r), cs.g), cs.b);
    let hi = max(max(max(max(max(max(1.0, cb.r), cb.g), cb.b), cs.r), cs.g), cs.b);
    let d = l - rocketfactory_lum(c);
    return rocketfactory_clip_colour(c + vec3<f32>(d), lo, hi);
}

fn rocketfactory_blend(mode: u32, cb: vec3<f32>, cs: vec3<f32>) -> vec3<f32> {
    switch mode {
        case 1u: { return cb * cs; }
        case 2u: { return cb + cs - cb * cs; }
        case 3u: {
            return vec3<f32>(rocketfactory_hard_light(cs.r, cb.r), rocketfactory_hard_light(cs.g, cb.g),
                rocketfactory_hard_light(cs.b, cb.b));
        }
        case 4u: {
            return vec3<f32>(rocketfactory_hard_light(cb.r, cs.r), rocketfactory_hard_light(cb.g, cs.g),
                rocketfactory_hard_light(cb.b, cs.b));
        }
        case 5u: {
            return vec3<f32>(rocketfactory_soft_light(cb.r, cs.r), rocketfactory_soft_light(cb.g, cs.g),
                rocketfactory_soft_light(cb.b, cs.b));
        }
        case 6u: { return min(cb, cs); }
        case 7u: { return max(cb, cs); }
        case 8u: {
            return vec3<f32>(rocketfactory_colour_burn(cb.r, cs.r), rocketfactory_colour_burn(cb.g, cs.g),
                rocketfactory_colour_burn(cb.b, cs.b));
        }
        case 9u: {
            return vec3<f32>(rocketfactory_colour_dodge(cb.r, cs.r), rocketfactory_colour_dodge(cb.g, cs.g),
                rocketfactory_colour_dodge(cb.b, cs.b));
        }
        case 10u: { return abs(cb - cs); }
        case 11u: { return cb + cs - 2.0 * cb * cs; }
        case 12u: {
            let c = rocketfactory_set_sat(cs, rocketfactory_sat(cb));
            return rocketfactory_set_lum(c, rocketfactory_lum(cb), cb, cs);
        }
        case 13u: {
            let c = rocketfactory_set_sat(cb, rocketfactory_sat(cs));
            return rocketfactory_set_lum(c, rocketfactory_lum(cb), cb, cs);
        }
        case 14u: { return rocketfactory_set_lum(cs, rocketfactory_lum(cb), cb, cs); }
        case 15u: { return rocketfactory_set_lum(cb, rocketfactory_lum(cs), cb, cs); }
        case 16u: { return cb + cs; }
        default: { return cs; }
    }
}

fn rocketfactory_blend_over(mode: u32, below: vec4<f32>, pixel: vec4<f32>, strength: f32) -> vec4<f32> {
    let a = clamp(pixel.a, 0.0, 1.0) * strength;
    if a == 0.0 {
        return below;
    }
    var mixed = pixel.rgb;
    if mode != 0u && mode <= 16u {
        let ab = below.a;
        var cb = vec3<f32>(0.0);
        if ab > 0.0 {
            cb = below.rgb / ab;
        }
        mixed = (1.0 - ab) * pixel.rgb + ab * rocketfactory_blend(mode, cb, pixel.rgb);
    }
    let rest = 1.0 - a;
    return vec4<f32>(mixed * a + below.rgb * rest, a + below.a * rest);
}

fn rocketfactory_blend_atop(mode: u32, below: vec4<f32>, pixel: vec4<f32>, strength: f32) -> vec4<f32> {
    let a = clamp(pixel.a, 0.0, 1.0) * strength;
    let ab = below.a;
    if a == 0.0 || ab <= 0.0 {
        return below;
    }
    var mixed = pixel.rgb;
    if mode != 0u && mode <= 16u {
        mixed = (1.0 - ab) * pixel.rgb + ab * rocketfactory_blend(mode, below.rgb / ab, pixel.rgb);
    }
    let rest = 1.0 - a;
    return vec4<f32>(mixed * (a * ab) + below.rgb * rest, ab);
}

fn rocketfactory_unpremultiply(c: vec4<f32>) -> vec4<f32> {
    if c.a > 0.0 {
        return vec4<f32>(c.rgb / c.a, c.a);
    }
    return vec4<f32>(0.0);
}
";
}

/// W3C's `HardLight`: multiply through the source's dark half, screen through its light half. Overlay is this with
/// the two swapped, so both are one function.
fn hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }
}

/// W3C's `SoftLight`.
fn soft_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        return b - (1.0 - 2.0 * s) * b * (1.0 - b);
    }
    let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
    b + (2.0 * s - 1.0) * (d - b)
}

/// W3C's `ColorBurn`: white is never burnt, and a black layer burns all the way.
fn colour_burn(b: f32, s: f32) -> f32 {
    if b >= 1.0 {
        1.0
    } else if s <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - b) / s).min(1.0)
    }
}

/// W3C's `ColorDodge`: black is never dodged, and a white layer dodges all the way.
fn colour_dodge(b: f32, s: f32) -> f32 {
    if b <= 0.0 {
        0.0
    } else if s >= 1.0 {
        1.0
    } else {
        (b / (1.0 - s)).min(1.0)
    }
}

/// W3C's `Lum`, with its weights.
fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

/// W3C's `Sat`: the colour's range.
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// W3C's `SetSat`, written as one affine map instead of its sort into min, mid and max, which comes to the same: the
/// smallest channel to 0, the largest to `s`, the middle in proportion; all 0 for a colour with no range.
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if x <= n {
        return [0.0; 3];
    }
    c.map(|v| (v - n) * s / (x - n))
}

/// W3C's `ClipColor`, toward the limits the module says: a colour reaching below `lo` or above `hi` is moved toward
/// its grey of the same luminosity until it is within them, its factor held to 0 to 1, and a colour with no range is
/// never divided by it. Continuous everywhere: no step where the luminosity crosses 0 or 1.
fn clip_colour(c: [f32; 3], [lo, hi]: [f32; 2]) -> [f32; 3] {
    let l = lum(c);
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    let mut out = c;
    if n < lo && l > n {
        let k = ((l - lo) / (l - n)).clamp(0.0, 1.0);
        out = out.map(|v| l + (v - l) * k);
    }
    if x > hi && x > l {
        let k = ((hi - l) / (x - l)).clamp(0.0, 1.0);
        out = out.map(|v| l + (v - l) * k);
    }
    out
}

/// The range `ClipColor` holds a colour to: 0 to 1 widened to take in both colours blended, so that colours within
/// 0 to 1 are held to it exactly as W3C holds them, and a working value beyond it is held to its own reach.
fn limits(cb: [f32; 3], cs: [f32; 3]) -> [f32; 2] {
    let lo = cb.iter().chain(&cs).fold(0.0f32, |m, v| m.min(*v));
    let hi = cb.iter().chain(&cs).fold(1.0f32, |m, v| m.max(*v));
    [lo, hi]
}

/// W3C's `SetLum`, held to `limits`.
fn set_lum(c: [f32; 3], l: f32, limits: [f32; 2]) -> [f32; 3] {
    let d = l - lum(c);
    clip_colour(c.map(|v| v + d), limits)
}
