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
use crate::{FontLimits, Source, Tag};

/// The tables this read reads.
const READ: [&[u8; 4]; 14] = [
    b"head", b"maxp", b"hhea", b"hmtx", b"vhea", b"vmtx", b"VORG", b"OS/2", b"post", b"name", b"cmap", b"loca",
    b"glyf", b"CFF ",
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
    TrueType(Glyf),
    Cff(Cff),
    /// CFF2's outlines, which a later part of this reader reads: until then its glyphs draw nothing, and the font says
    /// so.
    Not,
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
    bytes: Arc<[u8]>,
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
    drawn: Drawn,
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
        let (drawn, passed) = match outlines {
            Outlines::TrueType => {
                let (loca, glyf) = (need(b"loca")?, need(b"glyf")?);
                let (drawn, passed) = glyf::read(loca, glyf, head.long, glyphs, limits, &mut kept, &mut steps)?;
                (Drawn::TrueType(drawn), Passed { hints: passed.instructions, grid: passed.grid })
            }
            Outlines::Cff => {
                let at = need(b"CFF ")?;
                let (drawn, hints) = cff::read(at, glyphs, head.units_per_em, limits, &mut kept, &mut steps)?;
                (Drawn::Cff(drawn), Passed { hints, grid: false })
            }
            Outlines::Cff2 => (Drawn::Not, Passed::default()),
        };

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
        let unread = unread(&records, glyph_names, left_out, source.signed(), passed, &mut kept)?;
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
            drawn,
            unread,
            kept: kept.now(),
            peak: kept.peak(),
            steps: steps.used(),
        })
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

    /// Draws `glyph`'s outline through `pen`, in its font units, y up. A glyph with no outline, as a space, draws nothing;
    /// so does every glyph of a face whose outlines are CFF2's, which [`Font::unread`] says are not read yet.
    ///
    /// # Errors
    ///
    /// [`FontError::NoSuchGlyph`] for a glyph past its count; any other would be a fault of this crate, said as a
    /// sentence.
    pub fn outline(&self, glyph: u16, pen: &mut impl Pen) -> Result<(), FontError> {
        self.has(glyph)?;
        match &self.drawn {
            Drawn::TrueType(glyf) => glyf.draw(&self.bytes, glyph, pen),
            Drawn::Cff(cff) => cff.draw(&self.bytes, glyph, pen),
            Drawn::Not => Ok(()),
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
    kept: &mut Kept,
) -> Result<Box<[Unread]>, FontError> {
    let tables = records.iter().filter(|record| !READ.contains(&&record.tag.0));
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
