//! Value records, device tables and anchor matrices.
use super::*;

impl Walk<'_> {
    pub(super) fn device(&mut self, device: Option<At<'_>>) -> Result<()> {
        let Some(mut d) = device else { return Ok(()) };
        self.once(d, Kind::Device, 0, |w| {
            let a = d.word()?;
            let b = d.word()?;
            let fmt = d.word()?;
            if fmt == 0x8000 {
                return check(w.store.valid((a, b)), d.place(), "VariationIndex", (u32::from(a) << 16) | u32::from(b));
            }
            check((1..=3).contains(&fmt) && a <= b, d.place(), "device format or range", fmt)?;
            let bits = (u64::from(b) - u64::from(a) + 1) << fmt;
            d.holds(bits.div_ceil(16), 2, "device deltas")
        })
    }

    fn value(&mut self, c: &mut At<'_>, format: u16, base: At<'_>) -> Result<()> {
        c.skip((format & 15).count_ones() as usize * 2, "placement and advance")?;
        for _ in 0..(format >> 4).count_ones() {
            let off = c.word()?;
            if off != 0 {
                self.device(Some(base.child(off)?))?;
            }
        }
        Ok(())
    }

    fn anchor(&mut self, mut c: At<'_>) -> Result<()> {
        self.once(c, Kind::Anchor, 0, |w| {
            let f = c.format(3)?;
            c.skip(4, "anchor coordinates")?;
            if f == 2 {
                c.word()?;
            }
            if f == 3 {
                w.device(c.optional()?)?;
                w.device(c.optional()?)?;
            }
            Ok(())
        })
    }
    fn anchors(&mut self, c: &mut At<'_>, n: u64) -> Result<()> {
        self.charge(*c, n, 2)?;
        for _ in 0..n {
            if let Some(a) = c.optional()? {
                self.anchor(a)?;
            }
        }
        Ok(())
    }

    fn matrix(&mut self, mut c: At<'_>, classes: u16) -> Result<u16> {
        self.memo(c, Kind::Matrix, classes.into(), |w| {
            let n = c.word()?;
            w.anchors(&mut c, u64::from(n) * u64::from(classes))?;
            Ok(n)
        })
    }

    fn marks(&mut self, mut c: At<'_>, kind: u16, cov: At<'_>) -> Result<()> {
        let other = c.next16()?;
        let classes = c.word()?;
        check(classes != 0, c.place(), "mark class count", classes)?;
        let mut marks = c.next16()?;
        let mut targets = c.next16()?;
        let n = self.memo(marks, Kind::Mark, classes.into(), |w| {
            let n = w.count(&mut marks, 4)?;
            for _ in 0..n {
                marks.index(classes, "mark class")?;
                w.anchor(marks.next16()?)?;
            }
            Ok(n)
        })?;
        self.same_count(cov, n)?;
        let count = if kind == 5 {
            self.memo(targets, Kind::LigArray, classes.into(), |w| {
                let n = w.count(&mut targets, 2)?;
                for _ in 0..n {
                    w.matrix(targets.next16()?, classes)?;
                }
                Ok(n)
            })?
        } else {
            self.matrix(targets, classes)?
        };
        self.same_count(other, count)
    }

    pub(super) fn position(&mut self, mut c: At<'_>, kind: u16) -> Result<()> {
        let f = c.format(if kind <= 2 { 2 } else { 1 })?;
        let cov = c.next16()?;
        let count = self.coverage(cov)?;
        if kind >= 4 {
            return self.marks(c, kind, cov);
        }
        if kind == 3 {
            let n = c.word()?;
            check(n == count, c.place(), "cursive count", n)?;
            return self.anchors(&mut c, 2 * u64::from(n));
        }
        let a = c.word()?;
        let b = if kind == 2 { c.word()? } else { 0 };
        check(a | b <= 255, c.place(), "value format", a | b)?;
        let size = 2 * u64::from(a.count_ones() + b.count_ones());
        if kind == 1 {
            let n = if f == 1 {
                1
            } else {
                let n = c.word()?;
                check(n == count, c.place(), "value count", n)?;
                n
            };
            self.charge(c, n, size)?;
            let base = c;
            for _ in 0..n {
                self.value(&mut c, a, base)?;
            }
        } else if f == 1 {
            let n = self.count(&mut c, 2)?;
            check(n == count, c.place(), "pair set count", n)?;
            for _ in 0..n {
                let mut set = c.next16()?;
                self.once(set, Kind::PairSet, u64::from(a) * 256 + u64::from(b), |w| {
                    let base = set;
                    let mut prev = None;
                    for _ in 0..w.count(&mut set, size + 2)? {
                        let g = set.index(w.glyphs, "second glyph")?;
                        check(prev.is_none_or(|x| x < g), set.place(), "second glyph order", g)?;
                        prev = Some(g);
                        w.value(&mut set, a, base)?;
                        w.value(&mut set, b, base)?;
                    }
                    Ok(())
                })?;
            }
        } else {
            let first = self.classes(c.next16()?)?;
            let second = self.classes(c.next16()?)?;
            let rows = c.word()?;
            let cols = c.word()?;
            check(first < rows, c.place(), "PairPos first class", first)?;
            check(second < cols, c.place(), "PairPos second class", second)?;
            let cells = u64::from(rows) * u64::from(cols);
            c.holds(cells, size, "pair matrix")?;
            // Without device offsets the size check proves all signed values readable, including an empty record.
            if (a | b) & 0xf0 != 0 {
                self.steps.take(cells, c.place())?;
                let base = c;
                for _ in 0..cells {
                    self.value(&mut c, a, base)?;
                    self.value(&mut c, b, base)?;
                }
            }
        }
        Ok(())
    }
}
