//! `CFF `: CFF's outlines, a name-keyed font or a CID-keyed one. Its header and INDEXes, the top DICT, the `charset`
//! (formats 0, 1 and 2, its glyph count equal to `maxp`'s and every string id one the font has), the Private DICTs and
//! their subroutines, and for a CID font its Font DICTs and FDSelect (formats 0 and 3), are each read whole, and every
//! glyph's charstring is run at read through a pen that keeps nothing.
//!
//! `FontMatrix` is read as exact decimals and must be a scale with no skew and no shift, each axis 1 over the units per
//! em to one part in 1,000, the top DICT's times a Font DICT's where both give one: the format's default, 0.001, only
//! where neither does, and then only at 1,000 units. A `seac`'s codes go through the Standard Encoding to a string id
//! and from it to a glyph by the `charset`, the lowest glyph where several have that name, and `seac` in a CID font is
//! refused.

mod charstring;
mod dict;
mod index;
mod standard;

pub use charstring::SUBROUTINE_DEPTH;

use charstring::{Budget, Context, Machine, Seac};
use dict::{Decimal, Operand};
use index::Index;

use crate::cursor::Cursor;
use crate::error::{FontError, Where, invalid, not_yet};
use crate::fixed::Point;
use crate::kept::{Kept, Steps};
use crate::pen::{Counting, Pen};
use crate::{FontLimits, Tag};

mod two;
pub(crate) use two::Two;
const CFF: Tag = Tag(*b"CFF ");
const TABLE: Where = Where::Table(CFF);

/// What drawing a CFF face's glyphs needs.
#[derive(Clone, Debug)]
pub(crate) struct Cff {
    pub(crate) work: Vec<u32>,
    charstrings: Index,
    global: Index,
    /// A name-keyed font's subroutines, or each Font DICT's in a CID font.
    locals: Box<[Option<Index>]>,
    select: Option<Select>,
    charset: Charset,
    /// Each string id a glyph is named by, and the glyph, sorted on both: made for a font with a `seac`, so the glyphs
    /// of one name stand lowest first.
    names: Box<[(u16, u16)]>,
}

/// A CID font's FDSelect.
#[derive(Clone, Copy, Debug)]
enum Select {
    Bytes(usize),
    Ranges { start: usize, count: u16 },
    Wide { start: usize, count: usize },
}

/// A `charset`.
#[derive(Clone, Copy, Debug)]
enum Charset {
    IsoAdobe,
    Listed { start: usize, format: u8 },
}

/// What a DICT says that is read.
#[derive(Clone, Copy, Debug, Default)]
struct Said {
    store: Option<i32>,
    vs: Option<i32>,
    charset: Option<i32>,
    charstrings: Option<i32>,
    private: Option<(i32, i32)>,
    matrix: Option<[Decimal; 6]>,
    cid: bool,
    fonts: Option<i32>,
    select: Option<i32>,
    subrs: Option<i32>,
}

/// Each whole operand of an operator that takes `N`.
fn whole<const N: usize>(operands: &[Operand], place: Where) -> Result<[i32; N], FontError> {
    let mut out = [0; N];
    if operands.len() != N {
        return invalid(place, "a DICT's count of operands to an operator it reads", operands.len() as u64);
    }
    for (out, operand) in out.iter_mut().zip(operands) {
        match operand {
            Operand::Whole(value) => *out = *value,
            Operand::Real(_) => return invalid(place, "a DICT's operand that must be whole, given as a real", 0),
        }
    }
    Ok(out)
}

/// What a DICT says, each operator read once.
fn said(at: Cursor<'_>, steps: &mut Steps) -> Result<Said, FontError> {
    read_dict(at, steps, None)
}
fn read_dict(at: Cursor<'_>, steps: &mut Steps, store: Option<&crate::store::Store>) -> Result<Said, FontError> {
    let place = at.place();
    let mut said = Said::default();
    let mut seen = [false; 10];
    dict::walk(at, steps, store, |op, operands| {
        let key = match op {
            22 => 8,
            24 => 9,
            23 => return not_yet(place, "a blended Private DICT hint", 23),
            15 => 0,
            17 => 1,
            18 => 2,
            1207 => 3,
            1230 => 4,
            1236 => 5,
            1237 => 6,
            19 => 7,
            1206 if whole::<1>(operands, place)? != [2] => {
                return not_yet(place, "the type of its charstrings", whole::<1>(operands, place)?[0] as u64);
            }
            1205 if whole::<1>(operands, place)? != [0] => {
                return not_yet(place, "its paint type, which strokes its outlines", 0);
            }
            1220 => return not_yet(place, "a font made from another by SyntheticBase", 0),
            _ => return Ok(()),
        };
        if std::mem::replace(&mut seen[key], true) {
            return invalid(place, "an operator a DICT gives twice", op.into());
        }
        match op {
            22 => said.vs = Some(whole::<1>(operands, place)?[0]),
            24 => said.store = Some(whole::<1>(operands, place)?[0]),
            15 => said.charset = Some(whole::<1>(operands, place)?[0]),
            17 => said.charstrings = Some(whole::<1>(operands, place)?[0]),
            18 => said.private = Some(whole::<2>(operands, place)?.into()),
            1207 => {
                if operands.len() != 6 {
                    return invalid(place, "a DICT's count of operands to an operator it reads", operands.len() as u64);
                }
                let mut matrix = [Decimal::whole(0); 6];
                for (out, operand) in matrix.iter_mut().zip(operands) {
                    *out = operand.decimal();
                }
                said.matrix = Some(matrix);
            }
            1230 => {
                whole::<3>(operands, place)?;
                said.cid = true;
            }
            1236 => said.fonts = Some(whole::<1>(operands, place)?[0]),
            1237 => said.select = Some(whole::<1>(operands, place)?[0]),
            _ => said.subrs = Some(whole::<1>(operands, place)?[0]),
        }
        Ok(())
    })?;
    Ok(said)
}

/// A place a DICT gives, from the start of the table, which may not be below it.
fn offset(value: i32, what: &'static str) -> Result<u64, FontError> {
    u64::try_from(value).or_else(|_| invalid(TABLE, what, value as u64))
}

/// `FontMatrix` held to 1 over the units per em.
fn matrix(top: Option<[Decimal; 6]>, font: Option<[Decimal; 6]>, units: u16) -> Result<(), FontError> {
    let scale = |m: [Decimal; 6]| {
        if [m[1], m[2], m[4], m[5]].iter().all(|it| it.is_zero()) {
            Ok((m[0], m[3]))
        } else {
            not_yet(TABLE, "a FontMatrix that skews or moves, with units per em of", units.into())
        }
    };
    let (across, up) = match (top, font) {
        (None, None) if units == 1000 => return Ok(()),
        (None, None) => return not_yet(TABLE, "the units per em, with the default FontMatrix of 0.001", units.into()),
        (Some(m), None) | (None, Some(m)) => scale(m)?,
        (Some(top), Some(font)) => {
            let (top, font) = (scale(top)?, scale(font)?);
            (top.0.times(font.0), top.1.times(font.1))
        }
    };
    if across.is_one_over(units) && up.is_one_over(units) {
        Ok(())
    } else {
        not_yet(TABLE, "a FontMatrix other than 1 over the units per em, which are", units.into())
    }
}

/// The subroutines of the Private DICT of `size` bytes at `place`.
fn private(at: Cursor<'_>, size: i32, place: i32, steps: &mut Steps) -> Result<Option<Index>, FontError> {
    let (size, place) = (offset(size, "a Private DICT's size")?, offset(place, "a Private DICT's place")?);
    let said = said(at.part(place, size, "a Private DICT")?, steps)?;
    match said.subrs {
        Some(subrs) => {
            let mut subrs = at.at(place + offset(subrs, "the place of its subroutines")?, "its subroutines")?;
            Index::read(&mut subrs, steps, "the count of its subroutines").map(Some)
        }
        None => Ok(None),
    }
}

/// Reads `CFF ` whole and runs every glyph's charstring, giving what drawing needs and whether it has hints.
pub(crate) fn read(
    at: Cursor<'_>,
    glyphs: u16,
    units: u16,
    limits: &FontLimits,
    kept: &mut Kept,
    steps: &mut Steps,
) -> Result<(Cff, bool), FontError> {
    let mut header = at;
    let major = header.u8("its version")?;
    if major != 1 {
        return invalid(TABLE, "the major version", major.into());
    }
    header.skip(1, "its version")?;
    let size = header.u8("its header's size")?;
    let mut indexes = at.at(size.into(), "its header")?;
    if size < 4 {
        return invalid(TABLE, "its header's size", size.into());
    }
    let names = Index::read(&mut indexes, steps, "the count of its names")?;
    if names.count != 1 {
        return invalid(TABLE, "the count of fonts it holds", names.count.into());
    }
    let tops = Index::read(&mut indexes, steps, "the count of its top DICTs")?;
    if tops.count != 1 {
        return invalid(TABLE, "the count of its top DICTs", tops.count.into());
    }
    let strings = Index::read(&mut indexes, steps, "the count of its strings")?;
    let global = Index::read(&mut indexes, steps, "the count of its global subroutines")?;
    let item = |index: Index, i: u32| -> Result<Cursor<'_>, FontError> {
        let (start, end) = index.item(at.file(), i).ok_or_else(|| at.cut("an item of an INDEX"))?;
        at.part((start - at.start()) as u64, (end - start) as u64, "an item of an INDEX")
    };
    let top = said(item(tops, 0)?, steps)?;

    let Some(charstrings) = top.charstrings else {
        return invalid(TABLE, "the place of its charstrings, which it lacks", 0);
    };
    let mut place = at.at(offset(charstrings, "the place of its charstrings")?, "its charstrings")?;
    let charstrings = Index::read(&mut place, steps, "the count of its charstrings")?;
    if charstrings.count != u32::from(glyphs) {
        return invalid(TABLE, "the count of glyphs its charstrings give", charstrings.count.into());
    }
    let charset = charset(at, top.charset.unwrap_or(0), glyphs, strings.count, top.cid, steps)?;

    let (locals, select) = if top.cid {
        let (Some(fonts), Some(select)) = (top.fonts, top.select) else {
            return invalid(TABLE, "the places of a CID font's Font DICTs and FDSelect, which it lacks", 0);
        };
        let mut place = at.at(offset(fonts, "the place of its Font DICTs")?, "its Font DICTs")?;
        let fonts = Index::read(&mut place, steps, "the count of its Font DICTs")?;
        if fonts.count == 0 || fonts.count > 256 {
            return invalid(TABLE, "the count of its Font DICTs", fonts.count.into());
        }
        kept.things::<Option<Index>>(fonts.count as usize)?;
        let mut locals = Vec::with_capacity(fonts.count as usize);
        for i in 0..fonts.count {
            let font = said(item(fonts, i)?, steps)?;
            matrix(top.matrix, font.matrix, units)?;
            locals.push(match font.private {
                Some((size, place)) => private(at, size, place, steps)?,
                None => None,
            });
        }
        let select = select_read(at, offset(select, "the place of its FDSelect")?, glyphs, fonts.count, steps)?;
        (locals.into_boxed_slice(), Some(select))
    } else {
        matrix(top.matrix, None, units)?;
        kept.things::<Option<Index>>(1)?;
        let local = match top.private {
            Some((size, place)) => private(at, size, place, steps)?,
            None => None,
        };
        (Box::from([local]), None)
    };

    kept.things::<u32>(glyphs.into())?;
    let mut cff = Cff {
        work: Vec::with_capacity(glyphs.into()),
        charstrings,
        global,
        locals,
        select,
        charset,
        names: Box::default(),
    };
    let mut hints = false;
    for glyph in 0..glyphs {
        let here = Where::Glyph(CFF, glyph);
        let mut budget = Budget::new(limits.glyph_steps, steps.left(), steps.most(), here, TABLE);
        let mut pen = Counting::default();
        let seac = cff.run(at.file(), glyph, &mut pen, &mut budget, Point::default(), true)?;
        if let Some(seac) = seac {
            if top.cid {
                return invalid(here, "a seac, which a CID font may not have", 0);
            }
            if cff.names.is_empty() {
                cff.names = names_of(at.file(), &cff, glyphs, kept, steps)?;
            }
            cff.seac(at.file(), here, seac, &mut pen, &mut budget)?;
        }
        if !pen.within() {
            return invalid(here, "a point's distance from the origin, in units", (pen.reach >> 16) as u64);
        }
        steps.take(budget.used, TABLE)?;
        cff.work.push(u32::try_from(budget.used).map_err(|_| FontError::Work { place: here, limit: u32::MAX.into() })?);
        hints |= budget.hints;
    }
    Ok((cff, hints))
}

/// The `charset` at `place`, or the predefined one it names, its glyph count held to `glyphs`.
fn charset(
    at: Cursor<'_>,
    place: i32,
    glyphs: u16,
    strings: u32,
    cid: bool,
    steps: &mut Steps,
) -> Result<Charset, FontError> {
    match place {
        0 if glyphs > standard::ISO_ADOBE => {
            return invalid(TABLE, "the count of glyphs, past the predefined charset's", glyphs.into());
        }
        0 => return Ok(Charset::IsoAdobe),
        1 | 2 => return not_yet(TABLE, "a predefined charset of expert glyphs", place as u64),
        _ => {}
    }
    let mut set = at.at(offset(place, "the place of its charset")?, "its charset")?;
    let format = set.u8("its charset's format")?;
    let start = set.position();
    let most = if cid { 1 << 16 } else { standard::STANDARD_STRINGS + strings };
    let named = u32::from(glyphs) - 1;
    let id = |first: u16, more: u32| -> Result<(), FontError> {
        if u32::from(first) + more >= most {
            return invalid(TABLE, "a glyph's name or CID in its charset, past those the font has", first.into());
        }
        Ok(())
    };
    match format {
        0 => {
            set.holds(named.into(), 2, "its charset")?;
            steps.take(named.into(), TABLE)?;
            for _ in 0..named {
                id(set.u16("a glyph's name in its charset")?, 0)?;
            }
        }
        1 | 2 => {
            let mut covered = 0;
            while covered < named {
                steps.take(1, TABLE)?;
                let first = set.u16("a range of its charset")?;
                let more =
                    if format == 1 { set.u8("a range of its charset")?.into() } else { set.u16("a range")?.into() };
                id(first, more)?;
                covered += more + 1;
                if covered > named {
                    return invalid(TABLE, "the count of glyphs its charset gives", u64::from(covered) + 1);
                }
            }
        }
        _ => return invalid(TABLE, "its charset's format", format.into()),
    }
    Ok(Charset::Listed { start, format })
}

/// Each glyph's string id, in order, from a `charset` the read checked.
fn ids(bytes: &[u8], charset: Charset, glyphs: u16, mut each: impl FnMut(u16, u16)) {
    let u16_at = |at: usize| bytes.get(at..at + 2).map_or(0, |it| u16::from_be_bytes([it[0], it[1]]));
    each(0, 0);
    match charset {
        Charset::IsoAdobe => (1..glyphs).for_each(|glyph| each(glyph, glyph)),
        Charset::Listed { start, format: 0 } => {
            (1..glyphs).for_each(|glyph| each(glyph, u16_at(start + 2 * usize::from(glyph - 1))))
        }
        Charset::Listed { start, format } => {
            let (mut glyph, mut at) = (1u16, start);
            while glyph < glyphs {
                let first = u16_at(at);
                let more =
                    if format == 1 { u16::from(bytes.get(at + 2).copied().unwrap_or(0)) } else { u16_at(at + 2) };
                at += if format == 1 { 3 } else { 4 };
                for k in 0..=more {
                    if glyph < glyphs {
                        each(glyph, first.wrapping_add(k));
                        glyph += 1;
                    }
                }
            }
        }
    }
}

/// Every glyph's string id and the glyph, sorted, charged and kept, for finding a `seac`'s glyphs.
fn names_of(
    bytes: &[u8],
    cff: &Cff,
    glyphs: u16,
    kept: &mut Kept,
    steps: &mut Steps,
) -> Result<Box<[(u16, u16)]>, FontError> {
    kept.things::<(u16, u16)>(glyphs.into())?;
    let sorting = u64::from(glyphs) * u64::from(u16::BITS - glyphs.leading_zeros());
    steps.take(u64::from(glyphs) + sorting, TABLE)?;
    let mut names = Vec::with_capacity(glyphs.into());
    ids(bytes, cff.charset, glyphs, |glyph, id| names.push((id, glyph)));
    names.sort_unstable();
    Ok(names.into_boxed_slice())
}

/// The FDSelect at `place`, each glyph's Font DICT one the font has.
fn select_read(at: Cursor<'_>, place: u64, glyphs: u16, fonts: u32, steps: &mut Steps) -> Result<Select, FontError> {
    let mut select = at.at(place, "its FDSelect")?;
    let format = select.u8("its FDSelect's format")?;
    let start = select.position();
    let font = |fd: u8| -> Result<(), FontError> {
        if u32::from(fd) >= fonts {
            return invalid(at.place(), "a glyph's Font DICT, past those the font has", fd.into());
        }
        Ok(())
    };
    match format {
        0 => {
            select.holds(glyphs.into(), 1, "its FDSelect")?;
            steps.take(glyphs.into(), at.place())?;
            for _ in 0..glyphs {
                font(select.u8("a glyph's Font DICT")?)?;
            }
            Ok(Select::Bytes(start))
        }
        3 => {
            let count = select.u16("its FDSelect's count of ranges")?;
            select.holds(u64::from(count) * 3 + 2, 1, "its FDSelect's ranges")?;
            steps.take(count.into(), at.place())?;
            let mut before: Option<u16> = None;
            for _ in 0..count {
                let first = select.u16("a range's first glyph")?;
                if before.map_or(first != 0, |before| first <= before) {
                    return invalid(
                        at.place(),
                        "a range's first glyph, not 0 first or not past the one before",
                        first.into(),
                    );
                }
                before = Some(first);
                font(select.u8("a range's Font DICT")?)?;
            }
            let sentinel = select.u16("its FDSelect's last glyph")?;
            if count == 0 || sentinel != glyphs || before.is_some_and(|before| before >= sentinel) {
                return invalid(at.place(), "the count of glyphs its FDSelect gives", sentinel.into());
            }
            Ok(Select::Ranges { start: start + 2, count })
        }
        4 if at.place() == Where::Table(Tag(*b"CFF2")) => {
            let count = select.u32("FDSelect ranges")?;
            select.holds(u64::from(count) * 6 + 4, 1, "FDSelect ranges")?;
            steps.take(count.into(), at.place())?;
            let mut previous = None;
            for _ in 0..count {
                let first = select.u32("first glyph")?;
                let fd = select.u16("Font DICT")?;
                if previous.map_or(first != 0, |p| first <= p) || first >= u32::from(glyphs) {
                    return invalid(at.place(), "FDSelect range", first.into());
                }
                if u32::from(fd) >= fonts {
                    return invalid(at.place(), "Font DICT index", fd.into());
                }
                previous = Some(first);
            }
            let end = select.u32("sentinel")?;
            if count == 0 || end != u32::from(glyphs) {
                return invalid(at.place(), "FDSelect sentinel", end.into());
            }
            Ok(Select::Wide { start: start + 4, count: count as usize })
        }
        _ => not_yet(at.place(), "its FDSelect's format", format.into()),
    }
}

impl Cff {
    /// The Font DICT of `glyph`, 0 for a name-keyed font.
    fn font(&self, bytes: &[u8], glyph: u16) -> usize {
        let byte = |at: usize| usize::from(bytes.get(at).copied().unwrap_or(0));
        let u16_at = |at: usize| bytes.get(at..at + 2).map_or(0, |it| u16::from_be_bytes([it[0], it[1]]));
        match self.select {
            None => 0,
            Some(Select::Bytes(start)) => byte(start + usize::from(glyph)),
            Some(Select::Wide { start, count }) => {
                // Range starts were checked below the 16-bit glyph count.
                let mut lo = 0;
                let mut hi = count;
                while hi - lo > 1 {
                    let mid = (lo + hi) / 2;
                    if u16_at(start + 6 * mid + 2) <= glyph { lo = mid } else { hi = mid }
                }
                u16_at(start + 6 * lo + 4) as usize
            }
            Some(Select::Ranges { start, count }) => {
                let (mut low, mut high) = (0, usize::from(count));
                while high - low > 1 {
                    let middle = low + (high - low) / 2;
                    if u16_at(start + 3 * middle) <= glyph { low = middle } else { high = middle }
                }
                byte(start + 3 * low + 2)
            }
        }
    }

    /// Runs `glyph`'s charstring through `pen`, its points moved by `offset`, ending in a `seac` where `seac` allows.
    fn run(
        &self,
        bytes: &[u8],
        glyph: u16,
        pen: &mut impl Pen,
        budget: &mut Budget,
        offset: Point,
        seac: bool,
    ) -> Result<Option<Seac>, FontError> {
        let here = Where::Glyph(CFF, glyph);
        let local = self.locals.get(self.font(bytes, glyph)).copied().flatten();
        let context = Context { bytes, global: self.global, local, here };
        let (start, end) = self
            .charstrings
            .item(bytes, glyph.into())
            .ok_or(FontError::Truncated { place: here, what: "a charstring the read checked" })?;
        let code = Cursor::new(bytes, start as u64, (end - start) as u64, here, "its charstring")?;
        let mut machine = Machine::<_, { dict::MOST_OPERANDS }>::new(context, pen, budget, offset, seac);
        let out = machine.glyph(code);
        let hints = machine.hints;
        budget.hints |= hints;
        out
    }

    /// The glyph the Standard Encoding's `code` names, by its string id: the lowest, where the `charset` gives one name
    /// to several glyphs, as a reader that walks the `charset` from glyph 0 finds it.
    fn named(&self, here: Where, code: u8) -> Result<u16, FontError> {
        let id = standard::sid(code);
        if id == 0 {
            return invalid(here, "a seac's code, which names no glyph in the Standard Encoding", code.into());
        }
        match self.names.get(self.names.partition_point(|it| it.0 < id)) {
            Some(&(named, glyph)) if named == id => Ok(glyph),
            _ => invalid(here, "a seac's glyph, which the font's charset does not name", code.into()),
        }
    }

    /// Draws a `seac`'s two glyphs.
    fn seac(
        &self,
        bytes: &[u8],
        here: Where,
        seac: Seac,
        pen: &mut impl Pen,
        budget: &mut Budget,
    ) -> Result<(), FontError> {
        let (base, accent) = (self.named(here, seac.base)?, self.named(here, seac.accent)?);
        self.run(bytes, base, pen, budget, Point::default(), false)?;
        self.run(bytes, accent, pen, budget, seac.offset, false)?;
        Ok(())
    }

    /// Draws `glyph` through `pen`, of the file `bytes` the read checked.
    pub(crate) fn draw(&self, bytes: &[u8], glyph: u16, pen: &mut impl Pen) -> Result<(), FontError> {
        let here = Where::Glyph(CFF, glyph);
        let mut budget = Budget::new(self.work[glyph as usize].into(), u64::MAX, u64::MAX, here, TABLE);
        if let Some(seac) = self.run(bytes, glyph, pen, &mut budget, Point::default(), true)? {
            self.seac(bytes, here, seac, pen, &mut budget)?;
        }
        Ok(())
    }
}
