//! A brush: what a stroke does (paint, erase, smudge), its tip, and how pressure, tilt and speed change each dab.
//!
//! The contract is Argo's brush (`argo-raster`'s `brush.rs`), taken as a contract and written here afresh: a dab's
//! size, opacity and flow follow pressure through a response the person draws, and at full pressure with no curve a
//! dab is the brush as set; a dab is never smaller than a floor, so the lightest touch still marks; and hardness keeps
//! at least a pixel of soft edge, so a hard brush is smooth, not stepped. Three things are new: a response is a
//! monotone spline of up to sixteen points (raster's [`Spline`], the curves adjustment's), tilt flattens the dab into
//! an ellipse along the pen's lean, and speed may thin it.

use rocketfactory_raster::{LEAST_GAP, Spline};

use crate::{Dab, PaintError, Sample};

/// What a stroke does to the layer under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    /// Lays the brush's colour over what is there.
    Paint,
    /// Takes away what is there: its alpha, by the stroke's coverage.
    Erase,
    /// Drags what is there along the stroke: each dab takes what lay under the dab before it, `strength` (0 to 1)
    /// of the way at its centre.
    Smudge {
        /// How far each dab moves a pixel toward what the dab before carried: 0 moves nothing, 1 all the way.
        strength: f32,
    },
}

impl Tool {
    /// The number the GPU is given: 0 paint, 1 erase, 2 smudge.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::Paint => 0,
            Self::Erase => 1,
            Self::Smudge { .. } => 2,
        }
    }
}

/// How a dab's size, opacity or flow follows pressure: off (the setting as it is, whatever the pressure), or a curve
/// from pressure (`x`, 0 to 1) to the share of the setting a dab gets (`y`, 0 to 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Response(Option<Spline>);

impl Response {
    /// The most points a curve has: as many as a curves adjustment's.
    pub const MOST_POINTS: usize = 16;

    /// Pressure changes nothing.
    pub const OFF: Self = Self(None);

    /// The setting times the pressure: a curve from (0, 0) to (1, 1).
    #[must_use]
    pub fn linear() -> Self {
        Self(Some(Spline::through(&[(0.0, 0.0), (1.0, 1.0)])))
    }

    /// A curve through `points`: 2 to 16, each within 0 to 1, `x` rising by [`LEAST_GAP`] at least. Between them it
    /// is the curves adjustment's monotone cubic, which never overshoots a point; beyond the first and last it is
    /// level.
    ///
    /// # Errors
    ///
    /// [`PaintError::Curve`], naming `what`, when the points are not such a curve.
    pub fn curve(what: &'static str, points: &[(f32, f32)]) -> Result<Self, PaintError> {
        let refuse = |why| Err(PaintError::Curve { what, why });
        if points.len() < 2 || points.len() > Self::MOST_POINTS {
            return refuse("a curve has 2 to 16 points");
        }
        if points.iter().any(|&(x, y)| !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y)) {
            return refuse("each point's pressure and share is a number from 0 to 1");
        }
        if points.windows(2).any(|w| w[1].0 - w[0].0 < LEAST_GAP) {
            return refuse("each point's pressure is past the one before by 1/65536 at least");
        }
        Ok(Self(Some(Spline::through(points))))
    }

    /// The share of the setting at `pressure`, 1 when off.
    #[must_use]
    pub fn at(&self, pressure: f32) -> f32 {
        self.0.as_ref().map_or(1.0, |spline| spline.at(pressure.clamp(0.0, 1.0)).clamp(0.0, 1.0))
    }

    /// Whether pressure changes anything.
    #[must_use]
    pub const fn is_off(&self) -> bool {
        self.0.is_none()
    }
}

/// A brush. Every setting is checked when a stroke begins ([`Brush::check`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Brush {
    /// What a stroke does.
    pub tool: Tool,
    /// The colour painted, straight, in the stack's linear working space (a value below 0 or above 1 is kept).
    pub colour: [f32; 3],
    /// The dab's radius in pixels at full size: 0.5 to [`Brush::MOST_RADIUS`].
    pub radius: f32,
    /// 0 a soft dab, its coverage falling from the centre; 1 a hard one, solid to a pixel from its edge.
    pub hardness: f32,
    /// The distance from one dab to the next, a share of the dab's diameter: 0.01 to 10 (Argo's quarter of the
    /// radius is 0.125). Never under half a pixel.
    pub spacing: f32,
    /// The most coverage one stroke gives, 0 to 1: however many dabs overlap, a stroke at 0.5 covers half.
    pub opacity: f32,
    /// How much of the way to the stroke's opacity each dab takes a pixel, 0 to 1: a low flow builds up where dabs
    /// overlap and where the stroke passes again.
    pub flow: f32,
    /// How the dab's size follows pressure.
    pub size_by_pressure: Response,
    /// How the stroke's opacity, at each dab, follows pressure.
    pub opacity_by_pressure: Response,
    /// How each dab's flow follows pressure.
    pub flow_by_pressure: Response,
    /// 0 to 1: how far the pen's lean flattens the dab along it. At 1, a pen lying on the canvas draws a dab a tenth
    /// as wide as it is long; at 0 tilt changes nothing.
    pub tilt: f32,
    /// 0 to 1: how far speed thins the dab. At 1, a pen moving [`Brush::FAST`] pixels a millisecond or faster draws at
    /// the floor's size.
    pub speed: f32,
}

impl Brush {
    /// The largest radius: a dab 2,000 pixels across.
    pub const MOST_RADIUS: f32 = 1000.0;
    /// The smallest radius a dab is: pressure, speed and size narrow it to this and no further.
    pub const LEAST_RADIUS: f32 = 0.5;
    /// The smallest step between two dabs, in pixels.
    pub const LEAST_STEP: f32 = 0.5;
    /// The flattest a tilted dab is, its width over its length.
    pub const LEAST_ROUNDNESS: f32 = 0.1;
    /// The speed, in pixels a millisecond, at which [`Brush::speed`] has its whole effect.
    pub const FAST: f32 = 5.0;

    /// A round paint brush of `radius` in `colour`: soft, fully opaque, at Argo's spacing, with no dynamics.
    #[must_use]
    pub const fn paint(colour: [f32; 3], radius: f32) -> Self {
        Self {
            tool: Tool::Paint,
            colour,
            radius,
            hardness: 0.0,
            spacing: 0.125,
            opacity: 1.0,
            flow: 1.0,
            size_by_pressure: Response::OFF,
            opacity_by_pressure: Response::OFF,
            flow_by_pressure: Response::OFF,
            tilt: 0.0,
            speed: 0.0,
        }
    }

    /// The same brush doing `tool`.
    #[must_use]
    pub fn doing(self, tool: Tool) -> Self {
        Self { tool, ..self }
    }

    /// That every setting is a number in its range.
    ///
    /// # Errors
    ///
    /// [`PaintError::Setting`] naming the first that is not.
    pub fn check(&self) -> Result<(), PaintError> {
        let within = |what: &'static str, value: f32, lo: f32, hi: f32, range: &'static str| {
            if value.is_finite() && (lo..=hi).contains(&value) {
                Ok(())
            } else {
                Err(PaintError::Setting { what, value, range })
            }
        };
        let fraction = "a number from 0 to 1";
        within("radius", self.radius, Self::LEAST_RADIUS, Self::MOST_RADIUS, "a number of pixels from 0.5 to 1000")?;
        within("hardness", self.hardness, 0.0, 1.0, fraction)?;
        within("spacing", self.spacing, 0.01, 10.0, "a share of the dab's diameter from 0.01 to 10")?;
        within("opacity", self.opacity, 0.0, 1.0, fraction)?;
        within("flow", self.flow, 0.0, 1.0, fraction)?;
        within("tilt", self.tilt, 0.0, 1.0, fraction)?;
        within("speed", self.speed, 0.0, 1.0, fraction)?;
        for (k, channel) in self.colour.iter().enumerate() {
            within(["red", "green", "blue"][k], *channel, -65504.0, 65504.0, "a number a half float holds")?;
        }
        if let Tool::Smudge { strength } = self.tool {
            within("smudge strength", strength, 0.0, 1.0, fraction)?;
        }
        Ok(())
    }

    /// The dab this brush lays for `sample`, moving at `speed` pixels a millisecond, `shift` from the dab before.
    pub(crate) fn dab(&self, sample: &Sample, speed: f32, shift: (f32, f32)) -> Dab {
        let pressure = sample.pressure;
        let thinned = 1.0 - self.speed * (speed / Self::FAST).clamp(0.0, 1.0);
        let radius = (self.radius * self.size_by_pressure.at(pressure) * thinned).max(Self::LEAST_RADIUS);
        let (roundness, angle) = if self.tilt > 0.0 {
            let (azimuth, altitude) = sample.azimuth_altitude();
            ((1.0 - self.tilt * (1.0 - altitude.sin())).max(Self::LEAST_ROUNDNESS), azimuth)
        } else {
            (1.0, 0.0)
        };
        let opacity = self.opacity * self.opacity_by_pressure.at(pressure);
        let mut flow = self.flow * self.flow_by_pressure.at(pressure);
        if let Tool::Smudge { strength } = self.tool {
            flow *= strength;
        }
        Dab::new((sample.x, sample.y), radius, roundness, angle, self.hardness, opacity, flow)
            .at_time(sample.time)
            .shifted(shift)
    }

    /// The step from a dab of `radius` to the next.
    pub(crate) fn step(&self, radius: f32) -> f32 {
        (self.spacing * 2.0 * radius).max(Self::LEAST_STEP)
    }
}
