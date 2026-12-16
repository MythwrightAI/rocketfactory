//! SVG: a drawing of paths read from a file, or the picture it makes at its own size.
//!
//! **An allowlist, and nothing else.** What is read is groups, paths, SVG's basic shapes, `defs`, `symbol` and `use` of
//! what is in the same file, `style` rules by name, class and id, and the attributes and properties listed here.
//! Everything else never reaches the drawing, which has nowhere to put it: a script, a handler, a link, an address, a
//! picture, text, a foreign element. What is left out is named ([`Svg::left_out`]), told apart by whether the picture is
//! other for it. Nothing is fetched, whatever the file names.
//!
//! **Bounded.** A file is held to [`SvgLimits`]: its bytes, its nesting, its elements, its style rules and the segments
//! of its paths. A `use` of a `use` of a `use` doubles with each, so what is counted is the elements drawn, each time
//! they are drawn, and a `use` within itself comes to the limit of nesting.
//!
//! **Strict.** A file is UTF-8 and whole XML, or it is refused (`xml` says what of XML is never read). A value SVG does
//! not allow is as if it were not there where SVG says so, and path data is drawn as far as it can be read, and named.

mod style;
mod values;
mod xml;

use std::collections::HashMap;

use rocketfactory_colour::{Conversion, TransferFunction, WorkingSpace};
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{Format, Stack};
use rocketfactory_vector::{
    Affine, Drawing, FillError, Group, Item, Join, MOST_DEPTH, Paint, Path, Point, Shape, Stroke,
};

use crate::error::corrupt;
use crate::{Opened, ReadError, ReadOptions};
use style::{Colour, Own, PROPERTIES, Rules, Style, UNREAD};
use xml::{Event, Reader};

const SVG: &str = "SVG";
/// The names SVG's elements and its older links are in.
const SVG_NAMES: &str = "http://www.w3.org/2000/svg";
const LINK_NAMES: &str = "http://www.w3.org/1999/xlink";

/// What an SVG is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SvgLimits {
    /// Bytes of the file.
    pub bytes: u64,
    /// Elements within elements, those a `use` brings counted where it brings them.
    pub depth: u64,
    /// Elements kept, and elements drawn, each time they are.
    pub elements: u64,
    /// Segments of every path drawn together.
    pub segments: u64,
    /// Style rules, each for one selector.
    pub rules: u64,
    /// Bytes of attributes and style rules read while drawing, each time they are: a `use` reads again all that it draws.
    pub text: u64,
}

impl SvgLimits {
    /// 64 MiB of file, 64 deep, 262,144 elements, 4 million segments, 4,096 rules and 256 MiB of text read again.
    pub const DEFAULT: Self = Self {
        bytes: 64 << 20,
        depth: MOST_DEPTH,
        elements: 1 << 18,
        segments: 1 << 22,
        rules: 1 << 12,
        text: 256 << 20,
    };
}

/// Something a file held that the drawing does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// What it is, as a person says it.
    pub what: String,
    /// Whether the picture is, or may be, other without it: a gradient is drawn, and a script is not.
    pub drawn: bool,
    /// How many there were.
    pub count: u64,
}

/// What a file came to.
#[derive(Clone, Debug, PartialEq)]
pub struct Svg {
    /// The drawing.
    pub drawing: Drawing,
    /// What was left out of it, each kind once, in the order they were met.
    pub left_out: Vec<LeftOut>,
}

/// The drawing in `bytes`, its colours brought into `space`.
///
/// # Errors
///
/// [`ReadError::Truncated`] and [`ReadError::Corrupt`] where it is not UTF-8, not whole XML or not an SVG, and
/// [`ReadError::Refused`] past one of `limits`.
pub fn read(bytes: &[u8], space: WorkingSpace, limits: &SvgLimits) -> Result<Svg, ReadError> {
    if bytes.len() as u64 > limits.bytes {
        return Err(ReadError::past("bytes of file", limits.bytes));
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return corrupt(SVG, "its text is not UTF-8, the one way of writing it read here");
    };
    let mut file = File::parse(text.strip_prefix('\u{feff}').unwrap_or(text), limits)?;
    let drawing = file.drawing(space, limits)?;
    Ok(Svg { drawing, left_out: file.left_out })
}

/// The picture `bytes` makes at its own size, as a stack of one layer. The stack of [`picture_sized`].
///
/// # Errors
///
/// As [`picture_sized`].
pub fn picture(bytes: &[u8], options: &ReadOptions) -> Result<Stack, ReadError> {
    picture_sized(bytes, options).map(|opened| opened.stack)
}

/// The picture `bytes` makes at its own size, with its canvas: the drawing's size, each side rounded up, which it is
/// drawn on.
///
/// # Errors
///
/// As [`read`]; [`ReadError::LeftOut`] where the picture would be other than the file's for what is not read; and whatever
/// the stack refuses of a picture of that size.
pub fn picture_sized(bytes: &[u8], options: &ReadOptions) -> Result<Opened, ReadError> {
    let Svg { drawing, left_out } = read(bytes, options.space, &options.svg)?;
    if let Some(first) = left_out.into_iter().find(|one| one.drawn) {
        return Err(ReadError::LeftOut { format: SVG, what: first.what });
    }
    let (width, height) = (drawing.size.0.ceil(), drawing.size.1.ceil());
    // A cast of an f64 to u64 saturates.
    options.limits.pixels(width as u64, height as u64)?;
    // Every tile of it may be written, at eight bytes a pixel.
    let side = u64::from(options.tile.side());
    let tiles = (width as u64).div_ceil(side).checked_mul((height as u64).div_ceil(side));
    let asked = tiles.and_then(|tiles| tiles.checked_mul(side * side * 8));
    crate::error::within("bytes of tiles", asked, options.stack_bytes)?;
    if width > f64::from(i32::MAX) || height > f64::from(i32::MAX) {
        return Err(ReadError::past("pixels a side", i32::MAX as u64));
    }
    let canvas = Rect::new(0, 0, width as i32, height as i32);
    let mut stack = Stack::new(Format::F16, options.tile, options.space).with_limits(options.limits);
    let layer = stack.insert(0, "drawing")?;
    drawing.render(&mut stack, layer, canvas, &Affine::IDENTITY).map_err(|error| match error {
        FillError::Layer(why) => ReadError::Stack(why),
        FillError::PastLimit(why) => why.into(),
        other => ReadError::Drawing(other),
    })?;
    // Each side is within i32's, checked above.
    Ok(Opened { stack, width: width as u32, height: height as u32 })
}

/// The elements read. Any other is left out with all that is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Svg,
    /// `g`, and `a`, whose address is let go.
    Group,
    Defs,
    Symbol,
    Use,
    Path,
    Rect,
    Circle,
    Ellipse,
    Line,
    Polyline,
    Polygon,
    Style,
}

/// The kinds by their names.
const KINDS: &[(&str, Kind)] = &[
    ("svg", Kind::Svg),
    ("g", Kind::Group),
    ("a", Kind::Group),
    ("defs", Kind::Defs),
    ("symbol", Kind::Symbol),
    ("use", Kind::Use),
    ("path", Kind::Path),
    ("rect", Kind::Rect),
    ("circle", Kind::Circle),
    ("ellipse", Kind::Ellipse),
    ("line", Kind::Line),
    ("polyline", Kind::Polyline),
    ("polygon", Kind::Polygon),
    ("style", Kind::Style),
];

/// The attributes read beside the [`PROPERTIES`].
const ATTRIBUTES: &[&str] = &[
    "class",
    "cx",
    "cy",
    "d",
    "height",
    "href",
    "id",
    "points",
    "preserveAspectRatio",
    "r",
    "rx",
    "ry",
    "style",
    "transform",
    "viewBox",
    "width",
    "x",
    "x1",
    "x2",
    "y",
    "y1",
    "y2",
];

/// Elements that say something to a person and draw nothing.
const SAID: &[&str] = &["title", "desc", "metadata"];
/// Elements that do something, and draw nothing by themselves.
const ACTIVE: &[&str] = &["script", "handler", "listener"];

/// An element kept.
struct Element {
    kind: Kind,
    name: &'static str,
    attributes: Vec<(&'static str, String)>,
    children: Vec<u32>,
}

impl Element {
    fn get(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(known, _)| *known == name).map(|(_, value)| value.as_str())
    }
}

/// A file read: its elements, the outermost first, and its rules.
struct File {
    elements: Vec<Element>,
    ids: HashMap<String, u32>,
    rules: Rules,
    left_out: Vec<LeftOut>,
    /// Where in that each is, by what it is.
    named: HashMap<String, usize>,
}

/// The most kinds of things left out that are named one by one.
const MOST_KINDS: usize = 256;
/// The most prefixes for names that may hold at once.
const MOST_PREFIXES: usize = 64;

impl File {
    fn leave_out(&mut self, what: String, drawn: bool) {
        match self.named.get(&what) {
            Some(&at) => self.left_out[at].count += 1,
            // Past so many kinds no list says more, and what it draws has to be told all the same.
            None if self.left_out.len() == MOST_KINDS => self.left_out[MOST_KINDS - 1].drawn |= drawn,
            None => {
                self.named.insert(what.clone(), self.left_out.len());
                self.left_out.push(LeftOut { what, drawn, count: 1 });
            }
        }
    }

    fn parse(text: &str, limits: &SvgLimits) -> Result<Self, ReadError> {
        let mut file = Self {
            elements: Vec::new(),
            ids: HashMap::new(),
            rules: Rules::default(),
            left_out: Vec::new(),
            named: HashMap::new(),
        };
        let mut reader = Reader::new(text, limits.depth);
        // What each prefix stands for, with how deep it was said; and the elements open, those passed over not among them.
        let mut names: Vec<(usize, &str, String)> = Vec::new();
        let mut open: Vec<u32> = Vec::new();
        let mut sheets = String::new();
        loop {
            match reader.next()? {
                Event::Done => break,
                Event::End => {
                    names.retain(|(level, ..)| *level <= reader.level());
                    open.truncate(reader.level());
                }
                Event::Text(text) => {
                    if let Some(&at) = open.last()
                        && file.elements[at as usize].kind == Kind::Style
                    {
                        sheets += &text;
                        sheets.push('\n');
                    }
                }
                Event::Start { name, empty } => {
                    let level = reader.level() + usize::from(empty);
                    for attribute in &reader.attributes {
                        match attribute.name.split_once(':') {
                            Some(("xmlns", prefix)) => names.push((level, prefix, attribute.value.clone())),
                            None if attribute.name == "xmlns" => names.push((level, "", attribute.value.clone())),
                            _ => {}
                        }
                    }
                    // Each name is looked for among them, so they are few.
                    if names.len() > MOST_PREFIXES {
                        return Err(ReadError::past("prefixes for names", MOST_PREFIXES as u64));
                    }
                    let kept = file.element(&reader, name, &names, limits)?;
                    if file.elements.is_empty() {
                        return corrupt(SVG, "its outermost element is not an svg element of SVG's own names");
                    }
                    match kept {
                        Some(at) => {
                            if let Some(&parent) = open.last() {
                                file.elements[parent as usize].children.push(at);
                            }
                            if empty {
                                names.retain(|(level, ..)| *level <= reader.level());
                            } else {
                                open.push(at);
                            }
                        }
                        None => {
                            if !empty {
                                pass_over(&mut reader)?;
                            }
                            names.retain(|(level, ..)| *level <= reader.level());
                        }
                    }
                }
            }
        }
        let Some((rules, whole)) = style::sheet(&sheets, limits.rules as usize) else {
            return Err(ReadError::past("style rules", limits.rules));
        };
        file.rules = rules;
        if !whole {
            file.leave_out("a style rule of a kind not read here".to_owned(), true);
        }
        Ok(file)
    }

    /// Keeps the element just started, or names it as left out; `None` where it and all in it are passed over.
    fn element(
        &mut self,
        reader: &Reader<'_>,
        name: &str,
        names: &[(usize, &str, String)],
        limits: &SvgLimits,
    ) -> Result<Option<u32>, ReadError> {
        let of = |prefix: &str| names.iter().rev().find(|(_, p, _)| *p == prefix).map(|(.., of)| of.as_str());
        let (prefix, local) = name.split_once(':').unwrap_or(("", name));
        if of(prefix) != Some(SVG_NAMES) {
            // Another program's own notes: they draw nothing.
            return Ok(None);
        }
        let Some(&(known, kind)) = KINDS.iter().find(|(known, _)| *known == local) else {
            if ACTIVE.contains(&local) {
                self.leave_out(format!("a {local} element"), false);
            } else if !SAID.contains(&local) {
                self.leave_out(format!("a {} element", shown(local)), true);
            }
            return Ok(None);
        };
        if self.elements.is_empty() != (kind == Kind::Svg) {
            if kind == Kind::Svg {
                self.leave_out("an svg element within another".to_owned(), true);
            }
            return Ok(None);
        }
        if self.elements.len() as u64 >= limits.elements {
            return Err(ReadError::past("elements", limits.elements));
        }
        let at = self.elements.len() as u32;
        let mut attributes = Vec::new();
        for attribute in &reader.attributes {
            let local = match attribute.name.split_once(':') {
                None => attribute.name,
                Some((prefix, "href")) if of(prefix) == Some(LINK_NAMES) => "href",
                Some(_) => continue,
            };
            if let Some(known) = ATTRIBUTES.iter().chain(PROPERTIES).find(|known| **known == local) {
                // The newer link is the one meant where a file has both.
                let older = attribute.name != local;
                if older && reader.attributes.iter().any(|other| other.name == "href") {
                    continue;
                }
                attributes.push((*known, attribute.value.clone()));
            } else if let Some(&(unread, says_nothing)) = UNREAD.iter().find(|(unread, _)| *unread == local) {
                if attribute.value.trim() != says_nothing {
                    self.leave_out(format!("the property {unread}"), true);
                }
            } else if local.len() > 2 && local.get(..2).is_some_and(|on| on.eq_ignore_ascii_case("on")) {
                self.leave_out("a handler of events".to_owned(), false);
            }
        }
        let element = Element { kind, name: known, attributes, children: Vec::new() };
        if let Some(id) = element.get("id") {
            // The first of several is the one meant.
            self.ids.entry(id.to_owned()).or_insert(at);
        }
        if local == "a" && element.get("href").is_some() {
            self.leave_out("the address of a link".to_owned(), false);
        }
        self.elements.push(element);
        Ok(Some(at))
    }

    fn drawing(&mut self, space: WorkingSpace, limits: &SvgLimits) -> Result<Drawing, ReadError> {
        let root = &self.elements[0];
        let view = root.get("viewBox").and_then(style::view_box);
        let side = |name: &str, of: Option<f64>| {
            let given = root.get(name).and_then(|text| values::length(text, of.unwrap_or(100.0)));
            given.filter(|size| *size > 0.0)
        };
        let (width, height) = (side("width", view.map(|v| v[2])), side("height", view.map(|v| v[3])));
        // Of one side alone the other follows by the box's shape; of none the box is the size.
        let size = match (width, height, view) {
            (Some(w), Some(h), _) => (w, h),
            (Some(w), None, Some([.., vw, vh])) => (w, w * vh / vw),
            (None, Some(h), Some([.., vw, vh])) => (h * vw / vh, h),
            (None, None, Some([.., vw, vh])) => (vw, vh),
            // What a browser gives one that says nothing.
            (w, h, None) => (w.unwrap_or(300.0), h.unwrap_or(150.0)),
        };
        if !(size.0.is_finite() && size.1.is_finite()) {
            return corrupt(SVG, "its width or height is not finite");
        }
        let place = view.map_or(Affine::IDENTITY, |view| {
            into_box(view, (0.0, 0.0), size, self.elements[0].get("preserveAspectRatio").unwrap_or(""))
        });
        let viewport = view.map_or(size, |v| (v[2], v[3]));
        let mut draw = Draw {
            colours: WorkingSpace::LinearSrgb.conversion_to(space),
            viewport,
            elements: limits.elements,
            segments: limits.segments,
            text: limits.text,
            limits,
        };
        let (style, own) = draw.styled(self, 0, &Style::INITIAL)?;
        let items = if own.shown { draw.children(self, 0, &style, 1)? } else { Vec::new() };
        // The box's own transform and opacity are a group's, where they say anything.
        if !finite(&place) {
            return corrupt(SVG, "its view box brought to its size comes to more than a number holds");
        }
        let items = if place == Affine::IDENTITY && own.opacity >= 1.0 {
            items
        } else {
            vec![Item::Group(Group { transform: place, opacity: own.opacity, items })]
        };
        Ok(Drawing { size, items })
    }
}

/// A name from the file as it may be shown to a person: its plain characters, a few of them.
fn shown(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).take(40).collect()
}

/// Passes over all in the element just started, to its end.
fn pass_over(reader: &mut Reader<'_>) -> Result<(), ReadError> {
    let until = reader.level() - 1;
    while reader.level() > until {
        if reader.next()? == Event::Done {
            break;
        }
    }
    Ok(())
}

/// Whether every number of `transform` is a number: what an item's own transform has to be, to be drawn or written.
fn finite(transform: &Affine) -> bool {
    let Affine { xx, xy, yx, yy, x0, y0 } = *transform;
    [xx, xy, yx, yy, x0, y0].iter().all(|v| v.is_finite())
}

/// What brings the box `view` into the box of `size` at `at`, as `preserveAspectRatio` says.
fn into_box([x, y, w, h]: [f64; 4], at: (f64, f64), size: (f64, f64), ratio: &str) -> Affine {
    let (mut sx, mut sy) = (size.0 / w, size.1 / h);
    let (mut dx, mut dy) = (0.0, 0.0);
    if let Some((across, down, slice)) = style::fit(ratio) {
        let by = if slice { sx.max(sy) } else { sx.min(sy) };
        (sx, sy) = (by, by);
        (dx, dy) = ((size.0 - w * by) * across, (size.1 - h * by) * down);
    }
    Affine { xx: sx, yy: sy, x0: at.0 + dx - x * sx, y0: at.1 + dy - y * sy, ..Affine::IDENTITY }
}

/// Draws elements as items, counting what it draws.
struct Draw<'a> {
    colours: Conversion,
    /// What a percentage is of.
    viewport: (f64, f64),
    /// How many elements and segments may still be drawn.
    elements: u64,
    segments: u64,
    /// How many bytes of text may still be read.
    text: u64,
    limits: &'a SvgLimits,
}

impl Draw<'_> {
    /// How element `at` is painted, within one painted as `parent`: its attributes, under the file's rules, under its
    /// own style.
    fn styled(&mut self, file: &mut File, at: u32, parent: &Style) -> Result<(Style, Own), ReadError> {
        let mut style = parent.clone();
        let mut own = Own { opacity: 1.0, shown: true };
        let mut left_out = Vec::new();
        let element = &file.elements[at as usize];
        // All its attributes are read for it, here or after; and each rule near it, at the cost of its text and its class's.
        let (id, class) = (element.get("id"), element.get("class"));
        self.read(element.attributes.iter().map(|(_, value)| value.len() as u64 + 16).sum())?;
        let near = file.rules.near(element.name, id, class);
        let each = class.map_or(0, str::len) as u64 + 16;
        self.read(near.iter().map(|rule| rule.block.len() as u64 + each).fold(0, u64::saturating_add))?;
        let across = ((self.viewport.0 * self.viewport.0 + self.viewport.1 * self.viewport.1) / 2.0).sqrt();
        let mut set = |name: &str, value: &str| {
            left_out.extend(style::set(&mut style, &mut own, parent, (name, value), across));
        };
        for (name, value) in element.attributes.iter().filter(|(name, _)| PROPERTIES.contains(name)) {
            set(name, value);
        }
        let rules = near.into_iter().filter(|rule| rule.is_for(element.name, id, class)).map(|rule| &*rule.block);
        let blocks: Vec<&str> = rules.chain(element.get("style")).collect();
        // What is said to be important holds over what is not, wherever each is said.
        for important in [false, true] {
            let said = blocks.iter().flat_map(|block| style::declarations(block)).filter(|(.., i)| *i == important);
            said.for_each(|(name, value, _)| set(name, value));
        }
        left_out.into_iter().for_each(|what| file.leave_out(what, true));
        Ok((style, own))
    }

    /// Counts `bytes` of text about to be read.
    fn read(&mut self, bytes: u64) -> Result<(), ReadError> {
        self.text = self.text.checked_sub(bytes).ok_or(ReadError::past("bytes of text read", self.limits.text))?;
        Ok(())
    }

    fn children(&mut self, file: &mut File, at: u32, style: &Style, depth: u64) -> Result<Vec<Item>, ReadError> {
        let mut items = Vec::new();
        for i in 0..file.elements[at as usize].children.len() {
            let child = file.elements[at as usize].children[i];
            items.extend(self.element(file, child, style, depth)?);
        }
        Ok(items)
    }

    /// What element `at` draws, `depth` elements down, if anything.
    fn element(&mut self, file: &mut File, at: u32, parent: &Style, depth: u64) -> Result<Option<Item>, ReadError> {
        if depth > self.limits.depth {
            return Err(ReadError::past("levels of elements", self.limits.depth));
        }
        self.elements = match self.elements.checked_sub(1) {
            Some(left) => left,
            None => return Err(ReadError::past("elements drawn", self.limits.elements)),
        };
        let kind = file.elements[at as usize].kind;
        if matches!(kind, Kind::Svg | Kind::Defs | Kind::Symbol | Kind::Style) {
            return Ok(None);
        }
        let (style, own) = self.styled(file, at, parent)?;
        if !own.shown {
            return Ok(None);
        }
        let transform = match file.elements[at as usize].get("transform").map(values::transform) {
            None => Affine::IDENTITY,
            Some(Some(transform)) => transform,
            Some(None) => {
                file.leave_out("a transform that cannot be read, and what it is of".to_owned(), true);
                return Ok(None);
            }
        };
        let opacity = own.opacity;
        match kind {
            Kind::Group => {
                let items = self.children(file, at, &style, depth + 1)?;
                Ok(Some(Item::Group(Group { transform, opacity, items })))
            }
            Kind::Use => {
                let Some((moved, items)) = self.used(file, at, &style, depth)? else { return Ok(None) };
                // A box brought to its place may come to more than a number holds, as a transform may.
                let transform = moved.then(transform);
                if !finite(&transform) {
                    file.leave_out("a transform that cannot be read, and what it is of".to_owned(), true);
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
                Ok(self.shape(file, at)?.map(|path| {
                    let fill = self.colour(style.fill, style.fill_opacity, &style);
                    let stroke = self.colour(style.stroke, style.stroke_opacity, &style).filter(|_| style.width > 0.0);
                    let join = if let Join::Miter { .. } = style.join {
                        Join::Miter { limit: style.miter }
                    } else {
                        style.join
                    };
                    let pen = || Stroke {
                        width: style.width,
                        join,
                        cap: style.cap,
                        dashes: style.dashes.clone(),
                        dash_offset: style.dash_offset,
                    };
                    Item::Shape(Shape {
                        path,
                        transform,
                        opacity,
                        fill: fill.filter(|_| style.visible).map(|colour| Paint { rule: style.rule, colour }),
                        stroke: stroke.filter(|_| style.visible).map(|colour| (pen(), colour)),
                    })
                }))
            }
        }
    }

    /// What a `use` draws, and where it puts it.
    fn used(
        &mut self,
        file: &mut File,
        at: u32,
        style: &Style,
        depth: u64,
    ) -> Result<Option<(Affine, Vec<Item>)>, ReadError> {
        let element = &file.elements[at as usize];
        let Some(href) = element.get("href") else { return Ok(None) };
        let Some(id) = href.trim().strip_prefix('#') else {
            file.leave_out("a use of something in another file".to_owned(), true);
            return Ok(None);
        };
        let Some(&target) = file.ids.get(id) else {
            file.leave_out("a use of something that is not in the file".to_owned(), true);
            return Ok(None);
        };
        let (x, y) = (self.number(element, "x", true), self.number(element, "y", false));
        let place = Affine::translate(x.unwrap_or(0.0), y.unwrap_or(0.0));
        let symbol = &file.elements[target as usize];
        if symbol.kind != Kind::Symbol {
            return Ok(Some((place, self.element(file, target, style, depth + 1)?.into_iter().collect())));
        }
        let size = |name: &str, across: bool| self.number(element, name, across).filter(|v| *v >= 0.0);
        let view = symbol.get("viewBox").and_then(style::view_box);
        let fitted = view.map_or(place, |view| {
            let size =
                (size("width", true).unwrap_or(self.viewport.0), size("height", false).unwrap_or(self.viewport.1));
            into_box(view, (x.unwrap_or(0.0), y.unwrap_or(0.0)), size, symbol.get("preserveAspectRatio").unwrap_or(""))
        });
        let (style, own) = self.styled(file, target, style)?;
        if !own.shown {
            return Ok(None);
        }
        let items = self.children(file, target, &style, depth + 1)?;
        // A symbol is cut to its box, which is not done here: what stays within it is the same either way.
        if view.is_some_and(|[x, y, w, h]| {
            let (least, most) = (Point::new(x, y), Point::new(x + w, y + h));
            !within(&items, &Affine::IDENTITY, least, most)
        }) {
            file.leave_out("the cutting of a symbol to its box".to_owned(), true);
        }
        Ok(Some((fitted, items)))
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

    /// The path of a shape's element, if it draws one.
    fn shape(&mut self, file: &mut File, at: u32) -> Result<Option<Path>, ReadError> {
        let element = &file.elements[at as usize];
        let get = |name: &str, across: bool| match element.get(name) {
            None => Some(0.0),
            Some(_) => self.number(element, name, across),
        };
        let diagonal = ((self.viewport.0 * self.viewport.0 + self.viewport.1 * self.viewport.1) / 2.0).sqrt();
        let mut whole = true;
        let mut spare = self.segments;
        // A shape is at most nine segments.
        let mut made = 9;
        let path = match element.kind {
            Kind::Path | Kind::Polyline | Kind::Polygon => {
                let text = element.get(if element.kind == Kind::Path { "d" } else { "points" }).unwrap_or("");
                let read = if element.kind == Kind::Path {
                    values::data(text, &mut spare)
                } else {
                    values::points(text, element.kind == Kind::Polygon, &mut spare)
                };
                let Some((path, all)) = read else { return Err(ReadError::past("segments", self.limits.segments)) };
                whole = all;
                made = 0;
                Some(path)
            }
            Kind::Line => {
                let ends = (get("x1", true), get("y1", false), get("x2", true), get("y2", false));
                let line = if let (Some(x1), Some(y1), Some(x2), Some(y2)) = ends {
                    Path::build().move_to(x1, y1).line_to(x2, y2).finish().ok()
                } else {
                    None
                };
                whole = line.is_some();
                line
            }
            Kind::Circle | Kind::Ellipse => {
                let radius = |name: &str, across: f64| element.get(name).map(|text| values::length(text, across));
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
                let corner = |name: &str, across: f64| element.get(name).and_then(|text| values::length(text, across));
                let (rx, ry) = (corner("rx", self.viewport.0), corner("ry", self.viewport.1));
                let sides = (get("x", true), get("y", false), get("width", true), get("height", false));
                match sides {
                    (Some(x), Some(y), Some(w), Some(h)) if w > 0.0 && h > 0.0 => {
                        let path = rectangle((x, y), (w, h), rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                        whole = path.is_some();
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
        let name = element.name;
        match spare.checked_sub(if path.is_some() { made } else { 0 }) {
            Some(left) => self.segments = left,
            None => return Err(ReadError::past("segments", self.limits.segments)),
        }
        if !whole {
            file.leave_out(format!("part of a {name} whose numbers cannot be read"), true);
        }
        Ok(path.filter(|path| !path.contours().is_empty()))
    }
}

/// A rectangle, its corners rounded by quarters of an ellipse where both radii are above 0.
fn rectangle((x, y): (f64, f64), (w, h): (f64, f64), rx: f64, ry: f64) -> Option<Path> {
    let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
    if rx <= 0.0 || ry <= 0.0 {
        return Path::rectangle(x, y, w, h).ok();
    }
    let (right, bottom) = (x + w, y + h);
    let corner = |path: rocketfactory_vector::PathBuilder, to| path.arc_to((rx, ry), 0.0, false, true, to);
    let mut path = Path::build().move_to(x + rx, y);
    // Where a radius is half the side there is no straight part between two corners.
    if rx < w / 2.0 {
        path = path.line_to(right - rx, y);
    }
    path = corner(path, (right, y + ry));
    if ry < h / 2.0 {
        path = path.line_to(right, bottom - ry);
    }
    path = corner(path, (right - rx, bottom));
    if rx < w / 2.0 {
        path = path.line_to(x + rx, bottom);
    }
    path = corner(path, (x, bottom - ry));
    if ry < h / 2.0 {
        path = path.line_to(x, y + ry);
    }
    corner(path, (x + rx, y)).close().finish().ok()
}

/// Whether everything `items` draw is within a box, as far as the boxes of their paths and strokes say.
fn within(items: &[Item], to: &Affine, least: Point, most: Point) -> bool {
    items.iter().all(|item| match item {
        Item::Group(group) => within(&group.items, &group.transform.then(*to), least, most),
        Item::Shape(shape) => {
            let to = shape.transform.then(*to);
            let Some(bounds) = shape.path.bounds() else { return true };
            let half = shape.stroke.as_ref().map_or(0.0, |(stroke, _)| stroke.width / 2.0);
            let (a, b) = (bounds.least - Point::new(half, half), bounds.most + Point::new(half, half));
            // A millionth of the box is rounding.
            let spare = (most - least) * 1e-6;
            [(a.x, a.y), (b.x, a.y), (b.x, b.y), (a.x, b.y)].map(|corner| to.apply(corner)).iter().all(|&(x, y)| {
                x >= least.x - spare.x && x <= most.x + spare.x && y >= least.y - spare.y && y <= most.y + spare.y
            })
        }
    })
}
