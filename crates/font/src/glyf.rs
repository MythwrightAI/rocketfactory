//! `loca` and `glyf`: TrueType's outlines. Every glyph is read at read, and the glyphs made of components are checked as
//! a graph: a glyph among its own components is refused by name, components nest at most [`COMPONENT_DEPTH`] deep
//! (`maxp`'s own figure is not trusted), and each glyph's steps, points and farthest point are found once, remembered
//! for the read and held to [`FontLimits::glyph_steps`](crate::FontLimits::glyph_steps) and
//! [`MOST_UNITS`](crate::MOST_UNITS). So drawing a glyph that was read meets nothing unchecked.
//!
//! A component's place is given as an offset or by matching two points. An offset is unscaled unless the component
//! says otherwise, and saying both is refused. `ROUND_XY_TO_GRID` is for the pixel grid when hinting: rounding to whole
//! units would make accents jump as an axis moves, so it is not done, and the font says so.

use crate::cursor::Cursor;
use crate::error::{FontError, Where, invalid};
use crate::fixed::{MOST_UNITS, Matrix, ONE, Point};
use crate::gvar::{Glyph, Reader};
use crate::kept::{Kept, Steps};
use crate::pen::Pen;
use crate::{FontLimits, Tag};

/// The most levels of components a glyph may nest: 8, as the council set it.
pub const COMPONENT_DEPTH: u32 = 8;

const GLYF: Tag = Tag(*b"glyf");

const WORDS: u16 = 0x0001;
const XY: u16 = 0x0002;
const GRID: u16 = 0x0004;
const SCALE: u16 = 0x0008;
const MORE: u16 = 0x0020;
const XY_SCALE: u16 = 0x0040;
const TWO_BY_TWO: u16 = 0x0080;
const INSTRUCTIONS: u16 = 0x0100;
const SCALED_OFFSET: u16 = 0x0800;
const UNSCALED_OFFSET: u16 = 0x1000;

/// Where a face's TrueType outlines are.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyf {
    loca: (usize, usize),
    long: bool,
    glyf: (usize, usize),
}

/// What the outlines hold that is not drawn from: hinting instructions, and rounding to the grid.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Passed {
    pub(crate) instructions: bool,
    pub(crate) grid: bool,
}

/// What the read found of one glyph, remembered while it reads (its state 0 until it is come to): drawing it takes `steps`, gives `points`, reaches no
/// farther than `reach` in 16.16, and nests `depth` levels of components.
#[derive(Clone, Copy, Debug, Default)]
struct Found {
    state: u8,
    depth: u32,
    points: u64,
    steps: u64,
    reach: i64,
}

const SEEING: u8 = 1;
const SEEN: u8 = 2;

/// Reads `loca` and every glyph of `glyf`.
pub(crate) fn read<'a>(
    tables: (Cursor<'a>, Cursor<'a>, Option<Reader<'a>>),
    long: bool,
    glyphs: u16,
    work: &mut [u32],
    limits: &FontLimits,
    kept: &mut Kept,
    steps: &mut Steps,
) -> Result<(Glyf, Passed, Vec<Glyph>), FontError> {
    let (loca, glyf, reader) = tables;
    let mut variations = vec![];
    if reader.is_some() {
        kept.things::<Glyph>(glyphs.into())?;
        variations = vec![Glyph::default(); glyphs.into()];
    }
    let size = if long { 4 } else { 2 };
    let entries = loca.len() as u64 / size;
    if entries != u64::from(glyphs) + 1 {
        return invalid(loca.place(), "the count of glyphs its places give", entries.saturating_sub(1));
    }
    steps.take(entries, loca.place())?;
    let place = Glyf { loca: (loca.start(), loca.len()), long, glyf: (glyf.start(), glyf.len()) };
    let mut before = 0;
    for glyph in 0..=glyphs {
        let at = place.place(loca, glyph)?;
        if at < before {
            return invalid(loca.place(), "a glyph's place, before the place of the glyph before it", at as u64);
        }
        if at > glyf.len() {
            return Err(FontError::Truncated { place: glyf.place(), what: "a glyph its place in \"loca\" gives" });
        }
        before = at;
    }
    kept.things::<Found>(glyphs.into())?;
    let mut found = vec![Found::default(); glyphs.into()];
    let mut reading = Reading {
        reader,
        kept,
        variations: &mut variations,
        place,
        glyf,
        loca,
        glyphs,
        limits,
        steps,
        found: &mut found,
        passed: Passed::default(),
    };
    for glyph in 0..glyphs {
        let count = reading.visit(glyph, 0, glyph)?.steps;
        work[glyph as usize] = u32::try_from(count)
            .map_err(|_| FontError::Work { place: Where::Glyph(GLYF, glyph), limit: u32::MAX.into() })?;
    }
    let passed = reading.passed;
    drop(found);
    kept.release(u64::from(glyphs) * size_of::<Found>() as u64);
    Ok((place, passed, variations))
}

struct Reading<'a, 'b> {
    reader: Option<Reader<'a>>,
    kept: &'b mut Kept,
    variations: &'b mut [Glyph],
    place: Glyf,
    glyf: Cursor<'a>,
    loca: Cursor<'a>,
    glyphs: u16,
    limits: &'b FontLimits,
    steps: &'b mut Steps,
    found: &'b mut [Found],
    passed: Passed,
}

impl Reading<'_, '_> {
    /// What drawing `glyph` takes, found once: `level` is how many glyphs made of components lie above it as the read
    /// came to it from `root`.
    fn visit(&mut self, glyph: u16, level: u32, root: u16) -> Result<Found, FontError> {
        let here = Where::Glyph(GLYF, glyph);
        match self.found[usize::from(glyph)].state {
            SEEN => return Ok(self.found[usize::from(glyph)]),
            SEEING => return Err(FontError::Cycle { place: here }),
            _ => {}
        }
        self.found[usize::from(glyph)].state = SEEING;
        let mut at = self.place.glyph(self.glyf, self.loca, glyph)?;
        if let Some(reader) = &self.reader {
            let mut scan = at;
            let n = if scan.len() == 0 {
                0
            } else {
                let contours = scan.i16("contours")?;
                scan.skip(8, "box")?;
                if contours < 0 {
                    let mut n = 0;
                    loop {
                        self.steps.take(1, here)?;
                        n += 1;
                        if Component::read(&mut scan, here, self.glyphs)?.flags & MORE == 0 {
                            break n;
                        }
                    }
                } else if contours == 0 {
                    0
                } else {
                    scan.skip((contours as usize - 1) * 2, "endpoints")?;
                    usize::from(scan.u16("last point")?) + 1
                }
            };
            self.variations[glyph as usize] = reader.glyph(glyph, n, self.kept, self.steps)?;
        }
        let mut found = if at.len() == 0 {
            self.steps.take(1, self.glyf.place())?;
            Found { steps: 1, ..Found::default() }
        } else {
            let contours = at.i16("a glyph's count of contours")?;
            at.skip(8, "a glyph's box")?;
            if contours >= 0 {
                let mut reach = 0;
                let (points, instructions) =
                    simple(&mut at, contours as u16, here, Some(self.steps), |point, _, _| {
                        reach = reach.max(point.reach());
                    })?;
                self.passed.instructions |= instructions;
                let steps = 1 + u64::from(contours as u16) + points;
                Found { state: 0, depth: 0, points, steps, reach }
            } else {
                if level >= COMPONENT_DEPTH {
                    return Err(depth(root));
                }
                self.composite(&mut at, glyph, level, root)?
            }
        };
        if let Some(v) = self.variations.get(glyph as usize) {
            found.steps += v.work;
            if found.depth == 0 {
                found.reach += v.bound;
            }
            if found.reach > MOST_UNITS * ONE {
                return invalid(here, "varied point reach", (found.reach >> 16) as u64);
            }
        }
        if found.steps > self.limits.glyph_steps {
            return Err(FontError::Work { place: here, limit: self.limits.glyph_steps });
        }
        if found.depth > COMPONENT_DEPTH {
            return Err(depth(root));
        }
        self.found[usize::from(glyph)] = Found { state: SEEN, ..found };
        Ok(found)
    }

    fn composite(&mut self, at: &mut Cursor<'_>, glyph: u16, level: u32, root: u16) -> Result<Found, FontError> {
        let here = Where::Glyph(GLYF, glyph);
        let mut found = Found { steps: 1, ..Found::default() };
        self.steps.take(1, self.glyf.place())?;
        loop {
            self.steps.take(1, self.glyf.place())?;
            let component = Component::read(at, here, self.glyphs)?;
            self.passed.grid |= component.flags & GRID != 0;
            let child = self.visit(component.glyph, level + 1, root)?;
            let turned = component.matrix.reach(child.reach);
            let reach = match component.placed {
                Placed::By(offset) => {
                    let distance = offset.reach() + self.variations.get(glyph as usize).map_or(0, |v| v.bound);
                    let along = if component.scaled { component.matrix.reach(distance) } else { distance };
                    turned + along
                }
                Placed::Matching(parent, own) => {
                    if u64::from(parent) >= found.points {
                        return invalid(here, "the point of the glyph so far a component is matched to", parent.into());
                    }
                    if u64::from(own) >= child.points {
                        return invalid(here, "the point of a component matched to the glyph", own.into());
                    }
                    found.reach + 2 * turned
                }
            };
            if reach > MOST_UNITS * ONE {
                return invalid(here, "how far a component may reach, in units", (reach >> 16) as u64);
            }
            found.reach = found.reach.max(reach);
            found.points += child.points;
            found.steps += 1 + child.steps;
            found.depth = found.depth.max(child.depth + 1);
            if found.steps > self.limits.glyph_steps {
                return Err(FontError::Work { place: here, limit: self.limits.glyph_steps });
            }
            if component.flags & MORE == 0 {
                if component.flags & INSTRUCTIONS != 0 {
                    let length = at.u16("a glyph's count of instructions")?;
                    at.skip(length.into(), "a glyph's instructions")?;
                    self.passed.instructions |= length > 0;
                }
                return Ok(found);
            }
        }
    }
}

fn depth(root: u16) -> FontError {
    FontError::Depth { place: Where::Glyph(GLYF, root), what: "components", limit: COMPONENT_DEPTH }
}

/// Where a component is placed.
#[derive(Clone, Copy, Debug)]
enum Placed {
    /// By an offset in 16.16.
    By(Point),
    /// By matching a point of the glyph so far to one of the component's.
    Matching(u16, u16),
}

/// One component of a glyph made of them.
#[derive(Clone, Copy, Debug)]
struct Component {
    flags: u16,
    glyph: u16,
    placed: Placed,
    scaled: bool,
    matrix: Matrix,
}

impl Component {
    fn read(at: &mut Cursor<'_>, here: Where, glyphs: u16) -> Result<Self, FontError> {
        let flags = at.u16("a component's flags")?;
        let glyph = at.u16("a component's glyph")?;
        if glyph >= glyphs {
            return invalid(here, "a component's glyph, past the count", glyph.into());
        }
        let placed = match (flags & XY != 0, flags & WORDS != 0) {
            (true, true) => Placed::By(Point::units(at.i16("an offset")?.into(), at.i16("an offset")?.into())),
            (true, false) => {
                Placed::By(Point::units(i64::from(at.u8("an offset")? as i8), i64::from(at.u8("an offset")? as i8)))
            }
            (false, true) => Placed::Matching(at.u16("a point to match")?, at.u16("a point to match")?),
            (false, false) => Placed::Matching(at.u8("a point to match")?.into(), at.u8("a point to match")?.into()),
        };
        let forms = [SCALE, XY_SCALE, TWO_BY_TWO].iter().filter(|form| flags & **form != 0).count();
        if forms > 1 {
            return invalid(here, "a component's flags, giving more than one form of scale", flags.into());
        }
        if flags & SCALED_OFFSET != 0 && flags & UNSCALED_OFFSET != 0 {
            return invalid(here, "a component's flags, its offset both scaled and not", flags.into());
        }
        let matrix = if flags & SCALE != 0 {
            let scale = at.i16("a scale")?;
            Matrix { xx: scale, xy: 0, yx: 0, yy: scale }
        } else if flags & XY_SCALE != 0 {
            Matrix { xx: at.i16("a scale")?, xy: 0, yx: 0, yy: at.i16("a scale")? }
        } else if flags & TWO_BY_TWO != 0 {
            Matrix { xx: at.i16("a scale")?, xy: at.i16("a scale")?, yx: at.i16("a scale")?, yy: at.i16("a scale")? }
        } else {
            Matrix::IDENTITY
        };
        Ok(Self { flags, glyph, placed, scaled: flags & SCALED_OFFSET != 0, matrix })
    }
}

/// The bytes a coordinate takes, by whether it is short and whether its flag's other bit is set: a word, a byte, none
/// (the same as the one before), or a byte.
const BYTES: [u64; 4] = [2, 1, 0, 1];

/// A simple glyph from after its box: its contours' ends, held to rise, its instructions passed over, its flags and
/// coordinates. Each point is handed to `each` with whether it is on the curve and whether it ends a contour. Its steps,
/// a step for the glyph, each contour and each point, are taken before its points are walked, where `steps` is given.
/// Gives its count of points and whether it has instructions. A glyph of no contours that ends with its box, without
/// its count of instructions, is read as empty, as other readers read it: it has nothing to draw.
fn simple(
    at: &mut Cursor<'_>,
    contours: u16,
    here: Where,
    steps: Option<&mut Steps>,
    mut each: impl FnMut(Point, bool, bool),
) -> Result<(u64, bool), FontError> {
    at.holds(contours.into(), 2, "a glyph's ends of contours")?;
    let mut ends = *at;
    let mut last: Option<u16> = None;
    for _ in 0..contours {
        let end = at.u16("the end of a contour")?;
        if last.is_some_and(|last| end <= last) {
            return invalid(here, "the end of a contour, not past the end of the one before", end.into());
        }
        last = Some(end);
    }
    let points = last.map_or(0, |last| u64::from(last) + 1);
    if let Some(steps) = steps {
        steps.take(1 + u64::from(contours) + points, Where::Table(GLYF))?;
    }
    if contours == 0 && at.remaining() == 0 {
        return Ok((0, false));
    }
    let instructions = at.u16("a glyph's count of instructions")?;
    at.skip(instructions.into(), "a glyph's instructions")?;
    let flags = *at;
    let (mut across, mut up) = (0u64, 0u64);
    let mut walk = Flags::new(*at, points);
    for _ in 0..points {
        let flag = walk.next(here)?;
        across += BYTES[usize::from(((flag >> 1) & 1) | ((flag >> 3) & 2))];
        up += BYTES[usize::from(((flag >> 2) & 1) | ((flag >> 4) & 2))];
    }
    let mut xs = walk.at;
    xs.holds(across + up, 1, "a glyph's coordinates")?;
    let mut ys = xs;
    ys.skip(across as usize, "a glyph's coordinates")?;
    let mut walk = Flags::new(flags, points);
    let (mut x, mut y) = (0i64, 0i64);
    let mut next_end = None;
    for i in 0..points {
        let flag = walk.next(here)?;
        x += coordinate(&mut xs, flag & 0x02 != 0, flag & 0x10 != 0)?;
        y += coordinate(&mut ys, flag & 0x04 != 0, flag & 0x20 != 0)?;
        if x.abs() > MOST_UNITS || y.abs() > MOST_UNITS {
            return invalid(
                here,
                "a point's distance from the origin, in units",
                x.unsigned_abs().max(y.unsigned_abs()),
            );
        }
        let end = match next_end {
            Some(end) => end,
            None => u64::from(ends.u16("the end of a contour")?),
        };
        let ends_here = end == i;
        next_end = if ends_here { None } else { Some(end) };
        each(Point::units(x, y), flag & 1 != 0, ends_here);
    }
    *at = ys;
    Ok((points, instructions > 0))
}

/// A glyph's flags, each repeated as it says, a repeat never past the glyph's last point.
struct Flags<'a> {
    at: Cursor<'a>,
    left: u8,
    flag: u8,
    remaining: u64,
}

impl<'a> Flags<'a> {
    const fn new(at: Cursor<'a>, points: u64) -> Self {
        Self { at, left: 0, flag: 0, remaining: points }
    }

    fn next(&mut self, here: Where) -> Result<u8, FontError> {
        self.remaining -= 1;
        if self.left > 0 {
            self.left -= 1;
            return Ok(self.flag);
        }
        self.flag = self.at.u8("a point's flags")?;
        if self.flag & 0x08 != 0 {
            self.left = self.at.u8("a count of repeated flags")?;
            if u64::from(self.left) > self.remaining {
                return invalid(here, "a count of repeated flags, past the glyph's last point", self.left.into());
            }
        }
        Ok(self.flag)
    }
}

/// One coordinate's change: a byte whose sign the flag gives, none, or a signed word.
fn coordinate(at: &mut Cursor<'_>, short: bool, same: bool) -> Result<i64, FontError> {
    match (short, same) {
        (true, true) => Ok(at.u8("a coordinate")?.into()),
        (true, false) => Ok(-i64::from(at.u8("a coordinate")?)),
        (false, true) => Ok(0),
        (false, false) => Ok(at.i16("a coordinate")?.into()),
    }
}

/// A glyph's points and the ends of its contours, its components placed.
#[derive(Debug, Default)]
struct Points {
    points: Vec<(Point, bool)>,
    ends: Vec<usize>,
}

impl Glyf {
    /// Where glyph `glyph`'s data begins in `glyf`, from `loca`.
    fn place(self, loca: Cursor<'_>, glyph: u16) -> Result<usize, FontError> {
        let mut at = loca.at(u64::from(glyph) * if self.long { 4 } else { 2 }, "a glyph's place")?;
        Ok(if self.long { at.u32("a glyph's place")? as usize } else { 2 * usize::from(at.u16("a glyph's place")?) })
    }

    /// Glyph `glyph`'s data.
    fn glyph<'a>(self, glyf: Cursor<'a>, loca: Cursor<'a>, glyph: u16) -> Result<Cursor<'a>, FontError> {
        let (start, end) = (self.place(loca, glyph)?, self.place(loca, glyph + 1)?);
        glyf.part(start as u64, end.saturating_sub(start) as u64, "a glyph")
    }

    pub(crate) fn y_max(self, bytes: &[u8], g: u16) -> Result<i16, FontError> {
        let table = |(start, len): (usize, usize), tag: &[u8; 4]| {
            Cursor::new(bytes, start as u64, len as u64, Where::Table(Tag(*tag)), "a table the read checked")
        };
        let mut glyph = self.glyph(table(self.glyf, b"glyf")?, table(self.loca, b"loca")?, g)?;
        if glyph.remaining() == 0 {
            return Ok(0);
        }
        glyph.skip(8, "glyph header")?;
        glyph.i16("yMax")
    }

    /// Draws `glyph` through `pen`, of the file `bytes` the read checked.
    pub(crate) fn draw(
        self,
        bytes: &[u8],
        glyph: u16,
        bound: u32,
        var: (&[Glyph], &[i16]),
        pen: &mut impl Pen,
    ) -> Result<(), FontError> {
        let table = |(start, len): (usize, usize), tag: &[u8; 4]| {
            Cursor::new(bytes, start as u64, len as u64, Where::Table(Tag(*tag)), "a table the read checked")
        };
        let (loca, glyf) = (table(self.loca, b"loca")?, table(self.glyf, b"glyf")?);
        let mut points = Points::default();
        let used = self.gather(loca, glyf, glyph, 0, var, &mut points)?;
        debug_assert!(used <= u64::from(bound));
        let mut start = 0;
        for &end in &points.ends {
            contour(&points.points[start..end], pen);
            start = end;
        }
        Ok(())
    }

    /// Adds glyph `glyph`'s points to `out`, its components placed.
    fn gather(
        self,
        loca: Cursor<'_>,
        glyf: Cursor<'_>,
        glyph: u16,
        level: u32,
        var: (&[Glyph], &[i16]),
        out: &mut Points,
    ) -> Result<u64, FontError> {
        let here = Where::Glyph(GLYF, glyph);
        let mut work = 1 + var.0.get(glyph as usize).map_or(0, |v| v.work);
        let mut at = self.glyph(glyf, loca, glyph)?;
        if at.len() == 0 {
            return Ok(work);
        }
        let contours = at.i16("a glyph's count of contours")?;
        at.skip(8, "a glyph's box")?;
        if contours >= 0 {
            let (n, _) = simple(&mut at, contours as u16, here, None, |point, on, ends| {
                out.points.push((point, on));
                if ends {
                    out.ends.push(out.points.len());
                }
            })?;
            work += n + contours as u64;
            if let Some(v) = var.0.get(glyph as usize) {
                let deltas = v.shifts(var.1, &out.points, &out.ends);
                for ((p, _), d) in out.points.iter_mut().zip(deltas) {
                    *p = p.plus(d);
                }
            }
            return Ok(work);
        }
        let shifts = var.0.get(glyph as usize).map(|v| v.shifts(var.1, &[], &[])).unwrap_or_default();
        let mut shifts = shifts.into_iter();
        if level >= COMPONENT_DEPTH {
            return Err(depth(glyph));
        }
        loop {
            let component = Component::read(&mut at, here, u16::MAX)?;
            let mut child = Points::default();
            work += 1 + self.gather(loca, glyf, component.glyph, level + 1, var, &mut child)?;
            if component.matrix != Matrix::IDENTITY {
                for (point, _) in &mut child.points {
                    *point = component.matrix.apply(*point);
                }
            }
            let shift = shifts.next().unwrap_or_default();
            let offset = match component.placed {
                Placed::By(offset) if component.scaled => component.matrix.apply(offset.plus(shift)),
                Placed::By(offset) => offset.plus(shift),
                Placed::Matching(parent, own) => {
                    let parent = out.points.get(usize::from(parent)).map(|it| it.0);
                    let own = child.points.get(usize::from(own)).map(|it| it.0);
                    match (parent, own) {
                        (Some(parent), Some(own)) => parent.minus(own),
                        _ => return invalid(here, "a point to match, which the read checked", 0),
                    }
                }
            };
            let base = out.points.len();
            out.points.extend(child.points.iter().map(|(point, on)| (point.plus(offset), *on)));
            out.ends.extend(child.ends.iter().map(|end| base + end));
            if component.flags & MORE == 0 {
                return Ok(work);
            }
        }
    }
}

/// Draws one contour of quadratic points through `pen`: it starts at its first point on the curve, or its last, or
/// halfway between them where neither is, and two points off the curve in a row have one on it halfway between them.
fn contour(points: &[(Point, bool)], pen: &mut impl Pen) {
    let (Some(&(first, first_on)), Some(&(last, last_on))) = (points.first(), points.last()) else { return };
    let (start, rest) = if first_on {
        (first, &points[1..])
    } else if last_on {
        (last, &points[..points.len() - 1])
    } else {
        (last.halfway(first), points)
    };
    pen.move_to(start);
    let mut control: Option<Point> = None;
    for &(point, on) in rest {
        match (control, on) {
            (None, true) => pen.line_to(point),
            (None, false) => control = Some(point),
            (Some(held), true) => {
                pen.quad_to(held, point);
                control = None;
            }
            (Some(held), false) => {
                pen.quad_to(held, held.halfway(point));
                control = Some(point);
            }
        }
    }
    if let Some(held) = control {
        pen.quad_to(held, start);
    }
    pen.close();
}
