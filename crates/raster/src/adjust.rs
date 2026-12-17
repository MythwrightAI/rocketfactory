//! Adjustments: levels, curves, and hue and saturation, each a map of a colour that an adjustment layer applies to
//! what is below it (decision 0009). Their parameters are plain values, checked when they are given to a stack; the
//! maps are the CPU oracle, and [`Adjustment::WGSL`] is the same arithmetic for the GPU.
//!
//! The contracts are Argo's (`argo-raster`'s `effects.rs`): levels as a floor, a ceiling and a midtone gamma; curves
//! as a Fritsch–Carlson monotone cubic, each channel's curve first and the master's over it; hue, saturation and
//! lightness by its HSL formulas. Two things are new: levels have an output range and a curve for each channel and
//! the master, and curves take up to 16 points anywhere on 0 to 1, not five fixed stations.
//!
//! Each acts on a colour within 0 to 1, as these tools are defined: a working value below 0 or above 1 is held to
//! that range first, and what comes out is within it.

use std::fmt;

/// The least gap between two of a curve's points along x, and between a levels channel's input black and white:
/// 1/65536. Neighbouring 16-bit values (1/65535 apart) are wider. A slope across a gap so small stays finite (under
/// 3 × 65536), and its division is safe on a device that flushes tiny numbers to zero.
pub const LEAST_GAP: f32 = 1.0 / 65536.0;

/// What a levels channel does: inputs at or below `input_black` become `output_black`, at or above `input_white`
/// become `output_white`, and between them follow `t^(1/gamma)`, `t` their place from black to white.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelsChannel {
    /// The input that becomes black, 0 to 1, below `input_white`.
    pub input_black: f32,
    /// The input that becomes white, 0 to 1.
    pub input_white: f32,
    /// The midtones' bend, 0.1 to 10: 1 is straight, above 1 brightens.
    pub gamma: f32,
    /// What black becomes, 0 to 1.
    pub output_black: f32,
    /// What white becomes, 0 to 1 (below `output_black` inverts).
    pub output_white: f32,
}

impl LevelsChannel {
    /// Changes nothing.
    pub const IDENTITY: Self =
        Self { input_black: 0.0, input_white: 1.0, gamma: 1.0, output_black: 0.0, output_white: 1.0 };

    /// The channel's value for `x`, held to 0 to 1.
    #[must_use]
    pub fn apply(&self, x: f32) -> f32 {
        let t = ((x - self.input_black) / (self.input_white - self.input_black)).clamp(0.0, 1.0);
        // At a gamma of 1 the midtones are not bent: `t` as it is, not `exp2(log2(t))`, which was not `t` at 17% of the
        // inputs tested and up to 11 ulp off it near black. An identity channel then gives its input back to the bit, and
        // one that moves only its black and white costs no `log2` or `exp2` (way 1 of the compositing design; the
        // decision beside 0009).
        let bent = if t <= 0.0 {
            0.0
        } else if self.gamma == 1.0 {
            t
        } else {
            (t.log2() / self.gamma).exp2()
        };
        self.output_black + bent * (self.output_white - self.output_black)
    }

    fn check(&self, which: &'static str) -> Result<(), AdjustmentError> {
        let unit = |v: f32| (0.0..=1.0).contains(&v);
        if !(unit(self.input_black) && unit(self.input_white) && unit(self.output_black) && unit(self.output_white)) {
            return Err(AdjustmentError::LevelsOutsideZeroToOne(which));
        }
        if self.input_white - self.input_black < LEAST_GAP {
            return Err(AdjustmentError::LevelsBlackNotBelowWhite(which));
        }
        if !(0.1..=10.0).contains(&self.gamma) {
            return Err(AdjustmentError::LevelsGamma(which));
        }
        Ok(())
    }
}

/// Levels: a channel for red, green and blue, then the master over all three.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    /// Over all three, after each channel's own.
    pub master: LevelsChannel,
    /// Red's own.
    pub red: LevelsChannel,
    /// Green's own.
    pub green: LevelsChannel,
    /// Blue's own.
    pub blue: LevelsChannel,
}

impl Levels {
    /// Changes nothing.
    pub const IDENTITY: Self = Self {
        master: LevelsChannel::IDENTITY,
        red: LevelsChannel::IDENTITY,
        green: LevelsChannel::IDENTITY,
        blue: LevelsChannel::IDENTITY,
    };

    /// The four channels in the order a device is given them: master, red, green, blue.
    #[must_use]
    pub const fn channels(&self) -> [LevelsChannel; 4] {
        [self.master, self.red, self.green, self.blue]
    }
}

/// Curves: a curve for red, green and blue, then the master over all three. Each is 2 to 16 points `(x, y)`, every
/// coordinate within 0 to 1, `x` strictly ascending.
#[derive(Clone, Debug, PartialEq)]
pub struct Curves {
    /// Over all three, after each channel's own.
    pub master: Vec<(f32, f32)>,
    /// Red's own.
    pub red: Vec<(f32, f32)>,
    /// Green's own.
    pub green: Vec<(f32, f32)>,
    /// Blue's own.
    pub blue: Vec<(f32, f32)>,
}

impl Curves {
    /// The most points a curve has.
    pub const MOST_POINTS: usize = 16;

    /// Changes nothing: each curve from (0, 0) to (1, 1).
    #[must_use]
    pub fn identity() -> Self {
        let line = vec![(0.0, 0.0), (1.0, 1.0)];
        Self { master: line.clone(), red: line.clone(), green: line.clone(), blue: line }
    }

    /// The four curves as splines, in the order a device is given them: master, red, green, blue.
    #[must_use]
    pub fn splines(&self) -> [Spline; 4] {
        [&self.master, &self.red, &self.green, &self.blue].map(|points| Spline::through(points))
    }
}

/// A monotone cubic through a curve's points (Fritsch and Carlson's, with Fritsch and Butland's tangents for uneven
/// spacing): on each span it stays between the span's two `y`, so it never overshoots a point and a rising curve
/// never turns back. Outside the first and last points it is level.
#[derive(Clone, Debug, PartialEq)]
pub struct Spline {
    /// The points' `x`.
    pub x: Vec<f32>,
    /// The points' `y`.
    pub y: Vec<f32>,
    /// The slope at each point.
    pub m: Vec<f32>,
}

impl Spline {
    /// The spline through `points`, which must be a curve as [`Curves`] says and [`Adjustment::check`] holds it to.
    ///
    /// # Panics
    ///
    /// For fewer than two points.
    #[must_use]
    pub fn through(points: &[(f32, f32)]) -> Self {
        let (x, y): (Vec<f32>, Vec<f32>) = points.iter().copied().unzip();
        let n = x.len();
        let delta: Vec<f32> = (0..n - 1).map(|i| (y[i + 1] - y[i]) / (x[i + 1] - x[i])).collect();
        let mut m = vec![0.0; n];
        m[0] = delta[0];
        m[n - 1] = delta[n - 2];
        for i in 1..n - 1 {
            if delta[i - 1] * delta[i] > 0.0 {
                let (h0, h1) = (x[i] - x[i - 1], x[i + 1] - x[i]);
                m[i] = 3.0 * (h0 + h1) / ((2.0 * h1 + h0) / delta[i - 1] + (h1 + 2.0 * h0) / delta[i]);
            }
        }
        Self { x, y, m }
    }

    /// Whether it is the identity: exactly the two points (0, 0) and (1, 1), each with a slope of 1, as
    /// [`Spline::through`] makes them. The slopes are public, so two points alone do not make it the identity: with
    /// slopes of 0 the same two points are a curve below the line.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.x == [0.0, 1.0] && self.y == [0.0, 1.0] && self.m == [1.0, 1.0]
    }

    /// Its value at `x`.
    #[must_use]
    pub fn at(&self, x: f32) -> f32 {
        let last = self.x.len() - 1;
        if x <= self.x[0] {
            return self.y[0];
        }
        if x >= self.x[last] {
            return self.y[last];
        }
        // The identity curve, exactly (0, 0) to (1, 1) with slopes of 1, is `x` itself: no span is found or evaluated,
        // and its input comes back to the bit (way 1 of the compositing design).
        if self.is_identity() {
            return x;
        }
        let mut i = 0;
        while i + 1 < last && x >= self.x[i + 1] {
            i += 1;
        }
        hermite(x, self.x[i], self.x[i + 1], self.y[i], self.y[i + 1], self.m[i], self.m[i + 1])
    }
}

/// The cubic Hermite span from `(x0, y0)` to `(x1, y1)` with slopes `m0` and `m1`, at `x`.
fn hermite(x: f32, x0: f32, x1: f32, y0: f32, y1: f32, m0: f32, m1: f32) -> f32 {
    let h = x1 - x0;
    let t = (x - x0) / h;
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * y0 + (t3 - 2.0 * t2 + t) * h * m0 + (-2.0 * t3 + 3.0 * t2) * y1 + (t3 - t2) * h * m1
}

/// Hue and saturation: the hue turned, the saturation and the lightness moved, in HSL.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HueSaturation {
    /// Degrees around the wheel, −180 to 180.
    pub hue: f32,
    /// −1 drains to grey, 0 leaves alone, 1 doubles; −1 to 1.
    pub saturation: f32,
    /// −1 toward black, 1 toward white; −1 to 1.
    pub lightness: f32,
}

impl HueSaturation {
    /// Changes nothing.
    pub const IDENTITY: Self = Self { hue: 0.0, saturation: 0.0, lightness: 0.0 };

    /// `c` with its hue, saturation and lightness moved.
    #[must_use]
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let [h, s, l] = rgb_to_hsl(c);
        let s = (s * (1.0 + self.saturation)).clamp(0.0, 1.0);
        let l = if self.lightness >= 0.0 { l + (1.0 - l) * self.lightness } else { l * (1.0 + self.lightness) };
        hsl_to_rgb(h + self.hue / 360.0, s, l.clamp(0.0, 1.0))
    }
}

/// Argo's `rgb_to_hsl`, the hue in turns.
fn rgb_to_hsl(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c;
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) * 0.5;
    if (max - min).abs() < 1e-6 {
        return [0.0, 0.0, l];
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let sixths = if (max - r).abs() < 1e-6 {
        modulo((g - b) / d, 6.0)
    } else if (max - g).abs() < 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [sixths / 6.0, s, l]
}

/// Argo's `hsl_to_rgb`.
fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    if s <= 0.0 {
        return [l; 3];
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let channel = |t: f32| {
        let t = modulo(t, 1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0)]
}

/// `x` modulo `m`, never negative, written as the WGSL is, so the two agree to the bit.
fn modulo(x: f32, m: f32) -> f32 {
    x - m * (x / m).floor()
}

/// An adjustment, as an adjustment layer holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Adjustment {
    /// Levels.
    Levels(Levels),
    /// Curves.
    Curves(Curves),
    /// Hue and saturation.
    HueSaturation(HueSaturation),
}

impl Adjustment {
    /// Its number, as [`Adjustment::WGSL`]'s callers in `rocketfactory-gpu` are given it: 0 levels, 1 curves, 2 hue
    /// and saturation.
    #[must_use]
    pub const fn code(&self) -> u32 {
        match self {
            Self::Levels(_) => 0,
            Self::Curves(_) => 1,
            Self::HueSaturation(_) => 2,
        }
    }

    /// That its parameters are within their ranges and its curves are curves.
    ///
    /// # Errors
    ///
    /// The [`AdjustmentError`] that says which and why.
    pub fn check(&self) -> Result<(), AdjustmentError> {
        match self {
            Self::Levels(levels) => {
                for (channel, which) in levels.channels().iter().zip(["master", "red", "green", "blue"]) {
                    channel.check(which)?;
                }
                Ok(())
            }
            Self::Curves(curves) => {
                let all = [
                    (&curves.master, "master"),
                    (&curves.red, "red"),
                    (&curves.green, "green"),
                    (&curves.blue, "blue"),
                ];
                for (points, which) in all {
                    if !(2..=Curves::MOST_POINTS).contains(&points.len()) {
                        return Err(AdjustmentError::CurvePoints(which, points.len()));
                    }
                    if points.iter().any(|(x, y)| !(0.0..=1.0).contains(x) || !(0.0..=1.0).contains(y)) {
                        return Err(AdjustmentError::CurveOutsideZeroToOne(which));
                    }
                    if points.windows(2).any(|w| w[1].0 <= w[0].0) {
                        return Err(AdjustmentError::CurveNotAscending(which));
                    }
                    if points.windows(2).any(|w| w[1].0 - w[0].0 < LEAST_GAP) {
                        return Err(AdjustmentError::CurvePointsTooClose(which));
                    }
                }
                Ok(())
            }
            Self::HueSaturation(hs) => {
                let ok = (-180.0..=180.0).contains(&hs.hue)
                    && (-1.0..=1.0).contains(&hs.saturation)
                    && (-1.0..=1.0).contains(&hs.lightness);
                if ok { Ok(()) } else { Err(AdjustmentError::HueSaturationRange) }
            }
        }
    }

    /// Made ready to apply to many colours: curves made splines once. For an adjustment [`Adjustment::check`] holds;
    /// a stack takes no other.
    ///
    /// # Panics
    ///
    /// For a curve of fewer than two points, which [`Adjustment::check`] refuses.
    #[must_use]
    pub fn prepared(&self) -> Prepared {
        match self {
            Self::Levels(levels) => Prepared::Levels(*levels),
            Self::Curves(curves) => Prepared::Curves(Box::new(curves.splines())),
            Self::HueSaturation(hs) => Prepared::HueSaturation(*hs),
        }
    }

    /// The adjustments' functions as WGSL. `rocketfactory_levels` is a [`LevelsChannel`]'s map;
    /// `rocketfactory_hermite` is a span of a [`Spline`] (its caller finds the span); `rocketfactory_hue_saturation`
    /// is [`HueSaturation::apply`]. Each is the CPU's arithmetic in the same order.
    pub const WGSL: &str = r"
// rocketfactory shader: raster.adjust
fn rocketfactory_levels(x: f32, input_black: f32, input_white: f32, gamma: f32, output_black: f32, output_white: f32) -> f32 {
    let t = clamp((x - input_black) / (input_white - input_black), 0.0, 1.0);
    var bent = 0.0;
    if t > 0.0 && gamma == 1.0 {
        bent = t;
    } else if t > 0.0 {
        bent = exp2(log2(t) / gamma);
    }
    return output_black + bent * (output_white - output_black);
}

fn rocketfactory_hermite(x: f32, x0: f32, x1: f32, y0: f32, y1: f32, m0: f32, m1: f32) -> f32 {
    let h = x1 - x0;
    let t = (x - x0) / h;
    let t2 = t * t;
    let t3 = t * t * t;
    return (2.0 * t3 - 3.0 * t2 + 1.0) * y0 + (t3 - 2.0 * t2 + t) * h * m0 + (-2.0 * t3 + 3.0 * t2) * y1
        + (t3 - t2) * h * m1;
}

fn rocketfactory_modulo(x: f32, m: f32) -> f32 {
    return x - m * floor(x / m);
}

fn rocketfactory_rgb_to_hsl(c: vec3<f32>) -> vec3<f32> {
    let mx = max(max(c.r, c.g), c.b);
    let mn = min(min(c.r, c.g), c.b);
    let l = (mx + mn) * 0.5;
    if abs(mx - mn) < 1e-6 {
        return vec3<f32>(0.0, 0.0, l);
    }
    let d = mx - mn;
    var s = 0.0;
    if l > 0.5 {
        s = d / (2.0 - mx - mn);
    } else {
        s = d / (mx + mn);
    }
    var sixths = 0.0;
    if abs(mx - c.r) < 1e-6 {
        sixths = rocketfactory_modulo((c.g - c.b) / d, 6.0);
    } else if abs(mx - c.g) < 1e-6 {
        sixths = (c.b - c.r) / d + 2.0;
    } else {
        sixths = (c.r - c.g) / d + 4.0;
    }
    return vec3<f32>(sixths / 6.0, s, l);
}

fn rocketfactory_hsl_channel(t0: f32, p: f32, q: f32) -> f32 {
    let t = rocketfactory_modulo(t0, 1.0);
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 0.5 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    return p;
}

fn rocketfactory_hsl_to_rgb(h: f32, s: f32, l: f32) -> vec3<f32> {
    if s <= 0.0 {
        return vec3<f32>(l);
    }
    var q = 0.0;
    if l < 0.5 {
        q = l * (1.0 + s);
    } else {
        q = l + s - l * s;
    }
    let p = 2.0 * l - q;
    return vec3<f32>(rocketfactory_hsl_channel(h + 1.0 / 3.0, p, q), rocketfactory_hsl_channel(h, p, q),
        rocketfactory_hsl_channel(h - 1.0 / 3.0, p, q));
}

fn rocketfactory_hue_saturation(c: vec3<f32>, hue: f32, saturation: f32, lightness: f32) -> vec3<f32> {
    let hsl = rocketfactory_rgb_to_hsl(c);
    let s = clamp(hsl.y * (1.0 + saturation), 0.0, 1.0);
    var l = hsl.z;
    if lightness >= 0.0 {
        l = l + (1.0 - l) * lightness;
    } else {
        l = l * (1.0 + lightness);
    }
    return rocketfactory_hsl_to_rgb(hsl.x + hue / 360.0, s, clamp(l, 0.0, 1.0));
}
";
}

/// An adjustment ready to apply.
#[derive(Clone, Debug, PartialEq)]
pub enum Prepared {
    /// Levels.
    Levels(Levels),
    /// Curves, as splines: master, red, green, blue.
    Curves(Box<[Spline; 4]>),
    /// Hue and saturation.
    HueSaturation(HueSaturation),
}

impl Prepared {
    /// `c` (straight, linear) adjusted: held to 0 to 1, then mapped.
    #[must_use]
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let c = c.map(|v| v.clamp(0.0, 1.0));
        match self {
            Self::Levels(levels) => {
                let own = [levels.red, levels.green, levels.blue];
                [0, 1, 2].map(|k| levels.master.apply(own[k].apply(c[k])))
            }
            Self::Curves(splines) => [0, 1, 2].map(|k| splines[0].at(splines[k + 1].at(c[k]))),
            Self::HueSaturation(hs) => hs.apply(c),
        }
    }
}

/// Why an adjustment's parameters were refused, in a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdjustmentError {
    /// A levels channel's black or white, in or out, is not within 0 to 1.
    LevelsOutsideZeroToOne(&'static str),
    /// A levels channel's input black is not below its input white.
    LevelsBlackNotBelowWhite(&'static str),
    /// A levels channel's gamma is not within 0.1 to 10.
    LevelsGamma(&'static str),
    /// A curve has fewer than 2 points or more than 16.
    CurvePoints(&'static str, usize),
    /// A curve's point is not within 0 to 1.
    CurveOutsideZeroToOne(&'static str),
    /// A curve's points do not run left to right.
    CurveNotAscending(&'static str),
    /// Two of a curve's points are closer along x than [`LEAST_GAP`].
    CurvePointsTooClose(&'static str),
    /// Hue is not within −180 to 180, or saturation or lightness within −1 to 1.
    HueSaturationRange,
}

impl fmt::Display for AdjustmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LevelsOutsideZeroToOne(which) => {
                write!(f, "The {which} levels' blacks and whites, in and out, are each from 0 to 1.")
            }
            Self::LevelsBlackNotBelowWhite(which) => {
                write!(f, "The {which} levels' input black must be below its input white, by 1/65536 at least.")
            }
            Self::LevelsGamma(which) => write!(f, "The {which} levels' gamma is from 0.1 to 10."),
            Self::CurvePoints(which, n) => write!(f, "The {which} curve has {n} points, and a curve has 2 to 16."),
            Self::CurveOutsideZeroToOne(which) => write!(f, "The {which} curve's points are each within 0 to 1."),
            Self::CurveNotAscending(which) => {
                write!(f, "The {which} curve's points must run left to right, each x past the one before.")
            }
            Self::CurvePointsTooClose(which) => {
                write!(f, "The {which} curve's points must be 1/65536 apart along x at least.")
            }
            Self::HueSaturationRange => {
                f.write_str("Hue is from −180 to 180 degrees, and saturation and lightness each from −1 to 1.")
            }
        }
    }
}

impl std::error::Error for AdjustmentError {}
