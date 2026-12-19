//! Resolve stop styles once in definition order. The referencing viewport can
//! change through a symbol, so carry relative user coordinates until use.
use std::sync::Arc;

use super::{Affine, Colour, Draw, Element, File, Kind, Path, Point, ReadError, Rgba, Said, Style, values};
use rocketfactory_vector::{LinearGradient, Stop};

pub(super) struct Definition {
    at: u32,
    gradient: Arc<LinearGradient>,
    relative: [bool; 4],
}
type Paint = (Option<Rgba>, Option<Arc<LinearGradient>>);

fn coordinates(e: &Element) -> Option<(LinearGradient, [bool; 4])> {
    let boxed = match e.get("gradientUnits").unwrap_or("objectBoundingBox") {
        "objectBoundingBox" => true,
        "userSpaceOnUse" => false,
        _ => return None,
    };
    let transform = match e.get("gradientTransform") {
        None => Affine::IDENTITY,
        Some(t) => values::transform(t)?,
    };
    let mut relative = [false; 4];
    let mut xy = [0.; 4];
    for (i, name) in ["x1", "y1", "x2", "y2"].into_iter().enumerate() {
        let v = e.get(name).unwrap_or(if i == 2 { "100%" } else { "0" }).trim();
        relative[i] = !boxed && v.ends_with('%');
        xy[i] = values::length(v, 1.)?;
    }
    Some((
        LinearGradient {
            start: Point::new(xy[0], xy[1]),
            end: Point::new(xy[2], xy[3]),
            boxed,
            transform,
            stops: Arc::from([]),
        },
        relative,
    ))
}

impl Draw<'_> {
    pub(in crate::svg) fn gradients(&mut self, file: &mut File, root: &Style) -> Result<(), ReadError> {
        let n = file.elements.len();
        if !file.elements.iter().any(|e| e.kind == Kind::Linear) {
            return Ok(());
        }
        // Only ancestors of gradients need a second, charged style traversal.
        file.book.kept.blocks::<bool>(n)?;
        let mut needed = vec![false; n];
        for (i, e) in file.elements.iter().enumerate().rev() {
            needed[i] = e.kind == Kind::Linear || e.children.iter().any(|&child| needed[child as usize]);
        }
        self.collect(file, 0, root, &needed, 0)
    }
    fn collect(
        &mut self,
        file: &mut File,
        parent: u32,
        style: &Style,
        needed: &[bool],
        depth: u64,
    ) -> Result<(), ReadError> {
        for i in 0..file.elements[parent as usize].children.len() {
            let at = file.elements[parent as usize].children[i];
            if !needed[at as usize] {
                continue;
            }
            let next = self.deeper(depth)?;
            let (here, _) = self.styled(file, at, style)?;
            if file.elements[at as usize].kind == Kind::Linear {
                self.definition(file, at, &here)?;
            }
            self.collect(file, at, &here, needed, next)?;
        }
        Ok(())
    }

    fn definition(&mut self, file: &mut File, at: u32, style: &Style) -> Result<(), ReadError> {
        let e = &file.elements[at as usize];
        let omitted = if e.get("href").is_some() {
            Some("gradient inheritance by href")
        } else if e.get("spreadMethod").is_some_and(|v| v != "pad") {
            Some("a gradient spread other than pad")
        } else {
            None
        };
        if let Some(reason) = omitted {
            return file.book.leave_out(Said::plain(reason), true);
        }
        let invalid = Said::plain("a linear gradient with unsupported coordinates or transform");
        file.book.kept.block(2 * size_of::<usize>())?;
        let Some((mut gradient, relative)) = coordinates(e) else { return file.book.leave_out(invalid, true) };
        let mut stops = Vec::new();
        let mut last = 0.0f64;
        for i in 0..e.children.len() {
            let child = file.elements[at as usize].children[i];
            if file.elements[child as usize].kind != Kind::Stop {
                file.book.leave_out(Said::plain("a gradient child other than a stop"), true)?;
                continue;
            }
            if stops.len() == 256 {
                return Err(ReadError::past("gradient stops", 256));
            }
            let (here, own) = self.styled(file, child, style)?;
            let offset = file.elements[child as usize].get("offset").unwrap_or("0").trim();
            let value = match offset.strip_suffix('%') {
                Some(s) => values::number(s).map(|n| n / 100.),
                None => values::number(offset),
            };
            let Some(offset) = value else {
                return file.book.leave_out(Said::plain("an unreadable gradient stop offset"), true);
            };
            last = offset.clamp(last, 1.);
            let [r, g, b, a] = match own.stop {
                Colour::Is(c) => c,
                Colour::Current => here.current,
                Colour::None => [0.; 4],
            };
            file.book.kept.room(&mut stops, 1)?;
            stops.push(Stop { offset: last, colour: Rgba::new(r, g, b, a * own.alpha) });
        }
        file.book.kept.block(size_of_val(stops.as_slice()) + 2 * size_of::<usize>())?;
        gradient.stops = stops.into();
        file.book.kept.room(&mut self.gradients, 1)?;
        file.book.kept.block(size_of::<LinearGradient>() + 2 * size_of::<usize>())?;
        self.gradients.push(Definition { at, gradient: Arc::new(gradient), relative });
        Ok(())
    }

    pub(super) fn paint(
        &mut self,
        file: &mut File,
        path: &Path,
        style: &Style,
        slot: usize,
    ) -> Result<Paint, ReadError> {
        if !style.visible || slot == 1 && style.width <= 0. {
            return Ok((None, None));
        }
        let (solid, opacity) =
            if slot == 0 { (style.fill, style.fill_opacity) } else { (style.stroke, style.stroke_opacity) };
        let fallback = (self.colour(solid, opacity, style), None);
        let Some(at) = style.servers[slot] else { return Ok(fallback) };
        // Each inherited reference also costs a lookup, even off canvas.
        self.read(16)?;
        let Ok(index) = self.gradients.binary_search_by_key(&at, |d| d.at) else { return Ok(fallback) };
        let def = &self.gradients[index];
        let mut g = def.gradient.clone();
        if g.boxed && path.bounds().is_none_or(|b| b.width() == 0. || b.height() == 0.) {
            return Ok(fallback);
        }
        if def.relative.contains(&true) {
            file.book.kept.block(size_of::<LinearGradient>() + 2 * size_of::<usize>())?;
            let LinearGradient { start, end, .. } = Arc::make_mut(&mut g);
            for (i, v) in [&mut start.x, &mut start.y, &mut end.x, &mut end.y].into_iter().enumerate() {
                if def.relative[i] {
                    *v *= if i % 2 == 0 { self.viewport.0 } else { self.viewport.1 };
                }
            }
        }
        let Some(last) = g.stops.last() else { return Ok((None, None)) };
        if g.stops.len() == 1 || g.start == g.end {
            let Rgba { r, g, b, a } = last.colour;
            return Ok((self.colour(Colour::Is([r, g, b, a]), opacity, style), None));
        }
        // Bound the validation pass per use, independently of how little
        // text the reference itself took. The stop text and CSS were read once.
        self.read(size_of_val(g.stops.as_ref()) as u64)?;
        if g.check().is_err() {
            file.book.leave_out(Said::plain("an invalid linear gradient"), true)?;
            return Ok(fallback);
        }
        Ok((Some(Rgba::new(0., 0., 0., opacity)), Some(g)))
    }
}
