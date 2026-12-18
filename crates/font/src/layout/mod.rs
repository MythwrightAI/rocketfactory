//! OpenType layout. The reader checks every path before lending views into the original bytes.
mod positioning;
mod rules;
mod views;
pub use views::*;

use crate::{
    FontError, Tag, Where,
    cursor::Cursor,
    error::{invalid, not_yet},
    kept::{Kept, Steps},
    store::Store,
    variation::check,
};
type Result<T> = std::result::Result<T, FontError>;
type At<'a> = Cursor<'a>;
const SUB: Tag = Tag(*b"GSUB");
const POS: Tag = Tag(*b"GPOS");
const DEF: Tag = Tag(*b"GDEF");

impl<'a> Cursor<'a> {
    fn word(&mut self) -> Result<u16> {
        self.u16("a layout field")
    }
    fn long(&mut self) -> Result<u32> {
        self.u32("a layout offset or count")
    }
    fn child(self, offset: impl Into<u64>) -> Result<Self> {
        let n = offset.into();
        check(n != 0, self.place(), "a required layout offset", n)?;
        self.rest_from(n, "a layout structure")
    }
    fn next16(&mut self) -> Result<Self> {
        let off = self.word()?;
        self.child(off)
    }
    fn next32(&mut self) -> Result<Self> {
        let off = self.long()?;
        self.child(off)
    }
    fn optional(&mut self) -> Result<Option<Self>> {
        let off = self.word()?;
        if off == 0 { Ok(None) } else { self.child(off).map(Some) }
    }
    fn index(&mut self, limit: u16, what: &'static str) -> Result<u16> {
        let v = self.word()?;
        check(v < limit, self.place(), what, v)?;
        Ok(v)
    }
    fn format(&mut self, max: u16) -> Result<u16> {
        let f = self.word()?;
        if f == 0 || f > max {
            return not_yet(self.place(), "a layout format", f.into());
        }
        Ok(f)
    }
}

// Each table has its own set. Keys distinguish all interpretations of a shared offset.
// The summary is a count, highest class or extension type, depending on kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Coverage,
    Class,
    Script,
    Language,
    Feature,
    Params,
    Lookup,
    Subtable,
    Sequence,
    LigSet,
    Ligature,
    RuleSet,
    Rule,
    PairSet,
    Mark,
    Matrix,
    LigArray,
    Anchor,
    Device,
    Carets,
    Caret,
    Attach,
    Conditions,
    Condition,
    Alternates,
}
#[derive(Clone, Copy)]
struct Entry {
    offset: usize,
    kind: Kind,
    param: u64,
    summary: u16,
}
struct Walk<'a> {
    slots: Vec<Option<Entry>>,
    steps: &'a mut Steps,
    glyphs: u16,
    axes: usize,
    lookups: u16,
    features: u16,
    sets: u16,
    store: &'a Store,
    sub: bool,
}
impl Walk<'_> {
    fn charge(&mut self, c: At<'_>, n: impl Into<u64>, size: u64) -> Result<()> {
        let n = n.into();
        c.holds(n, size, "layout records")?;
        self.steps.take(n, c.place())
    }
    fn count(&mut self, c: &mut At<'_>, size: u64) -> Result<u16> {
        let n = c.word()?;
        self.charge(*c, n, size)?;
        Ok(n)
    }
    fn memo(&mut self, c: At<'_>, kind: Kind, param: u64, read: impl FnOnce(&mut Self) -> Result<u16>) -> Result<u16> {
        // Linear probing is charged even on collisions. Insert after children, which may take the first free slot.
        let key = (c.start() as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ param.rotate_left(23) ^ kind as u64;
        let hash = (key ^ (key >> 31)).wrapping_mul(0xbf58476d1ce4e5b9);
        let mut i = (hash >> 32) as usize;
        let mask = self.slots.len() - 1;
        for _ in 0..self.slots.len() {
            self.steps.take(1, c.place())?;
            match self.slots[i & mask] {
                Some(e) if e.offset == c.start() && e.kind == kind && e.param == param => return Ok(e.summary),
                Some(_) => i = i.wrapping_add(1),
                None => break,
            }
        }
        let summary = read(self)?;
        for _ in 0..self.slots.len() {
            self.steps.take(1, c.place())?;
            if self.slots[i & mask].is_none() {
                self.slots[i & mask] = Some(Entry { offset: c.start(), kind, param, summary });
                return Ok(summary);
            }
            i = i.wrapping_add(1);
        }
        invalid(c.place(), "the number of distinct layout structures beyond the checked set", self.slots.len() as u64)
    }
    fn once(&mut self, c: At<'_>, kind: Kind, param: u64, read: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        self.memo(c, kind, param, |w| {
            read(w)?;
            Ok(0)
        })
        .map(|_| ())
    }

    fn coverage(&mut self, mut c: At<'_>) -> Result<u16> {
        self.memo(c, Kind::Coverage, 0, |w| {
            let format = c.format(2)?;
            let count = w.count(&mut c, if format == 1 { 2 } else { 6 })?;
            let mut end = 0u32;
            let mut total = 0u32;
            for _ in 0..count {
                let first = c.word()?;
                let last = if format == 1 {
                    first
                } else {
                    let last = c.word()?;
                    let index = c.word()?;
                    check(u32::from(index) == total, c.place(), "startCoverageIndex", index)?;
                    last
                };
                check(
                    u32::from(first) >= end && last >= first && last < w.glyphs,
                    c.place(),
                    "a coverage range",
                    last,
                )?;
                end = u32::from(last) + 1;
                total += end - u32::from(first);
            }
            Ok(total as u16)
        })
    }
    fn same_count(&mut self, c: At<'_>, n: u16) -> Result<()> {
        check(self.coverage(c)? == n, c.place(), "an array length differing from coverage", n)
    }
    fn classes(&mut self, mut c: At<'_>) -> Result<u16> {
        self.memo(c, Kind::Class, 0, |w| {
            let f = c.format(2)?;
            let mut max = 0;
            if f == 1 {
                let start = c.word()?;
                let n = w.count(&mut c, 2)?;
                check(u32::from(start) + u32::from(n) <= u32::from(w.glyphs), c.place(), "class glyph range", n)?;
                for _ in 0..n {
                    max = max.max(c.word()?);
                }
            } else {
                let n = w.count(&mut c, 6)?;
                let mut end = 0;
                for _ in 0..n {
                    let a = c.word()?;
                    let b = c.word()?;
                    check(a >= end && a <= b && b < w.glyphs, c.place(), "a class range", b)?;
                    end = b + 1;
                    max = max.max(c.word()?);
                }
            }
            Ok(max)
        })
    }

    fn language(&mut self, mut c: At<'_>) -> Result<()> {
        self.once(c, Kind::Language, 0, |w| {
            let order = c.word()?;
            check(order == 0, c.place(), "lookup order", order)?;
            let required = c.word()?;
            check(required == 65535 || required < w.features, c.place(), "required feature", required)?;
            for _ in 0..w.count(&mut c, 2)? {
                c.index(w.features, "language feature")?;
            }
            Ok(())
        })
    }
    fn script(&mut self, mut c: At<'_>) -> Result<()> {
        self.once(c, Kind::Script, 0, |w| {
            if let Some(d) = c.optional()? {
                w.language(d)?;
            }
            for _ in 0..w.count(&mut c, 6)? {
                c.tag("language")?;
                w.language(c.next16()?)?;
            }
            Ok(())
        })
    }
    fn feature(&mut self, mut c: At<'_>, tag: Tag) -> Result<()> {
        self.once(c, Kind::Feature, tag.value().into(), |w| {
            if let Some(mut p) = c.optional()? {
                w.once(p, Kind::Params, tag.value().into(), |w| {
                    match &tag.0 {
                        b"size" => p.skip(10, "optical size parameters")?,
                        [b's', b's', _, _] => {
                            let version = p.word()?;
                            check(version == 0, p.place(), "stylistic set version", version)?;
                            p.word()?;
                        }
                        [b'c', b'v', _, _] => {
                            let version = p.word()?;
                            check(version == 0, p.place(), "character variant format", version)?;
                            p.skip(10, "character variant names")?;
                            for _ in 0..w.count(&mut p, 3)? {
                                let ch = p.u24("character")?;
                                check(char::from_u32(ch).is_some(), p.place(), "variant scalar", ch)?;
                            }
                        }
                        _ => return not_yet(p.place(), "parameters for feature", tag.value().into()),
                    }
                    Ok(())
                })?;
            }
            for _ in 0..w.count(&mut c, 2)? {
                c.index(w.lookups, "feature lookup")?;
            }
            Ok(())
        })
    }
    fn variations(&mut self, mut c: At<'_>, features: At<'_>) -> Result<()> {
        let v = c.long()?;
        check(v == 65536, c.place(), "feature variations version", v)?;
        let n = c.long()?;
        self.charge(c, n, 8)?;
        for _ in 0..n {
            let off = c.long()?;
            if off != 0 {
                let mut set = c.child(off)?;
                // Selection tests a shared condition set once per record in the worst case.
                self.steps.take(u64::from(set.word()?), set.place())?;
                set = c.child(off)?;
                self.once(set, Kind::Conditions, 0, |w| {
                    for _ in 0..w.count(&mut set, 4)? {
                        let mut a = set.next32()?;
                        w.once(a, Kind::Condition, 0, |w| {
                            a.format(1)?;
                            a.index(w.axes as u16, "condition axis")?;
                            let min = a.i16("minimum")?;
                            let max = a.i16("maximum")?;
                            check(min >= -16384 && min <= max && max <= 16384, a.place(), "condition range", max as u16)
                        })?;
                    }
                    Ok(())
                })?;
            }
            let mut alt = c.next32()?;
            self.once(alt, Kind::Alternates, 0, |w| {
                let v = alt.long()?;
                check(v == 65536, alt.place(), "feature substitutions version", v)?;
                let mut prev = None;
                for _ in 0..w.count(&mut alt, 6)? {
                    let id = alt.index(w.features, "substituted feature")?;
                    check(prev.is_none_or(|p| p < id), alt.place(), "duplicate or unordered feature", id)?;
                    prev = Some(id);
                    let tag = features.at(2 + 6 * u64::from(id), "feature record")?.tag("feature tag")?;
                    w.feature(alt.next32()?, tag)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn layout(&mut self, mut c: At<'_>) -> Result<()> {
        let version = c.long()?;
        check(matches!(version, 65536 | 65537), c.place(), "layout version", version)?;
        let mut scripts = c.next16()?;
        let mut features = c.next16()?;
        let mut lookups = c.next16()?;
        self.lookups = self.count(&mut lookups, 2)?;
        self.features = self.count(&mut features, 6)?;
        for _ in 0..self.count(&mut scripts, 6)? {
            scripts.tag("script")?;
            self.script(scripts.next16()?)?;
        }
        for _ in 0..self.features {
            let tag = features.tag("feature")?;
            self.feature(features.next16()?, tag)?;
        }
        for _ in 0..self.lookups {
            self.lookup(lookups.next16()?)?;
        }
        if version == 65537 {
            let off = c.long()?;
            if off != 0 {
                self.variations(c.child(off)?, features)?;
            }
        }
        Ok(())
    }

    fn gdef(&mut self, mut c: At<'_>) -> Result<()> {
        if let Some(a) = c.optional()? {
            let class = self.classes(a)?;
            check(class <= 4, c.place(), "glyph class", class)?;
        }
        for caret in [false, true] {
            let Some(mut list) = c.optional()? else { continue };
            let cov = list.next16()?;
            let n = self.count(&mut list, 2)?;
            self.same_count(cov, n)?;
            for _ in 0..n {
                let mut a = list.next16()?;
                if caret {
                    self.once(a, Kind::Carets, 0, |w| {
                        for _ in 0..w.count(&mut a, 2)? {
                            let mut value = a.next16()?;
                            w.once(value, Kind::Caret, 0, |w| {
                                let format = value.format(3)?;
                                value.word()?;
                                if format == 3 {
                                    w.device(value.optional()?)?;
                                }
                                Ok(())
                            })?;
                        }
                        Ok(())
                    })?;
                } else {
                    self.once(a, Kind::Attach, 0, |w| {
                        let mut prev = None;
                        for _ in 0..w.count(&mut a, 2)? {
                            let id = a.word()?;
                            check(prev.is_none_or(|p| p < id), a.place(), "attachment order", id)?;
                            prev = Some(id);
                        }
                        Ok(())
                    })?;
                }
            }
        }
        if let Some(a) = c.optional()? {
            self.classes(a)?;
        }
        if c.at(0, "version")?.long()? >= 65538
            && let Some(mut m) = c.optional()?
        {
            m.format(1)?;
            self.sets = self.count(&mut m, 4)?;
            for _ in 0..self.sets {
                self.coverage(m.next32()?)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn read(
    tables: [Option<At<'_>>; 3],
    glyphs: u16,
    axes: usize,
    k: &mut Kept,
    s: &mut Steps,
) -> Result<Store> {
    let mut store = Store::default();
    let mut sets = 0;
    for mut c in tables.into_iter().flatten() {
        let def = c.place() == Where::Table(DEF);
        if def {
            let version = c.long()?;
            check(matches!(version, 65536 | 65538 | 65539), c.place(), "GDEF version", version)?;
            if version == 65539 {
                let off = c.at(14, "store")?.long()?;
                if off != 0 {
                    store = Store::read(c.child(off)?, axes, k, s)?;
                }
            }
        }
        let size = (c.len() / 3).clamp(64, 1 << 19).next_power_of_two();
        k.things::<Option<Entry>>(size)?;
        let mut w = Walk {
            slots: vec![None; size],
            steps: s,
            glyphs,
            axes,
            lookups: 0,
            features: 0,
            sets,
            store: &store,
            sub: c.place() == Where::Table(SUB),
        };
        if def {
            w.gdef(c)?;
            sets = w.sets;
        } else {
            w.layout(c)?;
        }
        drop(w);
        k.release((size * size_of::<Option<Entry>>()) as u64);
    }
    Ok(store)
}
