//! The values SVG's attributes hold: numbers, lengths, transforms, colours and path data, each read from the front of
//! its text and none further than it goes.

use rocketfactory_vector::{Affine, Contour, Path, PathBuilder, Point, Segment, quarter_cubics, turn};

use super::css;
use crate::ReadError;
use crate::kept::Kept;

/// Text being read from its front.
#[derive(Clone, Copy, Debug)]
pub(super) struct Text<'a>(pub(super) &'a str);

impl<'a> Text<'a> {
    pub(super) fn skip_spaces(&mut self) {
        self.0 = self.0.trim_start_matches(css::SPACES);
    }

    /// Passes spaces and at most one comma among them.
    pub(super) fn skip_comma(&mut self) {
        self.skip_spaces();
        if let Some(rest) = self.0.strip_prefix(',') {
            self.0 = rest;
            self.skip_spaces();
        }
    }

    pub(super) fn eat(&mut self, c: char) -> bool {
        self.0.strip_prefix(c).is_some_and(|rest| {
            self.0 = rest;
            true
        })
    }

    /// A number: a sign, digits with a point among them, a power of ten. `None`, and nothing passed, where there is none.
    pub(super) fn number(&mut self) -> Option<f64> {
        let bytes = self.0.as_bytes();
        let digits = |mut at: usize| {
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            at
        };
        let start = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
        let whole = digits(start);
        let mut end = whole;
        if bytes.get(whole) == Some(&b'.') {
            let part = digits(whole + 1);
            if part > whole + 1 || whole > start {
                end = part;
            }
        }
        if end == start {
            return None;
        }
        // An "e" is a power's only where digits follow: "2em" is 2 and a unit.
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let sign = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
            let power = digits(sign);
            if power > sign {
                end = power;
            }
        }
        let value = self.0[..end].parse::<f64>().ok().filter(|v| v.is_finite())?;
        self.0 = &self.0[end..];
        Some(value)
    }

    /// Letters, as many as there are.
    pub(super) fn word(&mut self) -> &'a str {
        let end = self.0.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(self.0.len());
        let (word, rest) = self.0.split_at(end);
        self.0 = rest;
        word
    }
}

/// A number and nothing else.
pub(super) fn number(text: &str) -> Option<f64> {
    let mut text = Text(text);
    text.skip_spaces();
    let value = text.number()?;
    text.skip_spaces();
    text.0.is_empty().then_some(value)
}

/// 0 to 1, as a number or a percentage, held to that.
pub(super) fn fraction(text: &str) -> Option<f32> {
    let text = css::trim(text);
    let value = match text.strip_suffix('%') {
        Some(percent) => number(percent)? / 100.0,
        None => number(text)?,
    };
    Some(value.clamp(0.0, 1.0) as f32)
}

/// A length in the drawing's units: in pixels or a unit of fixed size, or a percentage of `whole`. `None` for what is no
/// length, and for one in a unit of the text's size, which no drawing of paths has.
pub(super) fn length(text: &str, whole: f64) -> Option<f64> {
    let (value, percent) = unresolved_length(text)?;
    Some(if percent { value * whole / 100. } else { value })
}

/// Keep percentages unscaled until the referencing viewport is known.
pub(super) fn unresolved_length(text: &str) -> Option<(f64, bool)> {
    let mut text = Text(text);
    text.skip_spaces();
    let value = text.number()?;
    if text.eat('%') {
        text.skip_spaces();
        return text.0.is_empty().then_some((value, true));
    }
    let unit = text.word();
    text.skip_spaces();
    if !text.0.is_empty() {
        return None;
    }
    // CSS's units, 96 pixels an inch.
    let size = match unit {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" | "Q" => 96.0 / 101.6,
        _ => return None,
    };
    Some((value * size, false))
}

/// Numbers parted by spaces and commas, `N` at most, and how many there are; `None` where anything else is among them.
/// Nothing is made for them.
pub(super) fn few<const N: usize>(text: &str) -> Option<([f64; N], usize)> {
    let mut text = Text(text);
    let (mut all, mut count) = ([0.0; N], 0);
    text.skip_spaces();
    while !text.0.is_empty() {
        *all.get_mut(count)? = text.number()?;
        count += 1;
        text.skip_comma();
    }
    Some((all, count))
}

/// A list of transforms, the first the outermost.
pub(super) fn transform(text: &str) -> Option<Affine> {
    let mut text = Text(text);
    let mut all = Affine::IDENTITY;
    text.skip_comma();
    while !text.0.is_empty() {
        let name = text.word();
        text.skip_spaces();
        if !text.eat('(') {
            return None;
        }
        let end = text.0.find(')')?;
        let (numbers, count) = few::<6>(&text.0[..end])?;
        let numbers = &numbers[..count];
        text.0 = &text.0[end + 1..];
        text.skip_comma();
        let origin = Point::new(0.0, 0.0);
        let skew = |degrees: f64| {
            let turned = turn(degrees, origin);
            (turned.xx != 0.0).then(|| turned.yx / turned.xx)
        };
        let next = match (name, numbers) {
            ("matrix", &[xx, yx, xy, yy, x0, y0]) => Affine { xx, xy, yx, yy, x0, y0 },
            ("translate", &[x]) => Affine::translate(x, 0.0),
            ("translate", &[x, y]) => Affine::translate(x, y),
            ("scale", &[by]) => Affine::scale(by, by, (0.0, 0.0)),
            ("scale", &[x, y]) => Affine::scale(x, y, (0.0, 0.0)),
            ("rotate", &[degrees]) => turn(degrees, origin),
            ("rotate", &[degrees, x, y]) => turn(degrees, Point::new(x, y)),
            ("skewX", &[degrees]) => Affine { xy: skew(degrees)?, ..Affine::IDENTITY },
            ("skewY", &[degrees]) => Affine { yx: skew(degrees)?, ..Affine::IDENTITY },
            _ => return None,
        };
        all = next.then(all);
        let held = [all.xx, all.xy, all.yx, all.yy, all.x0, all.y0];
        if held.iter().any(|v| !v.is_finite()) {
            return None;
        }
    }
    Some(all)
}

/// A colour in sRGB, each channel and the alpha 0 to 1: CSS's hexadecimal forms, `rgb()`, `rgba()`, `hsl()` and `hsla()`
/// in either way of writing them, and its names.
pub(super) fn colour(text: &str) -> Option<[f32; 4]> {
    let text = css::trim(text);
    if let Some(digits) = text.strip_prefix('#') {
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        let of = |shift: u32, wide: bool| {
            if wide { (value >> shift & 0xff) as f32 / 255.0 } else { (value >> shift & 0xf) as f32 / 15.0 }
        };
        return match digits.len() {
            3 => Some([of(8, false), of(4, false), of(0, false), 1.0]),
            4 => Some([of(12, false), of(8, false), of(4, false), of(0, false)]),
            6 => Some([of(16, true), of(8, true), of(0, true), 1.0]),
            8 => Some([of(24, true), of(16, true), of(8, true), of(0, true)]),
            _ => None,
        };
    }
    // A function's name, in any capitals, and what is between its brackets.
    let within = |name: &str| {
        let head = text.get(..name.len()).filter(|head| head.eq_ignore_ascii_case(name))?;
        text[head.len()..].strip_suffix(')')
    };
    if let Some(inner) = within("rgba(").or_else(|| within("rgb(")) {
        let channel = |part: &str| match part.strip_suffix('%') {
            Some(percent) => Some((number(percent)? / 100.0).clamp(0.0, 1.0) as f32),
            None => Some((number(part)? / 255.0).clamp(0.0, 1.0) as f32),
        };
        let (all, count, commas) = parts(inner)?;
        let [r, g, b, a] = all;
        // With commas, CSS takes the three as all numbers or all percentages, never the two mixed.
        if commas && !(r.ends_with('%') == g.ends_with('%') && g.ends_with('%') == b.ends_with('%')) {
            return None;
        }
        return match count {
            3 => Some([channel(r)?, channel(g)?, channel(b)?, 1.0]),
            4 => Some([channel(r)?, channel(g)?, channel(b)?, fraction(a)?]),
            _ => None,
        };
    }
    if let Some(inner) = within("hsla(").or_else(|| within("hsl(")) {
        let (all, count, commas) = parts(inner)?;
        // Saturation and lightness as percentages, or, without commas, as the numbers of them.
        let part = |part: &str| {
            let number = match part.strip_suffix('%') {
                Some(percent) => number(percent)?,
                None if !commas => number(part)?,
                None => return None,
            };
            Some((number / 100.0).clamp(0.0, 1.0))
        };
        let [h, s, l, a] = all;
        let alpha = match count {
            3 => 1.0,
            4 => fraction(a)?,
            _ => return None,
        };
        let [r, g, b] = hsl(hue(h)?, part(s)?, part(l)?);
        return Some([r as f32, g as f32, b as f32, alpha]);
    }
    if text.eq_ignore_ascii_case("transparent") {
        return Some([0.0; 4]);
    }
    let &(_, value) = NAMES.iter().find(|(name, _)| name.eq_ignore_ascii_case(text))?;
    Some([16, 8, 0, 32].map(|shift| if shift == 32 { 1.0 } else { (value >> shift & 0xff) as f32 / 255.0 }))
}

/// The parts of a colour's function, in either of CSS's ways of writing them: three or four parted by commas, or three
/// parted by spaces and a fourth after a slash. Whether commas parted them; nothing is made for them. A part is read
/// whole as a number afterwards, so one holding a space or a slash is refused there.
fn parts(inner: &str) -> Option<([&str; 4], usize, bool)> {
    /// One part more.
    fn put<'a>(part: &'a str, all: &mut [&'a str; 4], count: &mut usize) -> Option<()> {
        let part = css::trim(part);
        if part.is_empty() {
            return None;
        }
        *all.get_mut(*count)? = part;
        *count += 1;
        Some(())
    }
    let (mut all, mut count) = ([""; 4], 0);
    let commas = inner.contains(',');
    if commas {
        for part in inner.split(',') {
            put(part, &mut all, &mut count)?;
        }
    } else {
        let (channels, alpha) = inner.split_once('/').map_or((inner, None), |(c, a)| (c, Some(a)));
        let mut three = 0;
        for part in channels.split(css::SPACES).filter(|part| !part.is_empty()) {
            put(part, &mut all, &mut count)?;
            three += 1;
        }
        if three != 3 {
            return None;
        }
        if let Some(alpha) = alpha {
            put(alpha, &mut all, &mut count)?;
        }
    }
    Some((all, count, commas))
}

/// A hue in degrees, of an angle in any of CSS's units; `None` where it is past what a number holds.
fn hue(text: &str) -> Option<f64> {
    let mut text = Text(text);
    let value = text.number()?;
    let unit = text.word();
    let by = [("", 1.0), ("deg", 1.0), ("rad", 180.0 / std::f64::consts::PI), ("grad", 0.9), ("turn", 360.0)]
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(unit))?
        .1;
    let degrees = value * by;
    (text.0.is_empty() && degrees.is_finite()).then_some(degrees)
}

/// The red, green and blue of a hue in degrees, a saturation and a lightness, each of the last two 0 to 1, as CSS has it.
fn hsl(hue: f64, saturation: f64, lightness: f64) -> [f64; 3] {
    let hue = hue.rem_euclid(360.0);
    let each = |n: f64| {
        let k = (n + hue / 30.0) % 12.0;
        let a = saturation * lightness.min(1.0 - lightness);
        lightness - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [each(0.0), each(8.0), each(4.0)]
}

/// What a path being drawn may still make, and the rooms its builder's lists grow into, each charged before it is taken:
/// the segments to spare, the open contour's segments and their room, and the contours put down and theirs. A count
/// may be more than the builder makes (an arc is counted at the most it may be), so a room is never less than its.
pub(super) struct Room<'k> {
    pub(super) spare: u64,
    open: (usize, usize),
    contours: (usize, usize),
    kept: &'k mut Kept,
}

impl<'k> Room<'k> {
    pub(super) const fn new(spare: u64, kept: &'k mut Kept) -> Self {
        Self { spare, open: (0, 0), contours: (0, 0), kept }
    }

    /// `n` segments more in the open contour: counted, and the room its list grows into charged. `Ok(false)` where
    /// fewer than `n` are to spare.
    pub(super) fn segments(&mut self, n: u64) -> Result<bool, ReadError> {
        let Some(left) = self.spare.checked_sub(n) else { return Ok(false) };
        self.spare = left;
        let need = self.open.0.saturating_add(usize::try_from(n).unwrap_or(usize::MAX));
        self.open = (need, self.kept.rooms::<Segment>(self.open.1, need)?);
        Ok(true)
    }

    /// The open contour put down, as a move, a close or the end does, and another begun with nothing in it.
    pub(super) fn put(&mut self) -> Result<(), ReadError> {
        let need = self.contours.0 + 1;
        self.contours = (need, self.kept.rooms::<Contour>(self.contours.1, need)?);
        self.open = (0, 0);
        Ok(())
    }
}

/// The most segments an arc of path data from `from` to `to` is drawn in: a line where a radius is 0 or a number is
/// none, else five quarters of the circle it reaches, grown where its radii are too small to reach its end.
pub(super) fn arc_segments((rx, ry): (f64, f64), from: Point, to: Point) -> u64 {
    let (rx, ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || ![rx, ry, to.x, to.y].iter().all(|v| v.is_finite()) {
        return 1;
    }
    let half = (to - from).length() / 2.0;
    let reach = rx.max(ry) * (half / rx.min(ry)).max(1.0);
    5 * quarter_cubics(reach) as u64
}

/// Path data drawn as far as it can be read, as SVG has it, and whether that was all of it. What it makes is counted
/// and charged in `room`; `None` where its segments run out.
pub(super) fn data(text: &str, room: &mut Room<'_>) -> Result<Option<(Path, bool)>, ReadError> {
    let mut drawing = Drawn { path: Path::build(), at: Point::new(0.0, 0.0), start: Point::new(0.0, 0.0), last: None };
    let mut text = Text(text);
    let mut command = None;
    let mut whole = true;
    loop {
        text.skip_comma();
        let Some(c) = text.0.chars().next() else { break };
        if c.is_ascii_alphabetic() {
            text.0 = &text.0[1..];
            command = Some(c);
            text.skip_spaces();
        } else if matches!(command, None | Some('Z' | 'z')) {
            whole = false;
            break;
        }
        match command.map(|c| drawing.segment(c, &mut text, room)).transpose()?.flatten() {
            Some(true) => {}
            Some(false) => return Ok(None),
            None => {
                whole = false;
                break;
            }
        }
        // Points after a move's first are lines.
        command = command.map(|c| match c {
            'M' => 'L',
            'm' => 'l',
            c => c,
        });
    }
    room.put()?;
    match drawing.path.finish() {
        Ok(path) => Ok(Some((path, whole))),
        // A point no path may have: none of it is drawn.
        Err(_) => Ok(Some((Path::default(), false))),
    }
}

/// The points of a polyline or a polygon (`closed`), drawn as far as they can be read, and whether that was all of them;
/// counted and charged in `room`, and `None` where more segments are asked than are to spare.
pub(super) fn points(text: &str, closed: bool, room: &mut Room<'_>) -> Result<Option<(Path, bool)>, ReadError> {
    let mut text = Text(text);
    let mut path = Path::build();
    let (mut first, mut whole) = (true, true);
    text.skip_spaces();
    while !text.0.is_empty() {
        let x = text.number();
        text.skip_comma();
        let (Some(x), Some(y)) = (x, text.number()) else {
            whole = false;
            break;
        };
        text.skip_comma();
        if first {
            room.put()?;
            path = path.move_to(x, y);
        } else {
            if !room.segments(1)? {
                return Ok(None);
            }
            path = path.line_to(x, y);
        }
        first = false;
    }
    if closed && !first {
        room.put()?;
        path = path.close();
    }
    room.put()?;
    match path.finish() {
        Ok(path) => Ok(Some((path, whole))),
        Err(_) => Ok(Some((Path::default(), false))),
    }
}

/// Path data so far: where the pen is, where its contour started, and the last control point, for the commands that
/// carry a curve on, with whether it was a cubic's.
struct Drawn {
    path: PathBuilder,
    at: Point,
    start: Point,
    last: Option<(Point, bool)>,
}

impl Drawn {
    /// Draws what `command` takes from the front of `text`, counted in `room` before it is drawn. `None` where what it
    /// takes is not there, having drawn nothing; `Some(false)` where its segments are more than are to spare.
    fn segment(&mut self, command: char, text: &mut Text<'_>, room: &mut Room<'_>) -> Result<Option<bool>, ReadError> {
        let from = if command.is_ascii_lowercase() { self.at } else { Point::new(0.0, 0.0) };
        let mut number = || {
            let value = text.number();
            text.skip_comma();
            value
        };
        macro_rules! or_none {
            ($value:expr) => {
                match $value {
                    Some(value) => value,
                    None => return Ok(None),
                }
            };
        }
        let mut point = || Some(from + Point::new(number()?, number()?));
        // A curve carried on sets off as the last came in, if the last was of its kind.
        let carried = |cubic: bool| match self.last {
            Some((control, was)) if was == cubic => self.at * 2.0 - control,
            _ => self.at,
        };
        let path = |this: &mut Self| std::mem::replace(&mut this.path, Path::build());
        let upper = command.to_ascii_uppercase();
        let (end, last) = match upper {
            'M' => {
                let to = or_none!(point());
                room.put()?;
                self.path = path(self).move_to(to.x, to.y);
                self.start = to;
                (to, None)
            }
            'L' => (or_none!(point()), None),
            'H' => (Point::new(from.x + or_none!(number()), self.at.y), None),
            'V' => (Point::new(self.at.x, from.y + or_none!(number())), None),
            letter @ ('C' | 'S') => {
                let first = if letter == 'C' { or_none!(point()) } else { carried(true) };
                let (second, to) = (or_none!(point()), or_none!(point()));
                if !room.segments(1)? {
                    return Ok(Some(false));
                }
                self.path = path(self).cubic_to((first.x, first.y), (second.x, second.y), (to.x, to.y));
                (to, Some((second, true)))
            }
            letter @ ('Q' | 'T') => {
                let control = if letter == 'Q' { or_none!(point()) } else { carried(false) };
                let to = or_none!(point());
                if !room.segments(1)? {
                    return Ok(Some(false));
                }
                self.path = path(self).quadratic_to((control.x, control.y), (to.x, to.y));
                (to, Some((control, false)))
            }
            'A' => {
                let (radii, degrees) = ((or_none!(number()), or_none!(number())), or_none!(number()));
                let mut flag = || {
                    let flag = if text.eat('1') { Some(true) } else { text.eat('0').then_some(false) };
                    text.skip_comma();
                    flag
                };
                let (large, clockwise) = (or_none!(flag()), or_none!(flag()));
                let x = or_none!(text.number());
                text.skip_comma();
                let y = or_none!(text.number());
                text.skip_comma();
                let to = from + Point::new(x, y);
                if !room.segments(arc_segments(radii, self.at, to))? {
                    return Ok(Some(false));
                }
                self.path = path(self).arc_to(radii, degrees, large, clockwise, (to.x, to.y));
                (self.at, self.last) = (to, None);
                return Ok(Some(true));
            }
            'Z' => {
                room.put()?;
                self.path = path(self).close();
                (self.start, None)
            }
            _ => return Ok(None),
        };
        if matches!(upper, 'L' | 'H' | 'V') {
            if !room.segments(1)? {
                return Ok(Some(false));
            }
            self.path = path(self).line_to(end.x, end.y);
        }
        (self.at, self.last) = (end, last);
        Ok(Some(true))
    }
}

/// CSS's colour names.
const NAMES: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];
