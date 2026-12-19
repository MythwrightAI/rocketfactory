//! A drawing: shapes and groups of them, as a plain value, and the drawing rendered into a pixel layer.
//!
//! A shape is a path with a fill, a stroke, or both, the stroke over the fill; a group is shapes and groups drawn
//! together. Each has a transform, which holds for all within it, and an opacity, which holds for it as a whole: a group
//! half opaque is drawn by itself and then laid half opaque, so what overlaps within it does not show through. That is
//! how a drawing read from a file means it, and it costs a group with an opacity the part of a tile it reaches while that
//! tile is made. All that rendering makes of a drawing (its paths in canvas pixels, its strokes' outlines, and what making
//! an outline holds on the way) is counted against the stack's bytes before it is held: a file of a few lines can ask for
//! much. An alpha past 1 is all of a colour, before an opacity takes its share.

use crate::{LinearGradient, gradient::Sampler};
use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Refusal, Rgba};
use rocketfactory_raster::{LayerId, Stack};
use std::sync::Arc;

use crate::fill::{Laid, Layered, lay};
use crate::stroke::{MOST_SEGMENTS, Unmade, working};
use crate::{Affine, Contour, DEFAULT_TOLERANCE, FillError, FillRule, Path, PathError, Segment, Stroke};

/// How deep groups may be nested in one another to be drawn: what is held while a tile is made grows with it.
pub const MOST_DEPTH: u64 = 64;

/// A drawing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    /// Its width and height, in pixels at its own size. What lies past them is still drawn where the canvas reaches.
    pub size: (f64, f64),
    /// What it holds, the first lowest.
    pub items: Vec<Item>,
}

/// Something in a drawing.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A path, filled, stroked or both.
    Shape(Shape),
    /// Linear paint replaces the corresponding solid RGB. The solid alpha
    /// controls paint opacity. An empty object box uses the solid fallback.
    Gradient {
        /// Geometry, fill rule, pen and opacity.
        shape: Shape,
        /// Replacement for the solid fill, where present.
        fill: Option<Arc<LinearGradient>>,
        /// Replacement for the solid stroke, where present.
        stroke: Option<Arc<LinearGradient>>,
    },
    /// Items drawn together.
    Group(Group),
}

/// A path and what it is drawn with.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// The path, in the shape's own measure.
    pub path: Path,
    /// From its own measure to that of what it is in. A stroke is made before it, so a stretch stretches the pen.
    pub transform: Affine,
    /// How much of it shows, fill and stroke together, 0 to 1.
    pub opacity: f32,
    /// What fills it, if anything.
    pub fill: Option<Paint>,
    /// What strokes it, if anything, over the fill.
    pub stroke: Option<(Stroke, Rgba)>,
}

/// A fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    /// Which of the path's windings are filled.
    pub rule: FillRule,
    /// Straight alpha, linear light, in the working space the drawing is made for.
    pub colour: Rgba,
}

/// Items drawn together.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// From its own measure to that of what it is in.
    pub transform: Affine,
    /// How much of all of it, drawn together, shows, 0 to 1.
    pub opacity: f32,
    /// What it holds, the first lowest.
    pub items: Vec<Item>,
}

impl Shape {
    /// `path` filled with `colour` by the nonzero rule, where it is and wholly opaque.
    #[must_use]
    pub const fn filled(path: Path, colour: Rgba) -> Self {
        let fill = Some(Paint { rule: FillRule::NonZero, colour });
        Self { path, transform: Affine::IDENTITY, opacity: 1.0, fill, stroke: None }
    }
}

impl Drawing {
    /// Draws it into layer `layer` of `stack`, over what is there, through `transform` (what brings the drawing's own
    /// size to the size wanted); only `canvas` is drawn on. Returns the region that changed. Refused, it changes nothing.
    ///
    /// # Errors
    ///
    /// As [`fill`](crate::fill) and [`Path::stroked`], and [`FillError::PastLimit`] for groups nested deeper than
    /// [`MOST_DEPTH`].
    pub fn render(
        &self,
        stack: &mut Stack,
        layer: LayerId,
        canvas: Rect,
        transform: &Affine,
    ) -> Result<Rect, FillError> {
        let mut flat = Flat {
            space: stack.working_space(),
            made: Vec::new(),
            groups: Vec::new(),
            held: 0,
            limit: stack.limits().decompressed_bytes,
        };
        flat.items(&self.items, transform, 0, 0)?;
        let Flat { made, groups, held, .. } = flat;
        fn laid<'a>(made: &Made<'a>) -> Laid<'a> {
            Laid { rule: made.rule, colour: made.colour, group: made.group, gradient: made.gradient }
        }
        lay(stack, layer, canvas, (&made, |made: &Made| &made.path, laid), &groups, held)
    }
}

/// A path made of a shape, in canvas pixels, and the innermost group whose opacity holds for it.
struct Made<'a> {
    gradient: Option<Sampler<'a>>,
    path: Path,
    rule: FillRule,
    colour: Rgba,
    group: u32,
}

/// A drawing with its groups opened.
struct Flat<'a> {
    space: WorkingSpace,
    made: Vec<Made<'a>>,
    groups: Vec<Layered>,
    /// The bytes all that takes, counted before each is made, and the most it may.
    held: u64,
    limit: u64,
}

impl<'a> Flat<'a> {
    /// Takes `bytes` more, or refuses before they are held.
    fn take(&mut self, bytes: u64) -> Result<(), FillError> {
        self.held = self.held.saturating_add(bytes);
        if self.held <= self.limit {
            return Ok(());
        }
        Err(self.refused(Some(self.held)))
    }

    const fn refused(&self, asked: Option<u64>) -> FillError {
        FillError::PastLimit(Refusal::PastLimit { what: "bytes held at once", asked, limit: self.limit })
    }

    /// Adds `items`, within group `group` (0 for none), `depth` groups down.
    fn items(&mut self, items: &'a [Item], to: &Affine, group: u32, depth: u64) -> Result<(), FillError> {
        if depth > MOST_DEPTH {
            let what = "levels of groups";
            return Err(FillError::PastLimit(Refusal::PastLimit { what, asked: Some(depth), limit: MOST_DEPTH }));
        }
        for item in items {
            match item {
                Item::Shape(shape) => self.shape(shape, &shape.transform.then(*to), group, [None, None])?,
                Item::Gradient { shape, fill, stroke } => {
                    self.shape(shape, &shape.transform.then(*to), group, [fill.as_deref(), stroke.as_deref()])?
                }
                Item::Group(inner) => {
                    let Some(within) = self.within(inner.opacity, group)? else { continue };
                    self.items(&inner.items, &inner.transform.then(*to), within, depth + 1)?;
                }
            }
        }
        Ok(())
    }

    /// The group drawn within `group` at `opacity`, or `group` itself where that is all of it; `None` where none of it
    /// shows.
    fn within(&mut self, opacity: f32, group: u32) -> Result<Option<u32>, FillError> {
        if !opacity.is_finite() {
            return Err(FillError::Colour);
        }
        if opacity <= 0.0 {
            return Ok(None);
        }
        if opacity >= 1.0 {
            return Ok(Some(group));
        }
        // Twice, as all here: a list that grows by doubling may have room for twice what is in it.
        self.take(2 * size_of::<Layered>() as u64)?;
        let depth = if group == 0 { 1 } else { self.groups[group as usize - 1].depth + 1 };
        self.groups.push(Layered { parent: group, depth, opacity });
        Ok(Some(self.groups.len() as u32))
    }

    fn shape(
        &mut self,
        shape: &Shape,
        to: &Affine,
        group: u32,
        gradients: [Option<&'a LinearGradient>; 2],
    ) -> Result<(), FillError> {
        let numbers = [to.xx, to.xy, to.yx, to.yy, to.x0, to.y0];
        if numbers.iter().any(|v| !v.is_finite()) {
            return Err(FillError::Path(PathError::NotFinite { what: "a number of the transform" }));
        }
        // Fill and stroke overlap along half the stroke, so together they are a group; either alone takes the opacity.
        let both = shape.fill.is_some() && shape.stroke.is_some();
        let Some(within) = (if both { self.within(shape.opacity, group)? } else { Some(group) }) else {
            return Ok(());
        };
        let alone = if both { 1.0 } else { shape.opacity };
        // Every channel of the fill's and the stroke's colour a number, as `fill` asks, before an alpha is held to 1.
        let colours = shape.fill.iter().map(|paint| paint.colour).chain(shape.stroke.iter().map(|(_, colour)| *colour));
        let finite = |c: Rgba| [c.r, c.g, c.b, c.a].iter().all(|v| v.is_finite());
        if !alone.is_finite() || !colours.into_iter().all(finite) {
            return Err(FillError::Colour);
        }
        let [fill_gradient, stroke_gradient] = gradients;
        if fill_gradient.is_some() && shape.fill.is_none() || stroke_gradient.is_some() && shape.stroke.is_none() {
            return Err(FillError::Path(PathError::Shape { why: "a gradient has no corresponding paint" }));
        }
        let scale = to.xx.abs().max(to.xy.abs()).max(to.yx.abs()).max(to.yy.abs());
        if gradients.iter().any(Option::is_some) && (scale == 0. || (to.xx / scale) * to.yy == (to.xy / scale) * to.yx)
        {
            for g in gradients.into_iter().flatten() {
                g.check().map_err(FillError::Path)?;
            }
            return Ok(());
        }
        let bounds = if gradients.iter().flatten().any(|g| g.boxed) { shape.path.bounds() } else { None };
        let prepare = |g: Option<&'a LinearGradient>| {
            g.map(|g| g.prepare(bounds, *to, self.space)).transpose().map(Option::flatten).map_err(FillError::Path)
        };
        let (fill_gradient, stroke_gradient) = (prepare(fill_gradient)?, prepare(stroke_gradient)?);
        let made = |path: Path, rule: FillRule, colour: Rgba, gradient| {
            // An alpha past 1 is all of it, before the opacity takes its share: as it is where a group lays it.
            let colour = Rgba { a: colour.a.clamp(0.0, 1.0) * alone.clamp(0.0, 1.0), ..colour };
            Made { path, rule, colour, gradient, group: within }
        };
        if let Some(paint) = shape.fill {
            self.take(bytes(&shape.path))?;
            let path = shape.path.transformed(to).map_err(FillError::Path)?;
            self.made.push(made(path, paint.rule, paint.colour, fill_gradient));
        }
        if let Some((stroke, colour)) = &shape.stroke {
            // What the stroke strays by is stretched with it; a transform that flattens the plane leaves it nothing to
            // cover.
            let stretch = (numbers[..4].iter().map(|v| v * v).sum::<f64>()).sqrt();
            if stretch > 0.0 {
                // What making it holds beside the outline (its curves, measures, dashes and pieces) is charged before it
                // is made, and the outline has that much less room.
                let working = working(&shape.path, stroke);
                if working > self.limit - self.held {
                    return Err(self.refused(Some(self.held.saturating_add(working))));
                }
                // How long an outline is only making it tells, so it is held to what there is room for, twice over: it is
                // made as it is and then brought to its place.
                let room = self.limit - self.held - working;
                let most = room / (4 * (size_of::<Segment>() + size_of::<Contour>()) as u64);
                let outline =
                    shape.path.stroked_within(stroke, DEFAULT_TOLERANCE / stretch, [true, true], most as usize);
                let outline = match outline {
                    // Only the room given here running out is a matter of bytes, known by where it came from: too many
                    // dashes, or an outline past what any may have, keep their own words.
                    Err(Unmade::Room(_)) if most < MOST_SEGMENTS as u64 => return Err(self.refused(None)),
                    outline => outline.map_err(|unmade| FillError::Path(unmade.into()))?,
                };
                self.take(bytes(&outline))?;
                let path = outline.transformed(to).map_err(FillError::Path)?;
                self.made.push(made(path, FillRule::NonZero, *colour, stroke_gradient));
            }
        }
        Ok(())
    }
}

/// The bytes a path like `path` takes once made, and its place in the list of them.
fn bytes(path: &Path) -> u64 {
    let segments: usize = path.contours().iter().map(|contour| contour.segments().len()).sum();
    (segments * size_of::<Segment>() + 2 * path.contours().len() * size_of::<Contour>() + 2 * size_of::<Made>()) as u64
}

#[cfg(test)]
mod tests {
    use rocketfactory_colour::WorkingSpace;
    use rocketfactory_core::Limits;
    use rocketfactory_raster::{Format, TileSize};

    use super::*;

    #[test]
    fn too_many_dashes_keep_their_words_where_the_room_comes_to_as_many_segments() {
        // The dash ceiling is 2^20; at the limit whose room gives the outline exactly 2^20 segments, the two refusals are
        // told apart by where each comes from, not by their numbers.
        let line = Path::build().move_to(0.0, 45.0).line_to(3_000_000.0, 45.0).finish().expect("a line");
        let stroke = Stroke { dashes: vec![0.5, 0.5], ..Stroke::new(2.0) };
        let segment = 4 * (size_of::<Segment>() + size_of::<Contour>()) as u64;
        let limit = working(&line, &stroke) + (1 << 20) * segment;
        let shape = Shape { fill: None, stroke: Some((stroke, Rgba::BLACK)), ..Shape::filled(line, Rgba::BLACK) };
        let limits = Limits { decompressed_bytes: limit, ..Limits::DEFAULT };
        let stack = Stack::new(Format::F16, TileSize::new(32).expect("a size"), WorkingSpace::LinearSrgb);
        let mut stack = stack.with_limits(limits);
        let layer = stack.insert(0, "dashes").expect("a layer");
        let drawing = Drawing { size: (64.0, 64.0), items: vec![Item::Shape(shape)] };
        let refused = drawing.render(&mut stack, layer, Rect::new(0, 0, 64, 64), &Affine::IDENTITY);
        let refused = refused.expect_err("a refusal");
        assert!(matches!(refused, FillError::Path(PathError::TooManyLines { most: 1_048_576, .. })), "{refused:?}");
    }
}
