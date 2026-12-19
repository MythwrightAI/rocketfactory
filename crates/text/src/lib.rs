//! Horizontal and vertical shaping over checked faces. Source offsets are always UTF-8 bytes.
use rocketfactory_core::BLOCK;
use rocketfactory_font::{Axis, Coords, FaceId, Font, Tag};
use rocketfactory_unicode as u;
use std::{ops::Range, sync::Arc};
mod frames;
/// A glyph's local axes in page space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Orientation {
    /// Horizontal baseline.
    #[default]
    Horizontal,
    /// Upright on a vertical baseline.
    Upright,
    /// Clockwise quarter turn of a horizontal run.
    Turned,
}
pub use frames::*;
mod lookup;
use lookup::indic;
mod outline;
mod run;
pub use outline::*;
pub use u::Direction;

/// Ordered, borrowed fallback faces.
pub struct Fonts<'a> {
    faces: &'a [&'a Font],
    /// Charged storage including each distinct source buffer once.
    bytes: u64,
}
impl<'a> Fonts<'a> {
    /// Storage of all faces and distinct source buffers.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    /// Validate the list and its storage before shaping.
    pub fn new(faces: &'a [&'a Font], limits: &TextLimits) -> Result<Self, Error> {
        if faces.is_empty() || faces.len() > 64 {
            return Err(Error::Invalid("face count"));
        }
        let mut bytes = 0;
        for (i, f) in faces.iter().enumerate() {
            bytes += f.kept();
            if !faces[..i].iter().any(|p| Arc::ptr_eq(f.storage(), p.storage())) {
                bytes += (f.storage().len() + BLOCK + 2 * size_of::<usize>()) as u64;
            }
        }
        if bytes > limits.font_bytes.min(TextLimits::default().font_bytes) {
            return Err(Error::Invalid("font storage"));
        }
        Ok(Self { faces, bytes })
    }
}
/// An OpenType feature setting. Last matching range wins.
#[derive(Debug, Clone)]
pub struct Feature {
    /// Printable feature identifier.
    pub tag: Tag,
    /// Source byte range, ending just past the last character.
    pub bytes: Range<usize>,
    /// Zero disables the feature. Alternates are numbered from one.
    pub value: u16,
}
/// Paragraph settings for horizontal layout.
pub struct Style<'a> {
    /// Em size in layout units, 0.01 through 65,536.
    pub size: f64,
    /// Paragraph base direction.
    pub direction: Direction,
    /// OpenType language system tag, or the script default.
    pub language: Option<Tag>,
    /// At most 256 ranged settings.
    pub features: &'a [Feature],
    /// At most 64 distinct design coordinates.
    pub axes: &'a [(Tag, f64)],
}
impl Default for Style<'_> {
    fn default() -> Self {
        Self { size: 16., direction: Direction::Auto, language: None, features: &[], axes: &[] }
    }
}
#[derive(Debug, Clone, Copy)]
/// Hard ceilings may be tightened per call.
pub struct TextLimits {
    /// UTF-8 input bytes.
    pub bytes: usize,
    /// Analysis, shaping scratch and output storage in bytes.
    pub memory: usize,
    /// Combined storage for the face list.
    pub font_bytes: u64,
    /// Maximum glyph count after substitution.
    pub glyphs: usize,
    /// Total shaping work.
    pub steps: u64,
    /// Combined outline work, charged before drawing each glyph.
    pub outline_steps: u64,
    /// Maximum storage for returned outlines and their command buffers.
    pub outline_bytes: usize,
}
impl Default for TextLimits {
    fn default() -> Self {
        Self {
            bytes: 1 << 20,
            memory: 1 << 28,
            font_bytes: if usize::BITS == 32 { 1 << 29 } else { 1 << 30 },
            glyphs: 1 << 22,
            steps: 1 << 25,
            outline_steps: 1 << 26,
            outline_bytes: 1 << 27,
        }
    }
}
#[derive(Debug)]
/// A failed call returns no partial layout.
pub enum Error {
    /// A frame failed without changing the supplied prefix.
    Frame {
        /// Index in the combined thread.
        index: usize,
        /// Resource or input that failed.
        cause: Box<Error>,
    },
    /// Invalid input or settings.
    Invalid(&'static str),
    /// Paragraph analysis failed.
    Unicode(u::Error),
    /// Checked face query failed.
    Font(rocketfactory_font::FontError),
    /// A shaping or outline budget was exhausted.
    Limit {
        /// Exhausted resource.
        what: &'static str,
        /// Face slot.
        face: usize,
        /// Affected source range.
        bytes: Range<usize>,
    },
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Frame { index, cause } => write!(f, "Frame {index} failed. {cause}"),
            Self::Invalid(s) => write!(f, "Text refused because of invalid {s}."),
            Self::Unicode(e) => e.fmt(f),
            Self::Font(e) => e.fmt(f),
            Self::Limit { what, face, bytes } => write!(f, "Text exceeded {what} at face {face}, bytes {bytes:?}."),
        }
    }
}
impl std::error::Error for Error {}
impl From<rocketfactory_font::FontError> for Error {
    fn from(e: rocketfactory_font::FontError) -> Self {
        Self::Font(e)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// A diagnostic for a source range.
pub enum Kind {
    /// Another face covered this cluster.
    Fallback,
    /// No single face covered this cluster.
    Missing,
    /// Generic plan used for this script.
    Generic(u::Script),
    /// Axis absent on this face.
    Axis(Tag),
    /// Fallback coordinate limited to the supported interval.
    Clamped(Tag),
    /// No such feature in the selected language.
    Feature(Tag),
    /// Apple shaping tables left unread.
    Apple,
    /// Only monochrome outlines are used.
    Colour,
    /// Omitted notes by kind, in declaration order, covering all face slots.
    Summary([usize; 12]),
    /// A line is wider than its frame.
    Overwide,
    /// Upright glyphs used a one-em step because vmtx was absent.
    MissingVertical,
    /// Unattached Indic signs.
    Broken,
    /// A potential syllable spans multiple fallback faces.
    Split,
}
#[derive(Debug, Clone, PartialEq)]
/// Adjacent equivalent diagnostics share a range.
pub struct Note {
    /// Reason for the diagnostic.
    pub kind: Kind,
    /// Affected UTF-8 span.
    pub bytes: Range<usize>,
    /// Index in the supplied face list.
    pub face: usize,
    /// Occurrences combined after the diagnostic limit.
    pub count: usize,
}
#[derive(Debug, Clone, PartialEq)]
/// One visual glyph on a line or column.
pub struct Glyph {
    /// Applied to local ink only. The placed origin is pen plus offset.
    pub orientation: Orientation,
    /// Face list index.
    pub face: usize,
    /// Glyph index in the selected face.
    pub id: u16,
    /// Source cluster, including all ligated components.
    pub bytes: Range<usize>,
    /// Resolved bidi level.
    pub level: u8,
    /// Pen location before placement.
    pub x: f64,
    /// Pen y in layout coordinates.
    pub y: f64,
    /// Pen movement after this glyph.
    pub advance: f64,
    /// Placement relative to the pen, positive y down.
    pub offset: [f64; 2],
    /// Reflect the outline along the inline axis for bidi mirroring.
    pub mirror: bool,
    /// Control or deleted glyph retained for source coverage.
    pub hidden: bool,
    /// A shaping dependency may cross this position.
    pub unsafe_break: bool,
}
#[derive(Debug)]
/// Visual output and the corresponding face identities.
pub struct Layout {
    flow: frames::Flow,
    kept: usize,
    glyphs: Vec<Glyph>,
    notes: Vec<Note>,
    faces: Vec<(FaceId, Coords)>,
    size: f64,
    limits: TextLimits,
    /// Charged shaping work excluding Unicode analysis.
    pub steps: u64,
    /// Peak charged bytes during shaping.
    pub peak: usize,
}
impl Layout {
    /// Visual order within each paragraph.
    pub fn glyphs(&self) -> &[Glyph] {
        &self.glyphs
    }
    /// Fallback, missing and unsupported typography diagnostics.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }
    /// Resolved coordinates for one slot.
    pub fn coordinates(&self, face: usize) -> Option<&Coords> {
        self.faces.get(face).map(|x| &x.1)
    }
}
struct Budget {
    left: u64,
    used: usize,
    peak: usize,
    memory: usize,
    face: usize,
    bytes: Range<usize>,
    max: usize,
}
impl Budget {
    fn err(&self, what: &'static str) -> Error {
        Error::Limit { what, face: self.face, bytes: self.bytes.clone() }
    }
    fn pay(&mut self, n: usize) -> Result<(), Error> {
        self.left = self.left.checked_sub(n as u64).ok_or_else(|| self.err("shaping steps"))?;
        Ok(())
    }
    fn hold(&mut self, n: usize) -> Result<(), Error> {
        self.used = self.used.saturating_add(n);
        self.peak = self.peak.max(self.used);
        if self.used > self.memory {
            return Err(self.err("memory"));
        }
        Ok(())
    }
    fn reserve<T>(&mut self, v: &mut Vec<T>, n: usize) -> Result<(), Error> {
        if v.len() + n > v.capacity() {
            let cap = (v.len() + n).max(v.capacity() * 2).max(4);
            self.hold(cap.saturating_mul(size_of::<T>()).saturating_add(BLOCK))?;
            let old = v.capacity();
            v.try_reserve_exact(cap - v.len()).map_err(|_| self.err("allocation"))?;
            if old > 0 {
                self.used -= old * size_of::<T>() + BLOCK
            }
        }
        Ok(())
    }
    fn note(&mut self, l: &mut Layout, kind: Kind) -> Result<(), Error> {
        if let Some(p) = l.notes.last_mut()
            && p.kind == kind
            && p.face == self.face
            && p.bytes.end == self.bytes.start
        {
            p.bytes.end = self.bytes.end;
            return Ok(());
        }
        if l.notes.len() >= 4096 {
            let index = match kind {
                Kind::Fallback => 0,
                Kind::Missing => 1,
                Kind::Generic(_) => 2,
                Kind::Axis(_) => 3,
                Kind::Clamped(_) => 4,
                Kind::Feature(_) => 5,
                Kind::Apple => 6,
                Kind::Colour => 7,
                Kind::Overwide => 8,
                Kind::MissingVertical => 9,
                Kind::Broken => 10,
                Kind::Split => 11,
                Kind::Summary(_) => return Err(Error::Invalid("nested summary")),
            };
            if l.notes.len() == 4096 {
                self.reserve(&mut l.notes, 1)?;
                l.notes.push(Note { kind: Kind::Summary([0; 12]), face: 0, bytes: self.bytes.clone(), count: 0 });
            }
            let p = &mut l.notes[4096];
            if let Kind::Summary(counts) = &mut p.kind {
                counts[index] += 1
            }
            p.count += 1;
            p.bytes.start = p.bytes.start.min(self.bytes.start);
            p.bytes.end = p.bytes.end.max(self.bytes.end);
            return Ok(());
        }
        self.reserve(&mut l.notes, 1)?;
        l.notes.push(Note { kind, face: self.face, bytes: self.bytes.clone(), count: 1 });
        Ok(())
    }
}
/// Shape each paragraph on one unwrapped horizontal baseline.
pub fn shape(text: &str, fonts: &Fonts<'_>, style: &Style<'_>, limits: &TextLimits) -> Result<Layout, Error> {
    prepare(text, fonts, style, limits, false, false).map(|(l, _)| l)
}
fn prepare(
    text: &str,
    fonts: &Fonts<'_>,
    style: &Style<'_>,
    limits: &TextLimits,
    logical: bool,
    vertical: bool,
) -> Result<(Layout, u::Analysis), Error> {
    let hard = TextLimits::default();
    let n = text.len();
    if n > limits.bytes.min(hard.bytes) {
        return Err(Error::Invalid("text length"));
    }
    if fonts.bytes > limits.font_bytes {
        return Err(Error::Invalid("font storage"));
    }
    if !(0.01..=65536.).contains(&style.size) || style.language.is_some_and(|t| !t.is_printable()) {
        return Err(Error::Invalid("size or language"));
    }
    if style.features.len() > 256
        || style.features.iter().any(|f| !f.tag.is_printable() || text.get(f.bytes.clone()).is_none())
    {
        return Err(Error::Invalid("feature range, tag or count"));
    }
    if style.axes.len() > 64
        || style
            .axes
            .iter()
            .enumerate()
            .any(|(i, (t, v))| !v.is_finite() || !t.is_printable() || style.axes[..i].iter().any(|(p, _)| p == t))
    {
        return Err(Error::Invalid("variation settings"));
    }
    let memory = limits.memory.min(hard.memory);
    let ul = u::Limits { bytes: n, memory };
    let a = u::analyze(text, style.direction, &ul).map_err(Error::Unicode)?;
    let count = a.scalars().len();
    let steps = limits.steps.min(hard.steps).min((count as u64 * 2048).max(65536));
    let mut b = Budget {
        left: steps,
        memory,
        used: a.kept,
        peak: a.peak,
        bytes: 0..n,
        face: 0,
        max: limits.glyphs.min(hard.glyphs).min(count * 256),
    };
    let mut l = Layout {
        flow: frames::Flow::new(vertical),
        kept: 0,
        glyphs: vec![],
        notes: vec![],
        faces: vec![],
        size: style.size,
        limits: *limits,
        steps: 0,
        peak: 0,
    };
    b.hold(size_of::<Layout>())?;
    b.reserve(&mut l.faces, fonts.faces.len())?;
    for (i, f) in fonts.faces.iter().enumerate() {
        b.face = i;
        let mut input = [(Tag(*b"    "), 0.); 64];
        let mut k = 0;
        for &(t, v) in style.axes {
            if let Some(axis) = f.axes().iter().find(|p| p.tag == t) {
                let x = v.clamp(axis.min.to_f64(), axis.max.to_f64());
                if x != v {
                    if i == 0 {
                        return Err(Error::Invalid("primary axis range"));
                    }
                    b.note(&mut l, Kind::Clamped(t))?
                }
                input[k] = (t, x);
                k += 1;
            } else {
                b.note(&mut l, Kind::Axis(t))?
            }
        }
        b.hold(f.axes().len() * 2 + BLOCK)?;
        l.faces.push((f.id(), f.coords(&input[..k])?));
    }
    run::paragraphs(&a, fonts, style, &mut l, &mut b, logical)?;
    l.kept = b.used - a.kept;
    l.steps = steps - b.left;
    l.peak = b.peak;
    Ok((l, a))
}
