//! One face of a font, read whole: everything a query can reach is checked by the read, so a query of a font that was
//! read meets nothing it has not checked.

use std::sync::Arc;

use rocketfactory_core::ContentHash;

use crate::cff::{self, Cff};
use crate::cmap::{self, Cmap, CmapUsed};
use crate::cursor::Cursor;
use crate::directory::{self, CFF, TRUETYPE, TableRecord};
use crate::error::{FontError, Where, invalid, within};
use crate::glyf::{self, Glyf};
use crate::kept::{Kept, Steps};
use crate::names::{self, KEPT, Names};
use crate::pen::Pen;
use crate::tables::{self, Advances, Metrics, Origins};
use crate::unread::{Kind, Unread};
use crate::{Coords, Fixed, FontLimits, Source, Tag, gvar, store, variation::Design};

/// The tables this read reads.
const READ: [&[u8; 4]; 24] = [
    b"GDEF", b"GSUB", b"GPOS", b"fvar", b"avar", b"gvar", b"HVAR", b"VVAR", b"MVAR", b"CFF2", b"head", b"maxp",
    b"hhea", b"hmtx", b"vhea", b"vmtx", b"VORG", b"OS/2", b"post", b"name", b"cmap", b"loca", b"glyf", b"CFF ",
];

/// A face's identity: the hash of its file's bytes and its place in the file. Two faces of one collection are two
/// faces; the same bytes read twice are the same face.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FaceId {
    /// The hash of the file's bytes.
    pub source: ContentHash,
    /// The face's place in the file, from 0.
    pub face: u32,
}

/// Which outlines a face has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outlines {
    /// TrueType's quadratic outlines, in `glyf`.
    TrueType,
    /// CFF's cubic outlines, in `CFF `.
    Cff,
    /// CFF2's, in `CFF2`.
    Cff2,
}

/// What drawing a face's glyphs needs.
#[derive(Clone, Debug)]
enum Drawn {
    TrueType(Glyf, Vec<u32>),
    Cff(Cff),
    Two(cff::Two),
}

/// Which way an advance runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Across a horizontal line.
    Horizontal,
    /// Down a vertical one.
    Vertical,
}

/// One face of a font, read and checked.
#[derive(Clone, Debug)]
pub struct Font {
    pub(crate) bytes: Arc<[u8]>,
    id: FaceId,
    records: Box<[TableRecord]>,
    outlines: Outlines,
    glyphs: u16,
    horizontal: Advances,
    vertical: Option<Advances>,
    origins: Option<Origins>,
    metrics: Metrics,
    names: Names,
    cmap: Cmap,
    design: Design,
    variations: Vec<gvar::Glyph>,
    hvar: Option<store::Metrics>,
    vvar: Option<store::Metrics>,
    mvar: store::Metrics,
    pub(crate) layout_store: store::Store,
    drawn: Drawn,
    glyph_budget: u64,
    kern: Option<(usize, usize)>,
    unread: Box<[Unread]>,
    kept: u64,
    peak: u64,
    steps: u64,
}

impl Font {
    /// Face `face` of `source`, read whole and held to `limits`.
    ///
    /// # Errors
    ///
    /// [`FontError::NoSuchFace`] for a face the file lacks, and whatever the face breaks: each refusal says where.
    pub fn read(source: &Source, face: u32, limits: &FontLimits) -> Result<Self, FontError> {
        let offset = source.directory(face)?;
        let bytes = source.bytes();
        let mut kept = Kept::new(limits.kept);
        kept.things::<Self>(1)?;
        let mut steps = Steps::new(limits.budget(bytes.len() as u64));

        let count = Cursor::new(bytes, u64::from(offset) + 4, 2, Where::Directory, "the count of tables")?
            .u16("the count of tables")?;
        within("tables", Some(count.into()), limits.tables.into())?;
        kept.things::<TableRecord>(count.into())?;
        let mut records = Vec::with_capacity(count.into());
        let (version, _) = directory::walk(bytes, offset, limits, &mut steps, |record| {
            records.push(record);
            Ok(())
        })?;
        records.sort_unstable_by_key(|record| record.tag);
        if let Some(pair) = records.windows(2).find(|pair| pair[0].tag == pair[1].tag) {
            return Err(FontError::Twice { table: pair[0].tag });
        }
        let records = records.into_boxed_slice();
        let find = |tag: &[u8; 4]| -> Result<Option<Cursor<'_>>, FontError> {
            let tag = Tag(*tag);
            match records.binary_search_by_key(&tag, |record| record.tag) {
                Ok(i) => {
                    let record = records[i];
                    Cursor::new(bytes, record.offset.into(), record.length.into(), Where::Table(tag), "the table")
                        .map(Some)
                }
                Err(_) => Ok(None),
            }
        };
        let need = |tag: &[u8; 4]| find(tag)?.ok_or(FontError::Missing { table: Tag(*tag) });

        let outlines = outlines(version, |tag| records.binary_search_by_key(&Tag(*tag), |r| r.tag).is_ok())?;
        let head = tables::head(need(b"head")?)?;
        let glyphs = tables::maxp(need(b"maxp")?)?;
        let hhea = tables::line_header(need(b"hhea")?, glyphs)?;
        let horizontal = tables::advances(need(b"hmtx")?, hhea.long, glyphs)?;
        let (vhea, vertical) = match (find(b"vhea")?, find(b"vmtx")?) {
            (Some(header), Some(advances)) => {
                let vhea = tables::line_header(header, glyphs)?;
                (Some(vhea), Some(tables::advances(advances, vhea.long, glyphs)?))
            }
            (None, None) => (None, None),
            (Some(_), None) => return Err(FontError::Missing { table: Tag(*b"vmtx") }),
            (None, Some(_)) => return Err(FontError::Missing { table: Tag(*b"vhea") }),
        };
        let origins = find(b"VORG")?.map(|at| tables::origins(at, glyphs, &mut steps)).transpose()?;
        let os2 = find(b"OS/2")?.map(tables::os2).transpose()?;
        let post = find(b"post")?.map(tables::post).transpose()?;
        let (names, left_out) = match find(b"name")? {
            Some(at) => names::read(at, &mut kept, &mut steps)?,
            None => (Names::default(), [false; 6]),
        };
        let cmap = cmap::read(need(b"cmap")?, glyphs, &mut kept, &mut steps)?;
        let design = match find(b"fvar")? {
            Some(c) => Design::read(c, find(b"avar")?, &mut kept, &mut steps)?,
            None => {
                for t in [b"avar", b"gvar", b"HVAR", b"VVAR", b"MVAR"] {
                    if find(t)?.is_some() {
                        return Err(FontError::Missing { table: Tag(*b"fvar") });
                    }
                }
                Design::default()
            }
        };
        let axes = design.axes.len();
        let reader = find(b"gvar")?.map(|c| gvar::Reader::new(c, axes, glyphs)).transpose()?;
        if reader.is_some() && outlines != Outlines::TrueType {
            return invalid(Where::Directory, "gvar without glyf", 0);
        }
        let mut variations = vec![];
        let (drawn, passed) = match outlines {
            Outlines::TrueType => {
                let (loca, glyf) = (need(b"loca")?, need(b"glyf")?);
                kept.things::<u32>(glyphs.into())?;
                let mut work = vec![0; glyphs.into()];
                let (drawn, passed, v) =
                    glyf::read((loca, glyf, reader), head.long, glyphs, &mut work, limits, &mut kept, &mut steps)?;
                variations = v;
                (Drawn::TrueType(drawn, work), Passed { hints: passed.instructions, grid: passed.grid })
            }
            Outlines::Cff => {
                let at = need(b"CFF ")?;
                let (drawn, hints) = cff::read(at, glyphs, head.units_per_em, limits, &mut kept, &mut steps)?;
                (Drawn::Cff(drawn), Passed { hints, grid: false })
            }
            Outlines::Cff2 => {
                let (drawn, hints) =
                    cff::Two::read(need(b"CFF2")?, axes, glyphs, head.units_per_em, limits, &mut kept, &mut steps)?;
                (Drawn::Two(drawn), Passed { hints, grid: false })
            }
        };

        let hvar =
            find(b"HVAR")?.map(|c| store::Metrics::read(c, axes, glyphs, false, &mut kept, &mut steps)).transpose()?;
        let vvar =
            find(b"VVAR")?.map(|c| store::Metrics::read(c, axes, glyphs, true, &mut kept, &mut steps)).transpose()?;
        let mvar = find(b"MVAR")?
            .map(|c| store::Metrics::global(c, axes, &mut kept, &mut steps))
            .transpose()?
            .unwrap_or_default();
        let layout_store =
            crate::layout::read([find(b"GDEF")?, find(b"GSUB")?, find(b"GPOS")?], glyphs, axes, &mut kept, &mut steps)?;
        let typo = os2.filter(|os2| os2.use_typo).map(|os2| os2.typo);
        let (ascender, descender, line_gap) = typo.unwrap_or((hhea.ascender, hhea.descender, hhea.line_gap));
        let metrics = Metrics {
            units_per_em: head.units_per_em,
            ascender,
            descender,
            line_gap,
            x_height: os2.and_then(|os2| os2.heights).map(|heights| heights.0),
            cap_height: os2.and_then(|os2| os2.heights).map(|heights| heights.1),
            underline: post.map(|post| post.1),
            strikeout: os2.map(|os2| os2.strikeout),
            italic_angle: post.map_or(0, |post| post.0),
            weight: os2.map(|os2| os2.weight),
            vertical: vhea.map(|vhea| (vhea.ascender, vhea.descender, vhea.line_gap)),
        };

        let glyph_names = post.is_some_and(|post| post.2);
        let kern = find(b"kern")?.map(|c| pairs(c, glyphs, &mut steps)).transpose()?.flatten();
        let unread = unread(&records, glyph_names, left_out, source.signed(), passed, kern.is_some(), &mut kept)?;
        Ok(Self {
            bytes: Arc::clone(bytes),
            id: FaceId { source: source.hash(), face },
            records,
            outlines,
            glyphs,
            horizontal,
            vertical,
            origins,
            metrics,
            names,
            cmap,
            design,
            variations,
            hvar,
            vvar,
            mvar,
            layout_store,
            drawn,
            glyph_budget: limits.glyph_steps,
            kern,
            unread,
            kept: kept.now(),
            peak: kept.peak(),
            steps: steps.used(),
        })
    }

    /// Variation axes in file order.
    pub fn axes(&self) -> &[crate::VariationAxis] {
        &self.design.axes
    }

    /// Named instances.
    pub fn instances(&self) -> &[crate::Instance] {
        &self.design.instances
    }

    /// Normalise and clamp design values. The last setting for an axis wins.
    /// # Errors
    /// Unknown axes, nonfinite values or more than 64 settings.
    pub fn coords(&self, input: &[(Tag, f64)]) -> Result<Coords, FontError> {
        self.design.coords(self.id, input)
    }

    pub(crate) fn same(&self, c: &Coords) -> Result<(), FontError> {
        if self.id == c.face { Ok(()) } else { Err(FontError::OtherFace) }
    }

    /// A global MVAR adjustment by value tag. Absent tags give zero.
    /// # Errors
    /// Coordinates of another face.
    pub fn metric_delta(&self, tag: Tag, c: &Coords) -> Result<Fixed, FontError> {
        self.same(c)?;
        Ok(Fixed(self.mvar.metric(tag, c.values())))
    }

    /// Vertical origin from VORG with VVAR adjustment.
    /// # Errors
    /// Unknown glyph or coordinates of another face.
    pub fn vertical_origin_at(&self, g: u16, c: &Coords) -> Result<Option<Fixed>, FontError> {
        self.same(c)?;
        Ok(self
            .vertical_origin(g)?
            .map(|v| Fixed(Fixed::units(v.into()).0 + self.vvar.as_ref().map_or(0, |m| m.get(3, g, c.values())))))
    }

    /// Vertical origin in font units, including the TrueType top phantom
    /// where VORG is absent. Empty TrueType glyphs have zero yMax.
    pub fn column_origin(&self, g: u16, c: &Coords) -> Result<Option<Fixed>, FontError> {
        if let Some(y) = self.vertical_origin_at(g, c)? {
            return Ok(Some(y));
        }
        let (Drawn::TrueType(glyf, _), Some(v)) = (&self.drawn, self.vertical) else { return Ok(None) };
        let at = v.start + 2 * usize::from(g) + 2 * usize::from(v.long.min(g + 1));
        let bearing = i16::from_be_bytes([self.bytes[at], self.bytes[at + 1]]);
        let y = i64::from(glyf.y_max(&self.bytes, g)?) + i64::from(bearing);
        let delta = self.variations.get(g as usize).map_or(0, |v| v.top(c.values()));
        Ok(Some(Fixed((y << 16) + delta)))
    }
    /// Work bound for both advances and the vertical origin together.
    pub fn column_steps(&self, g: u16) -> u64 {
        self.advance_steps(g)
            + 2 * self.vvar.as_ref().map_or(0, |m| m.cost() as u64)
            + 2 * self.variations.get(g as usize).map_or(0, |v| v.work)
            + 8
    }

    /// Advance from the metric store, falling back to varied phantom points.
    /// # Errors
    /// Unknown glyph or coordinates of another face.
    pub fn advance_at(&self, g: u16, axis: Axis, c: &Coords) -> Result<Option<Fixed>, FontError> {
        self.same(c)?;
        let Some(base) = self.advance(g, axis)? else { return Ok(None) };
        let vertical = axis == Axis::Vertical;
        let table = if vertical { &self.vvar } else { &self.hvar };
        let d = match table {
            Some(m) => m.get(0, g, c.values()),
            None => self.variations.get(g as usize).map_or(0, |v| v.advance(vertical, c.values())),
        };
        Ok(Some(Fixed(Fixed::units(base.into()).0 + d)))
    }

    /// Its identity.
    #[must_use]
    pub const fn id(&self) -> FaceId {
        self.id
    }

    /// Its tables, by tag.
    #[must_use]
    pub fn tables(&self) -> &[TableRecord] {
        &self.records
    }

    /// Which outlines it has.
    #[must_use]
    pub const fn outlines(&self) -> Outlines {
        self.outlines
    }

    /// How many glyphs it has, glyph 0 the one drawn for a character it lacks.
    #[must_use]
    pub const fn glyph_count(&self) -> u16 {
        self.glyphs
    }

    /// What it measures.
    #[must_use]
    pub const fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// Its names.
    #[must_use]
    pub const fn names(&self) -> &Names {
        &self.names
    }

    /// The subtable its characters are mapped by.
    #[must_use]
    pub const fn cmap_used(&self) -> CmapUsed {
        self.cmap.used
    }

    /// What it holds that was not read.
    #[must_use]
    pub fn unread(&self) -> &[Unread] {
        &self.unread
    }

    /// The bytes the read kept, itself included, each block with what the allocator may round it up to.
    #[must_use]
    pub const fn kept(&self) -> u64 {
        self.kept
    }

    /// The most bytes the read kept at once.
    #[must_use]
    pub const fn peak(&self) -> u64 {
        self.peak
    }

    /// The steps the read took.
    #[must_use]
    pub const fn steps(&self) -> u64 {
        self.steps
    }

    /// The glyph for `c`, or `None` where the font maps `c` to none.
    ///
    /// # Errors
    ///
    /// None for a font that was read: an error would be a fault of this crate, said as a sentence.
    pub fn glyph(&self, c: char) -> Result<Option<u16>, FontError> {
        self.cmap.glyph(&self.bytes, c)
    }

    /// The glyph for `c` followed by the variation selector `selector`, where the font names that sequence: its usual
    /// glyph for `c` where the sequence is a default one, the sequence's own glyph else.
    ///
    /// # Errors
    ///
    /// As [`Font::glyph`].
    pub fn glyph_variant(&self, c: char, selector: char) -> Result<Option<u16>, FontError> {
        self.cmap.variant(&self.bytes, c, selector)
    }

    fn has(&self, glyph: u16) -> Result<(), FontError> {
        if glyph < self.glyphs { Ok(()) } else { Err(FontError::NoSuchGlyph { glyph, glyphs: self.glyphs }) }
    }

    /// How far `glyph` advances the pen along `axis`, in units per em; `None` along the vertical where the font has no
    /// vertical metrics.
    ///
    /// # Errors
    ///
    /// [`FontError::NoSuchGlyph`] for a glyph past its count.
    pub fn advance(&self, glyph: u16, axis: Axis) -> Result<Option<u16>, FontError> {
        self.has(glyph)?;
        let advances = match axis {
            Axis::Horizontal => self.horizontal,
            Axis::Vertical => match self.vertical {
                Some(advances) => advances,
                None => return Ok(None),
            },
        };
        let at = advances.start + 4 * usize::from(glyph.min(advances.long - 1));
        let place = Where::Table(Tag(if axis == Axis::Horizontal { *b"hmtx" } else { *b"vmtx" }));
        self.bytes
            .get(at..at + 2)
            .map(|it| Some(u16::from_be_bytes([it[0], it[1]])))
            .ok_or(FontError::Truncated { place, what: "a part the read checked" })
    }

    /// Draws `glyph`'s outline through `pen`, in its font units, y up. A glyph with no outline, as a space, draws nothing.
    ///
    /// # Errors
    ///
    /// [`FontError::NoSuchGlyph`] for a glyph past its count; any other would be a fault of this crate, said as a
    /// sentence.
    pub fn outline(&self, glyph: u16, pen: &mut impl Pen) -> Result<(), FontError> {
        self.has(glyph)?;
        self.draw(glyph, &[], pen)
    }

    /// Draw a glyph at normalised coordinates.
    /// # Errors
    /// Unknown glyph or coordinates of another face.
    pub fn outline_at(&self, glyph: u16, c: &Coords, pen: &mut impl Pen) -> Result<(), FontError> {
        self.same(c)?;
        self.has(glyph)?;
        self.draw(glyph, c.values(), pen)
    }

    fn draw(&self, glyph: u16, coords: &[i16], pen: &mut impl Pen) -> Result<(), FontError> {
        match &self.drawn {
            Drawn::TrueType(glyf, work) => {
                glyf.draw(&self.bytes, glyph, work[glyph as usize], (&self.variations, coords), pen)
            }
            Drawn::Cff(cff) => cff.draw(&self.bytes, glyph, pen),
            Drawn::Two(two) => two.draw(&self.bytes, glyph, coords, pen),
        }
    }

    /// Where `glyph`'s vertical origin is, in units per em up from the baseline, where the font says it in `VORG`.
    ///
    /// # Errors
    ///
    /// [`FontError::NoSuchGlyph`] for a glyph past its count.
    pub fn vertical_origin(&self, glyph: u16) -> Result<Option<i16>, FontError> {
        self.has(glyph)?;
        let Some(origins) = self.origins else { return Ok(None) };
        let entry = |i: usize| {
            let at = origins.start + 4 * i;
            self.bytes
                .get(at..at + 4)
                .map(|it| (u16::from_be_bytes([it[0], it[1]]), i16::from_be_bytes([it[2], it[3]])))
        };
        let (mut low, mut high) = (0, usize::from(origins.count));
        while low < high {
            let middle = low + (high - low) / 2;
            let Some((at, origin)) = entry(middle) else {
                return Err(FontError::Truncated {
                    place: Where::Table(Tag(*b"VORG")),
                    what: "a part the read checked",
                });
            };
            match at.cmp(&glyph) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Ok(Some(origin)),
            }
        }
        Ok(Some(origins.default))
    }
}

/// What the outlines hold that is passed over: hints, and a component's rounding to the grid.
#[derive(Clone, Copy, Debug, Default)]
struct Passed {
    hints: bool,
    grid: bool,
}

/// Which outlines a face of `version` with these tables has, or why it has none that can be read.
fn outlines(version: u32, has: impl Fn(&[u8; 4]) -> bool) -> Result<Outlines, FontError> {
    let truetype = has(b"glyf") || has(b"loca");
    let (cff, cff2) = (has(b"CFF "), has(b"CFF2"));
    let kinds = u64::from(truetype) + u64::from(cff) + u64::from(cff2);
    if kinds > 1 {
        return invalid(Where::Directory, "the count of kinds of outlines it has", kinds);
    }
    if truetype {
        for tag in [b"glyf", b"loca"] {
            if !has(tag) {
                return Err(FontError::Missing { table: Tag(*tag) });
            }
        }
    }
    let wanted = if truetype || (!cff && !cff2 && version == TRUETYPE) { TRUETYPE } else { CFF };
    if version != wanted {
        return invalid(Where::Directory, "the version, for the outlines it has", version.into());
    }
    match (truetype, cff, cff2) {
        (true, ..) => Ok(Outlines::TrueType),
        (_, true, _) => Ok(Outlines::Cff),
        (_, _, true) => Ok(Outlines::Cff2),
        _ if version == TRUETYPE => Err(FontError::Missing { table: Tag(*b"glyf") }),
        _ => Err(FontError::Missing { table: Tag(*b"CFF ") }),
    }
}

/// What the face holds that was not read, charged and kept exactly.
fn unread(
    records: &[TableRecord],
    glyph_names: bool,
    left_out: [bool; 6],
    signed: bool,
    passed: Passed,
    kern: bool,
    kept: &mut Kept,
) -> Result<Box<[Unread]>, FontError> {
    let tables = records.iter().filter(|record| !(READ.contains(&&record.tag.0) || kern && record.tag.0 == *b"kern"));
    let names = KEPT.iter().zip(left_out).filter(|(_, out)| *out).map(|(id, _)| Unread::Name { id: *id });
    let count = tables.clone().count()
        + 1
        + usize::from(glyph_names)
        + names.clone().count()
        + usize::from(signed)
        + usize::from(passed.hints)
        + usize::from(passed.grid);
    kept.things::<Unread>(count)?;
    let mut out = Vec::with_capacity(count);
    out.extend(tables.map(|record| Unread::Table { tag: record.tag, kind: Kind::of(record.tag) }));
    out.push(Unread::Checksums);
    if glyph_names {
        out.push(Unread::GlyphNames);
    }
    out.extend(names);
    if signed {
        out.push(Unread::Signature);
    }
    if passed.hints {
        out.push(Unread::Hints);
    }
    if passed.grid {
        out.push(Unread::GridRounding);
    }
    Ok(out.into_boxed_slice())
}

// Windows horizontal format 0. Leave other dialects and combined tables unread.
fn pairs(mut c: Cursor<'_>, glyphs: u16, steps: &mut Steps) -> Result<Option<(usize, usize)>, FontError> {
    let what = "the legacy kerning pairs";
    if c.u16(what)? != 0 || c.u16(what)? != 1 || c.u16(what)? != 0 {
        return Ok(None);
    }
    let len = c.u16(what)?;
    if c.u16(what)? != 1 {
        return Ok(None);
    }
    let n = c.u16(what)?;
    if usize::from(len) != 14 + 6 * usize::from(n) {
        return invalid(c.place(), what, len.into());
    }
    c.skip(6, what)?;
    let start = c.position();
    let mut prev = None;
    steps.take(n.into(), c.place())?;
    for _ in 0..n {
        let key = c.u32(what)?;
        if key >> 16 >= glyphs.into() || key as u16 >= glyphs || prev >= Some(key) {
            return invalid(c.place(), what, key.into());
        }
        prev = Some(key);
        c.skip(2, what)?;
    }
    Ok(Some((start, n.into())))
}

impl Font {
    /// Upper bound verified at read for each outline, including components.
    pub fn glyph_budget(&self) -> u64 {
        self.glyph_budget
    }
    /// Shared file storage for accounting across collection faces.
    pub fn storage(&self) -> &Arc<[u8]> {
        &self.bytes
    }
    /// Whether horizontal legacy kerning is available.
    pub fn has_kerning(&self) -> bool {
        self.kern.is_some()
    }
    /// Kerning in design units for a checked horizontal format-zero pair.
    pub fn kerning(&self, left: u16, right: u16) -> i16 {
        let Some((start, n)) = self.kern else { return 0 };
        let rows = self.bytes[start..start + 6 * n].as_chunks::<6>().0;
        let key = (u32::from(left) << 16) | u32::from(right);
        rows.binary_search_by_key(&key, |r| u32::from_be_bytes([r[0], r[1], r[2], r[3]]))
            .map_or(0, |i| i16::from_be_bytes([rows[i][4], rows[i][5]]))
    }
}

impl Font {
    /// Upper bound on region work for one horizontal advance.
    pub fn advance_steps(&self, g: u16) -> u64 {
        self.hvar.as_ref().map_or_else(|| self.variations.get(g as usize).map_or(0, |v| v.work), |m| m.cost() as u64)
    }
    /// Region work for one global metric.
    pub fn metric_steps(&self) -> usize {
        self.mvar.cost()
    }
    /// Region work for one adjustment coordinate in this face.
    pub fn adjustment_steps(&self) -> usize {
        self.layout_store.delta_steps
    }
}

impl Font {
    /// Per-glyph upper bound including traversal and pen emission at the checked coordinates.
    pub fn outline_work(&self, glyph: u16, c: &Coords) -> Result<u64, FontError> {
        self.same(c)?;
        self.has(glyph)?;
        let i = glyph as usize;
        // Each TT point can be transformed and copied at eight component levels.
        // Allow three visits per level and sixteen for decoding, variation passes,
        // contour extraction and output. Repeated children are counted each time.
        // Type 2 counts tokens and blend work, including calls and both seac paths.
        Ok(match &self.drawn {
            Drawn::TrueType(_, w) => 40 * u64::from(w[i]),
            Drawn::Cff(f) => 1 + 4 * u64::from(f.work[i]),
            Drawn::Two(f) => 1 + 4 * u64::from(f.font.work[i]),
        })
    }
    /// Simultaneous heap storage for gathering a checked outline, excluding the pen.
    pub fn outline_scratch(&self, glyph: u16) -> Result<usize, FontError> {
        self.has(glyph)?;
        // Live sibling prefixes are disjoint. Allow parent and child copies,
        // spare capacity and growth overlap, gvar total and delta vectors,
        // and small initial buffers at each of nine levels. Type 2 uses the stack.
        Ok(match &self.drawn {
            Drawn::TrueType(_, w) => (w[glyph as usize] as usize).saturating_mul(320).saturating_add(4096),
            _ => 0,
        })
    }
}
