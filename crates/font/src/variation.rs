//! Design coordinates, normalisation and the region scalar shared by both outline formats.
use crate::{
    FaceId, Fixed, FontError, Tag, Where,
    cursor::Cursor,
    error::invalid,
    fixed::{ONE, quotient},
    kept::{Kept, Steps},
};

/// One continuous design axis.
#[derive(Clone, Debug)]
pub struct VariationAxis {
    /// Axis identifier.
    pub tag: Tag,
    /// Lower endpoint.
    pub min: Fixed,
    /// Default value.
    pub default: Fixed,
    /// Upper endpoint.
    pub max: Fixed,
    /// Name table identifier.
    pub name: u16,
    /// Hidden in ordinary interfaces.
    pub hidden: bool,
    map: Vec<(i16, i16)>,
}

/// A named design instance.
#[derive(Clone, Debug)]
pub struct Instance {
    /// Subfamily name ID.
    pub name: u16,
    /// Values in axis order.
    pub values: Vec<Fixed>,
}

/// Normalised F2Dot14 values tied to a single face.
#[derive(Clone, Debug)]
pub struct Coords {
    pub(crate) face: FaceId,
    pub(crate) values: Vec<i16>,
}

impl Coords {
    /// Normalised values in axis order.
    pub fn values(&self) -> &[i16] {
        &self.values
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Design {
    pub axes: Vec<VariationAxis>,
    pub instances: Vec<Instance>,
}

const F: Where = Where::Table(Tag(*b"fvar"));

pub(crate) fn check(ok: bool, p: Where, w: &'static str, v: impl Into<u64>) -> Result<(), FontError> {
    if ok { Ok(()) } else { invalid(p, w, v.into()) }
}

pub(crate) fn list<T>(n: usize, k: &mut Kept) -> Result<Vec<T>, FontError> {
    k.things::<T>(n)?;
    Ok(Vec::with_capacity(n))
}

pub(crate) fn version(c: &mut Cursor<'_>) -> Result<(), FontError> {
    let v = c.u32("version")?;
    check(v == 65536, c.place(), "version", v)
}

impl Design {
    pub(crate) fn read(
        mut c: Cursor<'_>,
        avar: Option<Cursor<'_>>,
        k: &mut Kept,
        s: &mut Steps,
    ) -> Result<Self, FontError> {
        version(&mut c)?;
        let off = c.u16("axis offset")?;
        c.skip(2, "reserved")?;
        let n = c.u16("axes")?;
        let size = c.u16("axis size")?;
        let count = c.u16("instances")?;
        let width = c.u16("instance size")?;
        check((1..=64).contains(&n), F, "axis count", n)?;
        check(size == 20 && (width == 4 + n * 4 || width == 6 + n * 4), F, "record size", width)?;
        let mut a = c.at(off.into(), "axes")?;
        a.holds(n.into(), 20, "axes")?;
        let mut axes = list::<VariationAxis>(n.into(), k)?;
        for _ in 0..n {
            s.take(n.into(), F)?;
            let tag = a.tag("axis tag")?;
            let [min, default, max] =
                [Fixed(a.i32("minimum")?.into()), Fixed(a.i32("default")?.into()), Fixed(a.i32("maximum")?.into())];
            check(
                min <= default && default <= max && min < max && !axes.iter().any(|x| x.tag == tag),
                F,
                "axis record",
                axes.len() as u64,
            )?;
            axes.push(VariationAxis {
                min,
                default,
                max,
                tag,
                hidden: a.u16("flags")? & 1 != 0,
                name: a.u16("axis name")?,
                map: vec![],
            });
        }
        a.holds(count.into(), width.into(), "instances")?;
        let mut instances = list(count.into(), k)?;
        for _ in 0..count {
            s.take(n.into(), F)?;
            let name = a.u16("name")?;
            a.skip(2, "instance flags")?;
            let mut values = list(n.into(), k)?;
            for axis in &axes {
                let v = Fixed(a.i32("instance coordinate")?.into());
                check((axis.min..=axis.max).contains(&v), F, "instance coordinate", v.0 as u64)?;
                values.push(v);
            }
            if width == 6 + 4 * n {
                a.skip(2, "PostScript name")?;
            }
            instances.push(Instance { name, values });
        }
        if let Some(mut a) = avar {
            version(&mut a)?;
            a.skip(2, "reserved")?;
            let m = a.u16("axis count")?;
            check(m == n, a.place(), "axis count", m)?;
            for axis in &mut axes {
                let len = a.u16("segment count")?;
                a.holds(len.into(), 4, "segments")?;
                s.take(len.into(), a.place())?;
                axis.map = list(len.into(), k)?;
                for _ in 0..len {
                    let pair = (a.i16("from")?, a.i16("to")?);
                    check(
                        axis.map.last().is_none_or(|&(x, y)| x < pair.0 && y <= pair.1),
                        a.place(),
                        "segment order",
                        len,
                    )?;
                    axis.map.push(pair);
                }
                check(
                    axis.map.first() == Some(&(-16384, -16384))
                        && axis.map.last() == Some(&(16384, 16384))
                        && axis.map.contains(&(0, 0)),
                    a.place(),
                    "segment anchors",
                    len,
                )?;
            }
        }
        Ok(Self { axes, instances })
    }

    pub(crate) fn coords(&self, face: FaceId, input: &[(Tag, f64)]) -> Result<Coords, FontError> {
        check(input.len() <= 64, F, "coordinate count", input.len() as u64)?;
        let mut values = vec![0; self.axes.len()];
        for &(tag, v) in input {
            let Some(i) = self.axes.iter().position(|a| a.tag == tag) else {
                return invalid(F, "unknown axis", u32::from_be_bytes(tag.0).into());
            };
            check(v.is_finite(), F, "nonfinite coordinate", i as u64)?;
            let a = &self.axes[i];
            let d = v.clamp(a.min.to_f64(), a.max.to_f64()) - a.default.to_f64();
            let span = if d < 0. { a.default.0 - a.min.0 } else { a.max.0 - a.default.0 };
            let mut x = if d == 0. { 0 } else { (d * 65536. * 16384. / span as f64).round() as i16 };
            for pair in a.map.windows(2) {
                let [(l, b), (r, t)] = [pair[0], pair[1]];
                if x <= r {
                    x = (i64::from(b)
                        + quotient(
                            (i128::from(x) - i128::from(l)) * (i128::from(t) - i128::from(b)),
                            i128::from(r) - i128::from(l),
                        )) as i16;
                    break;
                }
            }
            values[i] = x;
        }
        Ok(Coords { face, values })
    }
}
pub(crate) type Region = Vec<[i16; 3]>;

pub(crate) fn mul(x: i64, y: i64) -> i64 {
    quotient(i128::from(x) * i128::from(y), ONE.into())
}

pub(crate) fn scalar(region: &Region, coords: &[i16]) -> i64 {
    let mut value = ONE;
    for (i, &[lo, p, hi]) in region.iter().enumerate() {
        let x = coords.get(i).copied().unwrap_or(0);
        if p == 0 || x == p || lo > p || p > hi || (lo < 0 && hi > 0) {
            continue;
        }
        if x <= lo || x >= hi {
            return 0;
        }
        let (x, p, l) = (i128::from(x), i128::from(p), i128::from(if x < p { lo } else { hi }));
        value = mul(value, quotient((x - l).abs() * 65536, (p - l).abs()));
    }
    value
}
