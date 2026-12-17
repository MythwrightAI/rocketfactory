//! Type 2 charstrings, run through a pen: every number and operator a step, held to the glyph's steps and to what the
//! read has left, at most 48 operands (513 in CFF2), subroutines at most [`SUBROUTINE_DEPTH`] deep, each called by a number held to
//! its INDEX after the bias. Hints are read and passed over, since outlines are drawn unhinted. The arithmetic and
//! storage operators are refused as not read yet, and `seac` is one level deep, its two glyphs found by the caller.

use crate::{
    fixed::{MOST_UNITS, ONE, Point},
    store::Store,
    variation::{mul, scalar},
};

use super::index::Index;
use crate::cursor::Cursor;
use crate::error::{FontError, Where, invalid, not_yet};
use crate::pen::Pen;

/// The most levels of subroutines a charstring may call into: 10, as the format's own limit.
pub const SUBROUTINE_DEPTH: u32 = 10;

/// The steps a glyph may take: its own limit, and what the read has left of its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Budget {
    pub(crate) used: u64,
    /// Whether any charstring run under it has hints, which are passed over.
    pub(crate) hints: bool,
    glyph: u64,
    read_left: u64,
    read: u64,
    here: Where,
    table: Where,
}

impl Budget {
    pub(crate) const fn new(glyph: u64, read_left: u64, read: u64, here: Where, table: Where) -> Self {
        Self { used: 0, hints: false, glyph, read_left, read, here, table }
    }

    pub(crate) const fn step(&mut self) -> Result<(), FontError> {
        self.used += 1;
        if self.used > self.glyph {
            return Err(FontError::Work { place: self.here, limit: self.glyph });
        }
        if self.used > self.read_left {
            return Err(FontError::Work { place: self.table, limit: self.read });
        }
        Ok(())
    }
}

/// A glyph made of two others by `seac`: the accent's offset, and the two glyphs' codes in the Standard Encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seac {
    pub(crate) offset: Point,
    pub(crate) base: u8,
    pub(crate) accent: u8,
}

/// How a run ended.
enum End {
    Return,
    Char(Option<Seac>),
}

/// Where a glyph's charstring runs: the file, the global subroutines and its own, and the glyph.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) global: Index,
    pub(crate) local: Option<Index>,
    pub(crate) here: Where,
}

/// One charstring's run: its stack, its place, and what it has drawn.
pub(crate) struct Machine<'a, 'p, P: Pen, const N: usize> {
    bytes: &'a [u8],
    global: Index,
    local: Option<Index>,
    here: Where,
    pen: &'p mut P,
    budget: &'p mut Budget,
    offset: Point,
    seac: bool,
    pub(crate) hints: bool,
    variation: Option<(&'a Store, &'a [i16])>,
    vs: usize,
    blended: [bool; N],
    reach: i64,
    used_vs: bool,
    stack: [i64; N],
    len: usize,
    at: Point,
    start: Option<Point>,
    drawn: bool,
    stems: u64,
    width: bool,
}

/// A subroutine's number is biased by the count of its INDEX.
const fn bias(count: u32) -> i64 {
    if count < 1240 {
        107
    } else if count < 33_900 {
        1131
    } else {
        32_768
    }
}

impl<'a, 'p, P: Pen, const N: usize> Machine<'a, 'p, P, N> {
    /// A run in `context` through `pen`, its points moved by `offset`, which may end in a `seac` where `seac` says so.
    pub(crate) const fn new(
        context: Context<'a>,
        pen: &'p mut P,
        budget: &'p mut Budget,
        offset: Point,
        seac: bool,
    ) -> Self {
        Self {
            bytes: context.bytes,
            global: context.global,
            local: context.local,
            here: context.here,
            pen,
            budget,
            offset,
            seac,
            hints: false,
            variation: None,
            vs: 0,
            blended: [false; N],
            reach: 0,
            used_vs: false,
            stack: [0; N],
            len: 0,
            at: Point::new(0, 0),
            start: None,
            drawn: false,
            stems: 0,
            width: true,
        }
    }

    /// Runs the charstring `code` to its `endchar`, giving the `seac` it ends with, if any.
    pub(crate) fn glyph(&mut self, code: Cursor<'_>) -> Result<Option<Seac>, FontError> {
        match self.run(code, 0)? {
            End::Char(seac) => Ok(seac),
            End::Return => invalid(self.here, "a return outside any subroutine", 11),
        }
    }

    pub(super) fn configure(&mut self, store: &'a Store, coords: &'a [i16], index: usize) {
        self.width = false;
        self.variation = Some((store, coords));
        self.vs = index;
    }
    fn variation_op(&mut self, op: u8) -> Result<(), FontError> {
        let Some((store, coords)) = self.variation else { return invalid(self.here, "variation operator", op.into()) };
        if self.len == 0 {
            return invalid(self.here, "missing variation operand", op.into());
        }
        self.len -= 1;
        let a = self.stack[self.len];
        if self.blended[self.len] {
            return invalid(self.here, "blended vsindex or blend count", op.into());
        }
        if a < 0 || a % ONE != 0 {
            return invalid(self.here, "variation operand", a as u64);
        }
        let n = (a / ONE) as usize;
        if op == 15 {
            if self.used_vs || store.regions(n).is_none() {
                return invalid(self.here, "vsindex", n as u64);
            }
            self.used_vs = true;
            self.vs = n;
            return Ok(());
        }
        self.used_vs = true;
        let Some(regions) = store.regions(self.vs) else { return invalid(self.here, "vsindex", self.vs as u64) };
        let count = regions.len();
        if n == 0 || n > self.len / (count + 1) {
            return invalid(self.here, "blend count", n as u64);
        }
        let start = self.len - n * (count + 1);
        let mut weights = [0; N];
        for (slot, region) in weights.iter_mut().zip(regions) {
            for _ in region {
                self.budget.step()?;
            }
            *slot = scalar(region, coords);
        }
        for i in 0..n {
            for (j, &weight) in weights[..count].iter().enumerate() {
                self.budget.step()?;
                self.stack[start + i] += mul(self.stack[start + n + i * count + j], weight);
            }
            self.blended[start + i] = true;
        }
        self.len = start + n;
        Ok(())
    }
    fn push(&mut self, value: i64) -> Result<(), FontError> {
        if self.len == N {
            return invalid(self.here, "a charstring's count of operands", N as u64 + 1);
        }
        if self.variation.is_some() {
            // Every input enters at most one accumulated displacement. Flex can undo a displacement,
            // which returns to an earlier coordinate. Count even hints and inactive deltas.
            self.reach += value.abs();
            if self.reach > MOST_UNITS * ONE {
                return invalid(self.here, "CFF2 operand sum", (self.reach >> 16) as u64);
            }
        }
        self.blended[self.len] = false;
        self.stack[self.len] = value;
        self.len += 1;
        Ok(())
    }

    /// The operands, less a width where this is the first operator that may carry one and `extra` says it does.
    fn operands(&mut self, extra: bool) -> ([i64; N], usize) {
        let skip = usize::from(self.width && extra);
        self.width = false;
        let mut out = [0; N];
        let n = self.len - skip;
        out[..n].copy_from_slice(&self.stack[skip..self.len]);
        self.len = 0;
        (out, n)
    }

    /// The operands of a drawing operator, which carries no width, held to the counts `fits` allows.
    fn drawing(&mut self, fits: impl Fn(usize) -> bool) -> Result<([i64; N], usize), FontError> {
        let n = self.len;
        self.len = 0;
        if !fits(n) {
            return invalid(self.here, "a count of operands its operator does not take", n as u64);
        }
        Ok((self.stack, n))
    }

    fn moved(&mut self, by: Point) {
        self.finish();
        self.at = self.at.plus(by);
        self.start = Some(self.at);
    }

    fn begin(&mut self) -> Result<(), FontError> {
        let Some(start) = self.start else { return invalid(self.here, "a line or curve before any move", 0) };
        if !self.drawn {
            self.pen.move_to(start.plus(self.offset));
            self.drawn = true;
        }
        Ok(())
    }

    fn line(&mut self, x: i64, y: i64) -> Result<(), FontError> {
        self.begin()?;
        self.at = self.at.plus(Point::new(x, y));
        self.pen.line_to(self.at.plus(self.offset));
        Ok(())
    }

    fn curve(&mut self, d: [i64; 6]) -> Result<(), FontError> {
        self.begin()?;
        let first = self.at.plus(Point::new(d[0], d[1]));
        let second = first.plus(Point::new(d[2], d[3]));
        self.at = second.plus(Point::new(d[4], d[5]));
        self.pen.cubic_to(first.plus(self.offset), second.plus(self.offset), self.at.plus(self.offset));
        Ok(())
    }

    fn finish(&mut self) {
        if self.drawn {
            self.pen.close();
        }
        self.drawn = false;
        self.start = None;
    }

    fn stems(&mut self) -> Result<(), FontError> {
        let (_, n) = self.operands(self.len % 2 == 1);
        if n % 2 != 0 {
            return invalid(self.here, "a count of a hint's operands, not in pairs", n as u64);
        }
        self.stems += n as u64 / 2;
        self.hints = true;
        Ok(())
    }

    fn call(&mut self, global: bool, level: u32) -> Result<Option<End>, FontError> {
        if self.len == 0 {
            return invalid(self.here, "a count of operands its operator does not take", 0);
        }
        self.len -= 1;
        if self.blended[self.len] {
            return invalid(self.here, "a blended subroutine number", 0);
        }
        let number = self.stack[self.len];
        if number & 0xFFFF != 0 {
            return invalid(self.here, "a subroutine's number, not whole", number as u64);
        }
        let index = if global { Some(self.global) } else { self.local };
        let count = index.map_or(0, |index| index.count);
        let i = (number >> 16) + bias(count);
        let item = u32::try_from(i).ok().and_then(|i| index.and_then(|index| index.item(self.bytes, i)));
        let Some((start, end)) = item else {
            return invalid(self.here, "a subroutine's number, past its INDEX", i as u64);
        };
        if level >= SUBROUTINE_DEPTH {
            return Err(FontError::Depth { place: self.here, what: "subroutines", limit: SUBROUTINE_DEPTH });
        }
        let code = Cursor::new(self.bytes, start as u64, (end - start) as u64, self.here, "a subroutine")?;
        match self.run(code, level + 1)? {
            End::Return => Ok(None),
            end => Ok(Some(end)),
        }
    }

    fn run(&mut self, mut code: Cursor<'_>, level: u32) -> Result<End, FontError> {
        while code.remaining() > 0 {
            self.budget.step()?;
            let b0 = code.u8("an operator or operand")?;
            match b0 {
                15 | 16 if self.variation.is_some() => self.variation_op(b0)?,
                11 | 14 if self.variation.is_some() => return invalid(self.here, "explicit end in CFF2", b0.into()),
                28 => self.push(i64::from(code.i16("an operand")?) << 16)?,
                32..=246 => self.push((i64::from(b0) - 139) << 16)?,
                247..=250 => {
                    let b1 = i64::from(code.u8("an operand")?);
                    self.push(((i64::from(b0) - 247) * 256 + b1 + 108) << 16)?;
                }
                251..=254 => {
                    let b1 = i64::from(code.u8("an operand")?);
                    self.push((-(i64::from(b0) - 251) * 256 - b1 - 108) << 16)?;
                }
                255 => self.push(code.i32("an operand")?.into())?,
                1 | 3 | 18 | 23 => self.stems()?,
                19 | 20 => {
                    if self.len > 0 {
                        self.stems()?;
                    }
                    self.width = false;
                    self.hints = true;
                    code.skip(self.stems.div_ceil(8) as usize, "a hint's mask")?;
                }
                10 | 29 => {
                    if let Some(end) = self.call(b0 == 29, level)? {
                        return Ok(end);
                    }
                }
                11 if level > 0 => return Ok(End::Return),
                11 => return invalid(self.here, "a return outside any subroutine", 11),
                14 => return self.end().map(End::Char),
                12 => self.escaped(code.u8("an escaped operator")?)?,
                _ => self.geometry(b0)?,
            }
        }
        if self.variation.is_some() {
            if level > 0 {
                return Ok(End::Return);
            }
            if self.len != 0 {
                return invalid(self.here, "unused CFF2 operands", self.len as u64);
            }
            self.finish();
            return Ok(End::Char(None));
        }
        let what = if level == 0 { "a charstring, with no endchar" } else { "a subroutine, with no return" };
        Err(FontError::Truncated { place: self.here, what })
    }

    // Keep operand copies off the recursive subroutine stack, including in debug wasm.
    #[inline(never)]
    fn geometry(&mut self, b0: u8) -> Result<(), FontError> {
        match b0 {
            21 | 22 | 4 => {
                let wanted = if b0 == 21 { 2 } else { 1 };
                let (a, n) = self.operands(self.len == wanted + 1);
                if n != wanted {
                    return invalid(self.here, "a count of operands its operator does not take", n as u64);
                }
                let by = match b0 {
                    21 => Point::new(a[0], a[1]),
                    22 => Point::new(a[0], 0),
                    _ => Point::new(0, a[0]),
                };
                self.moved(by);
            }
            5 => {
                let (a, n) = self.drawing(|n| n >= 2 && n % 2 == 0)?;
                for pair in a[..n].chunks(2) {
                    self.line(pair[0], pair[1])?;
                }
            }
            6 | 7 => {
                let (a, n) = self.drawing(|n| n >= 1)?;
                for (i, d) in a[..n].iter().enumerate() {
                    if (i % 2 == 0) == (b0 == 6) { self.line(*d, 0)? } else { self.line(0, *d)? }
                }
            }
            8 => {
                let (a, n) = self.drawing(|n| n >= 6 && n % 6 == 0)?;
                for six in a[..n].chunks(6) {
                    self.curve([six[0], six[1], six[2], six[3], six[4], six[5]])?;
                }
            }
            24 => {
                let (a, n) = self.drawing(|n| n >= 8 && (n - 2) % 6 == 0)?;
                for six in a[..n - 2].chunks(6) {
                    self.curve([six[0], six[1], six[2], six[3], six[4], six[5]])?;
                }
                self.line(a[n - 2], a[n - 1])?;
            }
            25 => {
                let (a, n) = self.drawing(|n| n >= 8 && n % 2 == 0)?;
                for pair in a[..n - 6].chunks(2) {
                    self.line(pair[0], pair[1])?;
                }
                let c = &a[n - 6..n];
                self.curve([c[0], c[1], c[2], c[3], c[4], c[5]])?;
            }
            26 | 27 => {
                let (a, n) = self.drawing(|n| n >= 4 && n % 4 <= 1)?;
                let (mut across, mut first) = (if n % 4 == 1 { a[0] } else { 0 }, n % 4);
                while first < n {
                    let c = &a[first..first + 4];
                    if b0 == 26 {
                        self.curve([across, c[0], c[1], c[2], 0, c[3]])?;
                    } else {
                        self.curve([c[0], across, c[1], c[2], c[3], 0])?;
                    }
                    across = 0;
                    first += 4;
                }
            }
            30 | 31 => {
                let (a, n) = self.drawing(|n| n >= 4 && n % 4 <= 1)?;
                let mut horizontal = b0 == 31;
                let mut first = 0;
                while first + 4 <= n {
                    let c = &a[first..first + 4];
                    let last = if first + 4 == n - 1 { a[n - 1] } else { 0 };
                    if horizontal {
                        self.curve([c[0], 0, c[1], c[2], last, c[3]])?;
                    } else {
                        self.curve([0, c[0], c[1], c[2], c[3], last])?;
                    }
                    horizontal = !horizontal;
                    first += 4;
                }
            }
            _ => return invalid(self.here, "an operator CFF does not have", b0.into()),
        }
        Ok(())
    }
    fn end(&mut self) -> Result<Option<Seac>, FontError> {
        let (a, n) = self.operands(self.len == 1 || self.len == 5);
        self.finish();
        match n {
            0 => Ok(None),
            4 if !self.seac => invalid(self.here, "a seac within the glyph of a seac", 4),
            4 => {
                let code = |value: i64| {
                    let whole = (value & 0xFFFF == 0).then_some(value >> 16);
                    whole.and_then(|it| u8::try_from(it).ok())
                };
                match (code(a[2]), code(a[3])) {
                    (Some(base), Some(accent)) => Ok(Some(Seac { offset: Point::new(a[0], a[1]), base, accent })),
                    _ => invalid(self.here, "a seac's code, not a whole number from 0 to 255", a[2] as u64),
                }
            }
            _ => invalid(self.here, "a count of operands its operator does not take", n as u64),
        }
    }

    fn escaped(&mut self, b1: u8) -> Result<(), FontError> {
        let flex = |n: usize| move |m: usize| m == n;
        match b1 {
            0 => self.len = 0,
            34 => {
                let (a, _) = self.drawing(flex(7))?;
                self.curve([a[0], 0, a[1], a[2], a[3], 0])?;
                self.curve([a[4], 0, a[5], -a[2], a[6], 0])?;
            }
            35 => {
                let (a, _) = self.drawing(flex(13))?;
                self.curve([a[0], a[1], a[2], a[3], a[4], a[5]])?;
                self.curve([a[6], a[7], a[8], a[9], a[10], a[11]])?;
            }
            36 => {
                let (a, _) = self.drawing(flex(9))?;
                self.curve([a[0], a[1], a[2], a[3], a[4], 0])?;
                self.curve([a[5], 0, a[6], a[7], a[8], -(a[1] + a[3] + a[7])])?;
            }
            37 => {
                let (a, _) = self.drawing(flex(11))?;
                let across: i64 = a[..10].iter().step_by(2).sum();
                let up: i64 = a[1..10].iter().step_by(2).sum();
                let last = if across.abs() > up.abs() { (a[10], -up) } else { (-across, a[10]) };
                self.curve([a[0], a[1], a[2], a[3], a[4], a[5]])?;
                self.curve([a[6], a[7], a[8], a[9], last.0, last.1])?;
            }
            3 | 4 | 5 | 9..=12 | 14 | 15 | 18 | 20..=24 | 26..=30 => {
                return not_yet(self.here, "an arithmetic or storage operator of a charstring", 1200 + u64::from(b1));
            }
            _ => return invalid(self.here, "an operator CFF does not have", 1200 + u64::from(b1)),
        }
        Ok(())
    }
}
