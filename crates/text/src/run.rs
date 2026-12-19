//! Itemise logical graphemes, then reorder complete shaped runs.
use super::*;
use rocketfactory_font::{Kind as UnreadKind, Unread};
#[derive(Clone, Debug, Default)]
pub(super) struct Slot {
    pub id: u16,
    pub ch: char,
    pub source: u32,
    pub rank: u8,
    pub mask: u8,
    pub initial: bool,
    pub bytes: Range<usize>,
    pub form: [u8; 4],
    pub hidden: bool,
    pub mirror: bool,
    pub advance: i64,
    pub x: i64,
    pub y: i64,
    pub parent: Option<usize>,
    pub cursive: bool,
    pub component: u16,
    pub unsafe_break: bool,
}
pub(super) type Key = (usize, u::Script, u8, Orientation);
pub(super) fn paragraphs(
    a: &u::Analysis,
    fonts: &Fonts<'_>,
    style: &Style<'_>,
    l: &mut Layout,
    b: &mut Budget,
    logical: bool,
) -> Result<(), Error> {
    let mut v = Vec::new();
    let mut scratch = Vec::new();
    let mut pos = 0;
    // Frame trials apply L1 and shape within a mandatory line. Prepare
    // exactly those ranges, keeping the paragraph-wide bidi resolution.
    // Standalone shape() still works a paragraph at a time.
    let mut paragraphs = a.paragraphs();
    let mut lines = a.hard_lines();
    while let Some((range, base_level)) = if logical { lines.next() } else { paragraphs.next() } {
        if range.is_empty() {
            continue;
        }
        let line = a
            .line_with_budget(
                range.clone(),
                &u::Limits { bytes: range.len(), memory: b.memory - b.used + a.kept },
                b.left,
            )
            .map_err(Error::Unicode)?;
        b.left -= line.work;
        let cost = line.peak - a.kept;
        b.hold(cost)?;
        let start = l.glyphs.len();
        let mut key = None;
        let mut level = base_level;
        let base = pos;
        while pos < base + line.levels.len() {
            let first = pos;
            pos += 1;
            while pos < base + line.levels.len() && !a.scalars()[pos].cluster {
                pos += 1
            }
            let s = &a.scalars()[first..pos];
            level = line.levels[first - base..pos - base].iter().flatten().next().copied().unwrap_or(level);
            let bytes = s[0].start as usize..a.scalars().get(pos).map_or(range.end, |x| x.start as usize);
            b.bytes = bytes.clone();
            let mut face = 0;
            let mut missing = true;
            for (i, f) in fonts.faces.iter().enumerate() {
                b.face = i;
                if map(s, f, level, &mut scratch, b)? {
                    face = i;
                    missing = false;
                    break;
                }
            }
            b.face = face;
            let orientation = if !l.flow.vertical {
                Orientation::Horizontal
            } else {
                b.pay(s.len())?;
                let base = s
                    .iter()
                    .find(|x| {
                        !matches!(x.properties().category(), "Mn" | "Mc" | "Me")
                            && !matches!(x.ch, '\u{200c}' | '\u{200d}')
                    })
                    .unwrap_or(&s[0]);
                match base.properties().vertical() {
                    "U" | "Tu" => Orientation::Upright,
                    "Tr" if !missing => {
                        if scratch.len() > b.max {
                            return Err(b.err("glyph count"));
                        }
                        let mut trial = Vec::new();
                        b.reserve(&mut trial, scratch.len())?;
                        b.pay(scratch.len())?;
                        trial.extend_from_slice(&scratch);
                        for g in &mut trial {
                            g.bytes = bytes.clone();
                        }
                        let changed = lookup::apply(
                            fonts.faces[face],
                            (face, s[0].script, level, Orientation::Upright),
                            style,
                            &mut trial,
                            l,
                            b,
                            true,
                        )?;
                        b.used -= frames::storage(&trial);
                        if changed { Orientation::Upright } else { Orientation::Turned }
                    }
                    _ => Orientation::Turned,
                }
            };
            let next = (face, s[0].script, level, orientation);
            let script = indic::script(s[0].script);
            if script.is_some() {
                b.pay(2 + scratch.len())?;
            }
            let linked = script.is_some() && first > base && indic::linked(&a.scalars()[base..first], s[0].ch);
            if linked && key.is_some_and(|old: Key| old.0 != face) {
                b.note(l, Kind::Split)?;
            }
            let joined = linked && key == Some(next) && !missing && v.last().is_some_and(|x: &Slot| x.ch != '\0');
            if logical {
                b.reserve(&mut l.flow.clusters, 1)?;
                let mut c = frames::Cluster::new(first, bytes.start, face, missing, level, base_level);
                c.orientation = orientation;
                c.joined = joined;
                l.flow.clusters.push(c);
            }

            if let Some(old) = key
                && (old != next || script.is_some() && !joined)
            {
                flush(old, fonts, style, &mut v, l, b)?
            }
            key = Some(next);
            b.bytes = bytes.clone();
            b.face = face;
            if missing {
                b.note(l, Kind::Missing)?;
                scratch.clear();
                b.reserve(&mut scratch, 1)?;
                scratch.push(Slot::default())
            } else if face != 0 {
                b.note(l, Kind::Fallback)?
            }
            if l.glyphs.len() + v.len() + scratch.len() > b.max {
                return Err(b.err("glyph count"));
            }
            b.reserve(&mut v, scratch.len())?;
            for mut item in scratch.drain(..) {
                item.bytes = bytes.clone();
                item.initial = script.is_some() && indic::initial(&a.scalars()[..first]);
                v.push(item)
            }
        }
        if let Some(old) = key {
            flush(old, fonts, style, &mut v, l, b)?
        }
        if !logical {
            visual(&mut l.glyphs[start..], b)?;
        }
        b.used -= cost;
    }
    b.used -= frames::storage(&v) + frames::storage(&scratch);
    Ok(())
}

pub(super) fn visual(out: &mut [Glyph], b: &mut Budget) -> Result<(), Error> {
    let max = out.iter().map(|g| g.level).max().unwrap_or(0);
    for level in (1..=max).rev() {
        b.pay(out.len())?;
        for segment in out.split_mut(|g| g.level < level) {
            segment.reverse()
        }
    }
    let mut x = 0.;
    for g in out {
        g.x = x;
        x += g.advance
    }
    Ok(())
}
pub(super) fn map(s: &[u::Scalar], font: &Font, level: u8, v: &mut Vec<Slot>, b: &mut Budget) -> Result<bool, Error> {
    v.clear();
    let mut scalars = s.iter().enumerate();
    while let Some((i, x)) = scalars.next() {
        b.pay(1)?;
        let mut c = x.ch;
        let mut mirror = false;
        match x.mirroring(level) {
            u::Mirroring::Character(m) if font.glyph(m)?.is_some() => c = m,
            u::Mirroring::None => {}
            _ => mirror = true,
        }
        if matches!(c,'\u{fe00}'..='\u{fe0f}'|'\u{e0100}'..='\u{e01ef}')
            && let Some(last) = v.last_mut()
        {
            if let Some(id) = font.glyph_variant(last.ch, c)? {
                last.id = id
            }
            continue;
        }
        let p = x.properties();
        let hidden = p.ignorable() || matches!(p.category(), "Cc" | "Cf" | "Zl" | "Zp");
        if hidden && !matches!(c, '\u{200c}' | '\u{200d}') {
            continue;
        }
        if let Some(last) = v.last_mut()
            && let Some(composed) = u::compose(last.ch, c)
            && let Some(id) = font.glyph(composed)?
        {
            last.ch = composed;
            last.id = id;
            continue;
        }
        if c == '\u{ccb}' {
            b.pay(7)?;
        }
        let mut emit = |ch: char, id: u16| -> Result<(), Error> {
            b.reserve(v, 1)?;
            v.push(Slot { ch, id, mirror, hidden, source: x.start, ..Slot::default() });
            Ok(())
        };
        // A subset may cover LVT without glyphs for L, V or the intermediate LV.
        if matches!(c, 'ᄀ'..='ᄒ')
            && let Some([vowel, tail]) = s.get(i + 1..i + 3)
            && let Some(lv) = u::compose(c, vowel.ch)
            && let Some(lvt) = u::compose(lv, tail.ch)
            && let Some(id) = font.glyph(lvt)?
        {
            emit(lvt, id)?;
            b.pay(2)?;
            scalars.nth(1);
            continue;
        }
        if matches!(c, 'ำ' | 'ຳ') {
            let (n, aa) = if c == 'ำ' { ('ํ', 'า') } else { ('ໍ', 'າ') };
            if let (Some(id), Some(t)) = (font.glyph(n)?, font.glyph(aa)?) {
                emit(n, id)?;
                emit(aa, t)?;
                let mut j = v.len() - 2;
                while j > 0 && matches!(v[j-1].ch,'\u{e48}'..='\u{e4b}'|'\u{ec8}'..='\u{ecb}') {
                    v.swap(j - 1, j);
                    j -= 1
                }
                continue;
            }
        }
        if let Some(id) = font.glyph(c)?.filter(|id| *id != 0) {
            emit(c, id)?
        } else if hidden {
            emit(c, 0)?
        } else if i + 1 < s.len()
            && let Some(pair) = u::compose(c, s[i + 1].ch)
            && let Some(id) = font.glyph(pair)?
        {
            emit(pair, id)?;
            b.pay(1)?;
            scalars.next();
        } else if c == '\u{ccb}'
            && let Some(parts) = indic::long_o(font)?
        {
            for part in parts {
                emit(part, font.glyph(part)?.ok_or(Error::Invalid("vowel coverage"))?)?
            }
        } else if let Some(parts) = u::decompose(c) {
            for part in parts {
                let Some(id) = font.glyph(part)? else { return Ok(false) };
                emit(part, id)?
            }
        } else {
            return Ok(false);
        }
    }
    if v.is_empty() {
        b.reserve(v, 1)?;
        v.push(Slot { hidden: true, ..Slot::default() })
    }
    Ok(true)
}
pub(super) fn flush(
    key @ (face, script, level, orientation): Key,
    fonts: &Fonts<'_>,
    style: &Style<'_>,
    v: &mut Vec<Slot>,
    l: &mut Layout,
    b: &mut Budget,
) -> Result<(), Error> {
    b.face = face;
    b.bytes = v[0].bytes.start..v.last().unwrap().bytes.end;
    let f = fonts.faces[face];
    for item in f.unread() {
        b.pay(1)?;
        match item {
            Unread::Table { kind: UnreadKind::Apple, .. } => b.note(l, Kind::Apple)?,
            Unread::Table { kind: UnreadKind::Colour, .. } => b.note(l, Kind::Colour)?,
            _ => {}
        }
    }
    match &script {
        b"Arab" | b"Syrc" | b"Mong" => join(v),
        b"Latn" | b"Grek" | b"Cyrl" | b"Hebr" | b"Hani" | b"Kana" | b"Hira" | b"Hang" | b"Thai" | b"Laoo" | b"Zyyy"
        | b"Zinh" => {}
        _ if indic::script(script).is_some() => {}
        _ => b.note(l, Kind::Generic(script))?,
    }
    if indic::script(script).is_some() && v.len() == 1 && v[0].ch == '\0' && !v[0].hidden {
        b.left = b.left.checked_sub(f.advance_steps(0)).ok_or(b.err("advance steps"))?;
        v[0].advance = f.advance_at(0, Axis::Horizontal, &l.faces[face].1)?.unwrap_or_default().0;
    } else {
        lookup::apply(f, key, style, v, l, b, false)?;
    }
    let mut baseline = 0.;
    if orientation == Orientation::Turned {
        b.pay(2 * (1 + f.metric_steps()))?;
        let m = f.metrics();
        let c = &l.faces[face].1;
        baseline = -(f64::from(m.ascender)
            + f64::from(m.descender)
            + f.metric_delta(Tag(*b"hasc"), c)?.to_f64()
            + f.metric_delta(Tag(*b"hdsc"), c)?.to_f64())
            * style.size
            / (2. * f64::from(m.units_per_em));
    }
    b.reserve(&mut l.glyphs, v.len())?;
    let scale = |x: i64| rocketfactory_font::Fixed(x).scaled(style.size, f.metrics().units_per_em);
    for g in v.drain(..) {
        l.glyphs.push(Glyph {
            face,
            id: g.id,
            bytes: g.bytes,
            level,
            x: 0.,
            y: 0.,
            advance: scale(g.advance),
            orientation,
            offset: match orientation {
                Orientation::Turned => [baseline + scale(g.y), scale(g.x)],
                Orientation::Upright => [scale(g.y), scale(g.x)],
                Orientation::Horizontal => [scale(g.x), -scale(g.y)],
            },
            hidden: g.hidden,
            mirror: g.mirror,
            unsafe_break: g.unsafe_break,
        })
    }
    Ok(())
}
// Transparent marks do not terminate joining. ZWNJ breaks it and ZWJ is join-causing.
fn join(v: &mut [Slot]) {
    let mut last: Option<usize> = None;
    for i in 0..v.len() {
        let p = u::properties(v[i].ch);
        let t = p.joining();
        if t == "T" {
            continue;
        }
        if matches!(t, "D" | "R" | "L") {
            v[i].form = *b"isol"
        }
        if let Some(j) = last {
            let q = u::properties(v[j].ch);
            let connects = matches!(t, "D" | "R" | "C");
            if matches!(q.joining(), "D" | "L" | "C") && connects {
                v[j].form = if v[j].form == *b"fina" { *b"medi" } else { *b"init" };
                v[i].form = *b"fina";
                v[i].unsafe_break = true;
            } else if connects && q.joining_group() == "ALAPH" {
                if v[j].form == *b"fina" {
                    v[j].form = *b"med2"
                } else if matches!(&v[j].form, b"fin2" | b"fin3") {
                    v[j].form = *b"isol"
                }
            } else if p.joining_group() == "ALAPH" && q.joining() == "R" {
                v[i].form = if q.joining_group() == "DALATH_RISH" { *b"fin3" } else { *b"fin2" }
            }
        }
        last = Some(i)
    }
}
#[test]
fn joining_forms() {
    let forms = |s: &str| {
        let mut slots: Vec<_> = s.chars().map(|ch| Slot { ch, ..Slot::default() }).collect();
        join(&mut slots);
        slots.into_iter().map(|x| x.form).collect::<Vec<_>>()
    };
    assert_eq!(forms("بَبب"), [*b"init", [0; 4], *b"medi", *b"fina"]);
    assert_eq!(forms("ܕܐ"), [*b"isol", *b"fin3"]);
    assert_eq!(forms("ܒܐܒ"), [*b"init", *b"med2", *b"isol"]);
    assert_eq!(forms("ᠠᠠᠠ"), [*b"init", *b"medi", *b"fina"]);
}
