//! Borrowed layout records. Offsets are relative to the enclosing structure.
// No index supplied by a caller is used without checking its record count.
use super::*;
use crate::{Coords, Fixed, Font};

#[derive(Clone, Copy, Debug, Default)]
struct Data<'a>(&'a [u8]);
impl<'a> Data<'a> {
    fn tail(self, i: usize) -> Self {
        Self(self.0.get(i..).unwrap_or_default())
    }
    fn u(self, i: usize) -> usize {
        self.0.get(i..i + 2).map_or(0, |b| usize::from(u16::from_be_bytes([b[0], b[1]])))
    }
    fn long(self, i: usize) -> usize {
        self.u(i) << 16 | self.u(i + 2)
    }
    fn tag(self, i: usize) -> Tag {
        Tag((self.long(i) as u32).to_be_bytes())
    }
    fn at(self, i: usize) -> Self {
        let off = self.u(i);
        if off == 0 { Self::default() } else { self.tail(off) }
    }
    fn wide(self, i: usize) -> Self {
        let off = self.long(i);
        if off == 0 { Self::default() } else { self.tail(off) }
    }
    fn words(self, i: usize, n: usize) -> impl ExactSizeIterator<Item = u16> + 'a {
        (0..n).map(move |j| self.u(i + 2 * j) as u16)
    }
    fn named(self, i: usize, tag: Tag) -> Option<Self> {
        (0..self.u(i)).map(|j| i + 2 + 6 * j).find(|&j| self.tag(j) == tag).map(|j| self.at(j + 4))
    }
    fn find(self, start: usize, count: usize, width: usize, g: u16) -> Option<usize> {
        let (mut l, mut r) = (0, count);
        while l < r {
            let m = (l + r) / 2;
            if self.u(start + width * m) <= usize::from(g) { l = m + 1 } else { r = m }
        }
        l.checked_sub(1)
    }
    fn range(self, g: u16) -> Option<(usize, usize)> {
        let i = 4 + 6 * self.find(4, self.u(2), 6, g)?;
        (usize::from(g) <= self.u(i + 2)).then(|| (self.u(i + 4), usize::from(g) - self.u(i)))
    }
    fn coverage(self, g: u16) -> Option<usize> {
        if self.u(0) == 1 {
            let i = self.find(4, self.u(2), 2, g)?;
            (self.u(4 + i * 2) == usize::from(g)).then_some(i)
        } else {
            self.range(g).map(|(i, d)| i + d)
        }
    }
    fn class(self, g: u16) -> usize {
        if self.u(0) == 1 {
            let i = usize::from(g).wrapping_sub(self.u(2));
            if i < self.u(4) { self.u(6 + 2 * i) } else { 0 }
        } else {
            self.range(g).map_or(0, |x| x.0)
        }
    }
}

/// Checked layout data for one face.
#[derive(Clone, Copy)]
pub struct Layout<'a> {
    font: &'a Font,
    def: Data<'a>,
}
impl Font {
    fn layout_bytes(&self, tag: Tag) -> Data<'_> {
        let Ok(i) = self.tables().binary_search_by_key(&tag, |r| r.tag) else { return Data::default() };
        let r = self.tables()[i];
        let start = r.offset as usize;
        Data(&self.bytes[start..start + r.length as usize])
    }
    /// Layout tables of this face. Absent tables yield empty views.
    pub fn layout(&self) -> Layout<'_> {
        Layout { font: self, def: self.layout_bytes(DEF) }
    }
}
impl<'a> Layout<'a> {
    /// GDEF glyph class, zero if unclassified.
    pub fn glyph_class(self, g: u16) -> u16 {
        self.def.at(4).class(g) as u16
    }
    /// Mark attachment class, zero if unclassified.
    pub fn mark_class(self, g: u16) -> u16 {
        self.def.at(10).class(g) as u16
    }
    /// Membership in a lookup's mark filtering set.
    pub fn in_mark_set(self, set: u16, g: u16) -> bool {
        if self.def.long(0) < 65538 {
            return false;
        }
        let m = self.def.at(12);
        usize::from(set) < m.u(2) && m.wide(4 + 4 * usize::from(set)).coverage(g).is_some()
    }
    /// Attachment point numbers.
    pub fn attachment_points(self, g: u16) -> impl ExactSizeIterator<Item = u16> + 'a {
        let list = self.def.at(6);
        let a = list.at(0).coverage(g).map_or(Data::default(), |i| list.at(4 + 2 * i));
        a.words(2, a.u(0))
    }
    /// Caret coordinates or outline point numbers at this instance.
    /// # Errors
    /// Coordinates of another face.
    pub fn carets(self, g: u16, c: &'a Coords) -> Result<impl ExactSizeIterator<Item = Caret> + 'a> {
        self.font.same(c)?;
        let list = self.def.at(8);
        let a = list.at(0).coverage(g).map_or(Data::default(), |i| list.at(4 + 2 * i));
        Ok((0..a.u(0)).map(move |i| {
            let v = a.at(2 + 2 * i);
            if v.u(0) == 2 {
                Caret::Point(v.u(2) as u16)
            } else {
                Caret::Coordinate(self.adjust(v, c, 2, if v.u(0) == 3 { v.at(4) } else { Data::default() }))
            }
        }))
    }
    fn adjust(self, v: Data<'_>, c: &Coords, i: usize, d: Data<'_>) -> Fixed {
        let delta =
            if d.u(4) == 0x8000 { self.font.layout_store.delta((d.u(0) as u16, d.u(2) as u16), c.values()) } else { 0 };
        Fixed(((v.u(i) as i16 as i64) << 16) + delta)
    }
    /// GSUB for the given instance.
    /// # Errors
    /// Coordinates of another face.
    pub fn substitutions(self, c: &'a Coords) -> Result<Table<'a>> {
        self.table(c, SUB)
    }
    /// GPOS for the given instance.
    /// # Errors
    /// Coordinates of another face.
    pub fn positioning(self, c: &'a Coords) -> Result<Table<'a>> {
        self.table(c, POS)
    }
    fn table(self, c: &'a Coords, tag: Tag) -> Result<Table<'a>> {
        self.font.same(c)?;
        let data = self.font.layout_bytes(tag);
        let mut alt = Data::default();
        if data.long(0) == 65537 {
            let fv = data.wide(10);
            for i in 0..fv.long(4) {
                let set = fv.wide(8 + 8 * i);
                if (0..set.u(0)).all(|j| {
                    let cond = set.wide(2 + 4 * j);
                    let v = c.values()[cond.u(2)];
                    (cond.u(4) as i16..=cond.u(6) as i16).contains(&v)
                }) {
                    alt = fv.wide(12 + 8 * i);
                    break;
                }
            }
        }
        Ok(Table { data, alt, layout: self, c, sub: tag == SUB })
    }
}

/// Ligature caret placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caret {
    /// Design coordinate with any variation applied.
    Coordinate(Fixed),
    /// Outline point number.
    Point(u16),
}

/// A GSUB or GPOS table with its first matching feature variation.
#[derive(Clone, Copy)]
pub struct Table<'a> {
    data: Data<'a>,
    alt: Data<'a>,
    layout: Layout<'a>,
    c: &'a Coords,
    sub: bool,
}
impl<'a> Table<'a> {
    /// The available scripts in file order.
    pub fn scripts(self) -> impl ExactSizeIterator<Item = Tag> + 'a {
        let list = self.data.at(4);
        (0..list.u(0)).map(move |i| list.tag(2 + 6 * i))
    }
    /// Required feature first, then optional features. Falls back to DFLT and the default language.
    pub fn features(self, script: Tag, language: Option<Tag>) -> impl Iterator<Item = Feature<'a>> + 'a {
        let list = self.data.at(4);
        let script = list.named(0, script).or_else(|| list.named(0, Tag(*b"DFLT"))).unwrap_or_default();
        let lang = language.and_then(|t| script.named(2, t)).unwrap_or_else(|| script.at(0));
        let req = lang.u(2);
        let first = (!lang.0.is_empty() && req != 65535).then_some((req, true));
        first.into_iter().chain(lang.words(6, lang.u(4)).map(|i| (usize::from(i), false))).map(move |(i, required)| {
            let features = self.data.at(6);
            let mut data = features.at(6 + 6 * i);
            if let Some(j) = self.alt.find(6, self.alt.u(4), 6, i as u16)
                && self.alt.u(6 + 6 * j) == i
            {
                data = self.alt.wide(8 + 6 * j);
            }
            Feature { tag: features.tag(2 + 6 * i), required, data, font: self.layout.font }
        })
    }
    /// Lookup count, including lookups used only by contextual rules.
    pub fn lookup_count(self) -> u16 {
        self.data.at(8).u(0) as u16
    }
    /// Lookup at a zero-based index.
    pub fn lookup(self, i: u16) -> Option<Lookup<'a>> {
        (i < self.lookup_count()).then(|| Lookup { table: self, data: self.data.at(8).at(2 + 2 * usize::from(i)) })
    }
}
/// A language's feature.
#[derive(Clone, Copy)]
pub struct Feature<'a> {
    /// Feature identifier.
    pub tag: Tag,
    /// Required by this language.
    pub required: bool,
    data: Data<'a>,
    font: &'a Font,
}
impl<'a> Feature<'a> {
    /// Indices in the enclosing table.
    pub fn lookups(self) -> impl ExactSizeIterator<Item = u16> + 'a {
        self.data.words(4, self.data.u(2))
    }
    /// Best decodable stylistic set label from the face's name records.
    pub fn stylistic_name(self) -> Option<String> {
        if !self.tag.0.starts_with(b"ss") || self.data.u(0) == 0 {
            return None;
        }
        let id = self.data.at(0).u(2);
        let names = self.font.layout_bytes(Tag(*b"name"));
        let (i, _, roman) = (0..names.u(2))
            .map(|i| 6 + 12 * i)
            .filter(|&i| names.u(i + 6) == id)
            .filter_map(|i| {
                let p = names.u(i) as u16;
                crate::names::rank(p, names.u(i + 2) as u16, names.u(i + 4) as u16).map(|r| (i, r, p == 1))
            })
            .min_by_key(|r| r.1)?;
        let start = names.u(4) + names.u(i + 10);
        let bytes = names.0.get(start..start + names.u(i + 8))?;
        if roman {
            return Some(bytes.iter().copied().map(crate::names::mac_roman).collect());
        }
        if !bytes.len().is_multiple_of(2) {
            return None;
        }
        char::decode_utf16(bytes.as_chunks::<2>().0.iter().map(|x| u16::from_be_bytes([x[0], x[1]])))
            .collect::<std::result::Result<String, _>>()
            .ok()
    }
}

/// A checked lookup.
#[derive(Clone, Copy)]
pub struct Lookup<'a> {
    table: Table<'a>,
    data: Data<'a>,
}
impl<'a> Lookup<'a> {
    /// Lookup flags including the mark attachment type.
    pub fn flags(self) -> u16 {
        self.data.u(2) as u16
    }
    /// GDEF mark filtering set when enabled.
    pub fn mark_set(self) -> Option<u16> {
        (self.flags() & 16 != 0).then(|| self.data.u(6 + 2 * self.data.u(4)) as u16)
    }
    /// Subtables in application order, with extensions resolved.
    pub fn subtables(self) -> impl ExactSizeIterator<Item = Subtable<'a>> + 'a {
        (0..self.data.u(4)).map(move |i| {
            let mut kind = self.data.u(0);
            let mut data = self.data.at(6 + 2 * i);
            if kind == if self.table.sub { 7 } else { 9 } {
                kind = data.u(2);
                data = data.wide(4);
            }
            Subtable { table: self.table, data, kind }
        })
    }
}
/// A checked subtable, with the extension wrapper removed.
#[derive(Clone, Copy)]
pub struct Subtable<'a> {
    table: Table<'a>,
    data: Data<'a>,
    kind: usize,
}
impl<'a> Subtable<'a> {
    /// OpenType lookup type.
    pub fn kind(self) -> u16 {
        self.kind as u16
    }
    /// Subtable format.
    pub fn format(self) -> u16 {
        self.data.u(0) as u16
    }
    fn context(self) -> Option<bool> {
        let chain = if self.table.sub { 6 } else { 8 };
        (self.kind == chain || self.kind + 1 == chain).then_some(self.kind == chain)
    }
    /// First-input coverage index, including contextual format 3.
    pub fn coverage(self, g: u16) -> Option<u16> {
        let d = self.data;
        let at = match (self.context(), self.format()) {
            (Some(false), 3) => 6,
            (Some(true), 3) => 6 + 2 * d.u(2),
            _ => 2,
        };
        d.at(at).coverage(g).map(|i| i as u16)
    }
    /// Single or reverse-chain substitution output for a covered glyph. The caller matches reverse context.
    pub fn replacement(self, g: u16) -> Option<u16> {
        if !self.table.sub || !matches!(self.kind, 1 | 8) {
            return None;
        }
        let i = self.coverage(g)? as usize;
        let d = self.data;
        if self.kind == 1 && self.format() == 1 {
            return Some(g.wrapping_add(d.u(4) as u16));
        }
        let mut at = 4;
        if self.kind == 8 {
            for _ in 0..2 {
                at += 2 + 2 * d.u(at);
            }
        }
        Some(d.u(at + 2 + 2 * i) as u16)
    }
    /// Multiple or alternate outputs in file order.
    pub fn sequence(self, g: u16) -> Option<impl ExactSizeIterator<Item = u16> + 'a> {
        if !self.table.sub || !matches!(self.kind, 2 | 3) {
            return None;
        }
        let a = self.data.at(6 + 2 * self.coverage(g)? as usize);
        Some(a.words(2, a.u(0)))
    }
    /// Ligature output and remaining component glyphs in preference order.
    pub fn ligatures(self, g: u16) -> impl Iterator<Item = (u16, impl Iterator<Item = u16> + 'a)> + 'a {
        let set = if self.table.sub && self.kind == 4 {
            self.coverage(g).map(|i| self.data.at(6 + 2 * i as usize)).unwrap_or_default()
        } else {
            Data::default()
        };
        (0..set.u(0)).map(move |i| {
            let a = set.at(2 + 2 * i);
            (a.u(0) as u16, a.words(4, a.u(2) - 1))
        })
    }
}

/// Placement and advance adjustments in unhinted font units.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Adjustment {
    /// Horizontal and vertical shifts.
    pub placement: crate::Point,
    /// Horizontal and vertical changes in advance.
    pub advance: crate::Point,
}

/// A context rule after selecting its first glyph. Input tests start at the next glyph.
#[derive(Clone, Copy)]
pub struct Rule<'a> {
    subtable: Subtable<'a>,
    parts: [(Data<'a>, usize); 3],
    actions: Data<'a>,
    count: usize,
}

/// Which sequence a rule tests. Backtrack is nearest first.
#[derive(Clone, Copy)]
pub enum Part {
    /// Glyphs preceding the input.
    Backtrack,
    /// Input after its first glyph.
    Input,
    /// Glyphs following the input.
    Lookahead,
}
impl<'a> Rule<'a> {
    /// Number of glyph tests in this sequence.
    pub fn len_of(self, part: Part) -> usize {
        self.parts[part as usize].1
    }
    /// Test one glyph without running a nested lookup.
    pub fn matches(self, part: Part, index: usize, g: u16) -> bool {
        let (list, n) = self.parts[part as usize];
        if index >= n {
            return false;
        }
        let value = list.u(index * 2);
        let s = self.subtable;
        if s.kind == 8 && s.table.sub || s.format() == 3 {
            return s.data.tail(value).coverage(g).is_some();
        }
        if s.format() == 1 {
            return value == g as usize;
        }
        let field = if s.context() == Some(true) { 4 + 2 * part as usize } else { 4 };
        s.data.at(field).class(g) == value
    }
    /// Input and lookup indices, in application order.
    pub fn actions(self) -> impl ExactSizeIterator<Item = (u16, u16)> + 'a {
        (0..self.count).map(move |i| (self.actions.u(4 * i) as u16, self.actions.u(4 * i + 2) as u16))
    }
}

impl<'a> Subtable<'a> {
    /// Contexts in preference order, including reverse-chain conditions.
    pub fn rules(self, g: u16) -> impl ExactSizeIterator<Item = Rule<'a>> + 'a {
        let d = self.data;
        let reverse = self.table.sub && self.kind == 8;
        let chain = reverse || self.context() == Some(true);
        let inline = reverse || self.format() == 3;
        let mut set = Data::default();
        let mut count = 0;
        if (reverse || self.context().is_some())
            && let Some(i) = self.coverage(g)
        {
            if inline {
                count = 1
            } else {
                let (field, key) = if self.format() == 1 {
                    (4, i as usize)
                } else if chain {
                    (10, d.at(6).class(g))
                } else {
                    (6, d.at(4).class(g))
                };
                if key < d.u(field) {
                    set = d.at(field + 2 + key * 2);
                    count = set.u(0);
                }
            }
        }
        (0..count).map(move |i| {
            let mut parts = [(Data::default(), 0); 3];
            let mut a = if reverse {
                d.tail(4)
            } else if inline {
                d.tail(2)
            } else {
                set.at(2 + i * 2)
            };
            if chain {
                parts[0] = (a.tail(2), a.u(0));
                a = a.tail(2 + 2 * a.u(0));
            }
            let mut count = 0;
            if !reverse {
                let n = a.u(0) - 1;
                if !chain {
                    count = a.u(2);
                }
                a = a.tail(2 + usize::from(!chain) * 2 + usize::from(inline) * 2);
                parts[1] = (a, n);
                a = a.tail(2 * n);
            }
            if chain {
                parts[2] = (a.tail(2), a.u(0));
                a = a.tail(2 + 2 * a.u(0));
                if !reverse {
                    count = a.u(0);
                    a = a.tail(2);
                }
            }
            Rule { subtable: self, parts, actions: a, count }
        })
    }

    fn value(self, base: Data<'_>, mut at: usize, fmt: usize) -> Adjustment {
        let mut v = [0; 4];
        let mut device = at + 2 * (fmt & 15).count_ones() as usize;
        for (i, x) in v.iter_mut().enumerate() {
            if fmt & (1 << i) != 0 {
                *x = (base.u(at) as i16 as i64) << 16;
                at += 2;
            }
            if fmt & (16 << i) != 0 {
                *x += self.table.layout.adjust(Data::default(), self.table.c, 0, base.at(device)).0;
                device += 2;
            }
        }
        Adjustment { placement: crate::Point::new(v[0], v[1]), advance: crate::Point::new(v[2], v[3]) }
    }

    /// Single positioning for a glyph in coverage.
    pub fn single(self, g: u16) -> Option<Adjustment> {
        if self.table.sub || self.kind != 1 {
            return None;
        }
        let i = self.coverage(g)? as usize;
        let fmt = self.data.u(4);
        let at = if self.format() == 1 { 6 } else { 8 + 2 * i * fmt.count_ones() as usize };
        Some(self.value(self.data, at, fmt))
    }

    /// Pair positioning for two glyphs, with both adjustments.
    pub fn pair(self, left: u16, right: u16) -> Option<[Adjustment; 2]> {
        if self.table.sub || self.kind != 2 || right >= self.table.layout.font.glyph_count() {
            return None;
        }
        let i = self.coverage(left)? as usize;
        let d = self.data;
        let (a, b) = (d.u(4), d.u(6));
        let first = 2 * a.count_ones() as usize;
        let width = first + 2 * b.count_ones() as usize;
        let (base, at) = if self.format() == 1 {
            let set = d.at(10 + 2 * i);
            let row = set.find(2, set.u(0), 2 + width, right)?;
            let off = 2 + (2 + width) * row;
            if set.u(off) != right as usize {
                return None;
            }
            (set, off + 2)
        } else {
            let row = d.at(8).class(left);
            let col = d.at(10).class(right);
            (d, 16 + (row * d.u(14) + col) * width)
        };
        Some([self.value(base, at, a), self.value(base, at + first, b)])
    }

    fn anchor(self, a: Data<'_>) -> Option<crate::Point> {
        if a.0.is_empty() {
            return None;
        }
        let coordinate =
            |i| self.table.layout.adjust(a, self.table.c, i, if a.u(0) == 3 { a.at(i + 4) } else { Data::default() });
        Some(crate::Point { x: coordinate(2), y: coordinate(4) })
    }
    /// Entry and exit anchors of a cursive glyph.
    pub fn cursive(self, g: u16) -> Option<[Option<crate::Point>; 2]> {
        if self.table.sub || self.kind != 3 {
            return None;
        }
        let at = 6 + 4 * self.coverage(g)? as usize;
        Some([self.anchor(self.data.at(at)), self.anchor(self.data.at(at + 2))])
    }
    /// Mark and target anchors. Component is zero-based and applies only to ligatures.
    pub fn mark(self, mark: u16, target: u16, component: u16) -> Option<[crate::Point; 2]> {
        if self.table.sub || !(4..=6).contains(&self.kind) {
            return None;
        }
        let d = self.data;
        let marks = d.at(8);
        let at = 2 + 4 * self.coverage(mark)? as usize;
        let class = marks.u(at);
        let mut row = d.at(4).coverage(target)?;
        let mut matrix = d.at(10);
        if self.kind == 5 {
            matrix = matrix.at(2 + 2 * row);
            row = component as usize;
            if row >= matrix.u(0) {
                return None;
            }
        }
        Some([self.anchor(marks.at(at + 2))?, self.anchor(matrix.at(2 + 2 * (row * d.u(6) + class)))?])
    }
}

impl Layout<'_> {
    /// Bound script selection and feature variation scans before selecting both tables.
    /// Return None as soon as the checked condition counts exceed the remaining work.
    pub fn selection_steps(self, limit: u64) -> Option<u64> {
        let mut used = 0;
        for tag in [SUB, POS] {
            let d = self.font.layout_bytes(tag);
            let scripts = d.at(4);
            used += 2 * scripts.u(0) as u64;
            if used > limit {
                return None;
            }
            let mut max = 0;
            for i in 0..scripts.u(0) {
                max = max.max(scripts.at(6 + i * 6).u(2))
            }
            used += max as u64;
            if d.long(0) == 65537 {
                let fv = d.wide(10);
                for i in 0..fv.long(4) {
                    used += 1 + fv.wide(8 + 8 * i).u(0) as u64;
                    if used > limit {
                        return None;
                    }
                }
            }
        }
        (used <= limit).then_some(used)
    }
}
