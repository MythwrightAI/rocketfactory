//! A gradient keeps its own coordinates. Moving just the ends would lose
//! the direction of the lines of equal colour under a shear.
use crate::{Affine, Bounds, MOST_COORDINATE, PathError, Point};
use rocketfactory_colour::{Conversion, TransferFunction, WorkingSpace};
use rocketfactory_core::Rgba;
use std::sync::Arc;

/// A straight-alpha stop, RGB encoded in sRGB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    /// Position on the axis from zero to one.
    pub offset: f64,
    /// Encoded sRGB channels and straight alpha.
    pub colour: Rgba,
}

/// Local coordinates for a padded gradient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientGeometry {
    /// Axis from the first to the last colour.
    Linear {
        /// Axis origin.
        start: Point,
        /// Axis end.
        end: Point,
    },
    /// Concentric circles with zero initial radius.
    Radial {
        /// Common centre.
        centre: Point,
        /// Radius at the last colour.
        radius: f64,
    },
}
use GradientGeometry::{Linear, Radial};

/// A padded gradient. Coordinates are fractions of the local path box
/// when boxed, and otherwise in the shape's own units.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    /// How local positions map to stop offsets.
    pub geometry: GradientGeometry,
    /// Applied before the optional object box mapping.
    pub transform: Affine,
    /// Whether coordinates use the geometry box before stroking.
    pub boxed: bool,
    /// Shared array of two to 256 ordered stops.
    pub stops: Arc<[Stop]>,
}

fn finite(t: Affine) -> bool {
    [t.xx, t.xy, t.yx, t.yy, t.x0, t.y0].into_iter().all(f64::is_finite)
}

impl Gradient {
    /// Checks the definition independently of the shape it paints.
    pub fn check(&self) -> Result<(), PathError> {
        let bad = |why| PathError::Shape { why };
        if !(2..=256).contains(&self.stops.len()) {
            return Err(bad("a gradient needs 2 to 256 stops"));
        }
        let mut last = 0.0;
        for stop in self.stops.iter() {
            if !(last..=1.).contains(&stop.offset) {
                return Err(bad("gradient offsets must increase or tie within 0 to 1"));
            }
            last = stop.offset;
            let Rgba { r, g, b, a } = stop.colour;
            if ![r, g, b, a].iter().all(|v| (0.0..=1.0).contains(v)) {
                return Err(bad("a gradient channel is outside 0 to 1"));
            }
        }
        let values = match self.geometry {
            Linear { start, end } if start == end => return Err(bad("the gradient axis has no length")),
            Linear { start, end } => [start.x, start.y, end.x, end.y],
            Radial { radius, .. } if radius <= 0. => return Err(bad("a radial gradient needs a positive radius")),
            Radial { centre, radius } => [centre.x, centre.y, radius, 0.],
        };
        for value in values {
            if !value.is_finite() {
                return Err(PathError::NotFinite { what: "a gradient coordinate" });
            }
            if value.abs() > MOST_COORDINATE {
                return Err(PathError::OutOfRange { value });
            }
        }
        if !finite(self.transform) || !self.transform.inverse().is_some_and(finite) {
            return Err(bad("the gradient transform cannot be inverted"));
        }
        Ok(())
    }

    pub(crate) fn prepare(
        &self,
        bounds: Option<Bounds>,
        to: Affine,
        space: WorkingSpace,
    ) -> Result<Option<Sampler<'_>>, PathError> {
        self.check()?;
        let mut map = self.transform;
        if self.boxed {
            let Some(b) = bounds else { return Ok(None) };
            if b.width() == 0. || b.height() == 0. {
                return Ok(None);
            }
            map = map.then(Affine { xx: b.width(), yy: b.height(), x0: b.least.x, y0: b.least.y, ..Affine::IDENTITY });
        }
        let bad = PathError::Shape { why: "the gradient projection exceeds the range of a number" };
        let inverse = map.then(to).inverse().filter(|t| finite(*t)).ok_or(bad)?;
        let (origin, projection, scale) = match self.geometry {
            Radial { centre, radius } => (centre, None, radius),
            Linear { start, end } => {
                let axis = end - start;
                let scale = axis.x.abs().max(axis.y.abs());
                let unit = Point::new(axis.x / scale, axis.y / scale);
                (start, Some(unit * (1. / unit.dot(unit))), scale)
            }
        };
        // Bound each intermediate over all canvas centres, even in a retried tile.
        let bound = |a: f64, b: f64, c: f64, o: f64| (a.abs() + b.abs()) * 2147483648. + c.abs() + o.abs();
        let x = bound(inverse.xx, inverse.xy, inverse.x0, origin.x);
        let y = bound(inverse.yx, inverse.yy, inverse.y0, origin.y);
        if !((x + y) / scale).is_finite() || !(x + y).is_finite() {
            return Err(bad);
        }
        Ok(Some(Sampler {
            gradient: self,
            inverse,
            origin,
            projection,
            scale,
            conversion: WorkingSpace::LinearSrgb.conversion_to(space),
        }))
    }

    fn encoded(&self, t: f64) -> Rgba {
        let stops = &self.stops;
        if t < stops[0].offset {
            return stops[0].colour;
        }
        let last = stops[stops.len() - 1];
        if t >= last.offset {
            return last.colour;
        }
        let i = stops.partition_point(|s| s.offset <= t);
        let (a, b) = (stops[i - 1], stops[i]);
        let k = ((t - a.offset) / (b.offset - a.offset)) as f32;
        let mix = |a: f32, b: f32| a + (b - a) * k;
        let (a, b) = (a.colour, b.colour);
        Rgba::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b), mix(a.a, b.a))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sampler<'a> {
    gradient: &'a Gradient,
    inverse: Affine,
    origin: Point,
    projection: Option<Point>,
    scale: f64,
    conversion: Conversion,
}
impl Sampler<'_> {
    pub(crate) fn at(&self, x: i32, y: i32, opacity: f32) -> Rgba {
        let p = Point::from(self.inverse.apply((f64::from(x) + 0.5, f64::from(y) + 0.5)));
        let d = p - self.origin;
        let t = match self.projection {
            Some(axis) => d.dot(axis),
            None => d.x.hypot(d.y),
        } / self.scale;
        let mut c = self.gradient.encoded(t);
        c.a *= opacity;
        self.conversion.apply(TransferFunction::Srgb.decode(c))
    }
}
