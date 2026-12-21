//! SVG: a drawing of paths read from a file, or the picture it makes at its own size.
//!
//! **An allowlist, and nothing else.** What is read is groups, paths, SVG's basic shapes, `defs`, `symbol` and `use` of
//! what is in the same file, `style` rules by name, class and id, and the attributes and properties listed here.
//! Everything else never reaches the drawing, which has nowhere to put it: a script, a handler, a link, an address, a
//! picture, text, a foreign element, a style sheet in another file or where none is read. Attributes, properties and values are held so too: one not read is named unless it
//! is known to draw nothing (a font's, a renderer's hint), and so is a value that cannot be read, which this reader cannot
//! tell from one CSS allows and it does not read. What is left out is named ([`Svg::left_out`]), told apart by whether the
//! picture is other for it. Nothing is fetched, whatever the file names.
//!
//! **Bounded.** A file is held to [`SvgLimits`]: its bytes, its nesting, its elements, its style rules and the segments
//! of its paths. A `use` of a `use` of a `use` doubles with each, so what is counted is the elements drawn, each time
//! they are drawn, and a `use` within itself comes to the limit of nesting. Every group the drawing has is counted where
//! it is made, a use's, a symbol's opacity and the outermost box's among them, so a drawing read is one a renderer and a
//! writer take. What telling a rule is for an element compares is charged as read (its selector and the element's
//! classes), and each item looked at to tell whether a symbol stays in its box is counted.
//!
//! **Kept, and charged first.** Every block the reader makes from the file is charged before it is made, through the
//! readers' one helper ([`Kept`]), with what the allocator may round it up to, and an empty one too: each text and value
//! read, each element and its lists, each id, the style sheets' text, rules and index, each name of what is left out,
//! and the drawing: its items, each copy of a list of dashes, and each path's lists as its builder grows them, an arc
//! counted at the most it may be drawn in. A list's room is charged as it grows, the whole of each new room, so what is
//! let go of on the way is counted too. All of it is held to [`SvgLimits::kept`].
//!
//! **Strict.** A file is UTF-8 and whole XML, or it is refused (`xml` says what of XML is never read). A value SVG does
//! not allow is as if it were not there where SVG says so, and path data is drawn as far as it can be read, and named.

mod css;
mod draw;
mod sheet;
mod style;
#[cfg(test)]
mod tests;
mod values;
mod xml;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::Rect;
use rocketfactory_raster::{Format, Stack};
use rocketfactory_vector::{Affine, Drawing, FillError, Group, Item, MOST_DEPTH};

use crate::error::corrupt;
use crate::kept::Kept;
use crate::{Opened, ReadError, ReadOptions};
use draw::{Draw, Work};
use sheet::Rules;
use style::Style;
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
    /// Elements within elements in the file; and groups within groups in the drawing, those a `use`, a symbol's opacity
    /// and the outermost box make counted where they make them, never more than a renderer takes ([`MOST_DEPTH`]).
    pub depth: u64,
    /// Elements kept, and elements drawn, each time they are.
    pub elements: u64,
    /// Segments of every path drawn together.
    pub segments: u64,
    /// Style rules, each for one selector.
    pub rules: u64,
    /// Bytes of attributes and style rules read while drawing, each time they are, and of the style blocks looked through
    /// while reading: a `use` reads again all that it draws.
    pub text: u64,
    /// Bytes of all the reader keeps as it reads and draws, each block charged before it is made, with its rounding.
    pub kept: u64,
    /// Items looked at to tell whether what symbols draw is within their boxes: each item once for each symbol it is in.
    pub looked: u64,
}

impl SvgLimits {
    /// 64 MiB of file, 64 deep, 262,144 elements, 4 million segments, 4,096 rules, 256 MiB of text read again, 1 GiB
    /// kept and 16 million items looked at.
    pub const DEFAULT: Self = Self {
        bytes: 64 << 20,
        depth: MOST_DEPTH,
        elements: 1 << 18,
        segments: 1 << 22,
        rules: 1 << 12,
        text: 256 << 20,
        kept: 1 << 30,
        looked: 1 << 24,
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
    read_kept(bytes, space, limits).map(|(svg, ..)| svg)
}

/// The same, with the bytes charged as kept and the work counted.
fn read_kept(bytes: &[u8], space: WorkingSpace, limits: &SvgLimits) -> Result<(Svg, u64, Work), ReadError> {
    if bytes.len() as u64 > limits.bytes {
        return Err(ReadError::past("bytes of file", limits.bytes));
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return corrupt(SVG, "its text is not UTF-8, the one way of writing it read here");
    };
    let mut file = File::parse(text.strip_prefix('\u{feff}').unwrap_or(text), limits)?;
    let (drawing, work) = file.drawing(space, limits)?;
    let kept = file.book.kept.kept();
    Ok((Svg { drawing, left_out: file.book.left_out }, kept, work))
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
/// drawn on as it is, unscaled.
///
/// # Errors
///
/// As [`read`]; [`ReadError::LeftOut`] where the picture would be other than the file's for what is not read; and whatever
/// the stack refuses of a picture of that size.
pub fn picture_sized(bytes: &[u8], options: &ReadOptions) -> Result<Opened, ReadError> {
    let svg = read(bytes, options.space, &options.svg)?;
    let (width, height) = (svg.drawing.size.0.ceil(), svg.drawing.size.1.ceil());
    let stack = laid(&svg, options, (width, height), &Affine::IDENTITY)?;
    // Each side is within i32's, checked as it was laid.
    Ok(Opened { stack, width: width as u32, height: height as u32 })
}

/// The picture `svg` makes on a canvas `width` by `height` pixels, its drawing brought there by `to`: a picture of a file
/// at another size than its own. It is held to all that [`picture`] is, on the size it is drawn at.
///
/// # Errors
///
/// [`ReadError::LeftOut`] where the picture would be other than the file's for what is not read; and whatever the stack
/// refuses of a picture of that size.
pub fn picture_of(svg: &Svg, options: &ReadOptions, width: u32, height: u32, to: &Affine) -> Result<Stack, ReadError> {
    laid(svg, options, (f64::from(width), f64::from(height)), to)
}

/// The one way a picture is made, for [`picture_sized`] and [`picture_of`] alike: what is left out that draws refuses
/// it, the canvas is held to the stack's limits, and the drawing is laid through `to`.
fn laid(svg: &Svg, options: &ReadOptions, (width, height): (f64, f64), to: &Affine) -> Result<Stack, ReadError> {
    if let Some(first) = svg.left_out.iter().find(|one| one.drawn) {
        return Err(ReadError::LeftOut { format: SVG, what: crate::error::copied(&first.what)? });
    }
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
    svg.drawing.render(&mut stack, layer, canvas, to).map_err(|error| match error {
        FillError::Layer(why) => ReadError::Stack(why),
        FillError::PastLimit(why) => why.into(),
        other => ReadError::Drawing(other),
    })?;
    Ok(stack)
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
    Linear,
    Radial,
    Stop,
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
    ("linearGradient", Kind::Linear),
    ("radialGradient", Kind::Radial),
    ("stop", Kind::Stop),
];

/// The attributes read beside the [`PROPERTIES`].
const ATTRIBUTES: &[&str] = &[
    "fx",
    "fy",
    "fr",
    "gradientUnits",
    "gradientTransform",
    "spreadMethod",
    "offset",
    "class",
    "cx",
    "cy",
    "d",
    "height",
    "href",
    "id",
    "media",
    "pathLength",
    "points",
    "preserveAspectRatio",
    "r",
    "rx",
    "ry",
    "style",
    "transform",
    "type",
    "viewBox",
    "width",
    "x",
    "x1",
    "x2",
    "y",
    "y1",
    "y2",
];

/// Attributes that are no property and draw nothing: what a file says of itself, of its names and of links, and what a
/// person or a program that reads aloud is told. Any other an element read here has, and this reader does not, is named.
const SAY_NOTHING: &[&str] = &[
    "baseProfile",
    "contentScriptType",
    "contentStyleType",
    "download",
    "externalResourcesRequired",
    "focusable",
    "hreflang",
    "lang",
    "ping",
    "referrerpolicy",
    "rel",
    "role",
    "tabindex",
    "target",
    "title",
    "version",
    "xmlns",
    "zoomAndPan",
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
    /// The names of attributes it has that are not read and may draw, as they may be shown.
    unread: Vec<String>,
    children: Vec<u32>,
}

impl Element {
    fn get(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(known, _)| *known == name).map(|(_, value)| value.as_str())
    }
}

/// What is left out, as a person reads it: the reader's own words about a name from the file, which is shown by its plain
/// characters, 40 of them at most. Nothing is made of it until it is kept, the first time it is said.
#[derive(Clone, Copy, Debug)]
pub(super) struct Said<'a> {
    before: &'static str,
    name: &'a str,
    after: &'static str,
}

impl<'a> Said<'a> {
    pub(super) const fn plain(words: &'static str) -> Self {
        Self { before: words, name: "", after: "" }
    }

    pub(super) const fn of(before: &'static str, name: &'a str, after: &'static str) -> Self {
        Self { before, name, after }
    }

    fn chars(self) -> impl Iterator<Item = char> + 'a {
        self.before.chars().chain(shown(self.name)).chain(self.after.chars())
    }
}

/// A name from the file as it may be shown to a person: its plain characters, a few of them, each a byte.
fn shown(name: &str) -> impl Iterator<Item = char> + '_ {
    name.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).take(40)
}

/// A name from the file as it is kept, charged first.
fn shown_kept(name: &str, kept: &mut Kept) -> Result<String, ReadError> {
    let len = shown(name).count();
    kept.block(len)?;
    let mut text = crate::error::text(len)?;
    text.extend(shown(name));
    Ok(text)
}

/// What a read has left out, each kind once, and what it keeps, charged.
struct Book {
    left_out: Vec<LeftOut>,
    /// The places in `left_out` in the order of what each says, to find one again by it.
    order: Vec<u16>,
    kept: Kept,
}

impl Book {
    /// Names what is left out, or counts it again where it was named; past so many kinds no list says more, and what
    /// it draws has to be told all the same.
    fn leave_out(&mut self, said: Said<'_>, drawn: bool) -> Result<(), ReadError> {
        // The words, put together once on the stack, so that finding them again compares bytes.
        let mut words = [0u8; 256];
        let mut len = 0;
        for c in said.chars() {
            if len + c.len_utf8() > words.len() {
                break;
            }
            len += c.encode_utf8(&mut words[len..]).len();
        }
        let said = std::str::from_utf8(&words[..len]).unwrap_or("");
        let at = self.order.partition_point(|&at| self.left_out[at as usize].what.as_str() < said);
        if let Some(&known) = self.order.get(at)
            && self.left_out[known as usize].what == said
        {
            self.left_out[known as usize].count += 1;
            return Ok(());
        }
        if self.left_out.len() == MOST_KINDS {
            self.left_out[MOST_KINDS - 1].drawn |= drawn;
            return Ok(());
        }
        self.kept.block(len)?;
        let mut what = crate::error::text(len)?;
        what.push_str(said);
        self.kept.room(&mut self.left_out, 1)?;
        self.kept.room(&mut self.order, 1)?;
        self.order.insert(at, self.left_out.len() as u16);
        self.left_out.push(LeftOut { what, drawn, count: 1 });
        Ok(())
    }
}

/// A file read: its elements, the outermost first, their ids, its rules, and what is left out and kept.
struct File {
    elements: Vec<Element>,
    /// Each id and the element of it, in the order of the ids and then of the elements.
    ids: Vec<(String, u32)>,
    rules: Rules,
    book: Book,
    /// How many bytes of text may still be read, of [`SvgLimits::text`].
    text: u64,
}

/// The most kinds of things left out that are named one by one.
const MOST_KINDS: usize = 256;
/// The most prefixes for names that may hold at once.
const MOST_PREFIXES: usize = 64;

impl File {
    fn parse(text: &str, limits: &SvgLimits) -> Result<Self, ReadError> {
        let book =
            Book { left_out: Vec::new(), order: Vec::new(), kept: Kept::new(limits.kept, "bytes of what is kept") };
        let mut file = Self { elements: Vec::new(), ids: Vec::new(), rules: Rules::default(), book, text: limits.text };
        let mut reader = Reader::new(text, limits.depth);
        // What each prefix stands for, with how deep it was said; and the elements open, those passed over not among them.
        let mut names: Vec<(usize, &str, String)> = Vec::new();
        let mut open: Vec<u32> = Vec::new();
        // The text of the style sheet open, read by itself as it ends, so that nothing left open in it runs on.
        let mut sheet = String::new();
        let (mut whole, mut closed) = (true, true);
        loop {
            match reader.next(&mut file.book.kept)? {
                Event::Done => break,
                Event::End => {
                    if open.last().is_some_and(|&at| file.elements[at as usize].kind == Kind::Style) {
                        let (read, ended) = file.rules.add(&sheet, limits, &mut file.text, &mut file.book.kept)?;
                        whole &= read;
                        closed &= ended;
                        sheet.clear();
                    }
                    names.retain(|(level, ..)| *level <= reader.level());
                    open.truncate(reader.level());
                }
                Event::Text(text) => {
                    if let Some(&at) = open.last()
                        && file.elements[at as usize].kind == Kind::Style
                    {
                        file.book.kept.text_room(&mut sheet, text.len())?;
                        sheet += &text;
                    }
                }
                Event::Start { name, empty } => {
                    let level = reader.level() + usize::from(empty);
                    for attribute in &reader.attributes {
                        let prefix = match attribute.name.split_once(':') {
                            Some(("xmlns", prefix)) => prefix,
                            None if attribute.name == "xmlns" => "",
                            _ => continue,
                        };
                        file.book.kept.room(&mut names, 1)?;
                        file.book.kept.block(attribute.value.len())?;
                        names.push((level, prefix, crate::error::copied(&attribute.value)?));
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
                                let children = &mut file.elements[parent as usize].children;
                                file.book.kept.room(children, 1)?;
                                children.push(at);
                            }
                            if empty {
                                names.retain(|(level, ..)| *level <= reader.level());
                            } else {
                                file.book.kept.room(&mut open, 1)?;
                                open.push(at);
                            }
                        }
                        None => {
                            let (style, link) =
                                if empty { (false, false) } else { pass_over(&mut reader, &mut file.book.kept)? };
                            if style {
                                file.book.leave_out(Said::plain(STYLE_NOT_READ), true)?;
                            }
                            if link {
                                file.book.leave_out(Said::plain(LINK_NOT_READ), true)?;
                            }
                            names.retain(|(level, ..)| *level <= reader.level());
                        }
                    }
                }
            }
        }
        file.rules.finish(&mut file.book.kept)?;
        if !whole {
            file.book.leave_out(Said::plain(RULE_NOT_READ), true)?;
        }
        if !closed {
            file.book.leave_out(Said::plain(SHEET_LEFT_OPEN), true)?;
        }
        // A style sheet another file holds is never fetched.
        if reader.sheets_elsewhere {
            file.book.leave_out(Said::plain("a style sheet in another file"), true)?;
        }
        // The first element of an id is the one meant.
        file.ids.sort_unstable();
        Ok(file)
    }

    /// The element of id `id`, the first of several.
    fn id(&self, id: &str) -> Option<u32> {
        let at = self.ids.partition_point(|(known, _)| known.as_str() < id);
        self.ids.get(at).filter(|(known, _)| known == id).map(|&(_, element)| element)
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
            // Another program's own notes: they draw nothing, but for a style sheet, which a reader of the file may read.
            if local == "style" {
                self.book.leave_out(Said::plain(STYLE_NOT_READ), true)?;
            }
            if local == "link" {
                self.book.leave_out(Said::plain(LINK_NOT_READ), true)?;
            }
            return Ok(None);
        }
        let Some(&(known, kind)) = KINDS.iter().find(|(known, _)| *known == local) else {
            if ACTIVE.contains(&local) {
                self.book.leave_out(Said::of("a ", local, " element"), false)?;
            } else if !SAID.contains(&local) {
                self.book.leave_out(Said::of("a ", local, " element"), true)?;
            }
            return Ok(None);
        };
        if self.elements.is_empty() != (kind == Kind::Svg) {
            if kind == Kind::Svg {
                self.book.leave_out(Said::plain("an svg element within another"), true)?;
            }
            return Ok(None);
        }
        if self.elements.len() as u64 >= limits.elements {
            return Err(ReadError::past("elements", limits.elements));
        }
        let at = self.elements.len() as u32;
        let (mut attributes, mut unread) = (Vec::new(), Vec::new());
        for attribute in &reader.attributes {
            // SVG's own attributes are in no names, so one with a prefix is another's, but for the older link.
            let local = match attribute.name.split_once(':') {
                None => attribute.name,
                Some((prefix, "href")) if of(prefix) == Some(LINK_NAMES) => "href",
                Some(_) => continue,
            };
            let property = style::PROPERTIES.iter().chain(style::UNREAD.iter().map(|(name, _)| name));
            if let Some(known) = ATTRIBUTES.iter().chain(property).find(|known| **known == local) {
                // The newer link is the one meant where a file has both.
                let older = attribute.name != local;
                if older && reader.attributes.iter().any(|other| other.name == "href") {
                    continue;
                }
                self.book.kept.room(&mut attributes, 1)?;
                self.book.kept.block(attribute.value.len())?;
                attributes.push((*known, crate::error::copied(&attribute.value)?));
            } else if local.len() > 2 && local.get(..2).is_some_and(|on| on.eq_ignore_ascii_case("on")) {
                self.book.leave_out(Said::plain("a handler of events"), false)?;
            } else if !(SAY_NOTHING.contains(&local)
                || style::says_nothing(local)
                || local.starts_with("data-")
                || local.starts_with("aria-"))
            {
                let kept = &mut self.book.kept;
                kept.room(&mut unread, 1)?;
                unread.push(shown_kept(local, kept)?);
            }
        }
        let element = Element { kind, name: known, attributes, unread, children: Vec::new() };
        // A sheet for some screens or media alone, or in a language other than CSS, is not read: as if not there, and named.
        if kind == Kind::Style
            && !(element.get("media").is_none_or(every_screen) && element.get("type").is_none_or(css))
        {
            self.book.leave_out(Said::plain("a style sheet for some screens alone, or not in CSS"), true)?;
            return Ok(None);
        }
        if let Some(id) = element.get("id") {
            self.book.kept.room(&mut self.ids, 1)?;
            self.book.kept.block(id.len())?;
            self.ids.push((crate::error::copied(id)?, at));
        }
        if local == "a" && element.get("href").is_some() {
            self.book.leave_out(Said::plain("the address of a link"), false)?;
        }
        self.book.kept.room(&mut self.elements, 1)?;
        self.elements.push(element);
        Ok(Some(at))
    }

    fn drawing(&mut self, space: WorkingSpace, limits: &SvgLimits) -> Result<(Drawing, Work), ReadError> {
        let root = &self.elements[0];
        // A value that cannot be read is as if not there, as SVG has it, and named.
        let view = root.get("viewBox").map(style::view_box);
        let fit = style::fit(root.get("preserveAspectRatio").unwrap_or(""));
        let (width, height) = (
            sized(root.get("width"), view.flatten().map(|v| v[2])),
            sized(root.get("height"), view.flatten().map(|v| v[3])),
        );
        let moved = root.get("transform").is_some();
        if [view == Some(None), fit.is_none(), width.is_none(), height.is_none()].contains(&true) {
            self.book.leave_out(Said::plain("a size, box or fit of the svg element that cannot be read"), true)?;
        }
        if moved {
            self.book.leave_out(Said::plain("a transform of the outermost svg element"), true)?;
        }
        let (view, fit, width, height) =
            (view.flatten(), fit.unwrap_or(Some((0.5, 0.5, false))), width.flatten(), height.flatten());
        // Of one side alone the other follows by the box's shape; of none the box is the size.
        let size = match (width, height, view) {
            (Some(w), Some(h), _) => (w, h),
            (Some(w), None, Some([.., vw, vh])) => (w, w * vh / vw),
            (None, Some(h), Some([.., vw, vh])) => (h * vw / vh, h),
            (None, None, Some([.., vw, vh])) => (vw, vh),
            // What a browser gives one that says nothing.
            (w, h, None) => (w.unwrap_or(300.0), h.unwrap_or(150.0)),
        };
        // A side given is above 0 and a box's sides are, so only one that follows by the box's shape can come to 0: it
        // underflows (`width='10' viewBox='0 0 1e300 1e-300'`), and a canvas is a pixel a side at least.
        if !(size.0.is_finite() && size.1.is_finite() && size.0 > 0.0 && size.1 > 0.0) {
            return corrupt(SVG, "its width or height is not finite or not above 0");
        }
        let place = view.map_or(Affine::IDENTITY, |view| into_box(view, (0.0, 0.0), size, fit));
        let viewport = view.map_or(size, |v| (v[2], v[3]));
        let mut draw = Draw::new(space, viewport, self.text, limits);
        let (style, own) = draw.styled(self, 0, &Style::INITIAL)?;
        draw.gradients(self, &style)?;
        // The box's own transform and opacity are a group's, where they say anything, and what it holds is a level down.
        let grouped = place != Affine::IDENTITY || own.opacity < 1.0;
        let depth = if grouped { draw.deeper(0)? } else { 0 };
        let items = if own.shown { draw.children(self, 0, &style, depth)? } else { Vec::new() };
        if !finite(&place) {
            return corrupt(SVG, "its view box brought to its size comes to more than a number holds");
        }
        let items = if grouped {
            self.book.kept.blocks::<Item>(1)?;
            vec![Item::Group(Group { transform: place, opacity: own.opacity, items })]
        } else {
            items
        };
        Ok((Drawing { size, items }, draw.work))
    }
}

/// Whether a sheet's `media` holds for every screen: one of its queries is all media or all screens.
fn every_screen(media: &str) -> bool {
    css::trim(media).is_empty()
        || media.split(',').any(|query| {
            let query = css::trim(query);
            let only = query.get(..5).filter(|only| only.eq_ignore_ascii_case("only "));
            let query = only.map_or(query, |only| css::trim(&query[only.len()..]));
            query.eq_ignore_ascii_case("all") || query.eq_ignore_ascii_case("screen")
        })
}

/// Whether a sheet's `type` is CSS, the one language of style read: said so, its parameters aside, or not said. It tells
/// the language of a part of the file, never what the file is.
fn css(kind: &str) -> bool {
    let kind = css::trim(kind.split(';').next().unwrap_or(""));
    kind.is_empty()
        || kind
            .split_once('/')
            .is_some_and(|(of, is)| of.eq_ignore_ascii_case("text") && is.eq_ignore_ascii_case("css"))
}

/// Said of a style element of other names, or within an element passed over: a reader of the whole file may read it.
const STYLE_NOT_READ: &str = "a style element of other names, or within an element not read";

/// Said of a link of other names than SVG's (XHTML's), or within an element passed over: it may load a style sheet.
const LINK_NOT_READ: &str = "a link of other names, or within an element not read, which may load a style sheet";
/// Said of a style rule of a kind not read, in a sheet or in a `style` attribute.
pub(super) const RULE_NOT_READ: &str = "a style rule of a kind not read here";
/// Said of a style sheet or a `style` attribute that ends with something left open, or with text that makes no rule.
pub(super) const SHEET_LEFT_OPEN: &str = "a style sheet or style left open, or with text that makes no rule";

/// Passes over all in the element just started, to its end; and says whether a style element, and a link, were among it.
fn pass_over(reader: &mut Reader<'_>, kept: &mut Kept) -> Result<(bool, bool), ReadError> {
    let until = reader.level() - 1;
    let (mut style, mut link) = (false, false);
    while reader.level() > until {
        match reader.next(kept)? {
            Event::Done => break,
            Event::Start { name, .. } => {
                let local = name.split_once(':').map_or(name, |(_, local)| local);
                style |= local == "style";
                link |= local == "link";
            }
            _ => {}
        }
    }
    Ok((style, link))
}

/// Whether every number of `transform` is a number: what an item's own transform has to be, to be drawn or written.
fn finite(transform: &Affine) -> bool {
    let Affine { xx, xy, yx, yy, x0, y0 } = *transform;
    [xx, xy, yx, yy, x0, y0].iter().all(|v| v.is_finite())
}

/// A width or height of a viewport, of a length or a percentage of `of` (100 where there is no box): `Some(None)` where it
/// is not said, or is `auto`, and `None` where it cannot be read or is no size above 0, which draws nothing.
fn sized(text: Option<&str>, of: Option<f64>) -> Option<Option<f64>> {
    match text.map(css::trim) {
        None | Some("auto") => Some(None),
        Some(text) => values::length(text, of.unwrap_or(100.0)).filter(|size| *size > 0.0).map(Some),
    }
}

/// What brings the box `view` into the box of `size` at `at`, as `preserveAspectRatio` says (`fit`, from [`style::fit`]).
fn into_box([x, y, w, h]: [f64; 4], at: (f64, f64), size: (f64, f64), fit: Option<(f64, f64, bool)>) -> Affine {
    let (mut sx, mut sy) = (size.0 / w, size.1 / h);
    let (mut dx, mut dy) = (0.0, 0.0);
    if let Some((across, down, slice)) = fit {
        let by = if slice { sx.max(sy) } else { sx.min(sy) };
        (sx, sy) = (by, by);
        (dx, dy) = ((size.0 - w * by) * across, (size.1 - h * by) * down);
    }
    Affine { xx: sx, yy: sy, x0: at.0 + dx - x * sx, y0: at.1 + dy - y * sy, ..Affine::IDENTITY }
}
