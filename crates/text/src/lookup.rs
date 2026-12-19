//! Lookup execution. Only indices from the checked views enter this interpreter.
use super::{run::Slot, *};
pub(crate) mod indic;
use rocketfactory_font::layout::{Adjustment, Lookup, Part, Table};
type Result<T> = std::result::Result<T, Error>;
type Code = [u8; 4];
fn form(t: &Code) -> bool {
    matches!(t, b"isol" | b"init" | b"medi" | b"fina" | b"fin2" | b"fin3" | b"med2")
}
fn standard(t: &Code) -> bool {
    matches!(
        t,
        b"ccmp"
            | b"locl"
            | b"rlig"
            | b"liga"
            | b"clig"
            | b"calt"
            | b"rclt"
            | b"kern"
            | b"mark"
            | b"mkmk"
            | b"curs"
            | b"dist"
    ) || form(t)
}
fn value(style: &Style<'_>, tag: Tag, g: &Slot, required: bool, upright: bool) -> u16 {
    if required {
        return 1;
    }
    if form(&tag.0) && tag.0 != g.form {
        return 0;
    }
    style
        .features
        .iter()
        .rev()
        .find(|x| x.tag == tag && x.bytes.contains(&g.bytes.start))
        .map_or(u16::from(standard(&tag.0) || upright && matches!(&tag.0, b"vert" | b"vkrn")), |x| x.value)
}
pub(super) fn apply(
    f: &Font,
    (_, mut script, level, orientation): run::Key,
    style: &Style<'_>,
    v: &mut Vec<Slot>,
    l: &mut Layout,
    b: &mut Budget,
    probe: bool,
) -> Result<bool> {
    let rtl = level % 2 == 1;
    let upright = orientation == Orientation::Upright;
    let mut prior_ids = None;
    let mut note = None;
    let system = indic::script(script);
    let original = script;
    script.make_ascii_lowercase();
    if script == *b"hira" {
        script = *b"kana"
    }
    if script == *b"laoo" {
        script = *b"lao "
    }
    b.left -= f.layout().selection_steps(b.left).ok_or_else(|| b.err("feature selection"))?;
    let c = &l.faces[b.face].1;
    let mut seen = [false; 256];
    let mut kern = false;
    let mut omitted_cursive = false;
    let mut plan = Vec::new();
    for (pos, table) in [(false, f.layout().substitutions(c)?), (true, f.layout().positioning(c)?)] {
        let mut language = Tag(script);
        let selected = if let Some((new, old)) = system {
            b.pay(table.scripts().len() * 2)?;
            if table.scripts().any(|x| x == Tag(new)) {
                language = Tag(new);
                Some(false)
            } else if table.scripts().any(|x| x == Tag(old)) {
                language = Tag(old);
                Some(true)
            } else {
                if !pos && !probe {
                    note = Some(Kind::Generic(original));
                }
                None
            }
        } else {
            None
        };
        if pos && probe {
            break;
        }
        if pos {
            for g in v.iter_mut() {
                b.pay(1)?;
                g.advance = if g.hidden || f.layout().glyph_class(g.id) == 3 || u::properties(g.ch).category() == "Mn" {
                    0
                } else {
                    if upright {
                        b.left = b.left.checked_sub(f.column_steps(g.id)).ok_or(b.err("column metrics"))?;
                        f.advance_at(g.id, Axis::Vertical, c)?
                            .map_or(i64::from(f.metrics().units_per_em) << 16, |a| a.0)
                    } else {
                        b.left = b.left.checked_sub(f.advance_steps(g.id)).ok_or_else(|| b.err("advance steps"))?;
                        f.advance_at(g.id, Axis::Horizontal, c)?.unwrap_or_default().0
                    }
                };
            }
        }
        plan.clear();
        for feature in table.features(language, style.language) {
            let tag = feature.tag;
            b.pay(1 + style.features.len())?;
            if upright && pos && tag.0 == *b"curs" {
                omitted_cursive = true;
                continue;
            }
            if l.flow.vertical
                && (tag.0 == *b"vrt2"
                    || upright && tag.0 == *b"kern"
                    || !upright && matches!(&tag.0, b"vert" | b"vkrn"))
            {
                continue;
            }
            let special = selected.is_some() && indic::stage(tag.0, pos).is_some();
            let mut enabled =
                special || feature.required || standard(&tag.0) || upright && matches!(&tag.0, b"vert" | b"vkrn");
            for (i, x) in style.features.iter().enumerate() {
                if x.tag == tag {
                    seen[i] = true;
                    enabled = true
                }
            }
            if !enabled {
                continue;
            }
            kern |= pos && tag.0 == *b"kern";
            let stage = if !pos && selected.is_some() {
                indic::stage(tag.0, false).unwrap_or(20)
            } else {
                match &tag.0 {
                    b"ccmp" | b"locl" => 0,
                    t if form(t) => 1,
                    b"rlig" => 2,
                    b"vert" if upright => 4,
                    _ => 3,
                }
            };
            for index in feature.lookups() {
                b.pay(1)?;
                b.reserve(&mut plan, 1)?;
                plan.push((stage, index, tag, feature.required))
            }
        }
        b.pay(plan.len() * ((plan.len() + 1).ilog2() as usize + 1))?;
        plan.sort_unstable();
        plan.dedup();
        let mut engine = Engine {
            f,
            table,
            pos,
            rtl,
            upright,
            early_indic: false,
            omitted_cursive: &mut omitted_cursive,
            b,
            v,
            prior: l.glyphs.len(),
        };
        if let Some(old) = selected
            && !pos
            && !probe
        {
            indic::shape(&mut engine, &plan, style, original, old, &mut note)?;
            continue;
        }
        let mut offset = 0;
        while offset < plan.len() {
            let (stage, idx, _, _) = plan[offset];
            if stage == 4 && probe && prior_ids.is_none() {
                let mut ids = vec![];
                engine.b.pay(engine.v.len())?;
                engine.b.reserve(&mut ids, engine.v.len())?;
                ids.extend(engine.v.iter().filter(|g| !g.hidden).map(|g| g.id));
                prior_ids = Some(ids);
            }
            let start = offset;
            while offset < plan.len() && plan[offset].0 == plan[start].0 && plan[offset].1 == idx {
                offset += 1
            }
            let reverse = !pos && table.lookup(idx).and_then(|k| k.subtables().next()).is_some_and(|s| s.kind() == 8);
            let mut cursor = if reverse { engine.v.len() } else { 0 };
            while if reverse { cursor > 0 } else { cursor < engine.v.len() } {
                let i = if reverse { cursor - 1 } else { cursor };
                let mut val = 0;
                for &(_, _, tag, required) in &plan[start..offset] {
                    engine.b.pay(1 + style.features.len())?;
                    val = if selected.is_some() && pos {
                        indic::setting(style, tag, &engine.v[i], required)
                    } else {
                        value(style, tag, &engine.v[i], required, upright)
                    };
                    if val != 0 {
                        break;
                    }
                }
                let advance = if val == 0 { 1 } else { engine.at(idx, i, val, 0)?.unwrap_or(1) };
                cursor = if reverse { i } else { i + advance };
            }
        }
    }
    if plan.capacity() > 0 {
        b.used -= plan.capacity() * size_of_val_type(&plan) + BLOCK
    }
    if probe {
        let Some(ids) = prior_ids else { return Ok(false) };
        b.pay(v.len())?;
        b.used -= frames::storage(&ids);
        return Ok(ids.into_iter().ne(v.iter().filter(|g| !g.hidden).map(|g| g.id)));
    }
    if upright {
        let m = f.metrics();
        b.pay(2 * (1 + f.metric_steps()) + v.len())?;
        let mid = ((i64::from(m.ascender) + i64::from(m.descender)) << 16)
            + f.metric_delta(Tag(*b"hasc"), c)?.0
            + f.metric_delta(Tag(*b"hdsc"), c)?.0;
        // Resolve the attachment graph in (down, right) coordinates. Only
        // roots translate from the vertical origin to the outline origin.
        for g in v.iter_mut() {
            (g.x, g.y) = (-g.y, g.x);
            if g.hidden {
                g.advance = 0;
                continue;
            }
            if g.parent.is_none() {
                b.left = b.left.checked_sub(f.column_steps(g.id)).ok_or(b.err("column origin"))?;
                // column_steps covers both advances and the origin. Re-read the
                // original step only for this tier rather than enlarging every slot.
                g.x += match f.column_origin(g.id, c)? {
                    Some(origin) => origin.0,
                    None => {
                        let step =
                            f.advance_at(g.id, Axis::Vertical, c)?.map_or(i64::from(m.units_per_em) << 16, |a| a.0);
                        (step + mid) / 2
                    }
                };
                g.y -= f.advance_at(g.id, Axis::Horizontal, c)?.unwrap_or_default().0 / 2;
            }
        }
        if m.vertical.is_none() && v.iter().any(|g| !g.hidden) {
            b.note(l, Kind::MissingVertical)?
        }
    }
    if let Some(kind) = note {
        b.note(l, kind)?;
    }
    if omitted_cursive {
        b.note(l, Kind::Feature(Tag(*b"curs")))?;
    }
    if !kern && !upright {
        for i in 1..v.len() {
            b.pay(1 + style.features.len())?;
            if value(style, Tag(*b"kern"), &v[i - 1], false, false) == 0 {
                continue;
            }
            // Legacy pairs and the split adjustment are in visual order.
            // The unsafe break remains at the logical boundary.
            let (left, right) = if rtl { (i, i - 1) } else { (i - 1, i) };
            let k = i64::from(f.kerning(v[left].id, v[right].id));
            if k != 0 {
                let half = k >> 1;
                v[left].advance += half << 16;
                v[right].advance += (k - half) << 16;
                v[right].x += (k - half) << 16;
                v[i].unsafe_break = true
            }
        }
    }
    for (i, x) in style.features.iter().enumerate() {
        if !seen[i]
            && !(omitted_cursive && x.tag.0 == *b"curs")
            && !(x.tag.0 == *b"kern" && f.has_kerning())
            && x.bytes.start < b.bytes.end
            && b.bytes.start < x.bytes.end
        {
            b.note(l, Kind::Feature(x.tag))?
        }
    }
    resolve(v, rtl, b)?;
    Ok(false)
}
fn size_of_val_type<T>(_: &[T]) -> usize {
    size_of::<T>()
}
struct Engine<'a, 'f> {
    f: &'f Font,
    table: Table<'f>,
    pos: bool,
    upright: bool,
    early_indic: bool,
    omitted_cursive: &'a mut bool,
    rtl: bool,
    b: &'a mut Budget,
    v: &'a mut Vec<Slot>,
    prior: usize,
}
impl Engine<'_, '_> {
    fn skip(&self, k: Lookup<'_>, i: usize) -> bool {
        let flags = k.flags();
        if self.v[i].hidden && self.v[i].rank != 0 && self.v[i].ch == '\u{200d}' {
            return true;
        }
        let id = self.v[i].id;
        let layout = self.f.layout();
        match layout.glyph_class(id) {
            1 => flags & 2 != 0,
            2 => flags & 4 != 0,
            3 => {
                flags & 8 != 0
                    || match k.mark_set() {
                        Some(s) => !layout.in_mark_set(s, id),
                        None => flags >> 8 != 0 && layout.mark_class(id) != flags >> 8,
                    }
            }
            _ => self.v[i].hidden && self.v[i].ch != '\u{200c}',
        }
    }
    fn next(&mut self, k: Lookup<'_>, mut i: usize, back: bool) -> Result<Option<usize>> {
        loop {
            self.b.pay(1)?;
            if back {
                if i == 0 {
                    return Ok(None);
                }
                i -= 1
            } else {
                i += 1;
                if i >= self.v.len() {
                    return Ok(None);
                }
            }
            if !self.skip(k, i) {
                return Ok(Some(i));
            }
        }
    }
    fn at(&mut self, idx: u16, i: usize, val: u16, depth: u8) -> Result<Option<usize>> {
        self.b.pay(1)?;
        if depth >= 64 {
            return Err(self.b.err("context depth"));
        }
        let k = self.table.lookup(idx).ok_or(Error::Invalid("lookup"))?;
        if i >= self.v.len() || self.skip(k, i) {
            return Ok(None);
        }
        let id = self.v[i].id;
        for s in k.subtables() {
            self.b.pay(2)?;
            if s.coverage(id).is_none() {
                continue;
            }
            if self.pos && s.kind() <= 6 {
                self.b.pay(self.f.adjustment_steps() * 8)?;
            }
            match (self.pos, s.kind()) {
                (false, 1) => {
                    if let Some(g) = s.replacement(id) {
                        self.v[i].id = g;
                        return Ok(Some(1));
                    }
                }
                (false, 2 | 3) => {
                    let Some(seq) = s.sequence(id) else { continue };
                    let n = seq.len();
                    self.b.pay(n)?;
                    if s.kind() == 3 {
                        if let Some(g) = seq.into_iter().nth(val as usize - 1) {
                            self.v[i].id = g;
                            return Ok(Some(1));
                        }
                        continue;
                    }
                    if n == 0 {
                        self.v[i].hidden = true;
                        self.v[i].id = 0;
                        return Ok(Some(1));
                    }
                    if self.prior + self.v.len() + n - 1 > self.b.max {
                        return Err(self.b.err("glyph count"));
                    }
                    let item = self.v[i].clone();
                    if n > 1 {
                        self.b.pay(self.v.len() - i)?;
                        self.b.reserve(self.v, n - 1)?;
                        self.v.resize(self.v.len() + n - 1, item.clone());
                        for j in (i + n..self.v.len()).rev() {
                            self.v[j] = self.v[j + 1 - n].clone()
                        }
                    }
                    for (j, id) in seq.enumerate() {
                        self.v[i + j] = Slot { id, ..item.clone() }
                    }
                    return Ok(Some(n));
                }
                (false, 4) => {
                    'lig: for (out, parts) in s.ligatures(id) {
                        self.b.pay(1)?;
                        let mut end = i;
                        for part in parts {
                            let Some(j) = self.next(k, end, false)? else { continue 'lig };
                            if self.v[j].id != part {
                                continue 'lig;
                            }
                            // Also applies to ligatures invoked by a contextual lookup.
                            if self.early_indic {
                                self.b.pay(1)?;
                                if indic::separate(&self.v[end], &self.v[j]) {
                                    continue 'lig;
                                }
                            }
                            end = j;
                        }
                        self.b.pay(self.v.len() - i)?;
                        let bytes = self.v[i].bytes.start..self.v[end].bytes.end;
                        // Keep a single cluster even when a component was itself expanded.
                        let mut p = i;
                        while p > 0 && self.v[p - 1].bytes.start == bytes.start {
                            self.b.pay(1)?;
                            p -= 1;
                            self.v[p].bytes = bytes.clone()
                        }
                        let mut p = end + 1;
                        while p < self.v.len() && self.v[p].bytes.end == bytes.end {
                            self.b.pay(1)?;
                            self.v[p].bytes = bytes.clone();
                            p += 1
                        }
                        self.v[i].id = out;
                        self.v[i].bytes = bytes.clone();
                        self.v[i].unsafe_break = true;
                        let mut write = i + 1;
                        let mut component = 0;
                        for j in i + 1..=end {
                            if self.skip(k, j) {
                                self.v[write] = Slot { component, bytes: bytes.clone(), ..self.v[j].clone() };
                                write += 1
                            } else {
                                component += 1
                            }
                        }
                        // A mark following the last input belongs to that component,
                        // even though matching the ligature stopped before the mark.
                        for mark in &mut self.v[end + 1..] {
                            self.b.pay(1)?;
                            if self.f.layout().glyph_class(mark.id) != 3 {
                                break;
                            }
                            mark.component = component;
                        }
                        self.v.drain(write..end + 1);
                        return Ok(Some(write - i));
                    }
                }
                (false, 5 | 6 | 8) | (true, 7 | 8) => {
                    'rules: for rule in s.rules(id) {
                        self.b.pay(1)?;
                        let mut end = i;
                        for part in [Part::Backtrack, Part::Input, Part::Lookahead] {
                            let mut p = if matches!(part, Part::Lookahead) { end } else { i };
                            for j in 0..rule.len_of(part) {
                                let Some(next) = self.next(k, p, matches!(part, Part::Backtrack))? else {
                                    continue 'rules;
                                };
                                p = next;
                                self.b.pay(1)?;
                                if !rule.matches(part, j, self.v[p].id) {
                                    continue 'rules;
                                }
                            }
                            if matches!(part, Part::Input) {
                                end = p
                            }
                        }
                        self.v[i].unsafe_break = true;
                        if !self.pos && s.kind() == 8 {
                            if let Some(g) = s.replacement(id) {
                                self.v[i].id = g
                            }
                        } else {
                            for (index, lookup) in rule.actions() {
                                self.b.pay(1)?;
                                let mut p = i;
                                for _ in 0..index {
                                    let Some(next) = self.next(k, p, false)? else { return Ok(Some(1)) };
                                    p = next
                                }
                                let before = self.v.len();
                                self.at(lookup, p, val, depth + 1)?;
                                end = (end + self.v.len()).saturating_sub(before).max(i)
                            }
                        }
                        return Ok(Some(end + 1 - i));
                    }
                }
                (true, 1) => {
                    if let Some(a) = s.single(id) {
                        adjust(&mut self.v[i], a, self.upright)?;
                        return Ok(Some(1));
                    }
                }
                (true, 2) => {
                    if let Some(j) = self.next(k, i, false)?
                        && let Some([a, b]) = s.pair(id, self.v[j].id)
                    {
                        adjust(&mut self.v[i], a, self.upright)?;
                        adjust(&mut self.v[j], b, self.upright)?;
                        self.v[j].unsafe_break = true;
                        return Ok(Some(j - i));
                    }
                }
                // Another feature or a contextual lookup can also reach type 3.
                (true, 3) if self.upright => *self.omitted_cursive = true,
                (true, 3) => {
                    if let Some(j) = self.next(k, i, false)?
                        && let Some([_, Some(exit)]) = s.cursive(id)
                        && let Some([Some(entry), _]) = s.cursive(self.v[j].id)
                    {
                        let d = exit.y.0 - entry.y.0;
                        if self.rtl {
                            self.v[i].advance -= exit.x.0 + self.v[i].x;
                            self.v[i].x = -exit.x.0;
                            self.v[j].advance = entry.x.0 + self.v[j].x
                        } else {
                            self.v[i].advance = exit.x.0 + self.v[i].x;
                            self.v[j].advance -= entry.x.0 + self.v[j].x;
                            self.v[j].x = -entry.x.0
                        }
                        let (child, parent, y) = cursive(k.flags(), i, j, d);
                        attach(self.v, child, parent, self.b)?;
                        self.v[child].cursive = true;
                        self.v[child].y = y;
                        return Ok(Some(1));
                    }
                }
                (true, 4..=6) => {
                    let mut p = i;
                    while let Some(j) = self.next(k, p, true)? {
                        p = j;
                        if s.kind() != 6 && self.f.layout().glyph_class(self.v[j].id) == 3 {
                            continue;
                        }
                        if let Some([mark, base]) = s.mark(id, self.v[j].id, self.v[i].component) {
                            attach(self.v, i, j, self.b)?;
                            self.v[i].x = base.x.0 - mark.x.0;
                            self.v[i].y = base.y.0 - mark.y.0;
                            self.v[i].cursive = false;
                            return Ok(Some(1));
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }
}
fn adjust(g: &mut Slot, a: Adjustment, upright: bool) -> Result<()> {
    g.advance += if upright { a.advance.y.0 } else { a.advance.x.0 };
    g.x += a.placement.x.0;
    g.y += a.placement.y.0;
    if [g.advance, g.x, g.y].iter().any(|n| n.unsigned_abs() > 1 << 56) {
        return Err(Error::Invalid("position magnitude"));
    }
    Ok(())
}
fn attach(v: &mut [Slot], child: usize, parent: usize, b: &mut Budget) -> Result<()> {
    let mut p = parent;
    while let Some(q) = v[p].parent {
        b.pay(1)?;
        if q == child {
            v[p].parent = None;
            v[p].y = 0;
            break;
        }
        p = q;
    }
    v[child].parent = Some(parent);
    v[child].unsafe_break = true;
    Ok(())
}
// Store cumulative origins, then unwind each unresolved chain once.
fn resolve(v: &mut [Slot], rtl: bool, b: &mut Budget) -> Result<()> {
    let mut path = Vec::new();
    let mut x = 0i64;
    for g in v.iter_mut() {
        if g.parent.is_some() && !g.cursive {
            g.advance = 0;
        }
        if rtl {
            x = x.checked_sub(g.advance).ok_or(b.err("position"))?
        }
        if g.parent.is_none() || g.cursive {
            g.x = g.x.checked_add(x).ok_or(b.err("position"))?;
        }
        if !rtl {
            x = x.checked_add(g.advance).ok_or(b.err("position"))?
        }
    }
    let total = x;
    for i in 0..v.len() {
        let mut p = i;
        while let Some(q) = v[p].parent {
            b.pay(1)?;
            b.reserve(&mut path, 1)?;
            path.push(p);
            p = q;
        }
        while let Some(j) = path.pop() {
            let parent = v[j].parent.take().unwrap();
            v[j].y = v[j].y.checked_add(v[parent].y).ok_or(b.err("attachment"))?;
            if !v[j].cursive {
                v[j].x = v[j].x.checked_add(v[parent].x).ok_or(b.err("attachment"))?
            }
        }
    }
    if path.capacity() > 0 {
        b.used -= path.capacity() * size_of::<usize>() + BLOCK
    }
    let mut x = 0;
    for g in v {
        if rtl {
            x -= g.advance
        }
        g.x = g.x.checked_sub(x).ok_or(b.err("position"))?;
        if !rtl {
            x += g.advance
        }
    }
    debug_assert_eq!(x, total);
    Ok(())
}
fn cursive(flags: u16, i: usize, j: usize, d: i64) -> (usize, usize, i64) {
    if flags & 1 == 0 { (j, i, d) } else { (i, j, -d) }
}
#[test]
fn chains() {
    let mut b = Budget { left: 100, memory: 4096, used: 0, peak: 0, bytes: 0..3, face: 0, max: 3 };
    for flags in [0, 1] {
        let mut v = vec![Slot::default(); 3];
        for i in 0..2 {
            let (child, parent, y) = cursive(flags, i, i + 1, 7);
            attach(&mut v, child, parent, &mut b).unwrap();
            v[child].cursive = true;
            v[child].y = y
        }
        let mut cycle = v.clone();
        let root = 2 * flags as usize;
        attach(&mut cycle, root, 2 - root, &mut b).unwrap();
        assert_eq!(cycle[1].parent, None);
        resolve(&mut cycle, false, &mut b).unwrap();
        resolve(&mut v, false, &mut b).unwrap();
        assert_eq!(v.iter().map(|g| g.y).collect::<Vec<_>>(), if flags == 0 { [0, 7, 14] } else { [-14, -7, 0] });
    }
}
