//! The XML an SVG is written in, and no more of it: elements, their attributes and the text in them, read once from
//! start to end.
//!
//! What makes XML dangerous to read is not read at all. A document type is passed over, and one that declares anything
//! (entities among it, its own or another file's) is refused. Only the five entities XML itself names and characters by
//! number are known. Instructions and comments are passed over, unread, but that one asking for a style sheet is told.
//! Nothing is ever fetched.
//!
//! What it makes is charged before it is made ([`Kept`]): each text and each attribute's value read, and the room of its
//! lists of the elements open and of an element's attributes as they grow.

use crate::ReadError;
use crate::error::corrupt;
use crate::kept::Kept;

/// One thing read.
#[derive(Debug, PartialEq)]
pub(super) enum Event<'a> {
    /// An element starts; its attributes, in order, are in [`Reader::attributes`].
    Start {
        name: &'a str,
        /// Whether it ends at once.
        empty: bool,
    },
    /// The innermost element ends.
    End,
    /// Text within an element, its entities read.
    Text(String),
    /// The file is at its end.
    Done,
}

/// An attribute: its name, and its value with its entities read and each break and tab a space, as XML has it.
#[derive(Debug, PartialEq)]
pub(super) struct Attribute<'a> {
    pub(super) name: &'a str,
    pub(super) value: String,
}

const SVG: &str = "SVG";

/// The most attributes one element may have.
const MOST_ATTRIBUTES: usize = 128;

/// A reader at some place in the text.
pub(super) struct Reader<'a> {
    rest: &'a str,
    /// The names of the elements open, the innermost last.
    open: Vec<&'a str>,
    /// Those of the last start read.
    pub(super) attributes: Vec<Attribute<'a>>,
    depth: u64,
    /// Whether the outermost element was met.
    begun: bool,
    /// Whether an instruction asked for a style sheet in another file, which is never fetched.
    pub(super) sheets_elsewhere: bool,
}

impl<'a> Reader<'a> {
    /// A reader of `text`, its elements nested at most `depth` deep.
    pub(super) const fn new(text: &'a str, depth: u64) -> Self {
        Self { rest: text, open: Vec::new(), attributes: Vec::new(), depth, begun: false, sheets_elsewhere: false }
    }

    /// How many elements are open.
    pub(super) const fn level(&self) -> usize {
        self.open.len()
    }

    /// What comes next.
    pub(super) fn next(&mut self, kept: &mut Kept) -> Result<Event<'a>, ReadError> {
        loop {
            if self.open.is_empty() {
                self.rest = self.rest.trim_start_matches(SPACE);
                if self.rest.is_empty() {
                    return if self.begun { Ok(Event::Done) } else { truncated("first element") };
                }
            }
            let Some(markup) = self.rest.strip_prefix('<') else {
                // Text before the outermost element or after it is no XML of one element, whether or not one follows.
                let text = match self.rest.find('<') {
                    _ if self.open.is_empty() => return corrupt(SVG, "there is text outside its outermost element"),
                    Some(end) => self.take(end),
                    None => return truncated("elements"),
                };
                return Ok(Event::Text(read(text, false, kept)?));
            };
            if let Some(rest) = markup.strip_prefix("!--") {
                self.rest = past(rest, "-->", "a comment")?.1;
            } else if let Some(rest) = markup.strip_prefix("![CDATA[") {
                let (text, rest) = past(rest, "]]>", "a section of plain text")?;
                if self.open.is_empty() {
                    return corrupt(SVG, "there is text outside its outermost element");
                }
                self.rest = rest;
                kept.block(text.len())?;
                return Ok(Event::Text(crate::error::copied(text)?));
            } else if let Some(rest) = markup.strip_prefix('?') {
                let (instruction, rest) = past(rest, "?>", "an instruction")?;
                let target = instruction.split(SPACE).next().unwrap_or("");
                self.sheets_elsewhere |= target == "xml-stylesheet";
                self.rest = rest;
            } else if markup.starts_with('!') {
                self.rest = doctype(markup, self.begun)?;
            } else if let Some(rest) = markup.strip_prefix('/') {
                let (name, rest) = past(rest, ">", "the end of an element")?;
                if self.open.pop() != Some(name.trim_end_matches(SPACE)) {
                    return corrupt(SVG, "an element is ended that is not the one last begun");
                }
                self.rest = rest;
                return Ok(Event::End);
            } else {
                self.rest = markup;
                return self.start(kept);
            }
        }
    }

    /// An element's start, after its `<`.
    fn start(&mut self, kept: &mut Kept) -> Result<Event<'a>, ReadError> {
        if self.open.is_empty() && self.begun {
            return corrupt(SVG, "there is a second outermost element");
        }
        self.begun = true;
        let name = self.name()?;
        self.attributes.clear();
        loop {
            let spaced = self.rest.starts_with(SPACE);
            self.rest = self.rest.trim_start_matches(SPACE);
            if let Some(rest) = self.rest.strip_prefix("/>") {
                self.rest = rest;
                return Ok(Event::Start { name, empty: true });
            }
            if let Some(rest) = self.rest.strip_prefix('>') {
                self.rest = rest;
                // An element that ends at once nests nothing, and is never open.
                if self.open.len() as u64 >= self.depth {
                    return Err(ReadError::past("levels of elements", self.depth));
                }
                kept.room(&mut self.open, 1)?;
                self.open.push(name);
                return Ok(Event::Start { name, empty: false });
            }
            if self.rest.is_empty() {
                return truncated("elements");
            }
            if !spaced {
                return corrupt(SVG, "an element's attributes are not parted by spaces");
            }
            if self.attributes.len() == MOST_ATTRIBUTES {
                return Err(ReadError::past("attributes of one element", MOST_ATTRIBUTES as u64));
            }
            let name = self.name()?;
            self.rest = self.rest.trim_start_matches(SPACE);
            let Some(rest) = self.rest.strip_prefix('=') else {
                return corrupt(SVG, "an attribute has no value");
            };
            let rest = rest.trim_start_matches(SPACE);
            let Some(quote @ ('"' | '\'')) = rest.chars().next() else {
                return corrupt(SVG, "an attribute's value is not in quotes");
            };
            let Some((value, rest)) = rest[1..].split_once(quote) else { return truncated("elements") };
            if value.contains('<') {
                return corrupt(SVG, "an attribute's value holds a \"<\"");
            }
            if self.attributes.iter().any(|other| other.name == name) {
                return corrupt(SVG, "an element has an attribute twice");
            }
            let value = read(value, true, kept)?;
            kept.room(&mut self.attributes, 1)?;
            self.attributes.push(Attribute { name, value });
            self.rest = rest;
        }
    }

    /// A name, of at least one character: what may be in one is held only so far as to find its end.
    fn name(&mut self) -> Result<&'a str, ReadError> {
        let end = self.rest.find(|c: char| SPACE.contains(&c) || "/>=<\"'&".contains(c)).unwrap_or(self.rest.len());
        if end == 0 {
            return corrupt(SVG, "an element or an attribute has no name");
        }
        Ok(self.take(end))
    }

    fn take(&mut self, end: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(end);
        self.rest = rest;
        taken
    }
}

/// XML's own spaces.
const SPACE: &[char] = &[' ', '\t', '\r', '\n'];

fn truncated<T>(what: &'static str) -> Result<T, ReadError> {
    Err(ReadError::Truncated { format: SVG, what })
}

/// What is before `end`, and what is after it.
fn past<'a>(text: &'a str, end: &str, what: &'static str) -> Result<(&'a str, &'a str), ReadError> {
    text.split_once(end).map_or_else(|| truncated(what), Ok)
}

/// What follows a document type, at its `!`.
fn doctype(markup: &str, begun: bool) -> Result<&str, ReadError> {
    if !markup.starts_with("!DOCTYPE") || begun {
        return corrupt(SVG, "there is a declaration where none may be");
    }
    // Its names and addresses may be in quotes, which may hold anything; none is ever followed.
    let mut quoted = None;
    for (at, c) in markup.char_indices() {
        match (quoted, c) {
            (Some(quote), c) if c == quote => quoted = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quoted = Some(c),
            (None, '[') => {
                return corrupt(
                    SVG,
                    "its document type declares entities or elements of its own, which are never read",
                );
            }
            (None, '>') => return Ok(&markup[at + 1..]),
            (None, _) => {}
        }
    }
    truncated("document type")
}

/// `text` with its entities read; in an attribute (`one_line`), each break and tab is a space. It is no longer than
/// `text`, so its block is charged at that.
fn read(text: &str, one_line: bool, kept: &mut Kept) -> Result<String, ReadError> {
    kept.block(text.len())?;
    let mut out = crate::error::text(text.len())?;
    let mut rest = text;
    while let Some(at) = rest.find(['&', '\t', '\r', '\n']) {
        out.push_str(&rest[..at]);
        let here = &rest[at..];
        if !here.starts_with('&') {
            out.push(if one_line { ' ' } else { char::from(here.as_bytes()[0]) });
            rest = &here[1..];
            continue;
        }
        // No entity known is longer than a character's number of eight digits.
        let Some(end) = here.bytes().take(12).position(|b| b == b';') else {
            return corrupt(SVG, "there is an \"&\" that begins no entity XML knows");
        };
        out.push(match &here[1..end] {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            number => numbered(number)?,
        });
        rest = &here[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// The character `#38` or `#x26` is.
fn numbered(name: &str) -> Result<char, ReadError> {
    let number = match name.strip_prefix('#') {
        Some(digits) => match digits.strip_prefix('x') {
            Some(hex) if hex.bytes().all(|b| b.is_ascii_hexdigit()) => u32::from_str_radix(hex, 16).ok(),
            None if digits.bytes().all(|b| b.is_ascii_digit()) => digits.parse().ok(),
            _ => None,
        },
        None => return corrupt(SVG, "there is an \"&\" that begins no entity XML knows"),
    };
    match number.and_then(char::from_u32) {
        Some(c) if c >= ' ' || SPACE.contains(&c) => Ok(c),
        _ => corrupt(SVG, "a character is given by a number that is none"),
    }
}
