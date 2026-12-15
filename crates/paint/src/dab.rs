//! A dab: one stamp of the brush, and the arithmetic every pixel it reaches goes through, on the CPU (the oracle) and
//! as WGSL ([`Dab::WGSL`]), which `rocketfactory-gpu` holds to it within [`F16_TOLERANCE`].
//!
//! - **Coverage.** A dab is an ellipse: `radius` along its angle, `radius × roundness` across it. Its coverage at a
//!   pixel's centre is 1 inside its hard core and falls to 0 at its edge by an inverted smoothstep, Argo's falloff.
//!   The core is `hardness` of the way out, but never nearer the edge than one pixel across the ellipse's narrow
//!   side, so a hard dab is still smooth.
//! - **Build-up.** A stroke keeps, for each pixel, how much it covers (`cover`, 0 to 1). A dab takes it toward the
//!   dab's opacity by its flow times its coverage there, and never lowers it: `cover + (opacity − cover) × flow ×
//!   coverage` where the opacity is above it. So overlapping dabs build up to the stroke's opacity and never past
//!   it, and a light dab over a firm one changes nothing.
//! - **Paint** lays the brush's colour over the layer as it was before the stroke, in normal mode, at `cover` times
//!   the mask; **erase** scales its alpha by `1 − cover × mask`. Both read the layer as it was before the stroke,
//!   so the stroke is drawn once however many dabs overlap.
//! - **Smudge** drags the layer as it stands: each dab moves a pixel toward what lay its shift back (the step from
//!   the dab before), read bilinearly, by its flow (strength) times its coverage times the mask, premultiplied.
//!
//! [`F16_TOLERANCE`]: rocketfactory_raster::F16_TOLERANCE

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::BlendMode;

/// One stamp of the brush, with everything its pixels need: where, its shape, its opacity and flow, when, and its
/// shift from the dab before. Made by a [`Stroke`](crate::Stroke) from pointer samples, or by hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    x: f32,
    y: f32,
    radius: f32,
    roundness: f32,
    angle: f32,
    cos: f32,
    sin: f32,
    minor: f32,
    inner: f32,
    opacity: f32,
    flow: f32,
    shift: (f32, f32),
    time: f64,
}

impl Dab {
    /// A dab centred at `centre` (pixels), `radius` pixels along `angle` (radians from +x toward +y) and `radius ×
    /// roundness` across, its core `hardness` of the way out, taking a stroke toward `opacity` by `flow`, each a
    /// number from 0 to 1 (`radius` at least 0.5, `roundness` above 0), held to those ranges.
    #[must_use]
    pub fn new(
        centre: (f32, f32),
        radius: f32,
        roundness: f32,
        angle: f32,
        hardness: f32,
        opacity: f32,
        flow: f32,
    ) -> Self {
        let radius = radius.max(0.5);
        let roundness = roundness.clamp(0.01, 1.0);
        let minor = radius * roundness;
        // At least a pixel of falloff across the narrow side.
        let inner = hardness.clamp(0.0, 1.0).min((1.0 - 1.0 / minor).max(0.0));
        Self {
            x: centre.0,
            y: centre.1,
            radius,
            roundness,
            angle,
            cos: angle.cos(),
            sin: angle.sin(),
            minor,
            inner,
            opacity: opacity.clamp(0.0, 1.0),
            flow: flow.clamp(0.0, 1.0),
            shift: (0.0, 0.0),
            time: 0.0,
        }
    }

    /// The same dab, laid at `time` milliseconds.
    #[must_use]
    pub const fn at_time(self, time: f64) -> Self {
        Self { time, ..self }
    }

    /// The same dab, `shift` pixels from the dab before it (what a smudge drags along).
    #[must_use]
    pub const fn shifted(self, shift: (f32, f32)) -> Self {
        Self { shift, ..self }
    }

    /// Its centre, in pixels.
    #[must_use]
    pub const fn centre(&self) -> (f32, f32) {
        (self.x, self.y)
    }

    /// Its radius along its angle, in pixels.
    #[must_use]
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    /// Its width over its length, above 0 to 1.
    #[must_use]
    pub const fn roundness(&self) -> f32 {
        self.roundness
    }

    /// The angle of its long side, radians from +x toward +y.
    #[must_use]
    pub const fn angle(&self) -> f32 {
        self.angle
    }

    /// The opacity it takes a stroke toward.
    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    /// How much of the way it takes a stroke there (for a smudge, the strength times the flow).
    #[must_use]
    pub const fn flow(&self) -> f32 {
        self.flow
    }

    /// Its shift from the dab before, in pixels: (0, 0) for a stroke's first.
    #[must_use]
    pub const fn shift(&self) -> (f32, f32) {
        self.shift
    }

    /// When it was laid, in the samples' milliseconds.
    #[must_use]
    pub const fn time(&self) -> f64 {
        self.time
    }

    /// Its coverage at the centre of pixel `(x, y)`: 1 in its core, falling to 0 at its edge.
    #[must_use]
    pub fn coverage(&self, x: i32, y: i32) -> f32 {
        coverage(&self.words(), x as f32 + 0.5, y as f32 + 0.5)
    }

    /// The pixels it may reach: every pixel whose centre is inside it, and one more each way.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        let (r, m) = (self.radius, self.minor);
        let half_width = ((r * self.cos).powi(2) + (m * self.sin).powi(2)).sqrt();
        let half_height = ((r * self.sin).powi(2) + (m * self.cos).powi(2)).sqrt();
        let edge = |v: f32| v.clamp(-2.0e9, 2.0e9) as i32;
        Rect::new(
            edge((self.x - half_width - 0.5).floor()) - 1,
            edge((self.y - half_height - 0.5).floor()) - 1,
            edge((self.x + half_width - 0.5).ceil()) + 2,
            edge((self.y + half_height - 0.5).ceil()) + 2,
        )
    }

    /// The pixels a smudge dab reads in `region`: those it reaches there, its shift back, two more each way (as far as
    /// its bilinear read and the rounding of the shift may go), each edge then clamped into `region`. A read beyond
    /// the region takes its nearest pixel, so a dab whose shift reaches outside reads the edge nearest it: this holds
    /// every pixel the read is clamped to, and is never empty for a dab that reaches the region. Empty where it
    /// reaches nothing.
    #[must_use]
    pub fn smudge_source(&self, region: Rect) -> Rect {
        let area = self.bounds().intersect(region);
        if area.is_empty() {
            return Rect::EMPTY;
        }
        crate::painting::source(self, area, region)
    }

    /// The twelve numbers the GPU reads for it, in the order of `RocketfactoryDab` in [`Dab::WGSL`]: centre,
    /// radius, the narrow radius, the angle's cosine and sine, the core, opacity, flow, and the shift.
    #[must_use]
    pub const fn words(&self) -> [f32; 12] {
        [
            self.x,
            self.y,
            self.radius,
            self.minor,
            self.cos,
            self.sin,
            self.inner,
            self.opacity,
            self.flow,
            self.shift.0,
            self.shift.1,
            0.0,
        ]
    }

    /// The dabs' arithmetic as WGSL: `RocketfactoryDab` (twelve `f32`s, as [`Dab::words`] gives them),
    /// `rocketfactory_dab_coverage(dab, px, py)` at a point, `rocketfactory_dab_build` the stroke's build-up,
    /// `rocketfactory_dab_painted` and `rocketfactory_dab_erased` the layer under the stroke, and
    /// `rocketfactory_dab_smudged` one pixel of a smudge. Each is the function of this module of the same name, in
    /// the same order of operations. It uses `raster.blend`'s `rocketfactory_blend_over` and
    /// `rocketfactory_unpremultiply`.
    pub const WGSL: &str = r"
// rocketfactory shader: paint.dab
struct RocketfactoryDab {
    x: f32, y: f32, radius: f32, minor: f32,
    cos: f32, sin: f32, inner: f32, opacity: f32,
    flow: f32, dx: f32, dy: f32, pad: f32,
}

fn rocketfactory_dab_coverage(d: RocketfactoryDab, px: f32, py: f32) -> f32 {
    let u = px - d.x;
    let v = py - d.y;
    let a = (u * d.cos + v * d.sin) / d.radius;
    let b = (v * d.cos - u * d.sin) / d.minor;
    let q = a * a + b * b;
    if q >= 1.0 {
        return 0.0;
    }
    let r = sqrt(q);
    if r <= d.inner {
        return 1.0;
    }
    let t = (r - d.inner) / (1.0 - d.inner);
    return 1.0 - t * t * (3.0 - 2.0 * t);
}

fn rocketfactory_dab_build(cover: f32, c: f32, opacity: f32, flow: f32) -> f32 {
    if opacity > cover {
        return cover + (opacity - cover) * (flow * c);
    }
    return cover;
}

fn rocketfactory_dab_painted(before: vec4<f32>, colour: vec3<f32>, amount: f32) -> vec4<f32> {
    if amount <= 0.0 {
        return before;
    }
    let below = vec4<f32>(before.rgb * before.a, before.a);
    return rocketfactory_unpremultiply(rocketfactory_blend_over(0u, below, vec4<f32>(colour, 1.0), amount));
}

fn rocketfactory_dab_erased(before: vec4<f32>, amount: f32) -> vec4<f32> {
    if amount <= 0.0 {
        return before;
    }
    return vec4<f32>(before.rgb, before.a * (1.0 - amount));
}

fn rocketfactory_dab_smudged(here: vec4<f32>, carried: vec4<f32>, amount: f32) -> vec4<f32> {
    return here + (carried - here) * amount;
}
";
}

/// [`Dab::coverage`] from the dab's words at the point `(px, py)`.
fn coverage(d: &[f32; 12], px: f32, py: f32) -> f32 {
    let [x, y, radius, minor, cos, sin, inner, ..] = *d;
    let (u, v) = (px - x, py - y);
    let a = (u * cos + v * sin) / radius;
    let b = (v * cos - u * sin) / minor;
    let q = a * a + b * b;
    if q >= 1.0 {
        return 0.0;
    }
    let r = q.sqrt();
    if r <= inner {
        return 1.0;
    }
    let t = (r - inner) / (1.0 - inner);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// A stroke's coverage at a pixel, `cover`, after a dab of coverage `c` there, taking it toward `opacity` by `flow`.
#[must_use]
pub fn build(cover: f32, c: f32, opacity: f32, flow: f32) -> f32 {
    if opacity > cover { cover + (opacity - cover) * (flow * c) } else { cover }
}

/// The pixel `before` (straight) with `colour` laid over it at `amount` (the stroke's cover times the mask), in
/// normal mode: `before` itself, to the bit, where `amount` is 0.
#[must_use]
pub fn painted(before: Rgba, colour: [f32; 3], amount: f32) -> Rgba {
    if amount <= 0.0 {
        return before;
    }
    let source = Rgba { r: colour[0], g: colour[1], b: colour[2], a: 1.0 };
    BlendMode::Normal.over(Premultiplied::from(before), source, amount).unpremultiply()
}

/// The pixel `before` (straight) with `amount` of its alpha taken away: `before` itself where `amount` is 0.
#[must_use]
pub fn erased(before: Rgba, amount: f32) -> Rgba {
    if amount <= 0.0 {
        return before;
    }
    Rgba { a: before.a * (1.0 - amount), ..before }
}

/// A premultiplied pixel `here` moved `amount` of the way to `carried`, what a smudge dab brings.
#[must_use]
pub fn smudged(here: [f32; 4], carried: [f32; 4], amount: f32) -> [f32; 4] {
    [0, 1, 2, 3].map(|k| here[k] + (carried[k] - here[k]) * amount)
}
