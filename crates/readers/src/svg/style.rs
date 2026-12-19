//! How a shape is painted: what its attributes, the file's style rules and its own style say, each property an allowed
//! one, and what it has from the elements it is in.

use rocketfactory_vector::{Cap, FillRule, Join, Stroke};

use super::values::{Text, colour, few, fraction, length, number};
use super::{Said, css};
use crate::ReadError;
use crate::kept::Kept;

/// What a shape is painted with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Colour {
    None,
    /// What `color` is where it is used.
    Current,
    /// sRGB, each channel and the alpha 0 to 1.
    Is([f32; 4]),
}

/// The painting an element hands to those within it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Style {
    /// The parent's stop properties are available only for explicit inherit.
    pub(super) computed_stop: (Colour, f32),
    pub(super) servers: [Option<u32>; 2],
    pub(super) fill: Colour,
    pub(super) fill_opacity: f32,
    pub(super) rule: FillRule,
    pub(super) stroke: Colour,
    pub(super) stroke_opacity: f32,
    pub(super) width: f64,
    pub(super) join: Join,
    pub(super) miter: f64,
    pub(super) cap: Cap,
    pub(super) dashes: Vec<f64>,
    pub(super) dash_offset: f64,
    pub(super) current: [f32; 4],
    pub(super) visible: bool,
    /// Whether the width, the dashes and the dash offset were each a percentage, of the viewport they were said in.
    pub(super) relative: [bool; 3],
}

impl Style {
    /// What SVG has where nothing is said: black, unstroked.
    pub(super) const INITIAL: Self = Self {
        computed_stop: (Own::INITIAL.stop, Own::INITIAL.alpha),
        servers: [None, None],
        fill: Colour::Is([0.0, 0.0, 0.0, 1.0]),
        fill_opacity: 1.0,
        rule: FillRule::NonZero,
        stroke: Colour::None,
        stroke_opacity: 1.0,
        width: 1.0,
        join: Join::Miter { limit: 4.0 },
        miter: 4.0,
        cap: Cap::Butt,
        dashes: Vec::new(),
        dash_offset: 0.0,
        current: [0.0, 0.0, 0.0, 1.0],
        visible: true,
        relative: [false; 3],
    };
}

/// What holds for an element alone and is not handed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Own {
    pub(super) opacity: f32,
    pub(super) stop: Colour,
    pub(super) alpha: f32,
    pub(super) shown: bool,
    /// Whether what it draws is cut to its viewport, where it has one: a symbol's is, unless `overflow` lets it out.
    pub(super) cut: bool,
}

impl Own {
    pub(super) const INITIAL: Self =
        Self { stop: Colour::Is([0., 0., 0., 1.]), alpha: 1., opacity: 1.0, shown: true, cut: true };
}

/// The properties read, as attributes and in styles.
pub(super) const PROPERTIES: &[&str] = &[
    "color",
    "color-interpolation",
    "stop-opacity",
    "stop-color",
    "display",
    "fill",
    "fill-opacity",
    "fill-rule",
    "opacity",
    "overflow",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "visibility",
];

/// Properties that change what is drawn and are not read: each with the value that says nothing.
pub(super) const UNREAD: &[(&str, &str)] = &[
    ("clip-path", "none"),
    ("filter", "none"),
    ("marker", "none"),
    ("marker-end", "none"),
    ("marker-mid", "none"),
    ("marker-start", "none"),
    ("mask", "none"),
    ("mix-blend-mode", "normal"),
    ("paint-order", "normal"),
    ("vector-effect", "none"),
];

/// Properties that draw nothing on what is read here, whatever their value: those of text, which is never read; those
/// of elements never read (stops, filters, clipping paths); and hints to a renderer that leave the shapes as they are.
const SAY_NOTHING: &[&str] = &[
    "alignment-baseline",
    "baseline-shift",
    "clip-rule",
    "color-interpolation-filters",
    "color-profile",
    "color-rendering",
    "cursor",
    "direction",
    "dominant-baseline",
    "enable-background",
    "flood-color",
    "flood-opacity",
    "font",
    "font-family",
    "font-feature-settings",
    "font-kerning",
    "font-size",
    "font-size-adjust",
    "font-stretch",
    "font-style",
    "font-variant",
    "font-variation-settings",
    "font-weight",
    "glyph-orientation-horizontal",
    "glyph-orientation-vertical",
    "image-rendering",
    "inline-size",
    "kerning",
    "letter-spacing",
    "lighting-color",
    "line-height",
    "mask-type",
    "pointer-events",
    "shape-rendering",
    "solid-color",
    "solid-opacity",
    "text-anchor",
    "text-decoration",
    "text-rendering",
    "unicode-bidi",
    "user-select",
    "white-space",
    "word-spacing",
    "writing-mode",
];

/// Whether property `name` (in small letters) draws nothing here, whatever it is set to: one of [`SAY_NOTHING`], or a
/// custom property, which says something only through `var()`, a value never read.
pub(super) fn says_nothing(name: &str) -> bool {
    SAY_NOTHING.iter().any(|nothing| nothing.eq_ignore_ascii_case(name)) || name.starts_with("--")
}

/// Whether `name` is a property this reader looks at: one it reads, or one it names where it says something.
pub(super) fn is_property(name: &str) -> bool {
    PROPERTIES.contains(&name) || UNREAD.iter().any(|(unread, _)| *unread == name)
}

/// A word in small letters, in a buffer of its own so nothing is made for it: CSS's keywords and the names of its
/// properties are short, and a longer word, or one not in ASCII, is none of them and comes to `""`.
struct Small([u8; 32], usize);

impl Small {
    fn of(text: &str) -> Self {
        let mut small = Self([0; 32], 0);
        if text.len() <= small.0.len() && text.is_ascii() {
            small.0[..text.len()].copy_from_slice(text.as_bytes());
            small.0[..text.len()].make_ascii_lowercase();
            small.1 = text.len();
        }
        small
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0[..self.1]).unwrap_or("")
    }
}

/// Sets property `name` to `value`. `across` is what a percentage is of. Says what was not read and may change the
/// picture, if anything: a property not read that may draw, and a value that cannot be read. A value CSS does not allow
/// is as if it were not there, as CSS has it, but it is named all the same, since this reader cannot tell it from one
/// CSS allows that it does not read. A list of dashes it keeps is charged before it is.
pub(super) fn set<'n>(
    (style, own): (&mut Style, &mut Own),
    parent: &Style,
    (name, value): (&'n str, &str),
    across: f64,
    lookup: impl Fn(&str) -> Option<u32>,
    kept: &mut Kept,
) -> Result<Option<Said<'n>>, ReadError> {
    let value = css::trim(value);
    // CSS's keywords and names are the same in capitals.
    let (lower, keyword) = (Small::of(name), Small::of(value));
    let (lower, keyword) = (lower.as_str(), keyword.as_str());
    // The words CSS has for another's value: the parent's, or what holds where nothing is said. Each property here but
    // the element's own (opacity, display, overflow) is handed down, so `unset` is `inherit` for it.
    let from = match keyword {
        "inherit" | "unset" => Some(parent),
        "initial" => Some(&Style::INITIAL),
        _ => None,
    };
    let own_from = match keyword {
        "initial" | "unset" => Some(Own::INITIAL),
        _ => None,
    };
    let mut left_out = None;
    let read = match lower {
        "color-interpolation" => matches!(keyword, "srgb" | "inherit" | "initial" | "unset"),
        "stop-color" if keyword == "inherit" => put(&mut own.stop, Some(parent.computed_stop.0)),
        "stop-opacity" if keyword == "inherit" => put(&mut own.alpha, Some(parent.computed_stop.1)),
        "stop-color" => put(&mut own.stop, own_from.map(|x| x.stop).or_else(|| plain(value))),
        "stop-opacity" => put(&mut own.alpha, own_from.map(|x| x.alpha).or_else(|| fraction(value))),
        "fill" | "stroke" => {
            let slot = usize::from(lower == "stroke");
            let server = from.and_then(|s| s.servers[slot]);
            let (was, from, plain) = if lower == "fill" {
                (&mut style.fill, from.map(|from| from.fill), "a fill that is no plain colour")
            } else {
                (&mut style.stroke, from.map(|from| from.stroke), "a stroke that is no plain colour")
            };
            match from.map(|from| (from, server, true)).or_else(|| paint(value, lookup)) {
                Some((paint, server, whole)) => {
                    style.servers[slot] = server;
                    *was = paint;
                    if !whole {
                        left_out = Some(Said::plain(plain));
                    }
                    true
                }
                None => false,
            }
        }
        "fill-opacity" => put(&mut style.fill_opacity, from.map(|from| from.fill_opacity).or_else(|| fraction(value))),
        "stroke-opacity" => {
            put(&mut style.stroke_opacity, from.map(|from| from.stroke_opacity).or_else(|| fraction(value)))
        }
        "fill-rule" => put(
            &mut style.rule,
            match keyword {
                "nonzero" => Some(FillRule::NonZero),
                "evenodd" => Some(FillRule::EvenOdd),
                _ => from.map(|from| from.rule),
            },
        ),
        "stroke-width" => {
            let width = from
                .map(|from| (from.width, from.relative[0]))
                .or_else(|| Some((length(value, across).filter(|w| *w >= 0.0)?, value.contains('%'))));
            width.map(|width| (style.width, style.relative[0]) = width).is_some()
        }
        "stroke-linejoin" => put(
            &mut style.join,
            match keyword {
                "miter" => Some(Join::Miter { limit: 4.0 }),
                "round" => Some(Join::Round),
                "bevel" => Some(Join::Bevel),
                _ => from.map(|from| from.join),
            },
        ),
        "stroke-miterlimit" => {
            put(&mut style.miter, from.map(|from| from.miter).or_else(|| number(value).filter(|v| *v >= 1.0)))
        }
        "stroke-linecap" => put(
            &mut style.cap,
            match keyword {
                "butt" => Some(Cap::Butt),
                "round" => Some(Cap::Round),
                "square" => Some(Cap::Square),
                _ => from.map(|from| from.cap),
            },
        ),
        "stroke-dasharray" => {
            let dashes = match from {
                Some(from) => {
                    kept.blocks::<f64>(from.dashes.len())?;
                    Some((from.dashes.clone(), from.relative[1]))
                }
                None if keyword == "none" => Some((Vec::new(), false)),
                // More than a stroke may have is not cut short, which would be another pattern: as if not there, and named.
                None if parts(value).nth(MOST_DASHES).is_some() => {
                    return Ok(Some(Said::plain("a stroke-dasharray of more than 1024 lengths")));
                }
                None => dashes(value, across, kept)?.map(|dashes| (dashes, value.contains('%'))),
            };
            match dashes {
                Some((lengths, relative)) => {
                    // Lengths that add up to more than a number holds are no pattern a pen can follow: as if not there,
                    // and named.
                    let pen = Stroke { dashes: lengths, ..Stroke::new(1.0) };
                    if pen.check().is_err() {
                        left_out =
                            Some(Said::plain("a stroke-dasharray whose lengths add up to more than a number holds"));
                    } else {
                        (style.dashes, style.relative[1]) = (pen.dashes, relative);
                    }
                    true
                }
                None => false,
            }
        }
        "stroke-dashoffset" => match from.map(|from| (from.dash_offset, from.relative[2])) {
            Some(offset) => {
                (style.dash_offset, style.relative[2]) = offset;
                true
            }
            None => length(value, across).is_some_and(|offset| {
                (style.dash_offset, style.relative[2]) = (offset, value.contains('%'));
                true
            }),
        },
        "color" => put(
            &mut style.current,
            from.or((keyword == "currentcolor").then_some(parent)).map(|from| from.current).or_else(|| colour(value)),
        ),
        "visibility" => put(
            &mut style.visible,
            match keyword {
                "visible" => Some(true),
                "hidden" | "collapse" => Some(false),
                _ => from.map(|from| from.visible),
            },
        ),
        // Not handed down: the parent's is not known here, so `inherit` is not read.
        "opacity" => put(&mut own.opacity, own_from.map(|from| from.opacity).or_else(|| fraction(value))),
        // Every value CSS has but `none` shows an element, and one shown is within one shown, so `inherit` shows it too. A
        // value not known is as if not there, as CSS has it, and named.
        "display" => put(
            &mut own.shown,
            match keyword {
                "none" => Some(false),
                "inherit" | "initial" | "unset" => Some(true),
                _ => shows(keyword).then_some(true),
            },
        ),
        "overflow" => put(
            &mut own.cut,
            match keyword {
                "visible" | "auto" | "initial" | "unset" => Some(false),
                "hidden" | "scroll" | "clip" => Some(true),
                _ => None,
            },
        ),
        _ => {
            if let Some(&(unread, nothing)) = UNREAD.iter().find(|(unread, _)| *unread == lower) {
                if keyword != nothing && own_from.is_none() {
                    left_out = Some(Said::of("the property ", unread, ""));
                }
            } else if !says_nothing(name) {
                left_out = Some(Said::of("the property ", name, ""));
            }
            true
        }
    };
    if !read && let Some(known) = PROPERTIES.iter().find(|known| **known == lower) {
        left_out = Some(Said::of("a value of ", known, " that cannot be read"));
    }
    Ok(left_out)
}

/// The words of CSS's `display` that show an element, alone or two together. `contents` is not among them: what it does
/// to an element of SVG is not one thing.
const DISPLAYS: &[&str] = &[
    "block",
    "flex",
    "flow",
    "flow-root",
    "grid",
    "inline",
    "inline-block",
    "inline-flex",
    "inline-grid",
    "inline-table",
    "list-item",
    "math",
    "ruby",
    "ruby-base",
    "ruby-base-container",
    "ruby-text",
    "ruby-text-container",
    "run-in",
    "table",
    "table-caption",
    "table-cell",
    "table-column",
    "table-column-group",
    "table-footer-group",
    "table-header-group",
    "table-row",
    "table-row-group",
];

/// Whether `display` (in small letters) is a value CSS allows that shows an element: one of [`DISPLAYS`] alone, or two or
/// three words each of its own kind and none twice: how it sits among others (`block`, `inline`, `run-in`), how it lays out
/// what is in it (`flow`, `flow-root`, `table`, `flex`, `grid`, `ruby`, `math`), and `list-item`, with `flow` or
/// `flow-root` alone.
fn shows(value: &str) -> bool {
    let mut count = 0;
    let (mut outside, mut inside, mut item) = (false, None, false);
    for word in value.split_ascii_whitespace() {
        count += 1;
        let taken = match word {
            "block" | "inline" | "run-in" => std::mem::replace(&mut outside, true),
            "flow" | "flow-root" | "table" | "flex" | "grid" | "ruby" | "math" => inside.replace(word).is_some(),
            "list-item" => std::mem::replace(&mut item, true),
            _ => return count == 1 && DISPLAYS.contains(&word) && value.split_ascii_whitespace().nth(1).is_none(),
        };
        if taken {
            return false;
        }
    }
    count > 0 && !(item && inside.is_some_and(|inside| !inside.starts_with("flow")))
}

/// Puts `value` where it goes, if there is one; and says whether there was.
fn put<T>(to: &mut T, value: Option<T>) -> bool {
    value.map(|value| *to = value).is_some()
}

/// Only a literal fragment may select a paint server. Never recurse into a fallback.
fn paint(value: &str, lookup: impl Fn(&str) -> Option<u32>) -> Option<(Colour, Option<u32>, bool)> {
    if !value.get(..4).is_some_and(|url| url.eq_ignore_ascii_case("url(")) {
        return Some((if value.eq_ignore_ascii_case("none") { Colour::None } else { plain(value)? }, None, true));
    }
    let (url, rest) = value[4..].split_once(')')?;
    let url = css::trim(url);
    let unquote = |q: char| url.strip_prefix(q)?.strip_suffix(q);
    let url = unquote('"').or_else(|| unquote(char::from(39))).unwrap_or(url);
    let rest = css::trim(rest);
    let fallback = if rest.is_empty() || rest.eq_ignore_ascii_case("none") { Colour::None } else { plain(rest)? };
    let id = url.strip_prefix('#').filter(|s| !s.is_empty() && !s.contains(['\\', ' ', '\n', '\t']));
    Some((fallback, id.and_then(lookup), id.is_some()))
}
fn plain(value: &str) -> Option<Colour> {
    if value.eq_ignore_ascii_case("currentcolor") { Some(Colour::Current) } else { colour(value).map(Colour::Is) }
}

/// The most lengths of dashes one stroke may have.
const MOST_DASHES: usize = 1024;
const _: () = assert!(MOST_DASHES == 1024, "the words for a list past the most say 1024");

/// The parts of a list of lengths, between its commas and spaces.
fn parts(value: &str) -> impl Iterator<Item = &str> {
    value.split([',', ' ', '\t', '\n', '\r', '\u{c}']).filter(|part| !part.is_empty())
}

/// The lengths of a dash pattern of at most [`MOST_DASHES`] parts, `None` where one is no length or is below 0; the
/// room of its list charged as it grows.
fn dashes(value: &str, across: f64, kept: &mut Kept) -> Result<Option<Vec<f64>>, ReadError> {
    let mut dashes = Vec::new();
    // Numbers as SVG lists them, parted by spaces, commas or their own signs and points; else lengths with their units.
    let mut text = Text(value);
    text.skip_spaces();
    let mut plain = true;
    while !text.0.is_empty() {
        let Some(number) = text.number().filter(|_| dashes.len() < MOST_DASHES) else {
            plain = false;
            break;
        };
        kept.room(&mut dashes, 1)?;
        dashes.push(number);
        text.skip_comma();
    }
    if !plain {
        dashes.clear();
        for part in parts(value) {
            let Some(length) = length(part, across) else { return Ok(None) };
            kept.room(&mut dashes, 1)?;
            dashes.push(length);
        }
    }
    Ok(dashes.iter().all(|d| *d >= 0.0).then_some(dashes))
}

/// The box `viewBox` gives: where it starts and its size, above 0.
pub(super) fn view_box(text: &str) -> Option<[f64; 4]> {
    match few::<4>(text)? {
        ([x, y, w, h], 4) if w > 0.0 && h > 0.0 => Some([x, y, w, h]),
        _ => None,
    }
}

/// How `preserveAspectRatio` fits a box into another: how much of what is over is put before it, across and down; and
/// whether it fills the other or stays within it. `Some(None)` stretches it, and `None` is a value that cannot be read.
pub(super) fn fit(text: &str) -> Option<Option<(f64, f64, bool)>> {
    let mut words = text.split([' ', '\t', '\r', '\n', '\u{c}']).filter(|word| !word.is_empty());
    let mut word = words.next();
    if word == Some("defer") {
        word = words.next();
    }
    let part = |word: &str| match word {
        "Min" => Some(0.0),
        "Mid" => Some(0.5),
        "Max" => Some(1.0),
        _ => None,
    };
    let align = match word {
        None => Some((0.5, 0.5)),
        Some("none") => None,
        Some(word) => {
            let (across, down) = word.strip_prefix('x')?.split_at_checked(3)?;
            Some((part(across)?, part(down.strip_prefix('Y')?)?))
        }
    };
    let slice = match words.next() {
        None | Some("meet") => false,
        Some("slice") => true,
        Some(_) => return None,
    };
    words.next().is_none().then_some(align.map(|(across, down)| (across, down, slice)))
}
