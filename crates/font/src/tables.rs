//! The tables that say what a font's glyphs measure: `head`, `maxp`, `hhea` and `hmtx`, `vhea` and `vmtx`, `VORG`, `OS/2`
//! and `post`. Each is read whole once, every count held to its bytes, and what a query will need is kept as places.

use crate::Tag;
use crate::cursor::Cursor;
use crate::error::{FontError, Where, invalid};
use crate::kept::Steps;

/// The least units per em the format allows, and the most.
pub const UNITS_PER_EM: std::ops::RangeInclusive<u16> = 16..=16_384;

/// What `head` says that is kept.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Head {
    pub(crate) units_per_em: u16,
    /// Whether `loca` gives its places in four bytes each, not two.
    pub(crate) long: bool,
}

pub(crate) fn head(mut at: Cursor<'_>) -> Result<Head, FontError> {
    let place = at.place();
    let major = at.u16("its version")?;
    if major != 1 {
        return invalid(place, "the major version", major.into());
    }
    at.skip(2 + 4 + 4, "its version, revision and checksum")?;
    let magic = at.u32("its magic number")?;
    if magic != 0x5F0F_3CF5 {
        return invalid(place, "the magic number", magic.into());
    }
    at.skip(2, "its flags")?;
    let units_per_em = at.u16("its units per em")?;
    if !UNITS_PER_EM.contains(&units_per_em) {
        return invalid(place, "the units per em", units_per_em.into());
    }
    at.skip(8 + 8 + 8 + 2 + 2 + 2, "its dates, box and style")?;
    let index_to_loc = at.u16("the form of its glyphs' places")?;
    if index_to_loc > 1 {
        return invalid(place, "the form of its glyphs' places", index_to_loc.into());
    }
    let data = at.u16("the form of its glyphs' data")?;
    if data != 0 {
        return invalid(place, "the form of its glyphs' data", data.into());
    }
    Ok(Head { units_per_em, long: index_to_loc == 1 })
}

/// `maxp`'s count of glyphs, at least 1, glyph 0 being the one drawn for a character the font lacks.
pub(crate) fn maxp(mut at: Cursor<'_>) -> Result<u16, FontError> {
    let place = at.place();
    let version = at.u32("its version")?;
    if version != 0x0000_5000 && version != 0x0001_0000 {
        return invalid(place, "the version", version.into());
    }
    let glyphs = at.u16("its count of glyphs")?;
    if glyphs == 0 {
        return invalid(place, "the count of glyphs", 0);
    }
    Ok(glyphs)
}

/// The header of a direction's metrics (`hhea` or `vhea`): the line's three numbers and how many glyphs have an advance
/// of their own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineHeader {
    pub(crate) ascender: i16,
    pub(crate) descender: i16,
    pub(crate) line_gap: i16,
    pub(crate) long: u16,
}

pub(crate) fn line_header(mut at: Cursor<'_>, glyphs: u16) -> Result<LineHeader, FontError> {
    let place = at.place();
    let version = at.u32("its version")?;
    let known = if place == Where::Table(Tag(*b"hhea")) {
        version == 0x0001_0000
    } else {
        version == 0x0001_0000 || version == 0x0001_1000
    };
    if !known {
        return invalid(place, "the version", version.into());
    }
    let ascender = at.i16("its ascender")?;
    let descender = at.i16("its descender")?;
    let line_gap = at.i16("its line gap")?;
    at.skip(2 + 2 + 2 + 2 + 2 + 2 + 2 + 8, "its extents, caret and reserved fields")?;
    let format = at.i16("the form of its metrics")?;
    if format != 0 {
        return invalid(place, "the form of its metrics", format as u16 as u64);
    }
    let long = at.u16("its count of advances")?;
    if long == 0 || long > glyphs {
        return invalid(place, "the count of advances", long.into());
    }
    Ok(LineHeader { ascender, descender, line_gap, long })
}

/// Where a direction's advances are: `long` of four bytes, then one side bearing of two for each other glyph.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Advances {
    pub(crate) start: usize,
    pub(crate) long: u16,
}

/// The advances table (`hmtx` or `vmtx`), held to hold what its header says before it is read.
pub(crate) fn advances(at: Cursor<'_>, long: u16, glyphs: u16) -> Result<Advances, FontError> {
    let needed = 4 * u64::from(long) + 2 * u64::from(glyphs - long);
    at.holds(needed, 1, "the metrics its glyphs need")?;
    Ok(Advances { start: at.start(), long })
}

/// `VORG`: the vertical origins that differ from its default, by glyph.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Origins {
    pub(crate) start: usize,
    pub(crate) count: u16,
    pub(crate) default: i16,
}

pub(crate) fn origins(mut at: Cursor<'_>, glyphs: u16, steps: &mut Steps) -> Result<Origins, FontError> {
    let place = at.place();
    let major = at.u16("its version")?;
    if major != 1 {
        return invalid(place, "the major version", major.into());
    }
    at.skip(2, "its minor version")?;
    let default = at.i16("its default origin")?;
    let count = at.u16("its count of origins")?;
    at.holds(count.into(), 4, "its origins")?;
    let start = at.position();
    let mut before = None;
    for _ in 0..count {
        steps.take(1, place)?;
        let glyph = at.u16("a glyph")?;
        at.skip(2, "an origin")?;
        if glyph >= glyphs || before.is_some_and(|before| glyph <= before) {
            return invalid(place, "a glyph past the count, or out of order", glyph.into());
        }
        before = Some(glyph);
    }
    Ok(Origins { start, count, default })
}

/// What a font measures, in its units per em, y up from the baseline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metrics {
    /// Units per em, which every other number is in.
    pub units_per_em: u16,
    /// How far the line rises above the baseline: `OS/2`'s where the font says to use it, else `hhea`'s.
    pub ascender: i16,
    /// How far it falls below, negative below the baseline.
    pub descender: i16,
    /// The gap between one line and the next.
    pub line_gap: i16,
    /// The height of a lowercase x, where `OS/2` says it.
    pub x_height: Option<i16>,
    /// The height of a capital, where `OS/2` says it.
    pub cap_height: Option<i16>,
    /// The underline's place and thickness, from `post`.
    pub underline: Option<(i16, i16)>,
    /// The strikeout's place and thickness, from `OS/2`.
    pub strikeout: Option<(i16, i16)>,
    /// The slant of its italic, in degrees as 16.16 fixed, counterclockwise from vertical; 0 where it has no `post`.
    pub italic_angle: i32,
    /// Its weight, 1 to 1,000, where `OS/2` says it.
    pub weight: Option<u16>,
    /// The vertical line's ascender, descender and gap, where it has `vhea`.
    pub vertical: Option<(i16, i16, i16)>,
}

/// What `OS/2` says that is kept.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Os2 {
    pub(crate) weight: u16,
    pub(crate) strikeout: (i16, i16),
    pub(crate) typo: (i16, i16, i16),
    pub(crate) use_typo: bool,
    pub(crate) heights: Option<(i16, i16)>,
}

pub(crate) fn os2(at: Cursor<'_>) -> Result<Os2, FontError> {
    let place = at.place();
    let version = at.at(0, "its version")?.u16("its version")?;
    let length = match version {
        0 => 78,
        1 => 86,
        2..=4 => 96,
        5 => 100,
        _ => return invalid(place, "the version", version.into()),
    };
    at.holds(length, 1, "the fields its version has")?;
    let field = |offset: u64| at.at(offset, "a field").and_then(|mut it| it.i16("a field"));
    let weight = field(4)? as u16;
    let strikeout = (field(28)?, field(26)?);
    let selection = field(62)? as u16;
    let typo = (field(68)?, field(70)?, field(72)?);
    let heights = if version >= 2 { Some((field(86)?, field(88)?)) } else { None };
    Ok(Os2 { weight, strikeout, typo, use_typo: selection & 0x80 != 0, heights })
}

/// What `post` says that is kept: the italic angle and the underline, and whether it names its glyphs, which is not read.
pub(crate) fn post(mut at: Cursor<'_>) -> Result<(i32, (i16, i16), bool), FontError> {
    let place = at.place();
    let version = at.u32("its version")?;
    let names = match version {
        0x0001_0000 | 0x0003_0000 => false,
        0x0002_0000 | 0x0002_5000 => true,
        _ => return invalid(place, "the version", version.into()),
    };
    let angle = at.i32("its italic angle")?;
    let underline = (at.i16("its underline's place")?, at.i16("its underline's thickness")?);
    at.skip(4 + 16, "its pitch and memory fields")?;
    Ok((angle, underline, names))
}
