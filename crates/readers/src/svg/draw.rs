//! A file's elements drawn as items: each painted by its attributes, the file's rules and its own style; each use and
//! symbol in its place; each counted as it is drawn and each block it keeps charged before it is made. Every group made
//! is counted for depth where it is made, so a drawing read is one a renderer takes; and what telling a rule is for an
//! element, or a symbol is within its box, goes over is counted, and held to what was charged for it.

mod gradient;
use rocketfactory_colour::{Conversion, TransferFunction, WorkingSpace};
use rocketfactory_core::Rgba;
use rocketfactory_vector::{
    Affine, Cap, Group, Item, Join, MOST_DEPTH, Paint, Path, PathBuilder, Point, Shape, Stroke, quarter_cubics,
};

use super::css::{self, declarations};
use super::sheet::{classes, uncommented};
use super::style::{self, Colour, Own, Style, is_property};
use super::values::{self, Room, arc_segments};
use super::{Element, File, Kind, Said, SvgLimits, finite, into_box, sized};
use crate::ReadError;

/// What a read went over beside what it is held to, counted: what the tests hold the work to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Work {
    /// Bytes compared telling which rules near an element are for it.
    pub(super) compared: u64,
    /// Bytes of selectors and of elements' classes charged as read for that, a byte more for each rule.
    pub(super) matched: u64,
    /// Segments gone over to find the boxes of paths within symbols.
    pub(super) boxed: u64,
    /// Items looked at to tell whether what a symbol draws is within its box, each time.
    pub(super) looked: u64,
}

/// A path's box, grown by what its stroke may reach past it.
type Boxed = Option<[Point; 2]>;

/// Draws elements as items, counting what it draws.
pub(super) struct Draw<'a> {
    gradients: Vec<gradient::Definition>,
    colours: Conversion,
    /// What a percentage is of.
    viewport: (f64, f64),
    /// How many elements and segments may still be drawn.
    elements: u64,
    segments: u64,
    /// How many bytes of text may still be read.
    text: u64,
    /// How deep groups may be: the limit's, and never more than a renderer takes.
    deepest: u64,
    /// How many symbols are being drawn into, and the boxes of the paths drawn within them, in the order drawn.
    symbols: u32,
    boxes: Vec<Boxed>,
    pub(super) work: Work,
    limits: &'a SvgLimits,
}

impl<'a> Draw<'a> {
    pub(super) fn new(space: WorkingSpace, viewport: (f64, f64), text: u64, limits: &'a SvgLimits) -> Self {
        Self {
            gradients: Vec::new(),
            colours: WorkingSpace::LinearSrgb.conversion_to(space),
            viewport,
            elements: limits.elements,
            segments: limits.segments,
            text,
            deepest: limits.depth.min(MOST_DEPTH),
            symbols: 0,
            boxes: Vec::new(),
            work: Work::default(),
            limits,
        }
    }

    /// The depth of the items of a group made among items `depth` groups down; refused past the deepest.
    pub(super) fn deeper(&self, depth: u64) -> Result<u64, ReadError> {
        match depth + 1 {
            deeper if deeper <= self.deepest => Ok(deeper),
            _ => Err(ReadError::past("levels of groups", self.deepest)),
        }
    }

    /// How element `at` is painted, within one painted as `parent`: its attributes, under the file's rules, under its
    /// own style.
    pub(super) fn styled(&mut self, file: &mut File, at: u32, parent: &Style) -> Result<(Style, Own), ReadError> {
        let File { elements, rules, book, ids, .. } = file;
        let element = &elements[at as usize];
        book.kept.blocks::<f64>(parent.dashes.len())?;
        let mut style = parent.clone();
        let mut own = Own::INITIAL;
        for name in &element.unread {
            book.leave_out(Said::of("the attribute ", name, ""), true)?;
        }
        // All its attributes are read for it, here or after; and each rule near it, at the cost of its block (with 16 for
        // each declaration), of its selector and of the element's classes: telling whether it is for the element compares
        // no more than the last two.
        let (id, class) = (element.get("id"), element.get("class"));
        let named = element.unread.iter().map(|name| name.len() as u64 + 16);
        self.read(element.attributes.iter().map(|(_, value)| value.len() as u64 + 16).chain(named).sum())?;
        let classes = classes(class, &mut book.kept)?;
        let mut near = rules.near(element.name, id, &classes, &mut book.kept)?;
        let each = class.map_or(0, str::len) as u64 + 16;
        let matched = near.iter().map(|&rule| rules.asks(rule) + each).fold(0, u64::saturating_add);
        self.read(near.iter().map(|&rule| rules.weight(rule)).fold(matched, u64::saturating_add))?;
        self.work.matched += matched;
        let compared = &mut self.work.compared;
        near.retain(|&rule| rules.is_for(rule, element.name, id, &classes, compared));
        debug_assert!(self.work.compared <= self.work.matched, "{:?}", self.work);
        let across = ((self.viewport.0 * self.viewport.0 + self.viewport.1 * self.viewport.1) / 2.0).sqrt();
        // Its own style is read at 16 bytes more for each declaration, as each rule's block is; one left open is named.
        let own_style = match element.get("style") {
            Some(text) => {
                let (plain, whole, parts, block) = uncommented(text, &mut book.kept)?;
                self.read(16 * u64::from(parts))?;
                if !whole {
                    book.leave_out(Said::plain(super::SHEET_LEFT_OPEN), true)?;
                }
                // CSS passes over a rule in a style and reads on after it, which this reader does not.
                if block {
                    book.leave_out(Said::plain(super::RULE_NOT_READ), true)?;
                }
                Some(plain)
            }
            None => None,
        };
        let lookup = |id: &str| {
            let i = ids.partition_point(|(known, _)| known.as_str() < id);
            ids.get(i).filter(|(known, _)| known == id).map(|&(_, at)| at)
        };
        let mut set = |name: &str, value: &str| -> Result<(), ReadError> {
            if let Some(said) =
                style::set((&mut style, &mut own), parent, (name, value), across, lookup, &mut book.kept)?
            {
                book.leave_out(said, true)?;
            }
            Ok(())
        };
        for (name, value) in element.attributes.iter().filter(|(name, _)| is_property(name)) {
            set(name, value)?;
        }
        let blocks = near.iter().map(|&rule| rules.block(rule)).chain(own_style.as_deref());
        // What is said to be important holds over what is not, wherever each is said.
        for important in [false, true] {
            // What is said to be important has its mark in the block.
            for block in blocks.clone().filter(|block| !important || block.contains('!')) {
                for (name, value, _) in declarations(block).filter(|(.., i)| *i == important) {
                    set(name, value)?;
                }
            }
        }
        // Recompute at each level. An unspecified stop starts from opaque black.
        style.computed_stop = (own.stop, own.alpha);
        Ok((style, own))
    }

    /// Counts `bytes` of text about to be read.
    fn read(&mut self, bytes: u64) -> Result<(), ReadError> {
        self.text = self.text.checked_sub(bytes).ok_or(ReadError::past("bytes of text read", self.limits.text))?;
        Ok(())
    }

    pub(super) fn children(
        &mut self,
        file: &mut File,
        at: u32,
        style: &Style,
        depth: u64,
    ) -> Result<Vec<Item>, ReadError> {
        let mut items = Vec::new();
        for i in 0..file.elements[at as usize].children.len() {
            let child = file.elements[at as usize].children[i];
            if let Some(item) = self.element(file, child, style, depth)? {
                file.book.kept.room(&mut items, 1)?;
                items.push(item);
            }
        }
        Ok(items)
    }

    /// What element `at` draws among items `depth` groups down, if anything.
    fn element(&mut self, file: &mut File, at: u32, parent: &Style, depth: u64) -> Result<Option<Item>, ReadError> {
        self.elements = match self.elements.checked_sub(1) {
            Some(left) => left,
            None => return Err(ReadError::past("elements drawn", self.limits.elements)),
        };
        let kind = file.elements[at as usize].kind;
        if matches!(
            kind,
            Kind::Svg | Kind::Defs | Kind::Symbol | Kind::Style | Kind::Linear | Kind::Radial | Kind::Stop
        ) {
            return Ok(None);
        }
        let (style, own) = self.styled(file, at, parent)?;
        if !own.shown {
            return Ok(None);
        }
        let unreadable = Said::plain("a transform that cannot be read, and what it is of");
        let transform = match file.elements[at as usize].get("transform").map(values::transform) {
            None => Affine::IDENTITY,
            Some(Some(transform)) => transform,
            Some(None) => {
                file.book.leave_out(unreadable, true)?;
                return Ok(None);
            }
        };
        let opacity = own.opacity;
        match kind {
            Kind::Group => {
                let items = self.children(file, at, &style, self.deeper(depth)?)?;
                Ok(Some(Item::Group(Group { transform, opacity, items })))
            }
            Kind::Use => {
                let boxes = self.boxes.len();
                let Some((moved, items)) = self.used(file, at, &style, depth)? else { return Ok(None) };
                // A box brought to its place may come to more than a number holds, as a transform may.
                let transform = moved.then(transform);
                if !finite(&transform) {
                    file.book.leave_out(unreadable, true)?;
                    // What it drew is let go, and so are the boxes of its paths.
                    self.boxes.truncate(boxes);
                    return Ok(None);
                }
                Ok(Some(Item::Group(Group { transform, opacity, items })))
            }
            _ => {
                // Its dashes are its own copy, so they count as segments do.
                self.segments = self
                    .segments
                    .checked_sub(style.dashes.len() as u64)
                    .ok_or(ReadError::past("segments", self.limits.segments))?;
                let measured = file.elements[at as usize].get("pathLength").is_some();
                if measured && !style.dashes.is_empty() && (style.stroke != Colour::None || style.servers[1].is_some())
                {
                    file.book.leave_out(Said::plain("a pathLength, by which dashes are measured"), true)?;
                }
                let Some(path) = self.shape(file, at)? else { return Ok(None) };
                let (fill, fill_gradient) = self.paint(file, &path, &style, 0)?;
                let (stroke, stroke_gradient) = self.paint(file, &path, &style, 1)?;
                let join =
                    if let Join::Miter { .. } = style.join { Join::Miter { limit: style.miter } } else { style.join };
                let stroke = match stroke {
                    Some(colour) => {
                        file.book.kept.blocks::<f64>(style.dashes.len())?;
                        let dashes = style.dashes.clone();
                        let pen =
                            Stroke { width: style.width, join, cap: style.cap, dashes, dash_offset: style.dash_offset };
                        Some((pen, colour))
                    }
                    None => None,
                };
                // Within a symbol, its box is found once, as it is drawn, for each symbol it is in to ask of.
                if self.symbols > 0 {
                    let boxed = self.boxed(&path, stroke.as_ref().map(|(pen, _)| pen));
                    file.book.kept.room(&mut self.boxes, 1)?;
                    self.boxes.push(boxed);
                }
                let fill = fill.map(|colour| Paint { rule: style.rule, colour });
                let shape = Shape { path, transform, opacity, fill, stroke };
                Ok(Some(if fill_gradient.is_some() || stroke_gradient.is_some() {
                    Item::Gradient { shape, fill: fill_gradient, stroke: stroke_gradient }
                } else {
                    Item::Shape(shape)
                }))
            }
        }
    }

    /// The box of `path`, grown by what `stroke` may reach past it: a mitre its limit times half the width, where there is
    /// a join, and a square cap the half width's diagonal. Its segments are gone over once, and counted.
    fn boxed(&mut self, path: &Path, stroke: Option<&Stroke>) -> Boxed {
        self.work.boxed += path.contours().iter().map(|contour| contour.segments().len() as u64).sum::<u64>();
        debug_assert!(self.work.boxed <= self.limits.segments - self.segments, "boxes go over no more than is drawn");
        let bounds = path.bounds()?;
        let joined = path.contours().iter().any(|contour| contour.segments().len() > 1 || contour.closed());
        let half = stroke.map_or(0.0, |stroke| {
            let mitre = match stroke.join {
                Join::Miter { limit } if joined => limit,
                _ => 1.0,
            };
            let cap = if stroke.cap == Cap::Square { std::f64::consts::SQRT_2 } else { 1.0 };
            stroke.width / 2.0 * mitre.max(cap).max(1.0)
        });
        Some([bounds.least - Point::new(half, half), bounds.most + Point::new(half, half)])
    }

    /// What a `use` among items `depth` groups down draws, and where it puts it: its items are in its group, a level down.
    fn used(
        &mut self,
        file: &mut File,
        at: u32,
        style: &Style,
        depth: u64,
    ) -> Result<Option<(Affine, Vec<Item>)>, ReadError> {
        let element = &file.elements[at as usize];
        let Some(href) = element.get("href") else { return Ok(None) };
        let Some(id) = css::trim(href).strip_prefix('#') else {
            file.book.leave_out(Said::plain("a use of something in another file"), true)?;
            return Ok(None);
        };
        let Some(target) = file.id(id) else {
            file.book.leave_out(Said::plain("a use of something that is not in the file"), true)?;
            return Ok(None);
        };
        let inner = self.deeper(depth)?;
        // Its place; and the size of the viewport it gives a symbol, all of the viewport it is in where none is said, which
        // is all a size says: what is not a symbol has its own.
        let is_symbol = file.elements[target as usize].kind == Kind::Symbol;
        let (across, down) = self.viewport;
        let length = |name: &str, of: f64| element.get(name).map(|text| values::length(text, of));
        let (x, y) = (length("x", across), length("y", down));
        let (width, height) = (sized(element.get("width"), Some(across)), sized(element.get("height"), Some(down)));
        if x == Some(None) || y == Some(None) || (is_symbol && (width.is_none() || height.is_none())) {
            file.book.leave_out(Said::plain("a place or size of a use that cannot be read"), true)?;
        }
        let (x, y) = (x.flatten().unwrap_or(0.0), y.flatten().unwrap_or(0.0));
        let size = (width.flatten().unwrap_or(across), height.flatten().unwrap_or(down));
        let place = Affine::translate(x, y);
        if !is_symbol {
            let item = self.element(file, target, style, inner)?;
            file.book.kept.blocks::<Item>(usize::from(item.is_some()))?;
            return Ok(Some((place, item.into_iter().collect())));
        }
        let symbol = &file.elements[target as usize];
        let view = symbol.get("viewBox").map(style::view_box);
        let fit = style::fit(symbol.get("preserveAspectRatio").unwrap_or(""));
        let placed = ["x", "y", "width", "height", "refX", "refY"].iter().any(|name| symbol.get(name).is_some());
        let moved = symbol.get("transform").is_some();
        if view == Some(None) || fit.is_none() {
            file.book.leave_out(Said::plain("a box or fit of a symbol that cannot be read"), true)?;
        }
        if placed {
            file.book.leave_out(Said::plain("the place or size a symbol gives itself"), true)?;
        }
        if moved {
            file.book.leave_out(Said::plain("a transform of a symbol"), true)?;
        }
        let view = view.flatten();
        let fitted = view.map_or(place, |view| into_box(view, (x, y), size, fit.unwrap_or(Some((0.5, 0.5, false)))));
        // Within it a percentage is of its own box, or of its viewport where it has none; one said outside it and handed
        // in was taken of the viewport outside, and is named where the two differ.
        let inner_box = view.map_or(size, |[.., w, h]| (w, h));
        if inner_box != self.viewport && style.relative.contains(&true) {
            file.book.leave_out(Said::plain("a percentage of a stroke handed into a symbol's box"), true)?;
        }
        let outer = std::mem::replace(&mut self.viewport, inner_box);
        let boxes = self.boxes.len();
        self.symbols += 1;
        let drawn = self.symbol(file, target, style, inner);
        self.symbols -= 1;
        self.viewport = outer;
        let (own, items) = drawn?;
        // A symbol is cut to its viewport, which is not done here: what stays within it is the same either way.
        let reach = (Point::new(x, y), Point::new(x + size.0, y + size.1));
        let mut looked = Looked { work: &mut self.work, most: self.limits.looked };
        if own.cut && !within(&items, &fitted, &mut self.boxes[boxes..].iter(), reach, &mut looked)? {
            file.book.leave_out(Said::plain("the cutting of a symbol to its box"), true)?;
        }
        if self.symbols == 0 {
            self.boxes.truncate(boxes);
        }
        let items = if own.opacity < 1.0 {
            file.book.kept.blocks::<Item>(1)?;
            vec![Item::Group(Group { transform: Affine::IDENTITY, opacity: own.opacity, items })]
        } else {
            items
        };
        Ok(Some((fitted, items)))
    }

    /// What symbol `at` holds, as painted within one painted as `style`, and what holds for it alone; in its own viewport,
    /// among items `depth` groups down, or a level more where its opacity is a group. `display` does not apply to it.
    fn symbol(&mut self, file: &mut File, at: u32, style: &Style, depth: u64) -> Result<(Own, Vec<Item>), ReadError> {
        let (style, own) = self.styled(file, at, style)?;
        let depth = if own.opacity < 1.0 { self.deeper(depth)? } else { depth };
        Ok((own, self.children(file, at, &style, depth)?))
    }

    /// Attribute `name` as a length, a percentage of the viewport across or down.
    fn number(&self, element: &Element, name: &str, across: bool) -> Option<f64> {
        values::length(element.get(name)?, if across { self.viewport.0 } else { self.viewport.1 })
    }

    /// The colour a paint comes to, if any.
    fn colour(&self, paint: Colour, opacity: f32, style: &Style) -> Option<Rgba> {
        let [r, g, b, a] = match paint {
            Colour::None => return None,
            Colour::Current => style.current,
            Colour::Is(colour) => colour,
        };
        let [r, g, b] = [r, g, b].map(|v| TransferFunction::Srgb.to_linear(v));
        Some(self.colours.apply(Rgba { r, g, b, a: a * opacity }))
    }

    /// The path of a shape's element, if it draws one; its segments counted against those to spare, and its lists
    /// charged as they are made.
    fn shape(&mut self, file: &mut File, at: u32) -> Result<Option<Path>, ReadError> {
        let File { elements, book, .. } = file;
        let element = &elements[at as usize];
        let get = |name: &str, across: bool| match element.get(name) {
            None => Some(0.0),
            Some(_) => self.number(element, name, across),
        };
        let diagonal = ((self.viewport.0 * self.viewport.0 + self.viewport.1 * self.viewport.1) / 2.0).sqrt();
        let past = || ReadError::past("segments", self.limits.segments);
        let mut room = Room::new(self.segments, &mut book.kept);
        let mut whole = true;
        let path = match element.kind {
            Kind::Path | Kind::Polyline | Kind::Polygon => {
                let text = element.get(if element.kind == Kind::Path { "d" } else { "points" }).unwrap_or("");
                let read = if element.kind == Kind::Path {
                    values::data(text, &mut room)?
                } else {
                    values::points(text, element.kind == Kind::Polygon, &mut room)?
                };
                let Some((path, all)) = read else { return Err(past()) };
                whole = all;
                Some(path)
            }
            Kind::Line => {
                let ends = (get("x1", true), get("y1", false), get("x2", true), get("y2", false));
                let line = if let (Some(x1), Some(y1), Some(x2), Some(y2)) = ends {
                    room.put()?;
                    if !room.segments(1)? {
                        return Err(past());
                    }
                    room.put()?;
                    Path::build().move_to(x1, y1).line_to(x2, y2).finish().ok()
                } else {
                    None
                };
                whole = line.is_some();
                line
            }
            Kind::Circle | Kind::Ellipse => {
                // `auto` is as if not said.
                let said = |name: &str| element.get(name).filter(|text| !css::trim(text).eq_ignore_ascii_case("auto"));
                let radius = |name: &str, across: f64| said(name).map(|text| values::length(text, across));
                let (rx, ry) = if element.kind == Kind::Circle {
                    let r = radius("r", diagonal).unwrap_or(Some(0.0));
                    (r, r)
                } else {
                    // A radius left unsaid is the other.
                    let (rx, ry) = (radius("rx", self.viewport.0), radius("ry", self.viewport.1));
                    (rx.or(ry).unwrap_or(Some(0.0)), ry.or(rx).unwrap_or(Some(0.0)))
                };
                match (get("cx", true), get("cy", false), rx, ry) {
                    (Some(x), Some(y), Some(rx), Some(ry)) if rx > 0.0 && ry > 0.0 => {
                        // Four quarters, each as many cubics as its circle asks, in a list made as they come.
                        if !room.segments(4 * quarter_cubics(rx.max(ry)) as u64)? {
                            return Err(past());
                        }
                        room.put()?;
                        let path = Path::ellipse(Point::new(x, y), rx, ry).ok();
                        whole = path.is_some();
                        path
                    }
                    (Some(_), Some(_), Some(rx), Some(ry)) if rx >= 0.0 && ry >= 0.0 => None,
                    _ => {
                        whole = false;
                        None
                    }
                }
            }
            _ => {
                // A radius that cannot be read, or is below 0, is as if not said, as SVG has it, and named; `auto` is
                // not said.
                let corner = |name: &str, across: f64| match element.get(name).map(css::trim) {
                    None => Some(None),
                    Some(text) if text.eq_ignore_ascii_case("auto") => Some(None),
                    Some(text) => values::length(text, across).filter(|r| *r >= 0.0).map(Some),
                };
                let (rx, ry) = (corner("rx", self.viewport.0), corner("ry", self.viewport.1));
                let read = rx.is_some() && ry.is_some();
                let (rx, ry) = (rx.flatten(), ry.flatten());
                let sides = (get("x", true), get("y", false), get("width", true), get("height", false));
                match sides {
                    (Some(x), Some(y), Some(w), Some(h)) if w > 0.0 && h > 0.0 => {
                        let corners = (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                        let Some(path) = rectangle((x, y), (w, h), corners, &mut room)? else { return Err(past()) };
                        whole = path.is_some() && read;
                        path
                    }
                    (Some(_), Some(_), Some(w), Some(h)) if w >= 0.0 && h >= 0.0 => None,
                    _ => {
                        whole = false;
                        None
                    }
                }
            }
        };
        self.segments = room.spare;
        if !whole {
            book.leave_out(Said::of("part of a ", element.name, " whose numbers cannot be read"), true)?;
        }
        Ok(path.filter(|path| !path.contours().is_empty()))
    }
}

/// A rectangle, its corners rounded by quarters of an ellipse where both radii are above 0; its segments counted and
/// charged in `room`, and `None` where they are more than are to spare.
fn rectangle(
    (x, y): (f64, f64),
    (w, h): (f64, f64),
    (rx, ry): (f64, f64),
    room: &mut Room<'_>,
) -> Result<Option<Option<Path>>, ReadError> {
    let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
    if rx <= 0.0 || ry <= 0.0 {
        // Its three sides after the first corner, in a list as long as they, and the one contour.
        if !room.segments(3)? {
            return Ok(None);
        }
        room.put()?;
        return Ok(Some(Path::rectangle(x, y, w, h).ok()));
    }
    let (right, bottom) = (x + w, y + h);
    let mut path = Path::build().move_to(x + rx, y);
    room.put()?;
    let mut at = Point::new(x + rx, y);
    let mut step =
        |path: PathBuilder, to: Point, arc: bool, room: &mut Room<'_>| -> Result<Option<PathBuilder>, ReadError> {
            let made = if arc { arc_segments((rx, ry), at, to) } else { 1 };
            if !room.segments(made)? {
                return Ok(None);
            }
            at = to;
            Ok(Some(if arc { path.arc_to((rx, ry), 0.0, false, true, (to.x, to.y)) } else { path.line_to(to.x, to.y) }))
        };
    // Where a radius is half the side there is no straight part between two corners.
    let sides = [
        (rx < w / 2.0, Point::new(right - rx, y), Point::new(right, y + ry)),
        (ry < h / 2.0, Point::new(right, bottom - ry), Point::new(right - rx, bottom)),
        (rx < w / 2.0, Point::new(x + rx, bottom), Point::new(x, bottom - ry)),
        (ry < h / 2.0, Point::new(x, y + ry), Point::new(x + rx, y)),
    ];
    for (straight, side, corner) in sides {
        if straight {
            let Some(next) = step(path, side, false, room)? else { return Ok(None) };
            path = next;
        }
        let Some(next) = step(path, corner, true, room)? else { return Ok(None) };
        path = next;
    }
    room.put()?;
    room.put()?;
    Ok(Some(path.close().finish().ok()))
}

/// Items looked at to tell whether what symbols draw is within their boxes, each counted against the most there may be.
struct Looked<'w> {
    work: &'w mut Work,
    most: u64,
}

/// Whether everything `items` draw, taken through `to`, is within the box from `least` to `most`, as far as the boxes of
/// their paths say: `boxes`, in the order the paths were drawn, each found once. Each item is looked at once here, and
/// counted, so a symbol within symbols is looked at once for each.
fn within(
    items: &[Item],
    to: &Affine,
    boxes: &mut std::slice::Iter<'_, Boxed>,
    (least, most): (Point, Point),
    looked: &mut Looked<'_>,
) -> Result<bool, ReadError> {
    for item in items {
        if looked.work.looked == looked.most {
            return Err(ReadError::past("items looked at to cut symbols to their boxes", looked.most));
        }
        looked.work.looked += 1;
        let inside = match item {
            Item::Group(group) => within(&group.items, &group.transform.then(*to), boxes, (least, most), looked)?,
            Item::Shape(shape) | Item::Gradient { shape, .. } => {
                let to = shape.transform.then(*to);
                // Every path drawn within a symbol has its box; one missing is taken as reaching past.
                let Some(boxed) = boxes.next() else { return Ok(false) };
                let Some([a, b]) = *boxed else { continue };
                // A millionth of the box is rounding.
                let spare = (most - least) * 1e-6;
                [(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y)].map(|corner| to.apply(corner)).iter().all(|&(x, y)| {
                    x >= least.x - spare.x && x <= most.x + spare.x && y >= least.y - spare.y && y <= most.y + spare.y
                })
            }
        };
        if !inside {
            return Ok(false);
        }
    }
    Ok(true)
}
