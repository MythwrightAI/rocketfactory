//! Unicode 17 paragraph analysis over unchanged UTF-8. All public ranges are byte ranges.
mod properties;
pub use properties::*;
mod bidi;
mod breaks;
use bidi::Class;
use std::ops::Range;
/// Paragraph direction.
#[derive(Clone, Copy, Debug)]
pub enum Direction {
    /// First strong outside isolates.
    Auto,
    /// Forced even base.
    Ltr,
    /// Forced odd base.
    Rtl,
}
/// Allocation rounding charge, checked against core in the tests.
pub const BLOCK: usize = 4 * size_of::<usize>();
/// Lower either cap for a particular client.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Maximum UTF-8 bytes.
    pub bytes: usize,
    /// Maximum live allocation including scratch.
    pub memory: usize,
}
impl Limits {
    /// CPU ceiling for the host to enforce. The engine reads no clock.
    pub const CPU: std::time::Duration = std::time::Duration::from_secs(2);
}
impl Default for Limits {
    fn default() -> Self {
        Self { bytes: 1 << 20, memory: 64 << 20 }
    }
}
/// Reason for a refused analysis or line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The line exceeded its caller’s remaining work.
    Work,
    /// Input too long.
    Length,
    /// Allocation budget exceeded.
    Memory,
    /// Descending byte range.
    Reversed,
    /// Offset past text.
    Outside,
    /// Interior UTF-8 byte.
    Boundary,
    /// Line crosses a paragraph end.
    Paragraph,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Work => "Line exceeds the work limit.",
            Self::Length => "Text exceeds the byte limit.",
            Self::Memory => "Analysis exceeds the memory limit.",
            Self::Reversed => "The line runs backwards.",
            Self::Outside => "The line extends beyond the text.",
            Self::Boundary => "The line cuts a scalar.",
            Self::Paragraph => "The line crosses a paragraph.",
        })
    }
}
impl std::error::Error for Error {}
/// Line opportunity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Break {
    /// Optional break.
    Allowed,
    /// Mandatory after a separator, opens another line.
    Hard,
    /// Mandatory at end without separator.
    End,
}
/// One scalar of the original text.
#[derive(Debug, Clone, Copy)]
pub struct Scalar {
    /// Source value.
    pub ch: char,
    /// UTF-8 start.
    pub start: u32,
    /// Resolved script.
    pub script: Script,
    /// Level before L1, absent for X9.
    pub level: Option<u8>,
    /// Start of extended grapheme.
    pub cluster: bool,
    p: Properties,
    /// Encoded mirror, if any. Use at odd line levels when mirrored.
    pub mirror: Option<char>,
    class: Class,
    base: u8,
    paragraph_end: bool,
    op: Option<Break>,
    prohibit_start: bool,
    prohibit_end: bool,
}
/// L4 action for the shaper after resolving a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirroring {
    /// Keep the original glyph.
    None,
    /// Use the mirrored character where available.
    Character(char),
    /// Mirror the glyph without changing the character.
    Glyph,
}
impl Scalar {
    /// Decide L4 using the containing run's adjusted level.
    pub fn mirroring(&self, level: u8) -> Mirroring {
        if level.is_multiple_of(2) || !self.p.mirrored() {
            Mirroring::None
        } else {
            self.mirror.map_or(Mirroring::Glyph, Mirroring::Character)
        }
    }
    /// Original Unicode properties, including the mirrored flag and bidi class.
    pub fn properties(&self) -> Properties {
        self.p
    }
    fn end(&self) -> usize {
        self.start as usize + self.ch.len_utf8()
    }
}
/// Immutable scalar and paragraph analysis.
#[derive(Debug)]
pub struct Analysis {
    s: Vec<Scalar>,
    len: usize,
    empty: u8,
    /// Allocation retained.
    pub kept: usize,
    /// Maximum charged live allocation.
    pub peak: usize,
    /// Scalar work including bidi processing.
    pub work: u64,
}
// All counts are bounded by 2^20 before this call. Even the sum of
// all simultaneously live arrays fits in a 32-bit address space.
fn charge<T>(n: usize) -> usize {
    if n == 0 { 0 } else { size_of::<T>() * n + BLOCK }
}
/// Analyze once for repeated wrapping.
/// # Errors
/// Refuses oversized text and allocations before reserving.
pub fn analyze(text: &str, dir: Direction, l: &Limits) -> Result<Analysis, Error> {
    if text.len() > l.bytes.min(1 << 20) {
        return Err(Error::Length);
    }
    let n = text.chars().count();
    let kept = charge::<Scalar>(n);
    let peak = kept + charge::<bidi::Node>(n).max(charge::<breaks::Item>(n));
    if peak > l.memory.min(64 << 20) {
        return Err(Error::Memory);
    }
    let mut s = Vec::with_capacity(n);
    for (i, ch) in text.char_indices() {
        let p = properties(ch);
        s.push(Scalar {
            mirror: if p.mirrored() { mirror(ch) } else { None },
            ch,
            start: i as u32,
            script: p.script(),
            level: None,
            p,
            cluster: false,
            class: Class::of(p.bidi()),
            base: 0,
            op: None,
            paragraph_end: false,
            prohibit_start: PROHIBITED_START.contains(ch),
            prohibit_end: PROHIBITED_END.contains(ch),
        });
    }
    let mut work = n as u64;
    breaks::resolve(&mut s, &mut work);
    let mut nodes = vec![bidi::Node::default(); n];
    let mut first = 0;
    for i in 0..n {
        let end = s[i].class == Class::B && !(s[i].ch == '\r' && text.as_bytes().get(s[i].end()) == Some(&b'\n'));
        if end || i + 1 == n {
            s[i].paragraph_end = end;
            let para = &mut s[first..=i];
            breaks::scripts(para, &mut work);
            bidi::resolve(para, &mut nodes[first..=i], dir, &mut work);
            first = i + 1;
        }
    }
    Ok(Analysis { s, len: text.len(), kept, peak, work, empty: u8::from(matches!(dir, Direction::Rtl)) })
}
/// A level run in visual order.
#[derive(Clone, Debug)]
pub struct Run {
    /// Logical byte span.
    pub bytes: Range<u32>,
    /// Odd runs expand backwards.
    pub level: u8,
}
/// Line-specific L1 and L2 answers.
#[derive(Debug)]
pub struct Line {
    /// L1 levels in logical order, X9 entries absent.
    pub levels: Vec<Option<u8>>,
    /// L2 byte starts excluding X9.
    pub order: Vec<u32>,
    /// Visual runs retaining all source bytes.
    pub runs: Vec<Run>,
    /// Peak including analysis.
    pub peak: usize,
    /// Line work.
    pub work: u64,
}
impl Analysis {
    /// Original scalar records in logical order.
    pub fn scalars(&self) -> &[Scalar] {
        &self.s
    }
    /// Paragraph byte ranges and base levels.
    pub fn paragraphs(&self) -> impl Iterator<Item = (Range<usize>, u8)> + '_ {
        self.ranges(false)
    }
    /// Mandatory layout lines with their original paragraph base. Includes
    /// the empty line after a final hard break. No new paragraph analysis.
    pub fn hard_lines(&self) -> impl Iterator<Item = (Range<usize>, u8)> + '_ {
        self.ranges(true)
    }
    fn ranges(&self, lines: bool) -> impl Iterator<Item = (Range<usize>, u8)> + '_ {
        let mut i = 0;
        let boundary = move |x: &Scalar| x.paragraph_end || (lines && x.op == Some(Break::Hard));
        let trailing = self.s.last().filter(|x| !x.paragraph_end).map_or(self.empty, |x| x.base);
        self.s
            .split_inclusive(boundary)
            .map(move |r| {
                let start = i;
                i = r.last().unwrap().end();
                (start..i, r[0].base)
            })
            .chain(self.s.last().is_none_or(boundary).then_some((self.len..self.len, trailing)))
    }
    /// Extended grapheme ranges.
    pub fn graphemes(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let mut i = 0;
        self.s.iter().enumerate().filter_map(move |(j, x)| {
            if self.s.get(j + 1).is_none_or(|y| y.cluster) {
                let a = i;
                i = x.end();
                Some(a..i)
            } else {
                None
            }
        })
    }
    /// Untailored UAX 14.
    pub fn breaks(&self) -> impl Iterator<Item = (usize, Break)> + '_ {
        self.s.iter().filter_map(|x| Some((x.end(), x.op?))).chain(self.s.is_empty().then_some((0, Break::End)))
    }
    /// Paragraph-safe layout opportunities, optionally applying Japanese prohibitions.
    pub fn layout_breaks(&self, japanese: bool) -> impl Iterator<Item = (usize, Break)> + '_ {
        self.s
            .iter()
            .enumerate()
            .filter_map(move |(i, x)| {
                let op = if x.paragraph_end { Break::Hard } else { x.op? };
                if op == Break::Allowed {
                    let y = self.s.get(i + 1)?;
                    if !y.cluster || japanese && (x.prohibit_end || y.prohibit_start) {
                        return None;
                    }
                }
                Some((x.end(), op))
            })
            .chain(self.s.is_empty().then_some((0, Break::End)))
    }
    /// Thai and Lao spans without dictionary segmentation.
    pub fn dictionary_spans(&self) -> impl Iterator<Item = (Range<usize>, Script)> + '_ {
        self.s.chunk_by(|a, b| a.script == b.script && a.p.line() == b.p.line()).filter_map(|r| {
            let x = r[0];
            (x.p.line() == "SA" && matches!(&x.script, b"Thai" | b"Laoo"))
                .then(|| (x.start as usize..r.last().unwrap().end(), x.script))
        })
    }
    fn index(&self, i: usize) -> Result<usize, Error> {
        if i > self.len {
            return Err(Error::Outside);
        }
        if i == self.len {
            return Ok(self.s.len());
        }
        self.s.binary_search_by_key(&(i as u32), |x| x.start).map_err(|_| Error::Boundary)
    }
    /// Resolve a line within one paragraph.
    /// # Errors
    /// Rejects invalid ranges and exceeded limits.
    pub fn line(&self, r: Range<usize>, limits: &Limits) -> Result<Line, Error> {
        self.line_with_budget(r, limits, u64::MAX)
    }
    /// As line, debiting each pass before walking it.
    pub fn line_with_budget(&self, r: Range<usize>, limits: &Limits, budget: u64) -> Result<Line, Error> {
        if r.start > r.end {
            return Err(Error::Reversed);
        }
        let s = &self.s[self.index(r.start)?..self.index(r.end)?];
        let n = s.len();
        let mut work = 3 * n as u64;
        if work > budget {
            return Err(Error::Work);
        }
        if s[..n.saturating_sub(1)].iter().any(|x| x.paragraph_end) {
            return Err(Error::Paragraph);
        }
        if r.len() > limits.bytes {
            return Err(Error::Length);
        }
        let peak = self.kept + charge::<Option<u8>>(n) + charge::<u32>(n) + charge::<Run>(n);
        if peak > limits.memory.min(64 << 20) {
            return Err(Error::Memory);
        }
        let mut levels = Vec::with_capacity(n);
        levels.extend(s.iter().map(|x| x.level));
        let mut reset = true;
        for (x, v) in s.iter().zip(&mut levels).rev() {
            use Class::*;
            if v.is_none() {
                continue;
            }
            reset = match x.class {
                B | S => true,
                WS | Lri | Rli | Fsi | Pdi => reset,
                _ => false,
            };
            if reset {
                *v = Some(x.base)
            }
        }

        let mut runs: Vec<Run> = Vec::with_capacity(n);
        let mut level = s.first().map_or(self.empty, |x| x.base);
        for (x, v) in s.iter().zip(&levels) {
            level = v.unwrap_or(level);
            if let Some(last) = runs.last_mut()
                && last.level == level
            {
                last.bytes.end = x.end() as u32
            } else {
                runs.push(Run { bytes: x.start..x.end() as u32, level })
            }
        }
        let mut order = Vec::with_capacity(n);
        for (i, v) in levels.iter().enumerate() {
            if v.is_some() {
                order.push(i as u32)
            }
        }
        reorder(&mut runs, |x| x.level, &mut work, budget)?;
        reorder(&mut order, |i| levels[*i as usize].unwrap(), &mut work, budget)?;
        for i in &mut order {
            *i = s[*i as usize].start
        }
        Ok(Line { levels, order, runs, peak, work })
    }
}
fn reorder<T>(a: &mut [T], level: impl Fn(&T) -> u8, work: &mut u64, budget: u64) -> Result<(), Error> {
    let high = a.iter().map(&level).max().unwrap_or(0);
    let low = a.iter().map(&level).filter(|v| v % 2 == 1).min().unwrap_or(127);
    for k in (low..=high).rev() {
        *work += a.len() as u64;
        if *work > budget {
            return Err(Error::Work);
        }
        for part in a.split_mut(|x| level(x) < k) {
            *work += part.len() as u64;
            if *work > budget {
                return Err(Error::Work);
            }
            part.reverse();
        }
    }
    Ok(())
}
// Japanese tailoring from the Argo vertical layout contract.
const PROHIBITED_START: &str =
    "、。，．〕〉》」』】〙〗〟｠»ヽヾーァィゥェォッャュョヮヵヶぁぃぅぇぉっゃゅょゎ゛゜‐–〜?!‼⁇⁈⁉・:;/､）］｝";
const PROHIBITED_END: &str = "〔〈《「『【〘〖〝｟«（［｛｢£$¥＄￥＃";

#[cfg(test)]
mod tests;
