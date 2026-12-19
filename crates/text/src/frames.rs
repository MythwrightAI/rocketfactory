//! Paragraph state shared by immutable prefixes.
use super::*;
use u::Break;

#[derive(Debug, Clone, Copy, PartialEq)]
/// Destination in the thread.
pub enum Frame {
    /// Unbounded terminal frame.
    Point {
        /// First baseline anchor.
        origin: Position,
    },
    /// Rectangular area in layout units.
    Area {
        /// Upper left.
        origin: Position,
        /// Available horizontal span.
        width: f64,
        /// Available vertical span.
        height: f64,
    },
}
impl Frame {
    fn geometry(self) -> (Position, f64, f64) {
        match self {
            Self::Point { origin } => (origin, f64::INFINITY, f64::INFINITY),
            Self::Area { origin, width, height } => (origin, width, height),
        }
    }
    fn validate(self, last: bool) -> Result<(), Error> {
        let (o, w, h) = self.geometry();
        const MAX: f64 = 16777216.;
        if !o.iter().all(|x| x.abs() <= MAX) {
            return Err(Error::Invalid("frame origin"));
        }
        match self {
            Self::Point { .. } if !last => Err(Error::Invalid("point order")),
            Self::Area { .. } if !(0. ..=MAX).contains(&w) || !(0. ..=MAX).contains(&h) => {
                Err(Error::Invalid("frame extent"))
            }
            _ => Ok(()),
        }
    }
}
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
/// Alignment relative to frame edges or a point anchor.
pub enum Align {
    /// Left edge or column start at the top.
    Left,
    /// Right edge or column end at the bottom.
    Right,
    /// Midpoint.
    Center,
    #[default]
    /// Paragraph start.
    Start,
    /// Paragraph end.
    End,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Reason for a line boundary.
pub enum End {
    /// Optional opportunity.
    Wrap,
    /// Break at a grapheme without an opportunity.
    Emergency,
    /// Mandatory separator.
    Hard,
    /// End of input.
    Text,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Which neighbour supplies the insertion point.
pub enum Affinity {
    /// After the preceding grapheme.
    Upstream,
    /// Before the following grapheme.
    Downstream,
}
#[derive(Debug, Clone, PartialEq)]
/// One insertion position.
pub struct Caret {
    /// Original UTF-8 boundary.
    pub byte: usize,
    /// Line index.
    pub line: usize,
    /// Neighbour at a directional or line boundary.
    pub affinity: Affinity,
    /// Absolute baseline position. In a column this is [axis, y along the column].
    pub position: Position,
    /// An internal division of a merged cluster.
    pub approximate: bool,
    natural: f64,
}
#[derive(Debug, Clone, PartialEq)]
/// Coverage of one frame, possibly empty.
pub struct FrameInfo {
    /// Original frame.
    pub frame: Frame,
    /// Logical source bytes.
    pub bytes: Range<usize>,
    /// Range of line indices.
    pub lines: Range<usize>,
    /// Height of accepted lines, or width consumed by columns.
    pub used_height: f64,
}
#[derive(Debug, Clone, PartialEq)]
/// One committed line or column.
pub struct Line {
    /// Index in the thread.
    pub frame: usize,
    /// Logical source bytes, including consumed separators.
    pub bytes: Range<usize>,
    /// Visual glyph indices.
    pub glyphs: Range<usize>,
    /// Caret indices.
    pub carets: Range<usize>,
    /// Paragraph embedding level.
    pub base: u8,
    /// Origin of the visual pen. A column starts at [axis, first pen y].
    pub baseline: Position,
    /// Signed pen displacement.
    pub advance: f64,
    /// Distance between extreme pen positions excluding logical trailing whitespace.
    /// A wrapped layout can break differently at its widest line’s width.
    pub width: f64,
    /// Common ascent, half the pitch for columns.
    pub ascent: f64,
    /// Common positive descent, half the pitch for columns.
    pub descent: f64,
    /// Top of the line box or right edge x of the column.
    pub top: f64,
    /// Strut height including leading, or column pitch.
    pub height: f64,
    /// Why the line ended.
    pub end: End,
    min: f64,
}
#[derive(Debug, Default)]
pub(super) struct Flow {
    pub(super) vertical: bool,
    pub(super) clusters: Vec<Cluster>,
    held: Option<Arc<Held>>,
    frames: Vec<FrameInfo>,
    lines: Vec<Line>,
    carets: Vec<Caret>,
    next: usize,
    empty: bool,
    align: Align,
}
impl Flow {
    pub(super) fn new(vertical: bool) -> Self {
        Self { vertical, ..Default::default() }
    }
}
#[derive(Debug)]
pub(super) struct Cluster {
    pub(super) orientation: Orientation,
    pub(super) joined: bool,
    pub(super) scalar: u32,
    pub(super) byte: u32,
    pub(super) face: u8,
    pub(super) missing: bool,
    level: u8,
    base: u8,
    glyph: u32,
    advance: f64,
    op: Option<Break>,
    whitespace: bool,
    unsafe_before: bool,
}
impl Cluster {
    pub(super) fn new(s: usize, byte: usize, face: usize, missing: bool, level: u8, base: u8) -> Self {
        Self {
            orientation: Orientation::Horizontal,
            joined: false,
            scalar: s as u32,
            byte: byte as u32,
            face: face as u8,
            missing,
            level,
            base,
            glyph: 0,
            advance: 0.,
            op: None,
            whitespace: false,
            unsafe_before: false,
        }
    }
}
#[derive(Debug)]
struct Held {
    margin: Option<f64>,
    text: String,
    analysis: u::Analysis,
    raw: Layout,
    features: Vec<Feature>,
    language: Option<Tag>,
    direction: Direction,
    height: f64,
    ascent: f64,
    descent: f64,
    kept: usize,
    max: usize,
    steps: u64,
}
/// Prepared paragraph state borrowing the checked face list.
pub struct Shaped<'f> {
    held: Arc<Held>,
    fonts: &'f Fonts<'f>,
}

pub(super) fn storage<T>(v: &Vec<T>) -> usize {
    if v.capacity() == 0 { 0 } else { v.capacity() * size_of::<T>() + BLOCK }
}
fn copy<T: Clone>(v: &[T], b: &mut Budget) -> Result<Vec<T>, Error> {
    b.pay(v.len())?;
    if !v.is_empty() {
        b.hold(size_of_val(v) + BLOCK)?
    }
    Ok(v.to_vec())
}
fn bounded(v: f64) -> Result<f64, Error> {
    if v.abs() <= 281474976710656. { Ok(v) } else { Err(Error::Invalid("position magnitude")) }
}
#[derive(Default)]
struct Measure {
    pen: f64,
    min: f64,
    max: f64,
}
impl Measure {
    fn add(&mut self, d: f64) -> Result<(), Error> {
        self.pen = bounded(self.pen + d)?;
        self.min = self.min.min(self.pen);
        self.max = self.max.max(self.pen);
        bounded(self.width())?;
        Ok(())
    }
    fn width(&self) -> f64 {
        self.max - self.min
    }
}

impl<'f> Shaped<'f> {
    /// Analyze and shape once, copying input and settings.
    pub fn new(text: &str, fonts: &'f Fonts<'f>, style: &Style<'_>, limits: &TextLimits) -> Result<Self, Error> {
        Self::build(text, fonts, style, limits, false)
    }
    /// Prepare top-to-bottom text with successive columns to the left.
    pub fn vertical_rl(
        text: &str,
        fonts: &'f Fonts<'f>,
        style: &Style<'_>,
        limits: &TextLimits,
    ) -> Result<Self, Error> {
        Self::build(text, fonts, style, limits, true)
    }
    fn build(
        text: &str,
        fonts: &'f Fonts<'f>,
        style: &Style<'_>,
        limits: &TextLimits,
        vertical: bool,
    ) -> Result<Self, Error> {
        let (mut raw, a) = prepare(text, fonts, style, limits, true, vertical)?;
        let n = a.scalars().len();
        let steps = limits.steps.min(1 << 25).min((2048 * n as u64).max(65536));
        let mut b = Budget {
            used: raw.kept + a.kept,
            peak: raw.peak,
            left: steps - raw.steps,
            memory: limits.memory.min(1 << 28),
            face: 0,
            bytes: 0..text.len(),
            max: limits.glyphs.min(1 << 22).min(n * 256),
        };
        b.hold(size_of::<Held>() - size_of::<Layout>() + 2 * size_of::<usize>() + BLOCK + text.len() + BLOCK)?;
        b.pay(3 * n)?;
        let features = copy(style.features, &mut b)?;
        let cs = &mut raw.flow.clusters;
        let mut used = [false; 64];
        used[0] = true;
        let mut turned = [false; 64];
        let mut pitch = style.size;
        for c in cs.iter() {
            used[c.face as usize] = true;
        }
        if vertical {
            b.pay(raw.glyphs.len())?;
            for g in &raw.glyphs {
                turned[g.face] |= !g.hidden && g.orientation == Orientation::Turned;
            }
        }
        let (mut ascent, mut descent, mut gap) = (0f64, 0f64, 0f64);
        let mut complex = [false; 64];
        for (i, f) in fonts.faces.iter().enumerate() {
            if !used[i] {
                continue;
            }
            b.face = i;
            let m = f.metrics();
            let co = &raw.faces[i].1;
            let metric = |v: i16, t| -> Result<f64, Error> {
                bounded((v as f64 + f.metric_delta(Tag(t), co)?.to_f64()) * style.size / f64::from(m.units_per_em))
            };
            b.pay(3 * (1 + f.metric_steps()))?;
            ascent = ascent.max(metric(m.ascender, *b"hasc")?);
            descent = descent.max(-metric(m.descender, *b"hdsc")?);
            gap = gap.max(metric(m.line_gap, *b"hlgp")?);
            if vertical {
                if let Some((a, d, g)) = m.vertical {
                    b.pay(3 * (1 + f.metric_steps()))?;
                    pitch = pitch.max(metric(a, *b"vasc")? - metric(d, *b"vdsc")? + metric(g, *b"vlgp")?);
                }
                if turned[i] {
                    b.pay(3 * (1 + f.metric_steps()))?;
                    pitch = pitch.max(
                        metric(m.ascender, *b"hasc")? - metric(m.descender, *b"hdsc")? + metric(m.line_gap, *b"hlgp")?,
                    );
                }
            }
            b.left -= f.layout().selection_steps(b.left).ok_or_else(|| b.err("feature selection"))?;
            complex[i] = f.has_kerning()
                || f.layout().substitutions(co)?.lookup_count() != 0
                || f.layout().positioning(co)?.lookup_count() != 0;
        }
        if vertical {
            ascent = pitch / 2.;
            descent = ascent;
            gap = 0.;
        }
        let height = bounded(style.size.max(ascent + descent + gap))?;
        let base = a.paragraphs().last().map_or(0, |x| x.1);
        b.reserve(cs, 1)?;
        cs.push(Cluster::new(n, text.len(), 0, false, base, base));
        let mut ops = a.layout_breaks(vertical).peekable();
        let mut eligible = true;
        let mut separator = false;
        for i in 0..cs.len() - 1 {
            b.pay(1)?;
            let c = &cs[i];
            let script = a.scalars()[c.scalar as usize].script;
            // All internal boundaries of a run with potentially contextual lookups are conservative.
            let unsafe_before = i > 0
                && cs[i - 1].face == c.face
                && cs[i - 1].level == c.level
                && cs[i - 1].orientation == c.orientation
                && a.scalars()[cs[i - 1].scalar as usize].script == script
                && (complex[c.face as usize] || matches!(&script, b"Arab" | b"Syrc" | b"Mong"));
            // Preparation already broke the run at a paragraph edge.
            cs[i].unsafe_before = separator || (unsafe_before && cs[i - 1].op != Some(Break::Hard));
            // Keep a space with a visible combining mark in the measured span.
            let scalars = &a.scalars()[cs[i].scalar as usize..cs[i + 1].scalar as usize];
            b.pay(scalars.len())?;
            separator = matches!(scalars[0].ch, '\u{b}' | '\u{c}' | '\u{2028}');
            eligible &= !separator && !matches!(scalars[0].ch, '\u{1c}'..='\u{1e}');
            cs[i].whitespace = scalars.iter().all(|s| {
                matches!(s.ch,
                '\t'..='\r' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
                | ' ' | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200b}'
                | '\u{205f}' | '\u{3000}')
            });
            if ops.peek().is_some_and(|x| x.0 == cs[i + 1].byte as usize) {
                cs[i].op = ops.next().map(|x| x.1)
            }
        }
        drop(ops);
        let mut total = 0.;
        let mut j = 0;
        for (k, g) in raw.glyphs.iter().enumerate() {
            b.pay(1)?;
            eligible &= g.advance >= 0.;
            total += g.advance;
            if k > 0 && raw.glyphs[k - 1].bytes == g.bytes {
                continue;
            }
            let first = j;
            while j + 1 < cs.len() && (cs[j].byte as usize) < g.bytes.end {
                cs[j].glyph = k as u32;
                cs[j].unsafe_before |= j != first;
                j += 1;
            }
            if first == j || cs[first].byte as usize != g.bytes.start || cs[j].byte as usize != g.bytes.end {
                return Err(Error::Invalid("cluster coverage"));
            }
            let mut width = 0.;
            for x in raw.glyphs[k..].iter().take_while(|x| x.bytes == g.bytes) {
                width = bounded(width + x.advance)?
            }
            let part = width / (j - first) as f64;
            let mut left = width;
            for c in &mut cs[first..j] {
                c.advance = part;
                left -= part
            }
            cs[j - 1].advance += left;
        }
        if j + 1 != cs.len() {
            return Err(Error::Invalid("cluster coverage"));
        }
        cs[j].unsafe_before = separator;
        cs[j].glyph = raw.glyphs.len() as u32;
        raw.steps = steps - b.left;
        raw.peak = b.peak;
        Ok(Self {
            fonts,
            held: Arc::new(Held {
                margin: eligible.then_some(total / 268435456.),
                text: text.into(),
                analysis: a,
                raw,
                features,
                language: style.language,
                direction: style.direction,
                height,
                ascent,
                descent,
                kept: b.used,
                max: b.max,
                steps,
            }),
        })
    }
    /// Height of every line box, or column pitch.
    pub fn height(&self) -> f64 {
        self.held.height
    }
    /// Storage retained including shared analysis.
    pub fn kept(&self) -> usize {
        self.held.kept
    }
    /// Peak storage during preparation.
    pub fn peak(&self) -> usize {
        self.held.raw.peak
    }
    /// Preparation work excluding paragraph analysis.
    pub fn steps(&self) -> u64 {
        self.held.raw.steps
    }
    /// Fill a finite list of frames from the beginning.
    pub fn lay_out(&self, frames: &[Frame], align: Align) -> Result<Layout, Error> {
        self.fill(None, frames, align).map_err(layout_error)
    }
    /// Append frames to a prefix made by this exact preparation.
    pub fn resume(&self, prefix: &Layout, frames: &[Frame]) -> Result<Layout, Error> {
        if !prefix.flow.held.as_ref().is_some_and(|h| Arc::ptr_eq(h, &self.held)) {
            return Err(Error::Invalid("foreign prefix"));
        }
        self.fill(Some(prefix), frames, prefix.flow.align).map_err(layout_error)
    }
}
/// Prepare and lay out a single frame.
pub fn lay_out(
    text: &str,
    fonts: &Fonts<'_>,
    style: &Style<'_>,
    limits: &TextLimits,
    frame: Frame,
    align: Align,
) -> Result<Layout, Error> {
    Shaped::new(text, fonts, style, limits)?.lay_out(&[frame], align)
}

impl Held {
    fn cs(&self) -> &[Cluster] {
        &self.raw.flow.clusters
    }
    fn start(self: &Arc<Self>, prefix: Option<&Layout>, align: Align) -> Result<(Layout, Budget), Error> {
        let limits = self.raw.limits;
        let overlap = prefix.map_or(0, |p| p.kept - self.kept);
        let mut b = Budget {
            used: self.kept,
            peak: self.kept,
            left: self.steps,
            memory: limits.memory.min(1 << 28),
            face: 0,
            bytes: 0..self.text.len(),
            max: self.max,
        };
        b.hold(overlap + size_of::<Layout>())?;
        for (_, c) in &self.raw.faces {
            b.hold(size_of_val(c.values()) + BLOCK)?;
            b.pay(c.values().len())?
        }
        let mut flow = Flow {
            held: Some(Arc::clone(self)),
            vertical: self.raw.flow.vertical,
            align,
            empty: self.text.is_empty() || self.cs().iter().rev().nth(1).is_some_and(|c| c.op == Some(Break::Hard)),
            ..Default::default()
        };
        let mut glyphs = vec![];
        if let Some(p) = prefix {
            flow.frames = copy(&p.flow.frames, &mut b)?;
            flow.lines = copy(&p.flow.lines, &mut b)?;
            flow.carets = copy(&p.flow.carets, &mut b)?;
            flow.next = p.flow.next;
            flow.empty = p.flow.empty;
            glyphs = copy(&p.glyphs, &mut b)?;
        }
        let l = Layout {
            flow,
            kept: 0,
            glyphs,
            notes: copy(&prefix.unwrap_or(&self.raw).notes, &mut b)?,
            faces: copy(&self.raw.faces, &mut b)?,
            size: self.raw.size,
            limits,
            steps: 0,
            peak: 0,
        };
        Ok((l, b))
    }
    fn finish(&self, mut l: Layout, b: Budget, p: Option<&Layout>) -> Layout {
        l.kept = b.used - p.map_or(0, |x| x.kept - self.kept);
        l.peak = b.peak;
        l.steps = self.steps - b.left;
        l
    }
    fn cut(&self, start: usize, width: f64, b: &mut Budget) -> Result<(usize, Option<usize>), Error> {
        let cs = self.cs();
        let mut legal = None;
        let mut group = start;
        let mut m = Measure::default();
        for (i, c) in cs[..cs.len() - 1].iter().enumerate().skip(start) {
            b.pay(1)?;
            if !c.joined {
                group = i;
            }
            m.add(c.advance)?;
            // Pending spaces count only if we take another non-space. Keep
            // scanning after an oversized first grapheme for its spaces too.
            if !c.whitespace && m.width() > width && group > start {
                let strict = legal.unwrap_or(group);
                // Only a hard start can speculate. The margin rules out a trial,
                // never accepts a line (decision 0030).
                let hard = start == 0 || cs[start - 1].op == Some(Break::Hard);
                if hard && !self.margin.is_some_and(|margin| m.pen > width + margin) {
                    for (j, tail) in cs.iter().enumerate().skip(i) {
                        b.pay(1)?;
                        if matches!(tail.op, Some(Break::Hard | Break::End)) {
                            return Ok((j + 1, Some(strict)));
                        }
                    }
                }
                return Ok((strict, None));
            }
            match c.op {
                Some(Break::Hard | Break::End) => return Ok((i + 1, None)),
                Some(Break::Allowed) if !cs[i + 1].joined => legal = Some(i + 1),
                Some(Break::Allowed) => {}
                None => {}
            }
        }
        Ok((cs.len() - 1, None))
    }
    fn retreat(&self, start: usize, end: usize, b: &mut Budget) -> Result<usize, Error> {
        let mut emergency = None;
        for i in (start + 1..end).rev() {
            b.pay(1)?;
            if self.cs()[i].joined {
                continue;
            }
            emergency.get_or_insert(i);
            if self.cs()[i - 1].op.is_some() {
                return Ok(i);
            }
        }
        Ok(emergency.unwrap_or(start))
    }
}

impl Shaped<'_> {
    fn fill(&self, prefix: Option<&Layout>, frames: &[Frame], align: Align) -> Result<Layout, Error> {
        let prior = prefix.map_or(&[][..], |p| p.frames());
        if frames.len() > 1024 - prior.len() {
            return Err(Error::Invalid("frame count"));
        }
        let total = prior.len() + frames.len();
        for (i, f) in prior.iter().map(|x| x.frame).chain(frames.iter().copied()).enumerate() {
            f.validate(i + 1 == total)?
        }
        let h = &self.held;
        let (mut l, mut b) = h.start(prefix, align)?;
        b.pay(total)?;
        for &frame in frames {
            let first = l.flow.lines.len();
            let byte = h.cs()[l.flow.next].byte as usize;
            let (origin, w, hgt) = frame.geometry();
            let vertical = l.flow.vertical;
            let (width, height) = if vertical { (hgt, w) } else { (w, hgt) };
            while l.overflow().is_some() {
                let n = l.flow.lines.len() - first;
                if (n + 1) as f64 * h.height > height {
                    break;
                }
                let y = if vertical {
                    let first_axis = if w.is_infinite() { origin[0] } else { origin[0] + w - h.height / 2. };
                    bounded(first_axis - n as f64 * h.height)?
                } else {
                    bounded(
                        origin[1]
                            + n as f64 * h.height
                            + if height.is_infinite() { 0. } else { (h.height + h.ascent - h.descent) * 0.5 },
                    )?
                };
                let index = l.flow.frames.len();
                self.place(width, y, &mut l, &mut b)
                    .map_err(|e| Error::Frame { index, cause: Box::new(layout_error(e)) })?;
                l.position(l.flow.lines.len() - 1, frame)?;
            }
            let lines = first..l.flow.lines.len();
            b.reserve(&mut l.flow.frames, 1)?;
            l.flow.frames.push(FrameInfo {
                frame,
                bytes: byte..h.cs()[l.flow.next].byte as usize,
                used_height: bounded(lines.len() as f64 * h.height)?,
                lines,
            });
        }
        Ok(h.finish(l, b, prefix))
    }
    fn place(&self, width: f64, y: f64, l: &mut Layout, b: &mut Budget) -> Result<(), Error> {
        let h = &self.held;
        let cs = h.cs();
        let start = l.flow.next;
        let first = l.glyphs.len();
        b.bytes = cs[start].byte as usize..h.text.len();
        let (mut end, mut fallback) = h.cut(start, width, b)?;
        let mut retreats = 2;
        loop {
            let bytes = cs[start].byte as usize..cs[end].byte as usize;
            b.bytes = bytes.clone();
            b.face = cs[start].face as usize;
            if start < end {
                self.trial(start..end, l, b, false)?
            }
            let mut content = end;
            while content > start && cs[content - 1].whitespace {
                b.pay(1)?;
                content -= 1;
            }
            let cutoff = cs[content].byte as usize;
            // L1 can put the logical suffix at the visual left. Keep the
            // entire pen movement for carets, but bound only content edges.
            let mut m = Measure { pen: 0., min: f64::INFINITY, max: f64::NEG_INFINITY };
            let gs = &l.glyphs[first..];
            b.pay(3 * gs.len())?;
            for g in gs {
                let before = m.pen;
                m.pen = bounded(before + g.advance)?;
                if g.bytes.start < cutoff {
                    m.min = m.min.min(before).min(m.pen);
                    m.max = m.max.max(before).max(m.pen);
                }
            }
            if m.min > m.max {
                m.min = if cs[start].base % 2 == 1 { m.pen } else { 0. };
                m.max = m.min;
            }
            bounded(m.width())?;
            if m.width() > width {
                if let Some(strict) = fallback.take() {
                    l.glyphs.truncate(first);
                    end = strict;
                    continue;
                }
                if retreats > 0 && content > start + 1 {
                    retreats -= 1;
                    let shorter = h.retreat(start, content, b)?;
                    if shorter > start {
                        l.glyphs.truncate(first);
                        end = shorter;
                        continue;
                    }
                }
                b.bytes = bytes.clone();
                b.note(l, Kind::Overwide)?;
            }
            let kind = if end == start {
                l.flow.empty = false;
                End::Text
            } else {
                match cs[end - 1].op {
                    Some(Break::Hard) => End::Hard,
                    Some(Break::Allowed) => End::Wrap,
                    Some(Break::End) => End::Text,
                    None => End::Emergency,
                }
            };
            let i = l.flow.carets.len();
            h.stops(first, l, b)?;
            let line = Line {
                frame: l.flow.frames.len(),
                bytes,
                glyphs: first..l.glyphs.len(),
                carets: i..l.flow.carets.len(),
                base: cs[start].base,
                baseline: if l.flow.vertical { [y, 0.] } else { [0., y] },
                advance: m.pen,
                width: m.width(),
                min: m.min,
                ascent: h.ascent,
                descent: h.descent,
                top: if l.flow.vertical {
                    bounded(y + h.height / 2.)?
                } else {
                    bounded(y - (h.height + h.ascent - h.descent) * 0.5)?
                },
                height: h.height,
                end: kind,
            };
            b.reserve(&mut l.flow.lines, 1)?;
            l.flow.lines.push(line);
            l.flow.next = end;
            break;
        }
        Ok(())
    }

    fn trial(&self, r: Range<usize>, l: &mut Layout, b: &mut Budget, force: bool) -> Result<(), Error> {
        let h = &self.held;
        let cs = h.cs();
        let line = h
            .analysis
            .line_with_budget(
                b.bytes.clone(),
                &u::Limits { bytes: b.bytes.len(), memory: b.memory - b.used + h.analysis.kept },
                b.left,
            )
            .map_err(|e| if matches!(e, u::Error::Work) { b.err("layout steps") } else { Error::Unicode(e) })?;
        b.left -= line.work;
        let cost = line.peak - h.analysis.kept;
        b.hold(cost)?;
        let first = l.glyphs.len();
        let mut redo = cs[r.start].unsafe_before || cs[r.end].unsafe_before;
        let mut level = cs[r.start].base;
        let base = cs[r.start].scalar as usize;
        for i in r.clone() {
            b.pay(1)?;
            level = cluster_level(&line, &cs[i..], base, level);
            redo |= level != cs[i].level;
        }
        if redo || force {
            let style =
                Style { size: l.size, direction: h.direction, language: h.language, features: &h.features, axes: &[] };
            let mut v = vec![];
            let mut scratch = vec![];
            let mut key = None;
            let mut level = cs[r.start].base;
            // Paragraph diagnostics were already emitted. Never merge a trial into that stream.
            let notes = std::mem::take(&mut l.notes);
            for i in r {
                let c = &cs[i];
                let next = &cs[i + 1];
                let s = &h.analysis.scalars()[c.scalar as usize..next.scalar as usize];
                level = cluster_level(&line, &cs[i..], base, level);
                let face = c.face as usize;
                let k = (face, s[0].script, level, c.orientation);
                if let Some(old) = key
                    && (old != k || indic::script(k.1).is_some() && !c.joined)
                {
                    run::flush(old, self.fonts, &style, &mut v, l, b).map_err(reshape_error)?
                }
                key = Some(k);
                b.face = face;
                b.bytes = c.byte as usize..next.byte as usize;
                if c.missing {
                    scratch.clear();
                    b.reserve(&mut scratch, 1)?;
                    scratch.push(run::Slot::default())
                } else if !run::map(s, self.fonts.faces[face], level, &mut scratch, b)? {
                    return Err(Error::Invalid("line face coverage"));
                }
                if l.glyphs.len() + v.len() + scratch.len() > b.max {
                    return Err(b.err("glyph count"));
                }
                b.reserve(&mut v, scratch.len())?;
                for mut g in scratch.drain(..) {
                    g.bytes = b.bytes.clone();
                    if indic::script(k.1).is_some() {
                        b.pay(1)?;
                    }
                    g.initial =
                        indic::script(k.1).is_some() && indic::initial(&h.analysis.scalars()[..c.scalar as usize]);
                    v.push(g)
                }
            }
            if let Some(k) = key {
                run::flush(k, self.fonts, &style, &mut v, l, b).map_err(reshape_error)?
            }
            b.used -= storage(&v) + storage(&scratch) + storage(&l.notes);
            l.notes = notes;
        } else {
            let glyphs = &h.raw.glyphs[cs[r.start].glyph as usize..cs[r.end].glyph as usize];
            if first + glyphs.len() > b.max {
                return Err(b.err("glyph count"));
            }
            b.pay(glyphs.len())?;
            b.reserve(&mut l.glyphs, glyphs.len())?;
            l.glyphs.extend_from_slice(glyphs);
        }
        run::visual(&mut l.glyphs[first..], b)?;
        b.used -= cost;
        Ok(())
    }
}

fn cluster_level(line: &u::Line, c: &[Cluster], base: usize, prev: u8) -> u8 {
    line.levels[c[0].scalar as usize - base..c[1].scalar as usize - base]
        .iter()
        .flatten()
        .next()
        .copied()
        .unwrap_or(prev)
}

impl Held {
    fn stops(&self, first: usize, l: &mut Layout, b: &mut Budget) -> Result<(), Error> {
        let line = l.flow.lines.len();
        let cs = self.cs();
        b.pay(l.glyphs.len() - first)?;
        let mut stop = |byte, affinity, natural, approximate| -> Result<(), Error> {
            b.pay(1)?;
            b.reserve(&mut l.flow.carets, 1)?;
            l.flow.carets.push(Caret { byte, line, affinity, natural, approximate, position: [0.; 2] });
            Ok(())
        };
        if first == l.glyphs.len() {
            return stop(self.text.len(), Affinity::Downstream, 0., false);
        }
        let mut i = first;
        while i < l.glyphs.len() {
            let g = &l.glyphs[i];
            let mut x = g.x;
            while i < l.glyphs.len() && l.glyphs[i].bytes == g.bytes {
                x += l.glyphs[i].advance;
                i += 1
            }
            let a = cs.partition_point(|c| c.byte < g.bytes.start as u32);
            let z = cs.partition_point(|c| c.byte < g.bytes.end as u32);
            if z <= a || z >= cs.len() {
                return Err(Error::Invalid("caret cluster"));
            }
            let (left, right) = if g.level.is_multiple_of(2) { (g.x, x) } else { (x, g.x) };
            for j in a..z {
                let edge =
                    |k: usize| if k == z { right } else { left + (right - left) * ((k - a) as f64 / (z - a) as f64) };
                stop(cs[j].byte as usize, Affinity::Downstream, edge(j), j != a)?;
                stop(cs[j + 1].byte as usize, Affinity::Upstream, edge(j + 1), j + 1 != z)?;
            }
        }
        Ok(())
    }
}
impl Layout {
    /// Whether the inline axis runs downwards.
    pub fn is_vertical(&self) -> bool {
        self.flow.vertical
    }
    /// Nearest baseline, then nearest insertion stop across all lines sharing it.
    /// Ties retain stored order, including between distinct equidistant baselines.
    pub fn hit(&self, p: Position) -> Option<&Caret> {
        let a = usize::from(self.flow.vertical);
        let cmp = |x: f64, y: f64| x.abs().total_cmp(&y.abs());
        let line =
            self.lines().iter().min_by(|x, y| cmp(x.baseline[1 - a] - p[1 - a], y.baseline[1 - a] - p[1 - a]))?;
        self.lines()
            .iter()
            .filter(|l| l.baseline[1 - a] == line.baseline[1 - a])
            .flat_map(|l| &self.carets()[l.carets.clone()])
            .min_by(|x, y| cmp(x.position[a] - p[a], y.position[a] - p[a]))
    }
    /// Accepted lines in reading order.
    pub fn lines(&self) -> &[Line] {
        &self.flow.lines
    }
    /// All supplied frames including empty ones.
    pub fn frames(&self) -> &[FrameInfo] {
        &self.flow.frames
    }
    /// Insertion positions at grapheme edges.
    pub fn carets(&self) -> &[Caret] {
        &self.flow.carets
    }
    /// Retained storage including shared state once.
    pub fn kept(&self) -> usize {
        self.kept
    }
    /// First unplaced byte, or input length for a pending empty line.
    pub fn overflow(&self) -> Option<usize> {
        let h = self.flow.held.as_ref()?;
        (self.flow.next + 1 < h.cs().len() || self.flow.empty).then(|| h.cs()[self.flow.next].byte as usize)
    }
    /// Reposition from natural advances without reflow or shaping.
    pub fn aligned(&self, align: Align) -> Result<Self, Error> {
        let h = self.flow.held.as_ref().ok_or(Error::Invalid("unframed layout"))?;
        let (mut l, mut b) = h.start(Some(self), align)?;
        b.pay(l.glyphs.len() + l.flow.lines.len() + l.flow.carets.len())?;
        for i in 0..l.flow.lines.len() {
            let frame = l.flow.frames[l.flow.lines[i].frame].frame;
            l.position(i, frame)?;
        }
        Ok(h.finish(l, b, Some(self)))
    }
    fn position(&mut self, i: usize, frame: Frame) -> Result<(), Error> {
        let line = &mut self.flow.lines[i];
        let (o, w, height) = frame.geometry();
        let axis = usize::from(self.flow.vertical);
        let width = if self.flow.vertical { height } else { w };
        let slack = if width.is_infinite() { -line.width } else { width - line.width };
        let rtl = !line.base.is_multiple_of(2);
        let shift = match self.flow.align {
            Align::Center => slack * 0.5,
            Align::Right => slack,
            Align::Start if rtl => slack,
            Align::End if !rtl => slack,
            _ => 0.,
        };
        // line.min includes the displacement of any visually leading suffix.
        let x = bounded(o[axis] + shift - line.min)?;
        line.baseline[axis] = x;
        let y = line.baseline[1 - axis];
        let page = |p| if axis == 0 { [p, y] } else { [y, p] };
        let mut pen = 0.;
        for g in &mut self.glyphs[line.glyphs.clone()] {
            [g.x, g.y] = page(bounded(x + pen)?);
            pen += g.advance;
            bounded(g.x + g.offset[0])?;
            bounded(g.y + g.offset[1])?;
        }
        for c in &mut self.flow.carets[line.carets.clone()] {
            c.position = page(bounded(x + c.natural)?)
        }
        Ok(())
    }
}

fn layout_error(e: Error) -> Error {
    match e {
        Error::Limit { what: "shaping steps", face, bytes } => Error::Limit { what: "layout steps", face, bytes },
        Error::Limit { what: "memory", face, bytes } => Error::Limit { what: "layout memory", face, bytes },
        other => other,
    }
}
fn reshape_error(e: Error) -> Error {
    match e {
        Error::Limit { what: "shaping steps", face, bytes } => {
            Error::Limit { what: "line reshaping steps", face, bytes }
        }
        other => other,
    }
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
