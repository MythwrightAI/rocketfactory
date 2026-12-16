//! How a shape is painted: what its attributes, the file's style rules and its own style say, each property an allowed
//! one, and what it has from the elements it is in.

use std::collections::HashMap;
use std::rc::Rc;

use rocketfactory_vector::{Cap, FillRule, Join, Stroke};

use super::values::{Text, colour, fraction, length, number, numbers};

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
}

impl Style {
    /// What SVG has where nothing is said: black, unstroked.
    pub(super) const INITIAL: Self = Self {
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
    };
}

/// What holds for an element alone and is not handed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Own {
    pub(super) opacity: f32,
    pub(super) shown: bool,
}

/// The properties read, as attributes and in styles.
pub(super) const PROPERTIES: &[&str] = &[
    "color",
    "display",
    "fill",
    "fill-opacity",
    "fill-rule",
    "opacity",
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

/// Sets property `name` to `value` where the value is one it may have; one that is not is as if it were not there, as CSS
/// has it. `across` is what a percentage is of. Returns what was not read and changes the picture, if anything.
pub(super) fn set(
    style: &mut Style,
    own: &mut Own,
    parent: &Style,
    (name, value): (&str, &str),
    across: f64,
) -> Option<String> {
    let value = value.trim();
    let inherits = value == "inherit";
    let mut left_out = None;
    match name {
        "fill" | "stroke" => {
            let (was, from) =
                if name == "fill" { (&mut style.fill, parent.fill) } else { (&mut style.stroke, parent.stroke) };
            if inherits {
                *was = from;
            } else if let Some((paint, whole)) = paint(value) {
                *was = paint;
                if !whole {
                    left_out = Some(format!("a {name} that is no plain colour"));
                }
            }
        }
        "fill-opacity" => {
            put(&mut style.fill_opacity, inherits.then_some(parent.fill_opacity).or_else(|| fraction(value)))
        }
        "stroke-opacity" => {
            put(&mut style.stroke_opacity, inherits.then_some(parent.stroke_opacity).or_else(|| fraction(value)));
        }
        "fill-rule" => put(
            &mut style.rule,
            match value {
                "nonzero" => Some(FillRule::NonZero),
                "evenodd" => Some(FillRule::EvenOdd),
                _ => inherits.then_some(parent.rule),
            },
        ),
        "stroke-width" => {
            let width = length(value, across).filter(|w| *w >= 0.0);
            put(&mut style.width, inherits.then_some(parent.width).or(width));
        }
        "stroke-linejoin" => put(
            &mut style.join,
            match value {
                "miter" => Some(Join::Miter { limit: 4.0 }),
                "round" => Some(Join::Round),
                "bevel" => Some(Join::Bevel),
                _ => inherits.then_some(parent.join),
            },
        ),
        "stroke-miterlimit" => {
            put(&mut style.miter, inherits.then_some(parent.miter).or_else(|| number(value).filter(|v| *v >= 1.0)));
        }
        "stroke-linecap" => put(
            &mut style.cap,
            match value {
                "butt" => Some(Cap::Butt),
                "round" => Some(Cap::Round),
                "square" => Some(Cap::Square),
                _ => inherits.then_some(parent.cap),
            },
        ),
        "stroke-dasharray" => {
            let dashes = if value == "none" {
                Some(Vec::new())
            } else if inherits {
                Some(parent.dashes.clone())
            } else {
                dashes(value, across)
            };
            // Lengths that add up to more than a number holds are no pattern a pen can follow: as if not there, and named.
            let dashes = match dashes {
                Some(lengths) if (Stroke { dashes: lengths.clone(), ..Stroke::new(1.0) }).check().is_err() => {
                    left_out = Some("a stroke-dasharray whose lengths add up to more than a number holds".to_owned());
                    None
                }
                dashes => dashes,
            };
            put(&mut style.dashes, dashes);
        }
        "stroke-dashoffset" => {
            put(&mut style.dash_offset, inherits.then_some(parent.dash_offset).or_else(|| length(value, across)));
        }
        "color" => put(&mut style.current, inherits.then_some(parent.current).or_else(|| colour(value))),
        "visibility" => put(
            &mut style.visible,
            match value {
                "visible" => Some(true),
                "hidden" | "collapse" => Some(false),
                _ => inherits.then_some(parent.visible),
            },
        ),
        "opacity" => put(&mut own.opacity, fraction(value)),
        "display" => own.shown = value != "none",
        _ => {
            if UNREAD.iter().any(|&(unread, says_nothing)| unread == name && says_nothing != value) {
                left_out = Some(format!("the property {name}"));
            }
        }
    }
    left_out
}

fn put<T>(to: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *to = value;
    }
}

/// What a fill or a stroke is, and whether that is all it says: a gradient or a pattern is not read, and is the colour
/// given for where it cannot be, or nothing.
fn paint(value: &str) -> Option<(Colour, bool)> {
    if let Some(rest) = value.strip_prefix("url(") {
        let instead = rest.split_once(')').map_or("", |(_, instead)| instead.trim());
        return Some((paint(instead).map_or(Colour::None, |(paint, _)| paint), false));
    }
    match value {
        "none" => Some((Colour::None, true)),
        _ if value.eq_ignore_ascii_case("currentcolor") => Some((Colour::Current, true)),
        _ => colour(value).map(|colour| (Colour::Is(colour), true)),
    }
}

/// The most lengths of dashes one stroke may have.
const MOST_DASHES: usize = 1024;

fn dashes(value: &str, across: f64) -> Option<Vec<f64>> {
    if let Some(dashes) = numbers(value, MOST_DASHES) {
        return dashes.iter().all(|d| *d >= 0.0).then_some(dashes);
    }
    let parts = value.split([',', ' ', '\t', '\n']).filter(|part| !part.is_empty());
    parts.take(MOST_DASHES + 1).map(|part| length(part, across).filter(|d| *d >= 0.0)).collect::<Option<Vec<_>>>()
}

/// Each `name: value` of a block of declarations whose name means something here, and whether it was said to be
/// `!important`.
pub(super) fn declarations(block: &str) -> impl Iterator<Item = (&'static str, &str, bool)> {
    block.split(';').filter_map(|one| {
        let (name, value) = one.split_once(':')?;
        let name = name.trim();
        let mut known = PROPERTIES.iter().chain(UNREAD.iter().map(|(name, _)| name));
        let name = known.find(|known| known.eq_ignore_ascii_case(name))?;
        let value = value.trim();
        let (value, important) = match value.strip_suffix("important").map(str::trim_end) {
            Some(rest) if rest.ends_with('!') => (rest[..rest.len() - 1].trim_end(), true),
            _ => (value, false),
        };
        Some((*name, value, important))
    })
}

/// A rule of a style sheet: which elements it is for, how closely it says so, and what it sets.
#[derive(Debug)]
pub(super) struct Rule {
    selector: Selector,
    closeness: (u8, u8, u8),
    /// Its block, which as many rules share as it has selectors.
    pub(super) block: Rc<str>,
}

/// The rules of a file, found by what they ask for.
#[derive(Debug, Default)]
pub(super) struct Rules {
    /// In the order they hold, the last over the first.
    all: Vec<Rule>,
    /// Those that ask for an id, those for a class and no id, and those for a name alone, by the first such; and the rest.
    by_id: HashMap<String, Vec<u32>>,
    by_class: HashMap<String, Vec<u32>>,
    by_name: HashMap<String, Vec<u32>>,
    rest: Vec<u32>,
}

impl Rules {
    fn new(mut all: Vec<Rule>) -> Self {
        all.sort_by_key(|rule| rule.closeness);
        let mut rules = Self::default();
        for (at, Rule { selector: Selector { name, id, classes }, .. }) in (0u32..).zip(&all) {
            let list = match (id, classes.first(), name) {
                (Some(id), ..) => rules.by_id.entry(id.clone()).or_default(),
                (None, Some(class), _) => rules.by_class.entry(class.clone()).or_default(),
                (None, None, Some(name)) => rules.by_name.entry(name.clone()).or_default(),
                (None, None, None) => &mut rules.rest,
            };
            list.push(at);
        }
        Self { all, ..rules }
    }

    /// The rules that may be for an element of this name, id and class, in the order they hold, each once. Those that are
    /// for it are among them; what it costs to tell is the caller's to count, by how many there are.
    pub(super) fn near(&self, name: &str, id: Option<&str>, class: Option<&str>) -> Vec<&Rule> {
        let of = |by: &HashMap<String, Vec<u32>>, key: &str| by.get(key).cloned().unwrap_or_default();
        let mut near = self.rest.clone();
        near.extend(of(&self.by_name, name));
        near.extend(id.into_iter().flat_map(|id| of(&self.by_id, id)));
        // A class said twice is asked once: no more classes than rules are ever looked up.
        let mut classes: Vec<&str> = class.unwrap_or("").split_ascii_whitespace().collect();
        classes.sort_unstable();
        classes.dedup();
        near.extend(classes.into_iter().flat_map(|class| of(&self.by_class, class)));
        near.sort_unstable();
        near.into_iter().map(|at| &self.all[at as usize]).collect()
    }
}

/// An element's name, its id and its class, those that a rule asks for.
#[derive(Debug, Default)]
struct Selector {
    name: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
}

impl Rule {
    pub(super) fn is_for(&self, name: &str, id: Option<&str>, class: Option<&str>) -> bool {
        let Selector { name: named, id: with, classes } = &self.selector;
        let has = |asked: &String| class.is_some_and(|class| class.split_ascii_whitespace().any(|one| one == asked));
        named.as_deref().is_none_or(|asked| asked == name)
            && with.as_deref().is_none_or(|asked| Some(asked) == id)
            && classes.iter().all(has)
    }
}

/// The rules of a style sheet, in the order they hold, the last over the first; and whether any was passed over: one for
/// elements by where they are, one for some screens alone, one in another file.
pub(super) fn sheet(text: &str, most: usize) -> Option<(Rules, bool)> {
    let mut rules = Vec::new();
    let mut whole = true;
    let mut rest = text;
    let mut plain = String::new();
    // Comments go first: one may stand anywhere.
    while let Some((before, after)) = rest.split_once("/*") {
        plain += before;
        rest = after.split_once("*/").map_or("", |(_, after)| after);
    }
    plain += rest;
    let mut rest = plain.trim_start();
    while !rest.is_empty() {
        if rest.starts_with('@') {
            whole &= rest.starts_with("@charset") || rest.starts_with("@font-face");
            rest = past_at_rule(rest).trim_start();
            continue;
        }
        let Some((selectors, after)) = rest.split_once('{') else { break };
        let (block, after) = after.split_once('}').unwrap_or((after, ""));
        rest = after.trim_start();
        let block: Rc<str> = block.into();
        for one in selectors.split(',') {
            let Some((selector, closeness)) = selector(one.trim()) else {
                // A selector of a kind not read changes the picture only where its block says something; one that is
                // no selector at all (a stray `;` before it) is dropped by every reader of CSS, as here.
                whole &= one.contains(';') || declarations(&block).next().is_none();
                continue;
            };
            if rules.len() == most {
                return None;
            }
            rules.push(Rule { selector, closeness, block: Rc::clone(&block) });
        }
    }
    Some((Rules::new(rules), whole))
}

/// What follows a rule that begins with `@`: its block, with the blocks in it, or its semicolon.
fn past_at_rule(text: &str) -> &str {
    let mut deep = 0u32;
    for (at, c) in text.char_indices() {
        match c {
            ';' if deep == 0 => return &text[at + 1..],
            '{' => deep += 1,
            '}' if deep <= 1 => return &text[at + 1..],
            '}' => deep -= 1,
            _ => {}
        }
    }
    ""
}

/// `name`, `.class`, `#id`, `*` or these run together.
fn selector(text: &str) -> Option<(Selector, (u8, u8, u8))> {
    let plain = |word: &str| !word.is_empty() && word.chars().all(|c| c.is_alphanumeric() || "-_".contains(c));
    let mut selector = Selector::default();
    let mut close = (0u8, 0u8, 0u8);
    let first = text.find(['.', '#']).unwrap_or(text.len());
    let (name, mut rest) = text.split_at(first);
    match name {
        "" if rest.is_empty() => return None,
        "" | "*" => {}
        name if plain(name) => {
            selector.name = Some(name.to_owned());
            close.2 = 1;
        }
        _ => return None,
    }
    while let Some(kind) = rest.chars().next() {
        let end = rest[1..].find(['.', '#']).map_or(rest.len(), |at| at + 1);
        let word = &rest[1..end];
        if !plain(word) {
            return None;
        }
        if kind == '#' {
            if selector.id.replace(word.to_owned()).is_some() {
                return None;
            }
            close.0 = 1;
        } else {
            selector.classes.push(word.to_owned());
            close.1 = close.1.saturating_add(1);
        }
        rest = &rest[end..];
    }
    Some((selector, close))
}

/// The box `viewBox` gives: where it starts and its size, above 0.
pub(super) fn view_box(text: &str) -> Option<[f64; 4]> {
    match numbers(text, 4)?.as_slice() {
        &[x, y, w, h] if w > 0.0 && h > 0.0 => Some([x, y, w, h]),
        _ => None,
    }
}

/// How `preserveAspectRatio` fits a box into another: how much of what is over is put before it, across and down; and
/// whether it fills the other or stays within it. `None` stretches it.
pub(super) fn fit(text: &str) -> Option<(f64, f64, bool)> {
    let mut text = Text(text);
    text.skip_spaces();
    let word = text.word();
    text.skip_spaces();
    let part = |word: &str| match word {
        "Min" => 0.0,
        "Max" => 1.0,
        _ => 0.5,
    };
    match word {
        "none" => None,
        word if word.len() == 8 => Some((part(&word[1..4]), part(&word[5..8]), text.word() == "slice")),
        _ => Some((0.5, 0.5, false)),
    }
}
