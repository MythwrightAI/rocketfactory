//! Packed tuples, including the four phantom points. Keep sparse deltas and interpolate against original points.
use crate::{
    FontError, Point, Tag, Where,
    cursor::Cursor,
    fixed::{MOST_UNITS, ONE, quotient},
    kept::{Kept, Steps},
    variation::{Region, check, list, mul, scalar, version},
};

const P: Where = Where::Table(Tag(*b"gvar"));

#[derive(Clone, Debug, Default)]
pub(crate) struct Glyph {
    tuples: Vec<Tuple>,
    pub(crate) work: u64,
    pub(crate) bound: i64,
    n: usize,
}

#[derive(Clone, Debug)]
struct Tuple {
    region: Region,
    points: Vec<usize>,
    x: Vec<i16>,
    y: Vec<i16>,
}

pub(crate) struct Reader<'a> {
    c: Cursor<'a>,
    base: u64,
    long: bool,
    shared: Cursor<'a>,
    axes: usize,
}
impl<'a> Reader<'a> {
    pub(crate) fn new(mut c: Cursor<'a>, axes: usize, glyphs: u16) -> Result<Self, FontError> {
        version(&mut c)?;
        let n = c.u16("axis count")?;
        check(axes == n as usize && axes > 0, P, "axis count", n)?;
        let m = c.u16("shared count")?;
        let offset = c.u32("shared offset")?.into();
        let shared = c.part(offset, 2 * axes as u64 * u64::from(m), "shared tuples")?;
        let g = c.u16("glyph count")?;
        check(g == glyphs, P, "glyph count", g)?;
        let long = c.u16("flags")? & 1 != 0;
        let base = c.u32("data offset")?.into();
        c.holds(u64::from(g) + 1, if long { 4 } else { 2 }, "glyph offsets")?;
        Ok(Self { c, base, long, shared, axes })
    }

    fn offset(&self, i: u64) -> Result<u64, FontError> {
        Ok(self.base
            + if self.long {
                u64::from(self.c.at(20 + 4 * i, "offset")?.u32("offset")?)
            } else {
                2 * u64::from(self.c.at(20 + 2 * i, "offset")?.u16("offset")?)
            })
    }

    pub(crate) fn glyph(&self, id: u16, points: usize, k: &mut Kept, s: &mut Steps) -> Result<Glyph, FontError> {
        let l = self.offset(id.into())?;
        let r = self.offset(u64::from(id) + 1)?;
        check(r >= l, P, "glyph offset", r)?;
        let mut h = self.c.part(l, r - l, "glyph data")?;
        let n = points + 4;
        let mut g = Glyph { n, ..Glyph::default() };
        if l == r {
            return Ok(g);
        }
        let flags = h.u16("tuple count")?;
        let m = flags & 4095;
        let off = h.u16("data start")?;
        let mut data = h.at(off.into(), "tuple data")?;
        h.holds(m.into(), 4, "tuple headers")?;
        g.work = u64::from(m) * (n + 3 * self.axes + 1) as u64;
        s.take(g.work, P)?;
        g.tuples = list(m.into(), k)?;
        let shared = data;
        if flags & 32768 != 0 {
            s.take(n as u64, P)?;
            let indices = indices(&mut data, n, k)?;
            let bytes = indices.capacity() * size_of::<usize>();
            drop(indices);
            k.release(bytes as u64);
        }
        for _ in 0..m {
            let size = h.u16("tuple size")?;
            let index = h.u16("tuple index")?;
            let mut peak = if index & 32768 != 0 {
                let p = h;
                h.skip(2 * self.axes, "peak")?;
                p
            } else {
                let id = index & 4095;
                check(usize::from(id) < self.shared.len() / (2 * self.axes), P, "shared tuple index", id)?;
                self.shared.at(2 * self.axes as u64 * u64::from(id), "shared peak")?
            };
            let mut region = list(self.axes, k)?;
            let mut hi = h;
            if index & 16384 != 0 {
                hi.skip(2 * self.axes, "start")?;
            }
            for _ in 0..self.axes {
                let p = peak.i16("peak")?;
                let (a, b) = if index & 16384 != 0 { (h.i16("start")?, hi.i16("end")?) } else { (p.min(0), p.max(0)) };
                check(-16384 <= a && a <= p && p <= b && b <= 16384, P, "tuple coordinates", index)?;
                region.push([a, p, b]);
            }
            if index & 16384 != 0 {
                h = hi;
            }
            let mut d = data.part((data.position() - data.start()) as u64, size.into(), "tuple bytes")?;
            data.skip(size.into(), "tuple bytes")?;
            let points = if index & 8192 != 0 {
                indices(&mut d, n, k)?
            } else if flags & 32768 != 0 {
                let mut cursor = shared;
                indices(&mut cursor, n, k)?
            } else {
                vec![]
            };
            let count = if points.is_empty() { n } else { points.len() };
            let x = deltas(&mut d, count, k)?;
            let y = deltas(&mut d, count, k)?;
            g.bound += i64::from(x.iter().chain(&y).map(|v| v.unsigned_abs()).max().unwrap_or(0)) * ONE;
            check(2 * g.bound + 65535 * ONE <= MOST_UNITS * ONE, P, "phantom advance bound", (g.bound >> 16) as u64)?;
            g.tuples.push(Tuple { region, points, x, y });
        }
        check(h.position() - h.start() <= off as usize, P, "tuple header overlap", off)?;
        Ok(g)
    }
}

fn indices(c: &mut Cursor<'_>, n: usize, k: &mut Kept) -> Result<Vec<usize>, FontError> {
    let b = c.u8("point count")?;
    let count = if b < 128 { b as usize } else { ((b & 127) as usize) * 256 + c.u8("point count")? as usize };
    check(count <= n, P, "point count", count as u64)?;
    c.holds(count as u64, 1, "points")?;
    let mut v = list(count, k)?;
    let mut i = 0;
    while v.len() < count {
        let run = c.u8("point run")?;
        check(v.len() + usize::from(run & 127) < count, P, "point run", run)?;
        for _ in 0..=(run & 127) {
            let step = if run < 128 { c.u8("point")? as usize } else { c.u16("point")? as usize };
            i += step;
            check(i < n && (step != 0 || v.is_empty()), P, "point index including phantoms", i as u64)?;
            v.push(i);
        }
    }
    Ok(v)
}

fn deltas(c: &mut Cursor<'_>, n: usize, k: &mut Kept) -> Result<Vec<i16>, FontError> {
    let mut v = list(n, k)?;
    while v.len() < n {
        let b = c.u8("delta run")?;
        check(v.len() + usize::from(b & 63) < n, P, "delta run", b)?;
        for _ in 0..=(b & 63) {
            v.push(if b & 128 != 0 {
                0
            } else if b & 64 != 0 {
                c.i16("delta")?
            } else {
                i16::from(c.u8("delta")? as i8)
            });
        }
    }
    Ok(v)
}

impl Glyph {
    pub(crate) fn shifts(&self, coords: &[i16], points: &[(Point, bool)], ends: &[usize]) -> Vec<Point> {
        if self.tuples.is_empty() {
            return vec![];
        }
        let mut total = vec![Point::default(); self.n];
        let mut delta = vec![None; self.n];
        for t in &self.tuples {
            let weight = scalar(&t.region, coords);
            if weight == 0 {
                continue;
            }
            delta.fill(None);
            for (i, (&x, &y)) in t.x.iter().zip(&t.y).enumerate() {
                delta[t.points.get(i).copied().unwrap_or(i)] = Some(Point::units(x.into(), y.into()));
            }
            if !t.points.is_empty() {
                let mut start = 0;
                for &end in ends {
                    interpolate(&points[start..end], &mut delta[start..end]);
                    start = end;
                }
            }
            for (out, d) in total.iter_mut().zip(&delta) {
                if let Some(d) = d {
                    *out = out.plus(Point::new(mul(d.x.0, weight), mul(d.y.0, weight)));
                }
            }
        }
        total
    }

    pub(crate) fn advance(&self, vertical: bool, coords: &[i16]) -> i64 {
        self.phantoms(vertical, coords, false)
    }
    pub(crate) fn top(&self, coords: &[i16]) -> i64 {
        self.phantoms(true, coords, true)
    }
    fn phantoms(&self, vertical: bool, coords: &[i16], top: bool) -> i64 {
        // Phantom points never participate in contour interpolation. Evaluate only
        // the two requested deltas, without allocating two full point arrays.
        let mut advance = 0;
        for tuple in &self.tuples {
            let weight = scalar(&tuple.region, coords);
            let values = if vertical { &tuple.y } else { &tuple.x };
            let delta = |i: usize| {
                let index = if tuple.points.is_empty() { Some(i) } else { tuple.points.binary_search(&i).ok() };
                index.map_or(0, |j| mul(i64::from(values[j]) << 16, weight))
            };
            advance += if top {
                delta(self.n - 2)
            } else if vertical {
                delta(self.n - 2) - delta(self.n - 1)
            } else {
                delta(self.n - 3) - delta(self.n - 4)
            };
        }
        advance
    }
}

fn interpolate(p: &[(Point, bool)], d: &mut [Option<Point>]) {
    let Some(first) = d.iter().position(Option::is_some) else { return };
    let mut a = first;
    for j in first + 1..=first + p.len() {
        let b = j % p.len();
        if let (Some(u), Some(v)) = (d[a], d[b]) {
            let mut i = (a + 1) % p.len();
            while i != b {
                let (x, l, r) = (p[i].0, p[a].0, p[b].0);
                d[i] =
                    Some(Point::new(axis(x.x.0, l.x.0, r.x.0, u.x.0, v.x.0), axis(x.y.0, l.y.0, r.y.0, u.y.0, v.y.0)));
                i = (i + 1) % p.len();
            }
            a = b;
        }
    }
}

fn axis(x: i64, l: i64, r: i64, u: i64, v: i64) -> i64 {
    if l == r {
        return if u == v { u } else { 0 };
    }
    if l > r {
        return axis(x, r, l, v, u);
    }
    if x <= l {
        return u;
    }
    if x >= r {
        return v;
    }
    u + quotient(i128::from(v - u) * i128::from(x - l), i128::from(r - l))
}
