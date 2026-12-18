//! Lookup dispatch, substitution and shared context formats.
use super::*;

impl Walk<'_> {
    pub(super) fn lookup(&mut self, mut c: At<'_>) -> Result<()> {
        self.once(c, Kind::Lookup, 0, |w| {
            let kind = c.format(if w.sub { 8 } else { 9 })?;
            let flags = c.word()?;
            check(flags & 0xe0 == 0, c.place(), "lookup flags", flags)?;
            let n = w.count(&mut c, 2)?;
            let mut first = None;
            for _ in 0..n {
                let a = c.next16()?;
                let actual = w.subtable(a, kind)?;
                check(first.is_none_or(|v| v == actual), a.place(), "inconsistent extension types", actual)?;
                first = Some(actual);
            }
            if flags & 16 != 0 {
                c.index(w.sets, "mark filtering set")?;
            }
            Ok(())
        })
    }

    fn subtable(&mut self, mut c: At<'_>, kind: u16) -> Result<u16> {
        self.memo(c, Kind::Subtable, kind.into(), |w| {
            let extension = if w.sub { 7 } else { 9 };
            if kind == extension {
                c.format(1)?;
                let inner = c.format(if w.sub { 8 } else { 9 })?;
                check(inner != extension, c.place(), "nested extension", inner)?;
                return w.subtable(c.next32()?, inner);
            }
            if kind == extension - 1 || kind == extension - 2 {
                w.context(c, kind == extension - 1)?;
            } else if w.sub {
                w.substitute(c, kind)?;
            } else {
                w.position(c, kind)?;
            }
            Ok(kind)
        })
    }

    fn glyphs(&mut self, c: &mut At<'_>, n: u16) -> Result<()> {
        self.charge(*c, n, 2)?;
        for _ in 0..n {
            c.index(self.glyphs, "glyph index")?;
        }
        Ok(())
    }

    fn substitute(&mut self, mut c: At<'_>, kind: u16) -> Result<()> {
        let f = c.format(if kind == 1 { 2 } else { 1 })?;
        let cov = c.next16()?;
        let count = self.coverage(cov)?;
        if kind == 1 && f == 1 {
            let delta = c.word()?;
            // Translate [glyph_count,65535] back through the modular addition.
            // Search the first range ending at or after each interval's start.
            let lo = self.glyphs.wrapping_sub(delta);
            let hi = u16::MAX - delta;
            let mut intersects = |a, b| -> Result<bool> {
                let mut ranges = cov;
                let fmt = ranges.word()?;
                let mut high = u64::from(ranges.word()?);
                let mut low = 0;
                let width = if fmt == 1 { 2 } else { 6 };
                let n = high;
                while low < high {
                    self.steps.take(1, c.place())?;
                    let mid = (low + high) / 2;
                    let end =
                        ranges.at(2 + width * (mid + 1) - if fmt == 1 { 0 } else { 2 }, "coverage end")?.word()?;
                    if end < a { low = mid + 1 } else { high = mid }
                }
                Ok(low < n && ranges.at(4 + low * width, "coverage start")?.word()? <= b)
            };
            let bad = if lo <= hi { intersects(lo, hi)? } else { intersects(lo, 65535)? || intersects(0, hi)? };
            return check(!bad, c.place(), "SingleSubst delta producing an absent glyph", delta);
        }
        if kind == 8 {
            for _ in 0..2 {
                for _ in 0..self.count(&mut c, 2)? {
                    self.coverage(c.next16()?)?;
                }
            }
        }
        let n = c.word()?;
        check(n == count, c.place(), "substitution coverage count", n)?;
        if matches!(kind, 1 | 8) {
            return self.glyphs(&mut c, n);
        }
        self.charge(c, n, 2)?;
        for _ in 0..n {
            let mut set = c.next16()?;
            if kind == 4 {
                self.once(set, Kind::LigSet, 0, |w| {
                    for _ in 0..w.count(&mut set, 2)? {
                        let mut lig = set.next16()?;
                        w.once(lig, Kind::Ligature, 0, |w| {
                            lig.index(w.glyphs, "ligature glyph")?;
                            let n = lig.word()?;
                            check(n > 0, lig.place(), "component count", n)?;
                            w.glyphs(&mut lig, n - 1)
                        })?;
                    }
                    Ok(())
                })?;
            } else {
                self.once(set, Kind::Sequence, kind.into(), |w| {
                    let n = set.word()?;
                    check(kind == 2 || n > 0, set.place(), "alternate count", n)?;
                    w.glyphs(&mut set, n)
                })?;
            }
        }
        Ok(())
    }

    fn actions(&mut self, c: &mut At<'_>, n: u16, input: u16) -> Result<()> {
        self.charge(*c, n, 4)?;
        for _ in 0..n {
            c.index(input, "context sequence index")?;
            c.index(self.lookups, "nested lookup index")?;
        }
        Ok(())
    }

    fn context(&mut self, mut c: At<'_>, chain: bool) -> Result<()> {
        let format = c.format(3)?;
        if format == 3 {
            if chain {
                for _ in 0..self.count(&mut c, 2)? {
                    self.coverage(c.next16()?)?;
                }
            }
            let input = c.word()?;
            check(input != 0, c.place(), "empty context", input)?;
            let mut actions = if chain { 0 } else { c.word()? };
            self.charge(c, input, 2)?;
            for _ in 0..input {
                self.coverage(c.next16()?)?;
            }
            if chain {
                for _ in 0..self.count(&mut c, 2)? {
                    self.coverage(c.next16()?)?;
                }
                actions = c.word()?;
            }
            return self.actions(&mut c, actions, input);
        }
        let count = self.coverage(c.next16()?)?;
        if format == 2 {
            // A class outside the rule-set array simply has no rule.
            for _ in 0..if chain { 3 } else { 1 } {
                if let Some(class) = c.optional()? {
                    self.classes(class)?;
                }
            }
        }
        let sets = self.count(&mut c, 2)?;
        check(format == 2 || sets == count, c.place(), "context set count", sets)?;
        let param = u64::from(format) + 4 * u64::from(chain);
        for _ in 0..sets {
            let Some(mut set) = c.optional()? else { continue };
            self.once(set, Kind::RuleSet, param, |w| {
                for _ in 0..w.count(&mut set, 2)? {
                    let mut rule = set.next16()?;
                    w.once(rule, Kind::Rule, param, |w| {
                        let sequence = |w: &mut Self, r: &mut At<'_>, n| -> Result<()> {
                            if format == 1 {
                                w.glyphs(r, n)
                            } else {
                                w.charge(*r, n, 2)?;
                                r.skip(usize::from(n) * 2, "classes")
                            }
                        };
                        if chain {
                            let n = rule.word()?;
                            sequence(w, &mut rule, n)?;
                        }
                        let input = rule.word()?;
                        check(input > 0, rule.place(), "empty input", input)?;
                        let mut actions = if chain { 0 } else { rule.word()? };
                        sequence(w, &mut rule, input - 1)?;
                        if chain {
                            let n = rule.word()?;
                            sequence(w, &mut rule, n)?;
                            actions = rule.word()?;
                        }
                        w.actions(&mut rule, actions, input)
                    })?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}
