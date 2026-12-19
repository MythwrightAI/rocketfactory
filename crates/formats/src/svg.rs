//! SVG: a drawing written as paths, groups and local gradient definitions.
//!
//! Every shape is a `path` whose data is its segments in absolute numbers, every group a `g`, and a transform a
//! `matrix`. Each number is written as short as reads back to the same f64, so a drawing read again is the drawing, to
//! the bit, but for its colours: a file's are sRGB of 8 bits a channel, as every reader takes them, so a working colour
//! is moved to sRGB, held to 0 to 1 and rounded, and its alpha written beside it in full. And but for a dot: an open
//! contour of one point, which a stroke with round or square caps draws, is written as a line of no length, since a
//! move with nothing after it is drawn by no reader. Read again it is that line: the same picture, not the same value.
//!
//! What a drawing holds is said as SVG 1.1 and 2 both say, and what is as they take it unsaid is left unsaid: no
//! stroke, an opacity of 1, the nonzero rule, a miter limit of 4. One thing is not drawn the same: here colours are laid
//! over each other in linear light, and SVG's readers lay them in sRGB unless told otherwise. So what is seen through,
//! an opacity or a soft edge, looks other there: black half opaque on white is near 188 of 255 here, and 128 there.

use rocketfactory_vector::{Gradient, GradientGeometry};
use std::fmt::Write as _;
use std::io::Write;

use rocketfactory_colour::{Conversion, TransferFunction, WorkingSpace};
use rocketfactory_core::{Refusal, Rgba};
use rocketfactory_vector::{Affine, Cap, Drawing, FillRule, Item, Join, MOST_DEPTH, Path, PathError, Segment, Shape};

use crate::out::Out;
use crate::{Depth, WriteError};

/// `drawing`, its colours in `space`, as an SVG file, written to `to` from where it stands. Returns the bytes written.
/// The file goes out an element at a time, so what is held at once is the longest path's data.
///
/// # Errors
///
/// [`WriteError::Drawing`] for a number in the drawing a file cannot hold (one not finite, a size not above 0, or a
/// stroke its own [`check`](rocketfactory_vector::Stroke::check) refuses) and
/// [`WriteError::PastLimit`] for groups nested deeper than a reader takes ([`MOST_DEPTH`]), each before anything is
/// written; and [`WriteError::Io`] as soon as the destination fails.
pub fn svg<W: Write>(drawing: &Drawing, space: WorkingSpace, to: &mut W) -> Result<u64, WriteError> {
    let (width, height) = drawing.size;
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return Err(WriteError::Drawing("its width or height is not above 0"));
    }
    check(&drawing.items, 0)?;
    let mut writer = Writer {
        ids: Default::default(),
        out: Out::new(to, 0),
        colours: space.conversion_to(WorkingSpace::LinearSrgb),
    };
    let (w, h) = (number(width), number(height));
    writer.put(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n"
    ))?;
    writer.items(&drawing.items)?;
    writer.put("</svg>\n")?;
    Ok(writer.out.at())
}

/// That every number in `items` is one a file holds, and no group is too deep.
fn check(items: &[Item], depth: u64) -> Result<(), WriteError> {
    if depth > MOST_DEPTH {
        let what = "levels of groups";
        return Err(WriteError::PastLimit(Refusal::PastLimit { what, asked: Some(depth), limit: MOST_DEPTH }));
    }
    let finite = |numbers: &[f64]| numbers.iter().all(|v| v.is_finite());
    let placed = |t: &Affine, opacity: f32| finite(&[t.xx, t.xy, t.yx, t.yy, t.x0, t.y0]) && opacity.is_finite();
    for item in items {
        let whole = match item {
            Item::Group(group) => {
                check(&group.items, depth + 1)?;
                placed(&group.transform, group.opacity)
            }
            Item::Shape(shape) | Item::Gradient { shape, .. } => {
                if let Item::Gradient { fill, stroke, .. } = item {
                    if fill.is_some() && shape.fill.is_none() || stroke.is_some() && shape.stroke.is_none() {
                        return Err(WriteError::Drawing("a gradient has no corresponding paint"));
                    }
                    for gradient in [fill, stroke].into_iter().flatten() {
                        if let Err(why) = gradient.check() {
                            return Err(WriteError::Drawing(match why {
                                PathError::Shape { why } => why,
                                _ => "a gradient coordinate is invalid",
                            }));
                        }
                    }
                }
                let colour = |c: &Rgba| [c.r, c.g, c.b, c.a].iter().all(|v| v.is_finite());
                if let Some((stroke, _)) = &shape.stroke {
                    // What a reader would take as another stroke, or none (a width of 0, a miter limit below 1, a
                    // dash below 0), is refused as the stroke itself refuses it.
                    match stroke.check() {
                        Err(PathError::Shape { why }) => return Err(WriteError::Drawing(why)),
                        Err(_) => return Err(WriteError::Drawing("one of its numbers is not finite")),
                        Ok(()) => {}
                    }
                }
                let stroke = shape.stroke.as_ref().is_none_or(|(_, paint)| colour(paint));
                placed(&shape.transform, shape.opacity) && shape.fill.is_none_or(|fill| colour(&fill.colour)) && stroke
            }
        };
        if !whole {
            return Err(WriteError::Drawing("one of its numbers is not finite"));
        }
    }
    Ok(())
}

struct Writer<'a, W> {
    ids: std::collections::BTreeMap<*const Gradient, usize>,
    out: Out<'a, W>,
    colours: Conversion,
}

impl<W: Write> Writer<'_, W> {
    fn put(&mut self, text: &str) -> Result<(), WriteError> {
        self.out.put(text.as_bytes())
    }

    fn items(&mut self, items: &[Item]) -> Result<(), WriteError> {
        for item in items {
            match item {
                Item::Shape(shape) => self.shape(shape, [None, None])?,
                Item::Gradient { shape, fill, stroke } => self.shape(shape, [fill.as_deref(), stroke.as_deref()])?,
                Item::Group(group) => {
                    self.put(&format!("<g{}>\n", placed(&group.transform, group.opacity)))?;
                    self.items(&group.items)?;
                    self.put("</g>\n")?;
                }
            }
        }
        Ok(())
    }

    fn shape(
        &mut self,
        shape: &Shape,
        [fill_gradient, stroke_gradient]: [Option<&Gradient>; 2],
    ) -> Result<(), WriteError> {
        let empty = [fill_gradient, stroke_gradient].into_iter().flatten().any(|g| g.boxed)
            && shape.path.bounds().is_none_or(|b| b.width() == 0. || b.height() == 0.);
        let fill_gradient = fill_gradient.filter(|g| !g.boxed || !empty);
        let stroke_gradient = stroke_gradient.filter(|g| !g.boxed || !empty);
        let mut text = String::from("<path");
        text += &placed(&shape.transform, shape.opacity);
        match &shape.fill {
            None => text += " fill=\"none\"",
            Some(fill) => {
                self.paint(&mut text, "fill", &fill.colour, fill_gradient)?;
                if fill.rule == FillRule::EvenOdd {
                    text += " fill-rule=\"evenodd\"";
                }
            }
        }
        if let Some((stroke, colour)) = &shape.stroke {
            self.paint(&mut text, "stroke", colour, stroke_gradient)?;
            attribute(&mut text, "stroke-width", &number(stroke.width));
            match stroke.join {
                Join::Miter { limit: 4.0 } => {}
                Join::Miter { limit } => attribute(&mut text, "stroke-miterlimit", &number(limit)),
                Join::Round => attribute(&mut text, "stroke-linejoin", "round"),
                Join::Bevel => attribute(&mut text, "stroke-linejoin", "bevel"),
            }
            match stroke.cap {
                Cap::Butt => {}
                Cap::Round => attribute(&mut text, "stroke-linecap", "round"),
                Cap::Square => attribute(&mut text, "stroke-linecap", "square"),
            }
            if !stroke.dashes.is_empty() {
                let dashes: Vec<String> = stroke.dashes.iter().map(|&dash| number(dash)).collect();
                attribute(&mut text, "stroke-dasharray", &dashes.join(" "));
            }
            if stroke.dash_offset != 0.0 {
                attribute(&mut text, "stroke-dashoffset", &number(stroke.dash_offset));
            }
        }
        text += " d=\"";
        data(&mut text, &shape.path);
        text += "\"/>\n";
        self.put(&text)
    }

    /// The attributes of `colour` as what `name` ("fill" or "stroke") is painted with.
    fn paint(
        &mut self,
        text: &mut String,
        name: &str,
        colour: &Rgba,
        gradient: Option<&Gradient>,
    ) -> Result<(), WriteError> {
        if let Some(g) = gradient {
            let key = std::ptr::from_ref(g);
            let id = if let Some(id) = self.ids.get(&key) {
                *id
            } else {
                let id = self.ids.len();
                self.ids.insert(key, id);
                let units = if g.boxed { "objectBoundingBox" } else { "userSpaceOnUse" };
                let tag = match g.geometry {
                    GradientGeometry::Linear { .. } => "linearGradient",
                    GradientGeometry::Radial { .. } => "radialGradient",
                };
                let mut def = format!(r#"<defs><{tag} id="g{id}" gradientUnits="{units}""#);
                let mut set = |key, v| attribute(&mut def, key, &number(v));
                match g.geometry {
                    GradientGeometry::Linear { start, end } => {
                        set("x1", start.x);
                        set("y1", start.y);
                        set("x2", end.x);
                        set("y2", end.y);
                    }
                    GradientGeometry::Radial { centre, radius } => {
                        set("cx", centre.x);
                        set("cy", centre.y);
                        set("r", radius);
                    }
                }
                def += &placed(&g.transform, 1.).replace("transform=", "gradientTransform=");
                def.push('>');
                for stop in g.stops.iter() {
                    let Rgba { r, g, b, a } = stop.colour;
                    let [r, g, b] = [r, g, b].map(|v| Depth::Eight.quantise(v));
                    let _ = write!(
                        def,
                        r##"<stop offset="{}" stop-color="#{r:02x}{g:02x}{b:02x}" stop-opacity="{}"/>"##,
                        number(stop.offset),
                        single(a)
                    );
                }
                def += &format!("</{tag}></defs>\n");
                self.put(&def)?;
                id
            };
            attribute(text, name, &format!("url(#g{id})"));
        } else {
            let Rgba { r, g, b, .. } = self.colours.apply(*colour);
            let [r, g, b] = [r, g, b].map(|v| Depth::Eight.quantise(TransferFunction::Srgb.from_linear(v)));
            let _ = write!(text, " {name}=\"#{r:02x}{g:02x}{b:02x}\"");
        }
        let alpha = colour.a.clamp(0.0, 1.0);
        if alpha < 1.0 {
            attribute(text, &format!("{name}-opacity"), &single(alpha));
        }
        Ok(())
    }
}

fn attribute(text: &mut String, name: &str, value: &str) {
    let _ = write!(text, " {name}=\"{value}\"");
}

/// The attributes that say where something is and how much of it shows, those that say nothing left out.
fn placed(transform: &Affine, opacity: f32) -> String {
    let mut text = String::new();
    if *transform != Affine::IDENTITY {
        let Affine { xx, xy, yx, yy, x0, y0 } = *transform;
        let numbers = [xx, yx, xy, yy, x0, y0].map(number).join(" ");
        attribute(&mut text, "transform", &format!("matrix({numbers})"));
    }
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity < 1.0 {
        attribute(&mut text, "opacity", &single(opacity));
    }
    text
}

/// `path` as path data: each number parted from the last by its letter, its sign or a space.
fn data(text: &mut String, path: &Path) {
    let put = |text: &mut String, letter: char, numbers: &[f64]| {
        text.push(letter);
        for (i, &value) in numbers.iter().enumerate() {
            let value = number(value);
            if i > 0 && !value.starts_with('-') {
                text.push(' ');
            }
            *text += &value;
        }
    };
    for contour in path.contours() {
        put(text, 'M', &[contour.start().x, contour.start().y]);
        // A dot: what a move alone would lose, a line of no length keeps, and draws the same.
        if contour.segments().is_empty() && !contour.closed() {
            put(text, 'L', &[contour.start().x, contour.start().y]);
        }
        for segment in contour.segments() {
            match *segment {
                Segment::Line(p) => put(text, 'L', &[p.x, p.y]),
                Segment::Quadratic(c, p) => put(text, 'Q', &[c.x, c.y, p.x, p.y]),
                Segment::Cubic(c, d, p) => put(text, 'C', &[c.x, c.y, d.x, d.y, p.x, p.y]),
            }
        }
        if contour.closed() {
            text.push('Z');
        }
    }
}

/// A number as short as reads back to it: plain, or with a power of ten where that is shorter.
fn number(value: f64) -> String {
    shorter(format!("{value}"), format!("{value:e}"))
}

/// The same for a number of 32 bits: its own shortest, not that of the f64 it would widen to.
fn single(value: f32) -> String {
    shorter(format!("{value}"), format!("{value:e}"))
}

fn shorter(plain: String, power: String) -> String {
    let text = if power.len() < plain.len() { power } else { plain };
    // A whole 0 before the point says nothing.
    match text.strip_prefix("0.") {
        Some(rest) => format!(".{rest}"),
        None => match text.strip_prefix("-0.") {
            Some(rest) => format!("-.{rest}"),
            None if text == "-0" => "0".to_owned(),
            None => text,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{number, single};

    /// A number of 64 bits of every kind, from the bits of a generator: those a drawing holds are among them.
    fn every(count: usize) -> Vec<u64> {
        let mut state = 5u64;
        let mut all: Vec<u64> = (0..count)
            .map(|_| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                state
            })
            .collect();
        let ends =
            [f64::MAX, f64::MIN_POSITIVE, 5e-324, 2.2e-308, 1e21, 1e-7, 4_294_967_296.0, 0.1, 1.0 / 3.0, 123_456.789];
        all.extend(ends.iter().flat_map(|v| [v.to_bits(), (-v).to_bits()]));
        all
    }

    #[test]
    fn every_number_written_reads_back_to_itself() {
        for bits in every(200_000) {
            let value = f64::from_bits(bits);
            if value.is_finite() {
                let text = number(value);
                assert_eq!(text.parse::<f64>().map(f64::to_bits), Ok((value + 0.0).to_bits()), "{value:e} as {text}");
                assert!(text.len() <= 24 && !text.contains('+'), "{text}");
            }
            let narrow = f32::from_bits(bits as u32);
            if narrow.is_finite() {
                let text = single(narrow);
                assert_eq!(text.parse::<f32>().map(f32::to_bits), Ok((narrow + 0.0).to_bits()), "{narrow:e} as {text}");
            }
        }
    }
}
