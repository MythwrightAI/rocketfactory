//! `cmap`: from characters to glyphs. One subtable that maps Unicode is chosen by a fixed order and read whole, every
//! glyph it can give checked to be below the glyph count, so a lookup never meets a glyph the font lacks; the subtable
//! of variation sequences is read whole beside it. The other subtables are held to lie within the table, and passed
//! over: a font maps a character once.

use crate::cursor::Cursor;
use crate::error::{FontError, Where, invalid, not_yet};
use crate::kept::{Kept, Steps};
use crate::names::MAC_ROMAN;

/// The subtable a font's characters are mapped by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CmapUsed {
    /// Its platform.
    pub platform: u16,
    /// Its encoding on that platform.
    pub encoding: u16,
    /// Its format.
    pub format: u16,
}

/// Where a chosen subtable's arrays are in the file.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Map {
    /// Format 0: a glyph for each of 256 codes, a byte each.
    Bytes { start: usize },
    /// Format 6: a glyph for each of `count` codes from `first`.
    Trimmed { start: usize, first: u16, count: u16 },
    /// Format 4: segments of codes, by their four arrays.
    Segments { ends: usize, count: u16 },
    /// Format 12: groups of characters, each mapped to a run of glyphs.
    Groups { start: usize, count: u32 },
}

/// What a lookup needs of `cmap`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cmap {
    pub(crate) used: CmapUsed,
    map: Map,
    /// Where the subtable of variation sequences' records are, and how many.
    variants: Option<(usize, usize, u32)>,
}

/// The order subtables are preferred in, by platform and encoding: lower first. `None` for one that maps no Unicode.
fn rank(platform: u16, encoding: u16) -> Option<u8> {
    match (platform, encoding) {
        (3, 10) => Some(0),
        (0, 6) => Some(1),
        (0, 4) => Some(2),
        (3, 1) => Some(3),
        (0, 3) => Some(4),
        (0, 2) => Some(5),
        (0, 1) => Some(6),
        (0, 0) => Some(7),
        (3, 0) => Some(8),
        (1, 0) => Some(9),
        _ => None,
    }
}

pub(crate) fn read(at: Cursor<'_>, glyphs: u16, kept: &mut Kept, steps: &mut Steps) -> Result<Cmap, FontError> {
    let place = at.place();
    let mut header = at;
    let version = header.u16("its version")?;
    if version != 0 {
        return invalid(place, "the version", version.into());
    }
    let count = header.u16("its count of subtables")?;
    header.holds(count.into(), 8, "its records of subtables")?;
    let mut chosen: Option<(u8, u16, u16, u32)> = None;
    let mut variants = None;
    for _ in 0..count {
        steps.take(1, place)?;
        let platform = header.u16("a subtable's platform")?;
        let encoding = header.u16("a subtable's encoding")?;
        let offset = header.u32("a subtable's place")?;
        at.part(offset.into(), 2, "a subtable its record gives")?;
        if (platform, encoding) == (0, 5) {
            variants.get_or_insert(offset);
        } else if let Some(rank) = rank(platform, encoding)
            && chosen.is_none_or(|(held, ..)| rank < held)
        {
            chosen = Some((rank, platform, encoding, offset));
        }
    }
    let Some((_, platform, encoding, offset)) = chosen else {
        return invalid(place, "the count of subtables that map Unicode", 0);
    };
    let mut sub = at.rest_from(offset.into(), "a subtable")?;
    let format = sub.u16("a subtable's format")?;
    let map = match format {
        0 => bytes(sub, glyphs, steps)?,
        4 => segments(sub, glyphs, steps)?,
        6 => trimmed(sub, glyphs, steps)?,
        12 => groups(sub, glyphs, steps)?,
        _ => return not_yet(place, "the format of the subtable used", format.into()),
    };
    let variants = match variants {
        Some(offset) => {
            Some(sequences(at.rest_from(offset.into(), "the subtable of variation sequences")?, glyphs, kept, steps)?)
        }
        None => None,
    };
    Ok(Cmap { used: CmapUsed { platform, encoding, format }, map, variants })
}

fn bytes(mut sub: Cursor<'_>, glyphs: u16, steps: &mut Steps) -> Result<Map, FontError> {
    sub.skip(4, "its length and language")?;
    sub.holds(256, 1, "its 256 glyphs")?;
    steps.take(256, sub.place())?;
    let start = sub.position();
    for _ in 0..256 {
        let glyph = sub.u8("a glyph")?;
        if u16::from(glyph) >= glyphs {
            return invalid(sub.place(), "a character's glyph, past the count", glyph.into());
        }
    }
    Ok(Map::Bytes { start })
}

fn trimmed(mut sub: Cursor<'_>, glyphs: u16, steps: &mut Steps) -> Result<Map, FontError> {
    sub.skip(4, "its length and language")?;
    let first = sub.u16("its first code")?;
    let count = sub.u16("its count of codes")?;
    if u32::from(first) + u32::from(count) > 0x1_0000 {
        return invalid(sub.place(), "the last code of a trimmed subtable", u64::from(first) + u64::from(count) - 1);
    }
    sub.holds(count.into(), 2, "its glyphs")?;
    steps.take(count.into(), sub.place())?;
    let start = sub.position();
    for _ in 0..count {
        let glyph = sub.u16("a glyph")?;
        if glyph >= glyphs {
            return invalid(sub.place(), "a character's glyph, past the count", glyph.into());
        }
    }
    Ok(Map::Trimmed { start, first, count })
}

/// Format 4. Its length field is not used as a bound, since a subtable over 64 KiB cannot say its length in it: every
/// read is held to the end of `cmap`. The segments must ascend and lie apart, the last ending at U+FFFF, so at most
/// 65,536 characters are walked; the last segment, where it only marks the end, maps nothing.
fn segments(mut sub: Cursor<'_>, glyphs: u16, steps: &mut Steps) -> Result<Map, FontError> {
    let place = sub.place();
    sub.skip(4, "its length and language")?;
    let doubled = sub.u16("its count of segments")?;
    if doubled == 0 || doubled % 2 != 0 {
        return invalid(place, "twice the count of segments", doubled.into());
    }
    let count = doubled / 2;
    sub.skip(6, "its search fields")?;
    sub.holds(u64::from(count) * 8 + 2, 1, "its four arrays of segments")?;
    steps.take(count.into(), place)?;
    let ends = sub.position();
    let n = usize::from(count);
    let field = |array: usize, i: usize| {
        sub.at((array + 2 * i - sub.start()) as u64, "a segment").and_then(|mut it| it.u16("a segment"))
    };
    let (starts, deltas, ranges) = (ends + 2 * n + 2, ends + 4 * n + 2, ends + 6 * n + 2);
    let mut before: Option<u16> = None;
    for i in 0..n {
        let (end, start, delta, range) = (field(ends, i)?, field(starts, i)?, field(deltas, i)?, field(ranges, i)?);
        if start > end {
            return invalid(place, "the first character of a segment that ends before it", start.into());
        }
        if before.is_some_and(|before| start <= before) {
            return invalid(
                place,
                "the first character of a segment out of order or overlapping the one before",
                start.into(),
            );
        }
        before = Some(end);
        if i == n - 1 {
            if end != 0xFFFF {
                return invalid(place, "the last segment's end", end.into());
            }
            if start == 0xFFFF {
                continue;
            }
        }
        let span = u32::from(end - start);
        if range == 0 {
            // The glyphs run on from the first, so the first and the length bound them all, a run that wraps past
            // 65,535 included.
            let last = u32::from(start.wrapping_add(delta)) + span;
            if last >= u32::from(glyphs) {
                return invalid(place, "the last glyph a segment's characters map to, past the count", last.into());
            }
        } else {
            // Each character's entry in the glyph array is its own, so each is checked.
            steps.take(u64::from(span) + 1, place)?;
            let first = (ranges + 2 * i - sub.start()) as u64 + u64::from(range);
            for k in 0..=u64::from(span) {
                let entry = sub
                    .at(first + 2 * k, "a character's place in the glyph array")
                    .and_then(|mut it| it.u16("a character's place in the glyph array"))?;
                let glyph = if entry == 0 { 0 } else { entry.wrapping_add(delta) };
                if glyph >= glyphs {
                    return invalid(place, "a character's glyph, past the count", glyph.into());
                }
            }
        }
    }
    Ok(Map::Segments { ends, count })
}

fn groups(mut sub: Cursor<'_>, glyphs: u16, steps: &mut Steps) -> Result<Map, FontError> {
    let place = sub.place();
    sub.skip(2 + 4 + 4, "its length and language")?;
    let count = sub.u32("its count of groups")?;
    sub.holds(count.into(), 12, "its groups")?;
    steps.take(count.into(), place)?;
    let start = sub.position();
    let mut before: Option<u32> = None;
    for _ in 0..count {
        let first = sub.u32("a group's first character")?;
        let last = sub.u32("a group's last character")?;
        let glyph = sub.u32("a group's first glyph")?;
        if first > last || last > 0x10_FFFF {
            return invalid(place, "the last character of a group", last.into());
        }
        if before.is_some_and(|before| first <= before) {
            return invalid(
                place,
                "the first character of a group out of order or overlapping the one before",
                first.into(),
            );
        }
        before = Some(last);
        let end = u64::from(glyph) + u64::from(last - first);
        if end >= u64::from(glyphs) {
            return invalid(place, "the last glyph a group's characters map to, past the count", end);
        }
    }
    Ok(Map::Groups { start, count })
}

/// Format 14, read whole. A table of default or other sequences may be shared by several selectors: each is checked
/// once, the places of all of them gathered, sorted and the same ones let go.
fn sequences(
    mut sub: Cursor<'_>,
    glyphs: u16,
    kept: &mut Kept,
    steps: &mut Steps,
) -> Result<(usize, usize, u32), FontError> {
    let place = sub.place();
    let start = sub.start();
    let format = sub.u16("the variation subtable's format")?;
    if format != 14 {
        return invalid(place, "the format of the subtable of variation sequences", format.into());
    }
    sub.skip(4, "its length")?;
    let count = sub.u32("its count of selectors")?;
    sub.holds(count.into(), 11, "its selectors")?;
    steps.take(count.into(), place)?;
    let records = sub.position();
    let tables = 2 * count as usize;
    kept.things::<(bool, u32)>(tables)?;
    let mut places: Vec<(bool, u32)> = Vec::with_capacity(tables);
    let mut before: Option<u32> = None;
    for _ in 0..count {
        let selector = sub.u24("a selector")?;
        if selector > 0x10_FFFF || before.is_some_and(|before| selector <= before) {
            return invalid(place, "a selector past U+10FFFF, or out of order", selector.into());
        }
        before = Some(selector);
        for default in [true, false] {
            let offset = sub.u32("a selector's table")?;
            if offset != 0 {
                places.push((default, offset));
            }
        }
    }
    // Sorting n places takes about n times the bits of n steps.
    let sorting = places.len() as u64 * u64::from(usize::BITS - places.len().leading_zeros());
    steps.take(sorting, place)?;
    places.sort_unstable();
    places.dedup();
    for &(default, offset) in &places {
        let table = sub.rest_from(offset.into(), "a selector's table")?;
        if default { default_sequences(table, steps)? } else { other_sequences(table, glyphs, steps)? }
    }
    kept.release((tables * size_of::<(bool, u32)>()) as u64);
    Ok((start, records, count))
}

fn default_sequences(mut table: Cursor<'_>, steps: &mut Steps) -> Result<(), FontError> {
    let place = table.place();
    let count = table.u32("a count of ranges")?;
    table.holds(count.into(), 4, "its ranges")?;
    steps.take(count.into(), place)?;
    let mut before: Option<u32> = None;
    for _ in 0..count {
        let first = table.u24("a range's first character")?;
        let more = table.u8("a range's count")?;
        let last = first + u32::from(more);
        if last > 0x10_FFFF || before.is_some_and(|before| first <= before) {
            return invalid(place, "the first character of a range of default sequences", first.into());
        }
        before = Some(last);
    }
    Ok(())
}

fn other_sequences(mut table: Cursor<'_>, glyphs: u16, steps: &mut Steps) -> Result<(), FontError> {
    let place = table.place();
    let count = table.u32("a count of sequences")?;
    table.holds(count.into(), 5, "its sequences")?;
    steps.take(count.into(), place)?;
    let mut before: Option<u32> = None;
    for _ in 0..count {
        let character = table.u24("a sequence's character")?;
        let glyph = table.u16("a sequence's glyph")?;
        if character > 0x10_FFFF || before.is_some_and(|before| character <= before) {
            return invalid(place, "the character of a sequence", character.into());
        }
        if glyph >= glyphs {
            return invalid(place, "a sequence's glyph, past the count", glyph.into());
        }
        before = Some(character);
    }
    Ok(())
}

/// A number of a part already checked, read where it is.
fn u16_at(bytes: &[u8], at: usize) -> Result<u16, FontError> {
    bytes.get(at..at + 2).map(|it| u16::from_be_bytes([it[0], it[1]])).ok_or(CHECKED)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, FontError> {
    bytes.get(at..at + 4).map(|it| u32::from_be_bytes([it[0], it[1], it[2], it[3]])).ok_or(CHECKED)
}

fn u24_at(bytes: &[u8], at: usize) -> Result<u32, FontError> {
    bytes.get(at..at + 3).map(|it| u32::from_be_bytes([0, it[0], it[1], it[2]])).ok_or(CHECKED)
}

/// What a lookup says if a part the read checked is not there after all: a fault of ours, said, never a panic.
const CHECKED: FontError =
    FontError::Truncated { place: Where::Table(crate::Tag(*b"cmap")), what: "a part the read checked" };

/// The first of `count` entries of `size` bytes from `start` whose key (read by `key`) is at least `wanted`.
fn search(count: usize, mut key: impl FnMut(usize) -> Result<u32, FontError>, wanted: u32) -> Result<usize, FontError> {
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = low + (high - low) / 2;
        if key(middle)? < wanted { low = middle + 1 } else { high = middle }
    }
    Ok(low)
}

impl Cmap {
    /// The glyph for `c`, or `None` where the font maps it to none.
    pub(crate) fn glyph(&self, bytes: &[u8], c: char) -> Result<Option<u16>, FontError> {
        let code = match self.used {
            CmapUsed { platform: 1, .. } => match roman(c) {
                Some(code) => code,
                None => return Ok(None),
            },
            _ => c as u32,
        };
        let found = self.code(bytes, code)?;
        if found.is_none() && self.used.platform == 3 && self.used.encoding == 0 && code <= 0xFF {
            // A symbol font maps its codes from U+F000.
            return self.code(bytes, 0xF000 + code);
        }
        Ok(found)
    }

    fn code(&self, bytes: &[u8], code: u32) -> Result<Option<u16>, FontError> {
        let glyph = match self.map {
            Map::Bytes { start } => {
                if code > 0xFF {
                    return Ok(None);
                }
                bytes.get(start + code as usize).copied().map(u16::from).ok_or(CHECKED)?
            }
            Map::Trimmed { start, first, count } => {
                let Some(i) = code.checked_sub(first.into()).filter(|i| *i < u32::from(count)) else { return Ok(None) };
                u16_at(bytes, start + 2 * i as usize)?
            }
            Map::Segments { ends, count } => {
                if code > 0xFFFF {
                    return Ok(None);
                }
                let n = usize::from(count);
                let i = search(n, |i| u16_at(bytes, ends + 2 * i).map(u32::from), code)?;
                if i >= n {
                    return Ok(None);
                }
                let (starts, deltas, ranges) = (ends + 2 * n + 2, ends + 4 * n + 2, ends + 6 * n + 2);
                let start = u16_at(bytes, starts + 2 * i)?;
                if code < u32::from(start) || (i == n - 1 && start == 0xFFFF) {
                    return Ok(None);
                }
                let delta = u16_at(bytes, deltas + 2 * i)?;
                let range = u16_at(bytes, ranges + 2 * i)?;
                if range == 0 {
                    (code as u16).wrapping_add(delta)
                } else {
                    let at = ranges + 2 * i + usize::from(range) + 2 * (code - u32::from(start)) as usize;
                    match u16_at(bytes, at)? {
                        0 => 0,
                        entry => entry.wrapping_add(delta),
                    }
                }
            }
            Map::Groups { start, count } => {
                let n = count as usize;
                let i = search(n, |i| u32_at(bytes, start + 12 * i + 4), code)?;
                if i >= n {
                    return Ok(None);
                }
                let first = u32_at(bytes, start + 12 * i)?;
                if code < first {
                    return Ok(None);
                }
                (u32_at(bytes, start + 12 * i + 8)? + (code - first)) as u16
            }
        };
        Ok((glyph != 0).then_some(glyph))
    }

    /// The glyph for `c` followed by `selector`: the font's usual glyph for `c` where the sequence is a default one, the
    /// sequence's own where it gives one, and `None` where the font names no such sequence.
    pub(crate) fn variant(&self, bytes: &[u8], c: char, selector: char) -> Result<Option<u16>, FontError> {
        let Some((start, records, count)) = self.variants else { return Ok(None) };
        let n = count as usize;
        let i = search(n, |i| u24_at(bytes, records + 11 * i), selector as u32)?;
        if i >= n || u24_at(bytes, records + 11 * i)? != selector as u32 {
            return Ok(None);
        }
        let code = c as u32;
        let default = u32_at(bytes, records + 11 * i + 3)? as usize;
        if default != 0 {
            let table = start + default;
            let ranges = u32_at(bytes, table)? as usize;
            let j = search(
                ranges,
                |j| {
                    Ok(u24_at(bytes, table + 4 + 4 * j)?
                        + u32::from(bytes.get(table + 4 + 4 * j + 3).copied().ok_or(CHECKED)?))
                },
                code,
            )?;
            if j < ranges && u24_at(bytes, table + 4 + 4 * j)? <= code {
                return self.glyph(bytes, c);
            }
        }
        let other = u32_at(bytes, records + 11 * i + 7)? as usize;
        if other != 0 {
            let table = start + other;
            let mappings = u32_at(bytes, table)? as usize;
            let j = search(mappings, |j| u24_at(bytes, table + 4 + 5 * j), code)?;
            if j < mappings && u24_at(bytes, table + 4 + 5 * j)? == code {
                return Ok(Some(u16_at(bytes, table + 4 + 5 * j + 3)?));
            }
        }
        Ok(None)
    }
}

/// The Macintosh Roman code for `c`, where it has one.
fn roman(c: char) -> Option<u32> {
    if (c as u32) < 0x80 {
        return Some(c as u32);
    }
    MAC_ROMAN.iter().position(|it| *it == c).map(|i| 0x80 + i as u32)
}
