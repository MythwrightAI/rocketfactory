//! Item Variation Stores, checked including unused rows and maps.
use crate::{
    FontError, MOST_UNITS, Tag, Where,
    cursor::Cursor,
    kept::{Kept, Steps},
    variation::{Region, check, list, scalar, version},
};

#[derive(Clone, Debug, Default)]
pub(crate) struct Store {
    regions: Vec<Region>,
    pub(crate) delta_steps: usize,
    data: Vec<Data>,
}

#[derive(Clone, Debug)]
struct Data {
    ids: Vec<u16>,
    rows: usize,
    deltas: Vec<i32>,
}
pub(crate) type Key = (u16, u16);

const ZERO: Key = (65535, 65535);

impl Store {
    pub(crate) fn read(mut c: Cursor<'_>, axes: usize, k: &mut Kept, s: &mut Steps) -> Result<Self, FontError> {
        let p = c.place();
        let format = c.u16("store format")?;
        check(format == 1, p, "store format", format)?;
        let offset = c.u32("region list")?.into();
        let mut r = c.at(offset, "regions")?;
        let n = c.u16("data count")?;
        c.holds(n.into(), 4, "data offsets")?;
        let count = r.u16("axis count")?;
        check(count as usize == axes && axes > 0, p, "axis count", count)?;
        let nr = r.u16("regions")?;
        r.holds(nr.into(), 6 * axes as u64, "region coordinates")?;
        s.take(u64::from(nr) * axes as u64, p)?;
        let mut regions = list(nr.into(), k)?;
        for _ in 0..nr {
            let mut region = list(axes, k)?;
            for _ in 0..axes {
                let triple = [r.i16("start")?, r.i16("peak")?, r.i16("end")?];
                check(triple.iter().all(|x| x.unsigned_abs() <= 16384), p, "region coordinate", nr)?;
                region.push(triple);
            }
            regions.push(region);
        }
        let mut data = list(n.into(), k)?;
        for _ in 0..n {
            let offset = c.u32("data offset")?.into();
            let mut d = c.at(offset, "item data")?;
            let rows = d.u16("rows")?;
            let words = d.u16("word count")?;
            // CFF2 uses the region indices alone. Its deltas are embedded in blends.
            if p == Where::Table(Tag(*b"CFF2")) {
                check(rows == 0, p, "CFF2 itemCount", rows)?;
                check(words == 0, p, "CFF2 wordDeltaCount", words)?;
            }
            let m = d.u16("regions")?;
            let wide = words & 32768 != 0;
            let w = words & 32767;
            check(w <= m, p, "word count", w)?;
            check((axes + 1) * m as usize <= 65536, p, "work per delta", m)?;
            d.holds(m.into(), 2, "indices")?;
            s.take(1 + u64::from(m) + u64::from(rows) * (1 + u64::from(m)), p)?;
            let mut ids = list(m.into(), k)?;
            for _ in 0..m {
                let id = d.u16("region index")?;
                check(id < nr, p, "region index", id)?;
                ids.push(id);
            }
            d.holds(rows.into(), (u64::from(m) + u64::from(w)) << u32::from(wide), "delta rows")?;
            let mut deltas = list(rows as usize * m as usize, k)?;
            for _ in 0..rows {
                let mut bound = 65535i64;
                for i in 0..m {
                    let x = match (wide, i < w) {
                        (true, true) => d.i32("delta")?,
                        (false, false) => i32::from(d.u8("delta")? as i8),
                        _ => d.i16("delta")?.into(),
                    };
                    bound += i64::from(x).abs();
                    check(bound <= MOST_UNITS, p, "metric reach", bound as u64)?;
                    deltas.push(x);
                }
            }
            data.push(Data { ids, rows: rows.into(), deltas });
        }
        let delta_steps = data.iter().map(|x| x.ids.len() * (1 + axes)).max().unwrap_or(0);
        Ok(Self { regions, data, delta_steps })
    }

    pub(crate) fn valid(&self, key: Key) -> bool {
        key == ZERO || self.data.get(key.0 as usize).is_some_and(|d| (key.1 as usize) < d.rows)
    }

    pub(crate) fn regions(&self, index: usize) -> Option<impl ExactSizeIterator<Item = &Region>> {
        Some(self.data.get(index)?.ids.iter().map(|&i| &self.regions[i as usize]))
    }

    pub(crate) fn delta(&self, key: Key, coords: &[i16]) -> i64 {
        if key == ZERO {
            return 0;
        }
        let d = &self.data[key.0 as usize];
        let start = key.1 as usize * d.ids.len();
        d.ids
            .iter()
            .enumerate()
            .map(|(i, &id)| i64::from(d.deltas[start + i]) * scalar(&self.regions[id as usize], coords))
            .sum()
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Metrics {
    store: Store,
    maps: Vec<Vec<Key>>,
    tags: Vec<(Tag, Key)>,
}

impl Metrics {
    pub(crate) fn cost(&self) -> usize {
        self.store.delta_steps
    }
    pub(crate) fn read(
        mut c: Cursor<'_>,
        axes: usize,
        glyphs: u16,
        vertical: bool,
        k: &mut Kept,
        s: &mut Steps,
    ) -> Result<Self, FontError> {
        version(&mut c)?;
        let p = c.place();
        let offset = c.u32("store")?.into();
        let store = Store::read(c.rest_from(offset, "store")?, axes, k, s)?;
        let n = if vertical { 4 } else { 3 };
        let mut maps = list(n, k)?;
        for i in 0..n {
            let off = c.u32("mapping")?;
            if off == 0 {
                if i == 0 {
                    check(store.valid((0, glyphs - 1)), p, "implicit advance index", glyphs - 1)?;
                }
                maps.push(vec![]);
                continue;
            }
            let mut d = c.at(off.into(), "map")?;
            let format = d.u8("format")?;
            let entry = d.u8("entry format")?;
            check(format <= 1 && entry < 64, p, "map format", format)?;
            let size = 1 + (entry >> 4);
            let bits = 1 + (entry & 15);
            let count = if format == 0 { d.u16("count")?.into() } else { d.u32("count")? };
            check(count > 0 && bits <= size * 8, p, "map entries", count)?;
            d.holds(count.into(), size.into(), "entries")?;
            s.take(count.into(), p)?;
            let mut map = list(count as usize, k)?;
            for _ in 0..count {
                let mut v = 0u32;
                for _ in 0..size {
                    v = v * 256 + u32::from(d.u8("index")?);
                }
                let key = ((v >> bits) as u16, (v & ((1 << bits) - 1)) as u16);
                check(v >> bits <= 65535 && store.valid(key), p, "delta index", v)?;
                map.push(key);
            }
            maps.push(map);
        }
        Ok(Self { store, maps, tags: vec![] })
    }

    pub(crate) fn global(mut c: Cursor<'_>, axes: usize, k: &mut Kept, s: &mut Steps) -> Result<Self, FontError> {
        version(&mut c)?;
        c.skip(2, "reserved")?;
        let size = c.u16("record size")?;
        let n = c.u16("records")?;
        let off = c.u16("store")?;
        check(size >= 8, c.place(), "record size", size)?;
        c.holds(n.into(), size.into(), "records")?;
        if n == 0 && off == 0 {
            return Ok(Self::default());
        }
        let store = Store::read(c.rest_from(off.into(), "store")?, axes, k, s)?;
        s.take(n.into(), c.place())?;
        let mut tags = list::<(Tag, Key)>(n.into(), k)?;
        for _ in 0..n {
            let tag = c.tag("metric")?;
            let key = (c.u16("outer")?, c.u16("inner")?);
            check(
                store.valid(key) && tags.last().is_none_or(|x| x.0 < tag),
                c.place(),
                "metric index or order",
                key.1,
            )?;
            tags.push((tag, key));
            c.skip(size as usize - 8, "record tail")?;
        }
        Ok(Self { store, maps: vec![], tags })
    }

    pub(crate) fn get(&self, i: usize, g: u16, coords: &[i16]) -> i64 {
        let map = &self.maps[i];
        let key = map.get(g as usize).or(map.last()).copied().unwrap_or(if i == 0 { (0, g) } else { ZERO });
        self.store.delta(key, coords)
    }

    pub(crate) fn metric(&self, tag: Tag, coords: &[i16]) -> i64 {
        self.tags.binary_search_by_key(&tag, |x| x.0).map_or(0, |i| self.store.delta(self.tags[i].1, coords))
    }
}
