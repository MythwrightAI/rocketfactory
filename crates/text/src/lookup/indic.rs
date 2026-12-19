//! Indic syllables. Ranks order the working glyphs, never the source text.
use super::*;
pub(crate) fn script(code: Code) -> Option<(Code, Code)> {
    let new = match &code {
        b"Deva" => *b"dev2",
        b"Beng" => *b"bng2",
        b"Guru" => *b"gur2",
        b"Gujr" => *b"gjr2",
        b"Orya" => *b"ory2",
        b"Taml" => *b"tml2",
        b"Telu" => *b"tel2",
        b"Knda" => *b"knd2",
        b"Mlym" => *b"mlm2",
        _ => return None,
    };
    let mut old = code;
    old.make_ascii_lowercase();
    Some((new, old))
}
fn category(ch: char) -> &'static str {
    u::properties(ch).indic_syllabic()
}
fn base_char(c: char) -> bool {
    consonant(c) || category(c) == "Vowel_Independent" || c == '◌'
}
fn consonant(c: char) -> bool {
    category(c).starts_with("Consonant") && c != 'ൎ'
}
fn halant(c: char) -> bool {
    category(c) == "Virama"
}
pub(crate) fn initial(previous: &[u::Scalar]) -> bool {
    previous.last().is_none_or(|x| !matches!(x.properties().category().as_bytes().first(), Some(b'L' | b'M' | b'N')))
}
pub(crate) fn linked(previous: &[u::Scalar], ch: char) -> bool {
    let mut p = previous.iter().rev();
    let Some(last) = p.next() else { return false };
    let c = if last.ch == '\u{200d}' { p.next().map_or(last.ch, |x| x.ch) } else { last.ch };
    (halant(c) || c == 'ൎ') && base_char(ch)
}
const STAGES: [Code; 18] = [
    *b"locl", *b"ccmp", *b"nukt", *b"akhn", *b"rphf", *b"rkrf", *b"pref", *b"blwf", *b"abvf", *b"half", *b"pstf",
    *b"vatu", *b"cjct", *b"init", *b"pres", *b"abvs", *b"blws", *b"psts",
];
pub(super) fn stage(tag: Code, pos: bool) -> Option<u8> {
    if pos {
        return matches!(&tag, b"abvm" | b"blwm").then_some(0);
    }
    if tag == *b"haln" {
        return Some(18);
    }
    STAGES.iter().position(|&x| x == tag).map(|i| i as u8)
}
pub(super) fn setting(style: &Style<'_>, tag: Tag, g: &Slot, required: bool) -> u16 {
    if required {
        return 1;
    }
    style.features.iter().rev().find(|x| x.tag == tag && x.bytes.contains(&(g.source as usize))).map_or(1, |x| x.value)
}
type Plan = [(u8, u16, Tag, bool)];
const PRE: u8 = 1;
const BELOW: u8 = 2;
const POST: u8 = 4;
const HALF: u8 = 8;
const REPH: u8 = 16;
const BASE: u8 = 32;
fn enabled(g: &Slot, stage: u8) -> bool {
    match stage {
        4 => g.mask & REPH != 0,
        6 => g.mask & PRE != 0,
        7 => g.mask & BELOW != 0,
        8 | 10 => g.mask & POST != 0,
        9 => g.mask & HALF != 0,
        13 => g.rank == 1 && g.initial,
        _ => true,
    }
}
fn subset<'a>(b: &mut Budget, plan: &'a Plan, range: Range<u8>) -> Result<&'a Plan> {
    b.pay(2 * (1 + (plan.len() + 1).ilog2() as usize))?;
    let start = plan.partition_point(|x| x.0 < range.start);
    let end = plan.partition_point(|x| x.0 < range.end);
    b.pay(end - start)?;
    Ok(&plan[start..end])
}
fn apply(e: &mut Engine<'_, '_>, plan: &Plan, style: &Style<'_>, range: Range<u8>) -> Result<()> {
    let stages = subset(e.b, plan, range)?;
    for &(stage, idx, tag, required) in stages {
        e.early_indic = stage < 2;
        let reverse = e.table.lookup(idx).and_then(|k| k.subtables().next()).is_some_and(|s| s.kind() == 8);
        let mut i = if reverse { e.v.len() } else { 0 };
        while if reverse { i > 0 } else { i < e.v.len() } {
            if reverse {
                i -= 1
            }
            e.b.pay(1 + style.features.len())?;
            let g = &e.v[i];
            let mut step = 1;
            if enabled(g, stage) {
                let val = setting(style, tag, g, required);
                if val != 0 {
                    let old = (g.id, e.v.len());
                    step = e.at(idx, i, val, 0)?.unwrap_or(1);
                    if old != (e.v[i].id, e.v.len()) {
                        if stage == 4 && !e.v[i].hidden {
                            e.v[i].rank = 19;
                        }
                        if stage == 6 {
                            e.v[i].rank = 3;
                        }
                        if matches!(stage, 7 | 9 | 10) {
                            e.v[i].mask = 0;
                        }
                    }
                }
            }
            if !reverse { i += step } else { i = i.min(e.v.len()) }
        }
    }
    e.early_indic = false;
    Ok(())
}
// Probe a pair on scratch slots, using the same budget and checked lookup interpreter.
fn probe(e: &mut Engine<'_, '_>, plan: &Plan, style: &Style<'_>, pair: [usize; 2], stage: u8) -> Result<bool> {
    let lookups = subset(e.b, plan, stage..stage + 1)?;
    if lookups.is_empty() {
        return Ok(false);
    }
    e.b.pay(2)?;
    if e.prior + 2 > e.b.max {
        return Err(e.b.err("glyph count"));
    }
    let mut trial = vec![];
    e.b.reserve(&mut trial, 2)?;
    for i in pair {
        trial.push(e.v[i].clone());
    }
    let ids = [trial[0].id, trial[1].id];
    let mut p = Engine {
        f: e.f,
        table: e.table,
        pos: false,
        rtl: e.rtl,
        upright: false,
        early_indic: false,
        b: e.b,
        v: &mut trial,
        prior: e.prior,
        omitted_cursive: e.omitted_cursive,
    };
    for &(_, idx, tag, required) in lookups {
        let mut i = 0;
        while i < p.v.len() {
            p.b.pay(1 + style.features.len())?;
            let val = setting(style, tag, &p.v[i], required);
            i += if val == 0 { 1 } else { p.at(idx, i, val, 0)?.unwrap_or(1) };
        }
    }
    e.b.used -= frames::storage(&trial);
    Ok(trial.len() != 2 || [trial[0].id, trial[1].id] != ids)
}
// Stable counting sort. Merge only the original graphemes crossed by a move.
// The stack collapses overlapping intervals in amortised linear time.
fn order(e: &mut Engine<'_, '_>) -> Result<()> {
    let v = &mut e.v;
    e.b.pay(v.len())?;
    if v.windows(2).all(|w| w[0].rank <= w[1].rank) {
        return Ok(());
    }
    e.b.pay(6 * v.len() + 20)?;
    let mut starts = [0; 20];
    for g in v.iter() {
        starts[g.rank as usize] += 1;
    }
    let mut sum = 0;
    for n in &mut starts {
        let count = *n;
        *n = sum;
        sum += count;
    }
    let mut sorted = vec![];
    e.b.reserve(&mut sorted, v.len())?;
    sorted.resize(v.len(), Slot::default());
    for g in v.iter() {
        let n = &mut starts[g.rank as usize];
        sorted[*n] = g.clone();
        *n += 1;
    }
    let mut stack: Vec<(usize, Range<usize>)> = vec![];
    e.b.reserve(&mut stack, v.len())?;
    for (i, g) in sorted.iter().enumerate() {
        let mut r = g.bytes.clone();
        let mut at = i;
        while let Some((j, t)) = stack.last() {
            if t.end <= r.start {
                break;
            }
            at = *j;
            r.start = r.start.min(t.start);
            r.end = r.end.max(t.end);
            stack.pop();
        }
        stack.push((at, r))
    }
    let mut end = v.len();
    for (at, r) in stack.iter().rev() {
        for g in &mut sorted[*at..end] {
            g.bytes = r.clone();
        }
        end = *at;
    }
    v.clone_from_slice(&sorted);
    e.b.used -= frames::storage(&sorted) + frames::storage(&stack);
    Ok(())
}
// Increasing ranks: left (1), leading forms (2), pre-base (3), base (4),
// top (5), early reph (6), below (8), bottom (9), Bengali reph (10),
// legacy virama (11), post (12), legacy post virama (14), right (15),
// late reph (16), final marks (17). Hold reph at 19 through basic forms.
fn vowel(ch: char) -> u8 {
    match ch as u32 {
        0x93f | 0x94e | 0x9bf | 0x9c7 | 0x9c8 | 0xa3f | 0xabf | 0xb47 => 1,
        0xbc6..=0xbc8 | 0xd46..=0xd48 => 3,
        0x900..=0x97f
        | 0xa8ff
        | 0x9c1..=0x9c4
        | 0x9e2
        | 0x9e3
        | 0xac5
        | 0xac7
        | 0xac8
        | 0xb41..=0xb44
        | 0xb62
        | 0xb63
        | 0xbc0
        | 0xc43
        | 0xc44
        | 0xcc3
        | 0xcc4
        | 0xcd5
        | 0xcd6 => 9,
        0xb3f | 0xb56 | 0xc00..=0xcff => 5,
        _ => 15,
    }
}
fn is_sign(c: char, kind: &str) -> bool {
    kind == "Vowel_Dependent"
        || matches!(
            c,
            '\u{b56}' | '\u{b57}' | '\u{9d7}' | '\u{bd7}' | '\u{d57}' | '\u{cd5}' | '\u{cd6}' | '\u{c55}' | '\u{c56}'
        )
}
// Mark canonical components before any substitution consumes the prefix.
// Kannada long o composes as (e + uu) + length, never as e + (uu + length).
// Store provisional placement ranks, leaving source offsets for feature
// selection intact. The normal ranking pass replaces these before sorting.
fn mark_components(e: &mut Engine<'_, '_>) -> Result<()> {
    e.b.pay(e.v.len())?;
    let mut prefix = e.v[0].ch;
    for i in 1..e.v.len() {
        let ch = e.v[i].ch;
        if is_sign(ch, category(ch))
            && let Some(composed) = u::compose(prefix, ch)
            && category(composed) == "Vowel_Dependent"
        {
            e.v[i - 1].rank = vowel(e.v[i - 1].ch);
            e.v[i].rank = vowel(ch);
            prefix = composed;
        } else {
            prefix = ch;
        }
    }
    Ok(())
}
pub(super) fn separate(a: &Slot, b: &Slot) -> bool {
    a.rank != 0 && b.rank != 0 && a.rank != b.rank
}
// Kannada long o has a two-level canonical decomposition. A subset
// can cover all three leaves without covering the intermediate short o.
pub(crate) fn long_o(f: &Font) -> Result<Option<[char; 3]>> {
    let parts = ['\u{cc6}', '\u{cc2}', '\u{cd5}'];
    for c in parts {
        if !matches!(f.glyph(c)?, Some(id) if id != 0) {
            return Ok(None);
        }
    }
    Ok(Some(parts))
}
fn split(e: &mut Engine<'_, '_>) -> Result<()> {
    let mut out = vec![];
    e.b.pay(9 * e.v.len())?;
    if !e.v.iter().any(|g| category(g.ch) == "Vowel_Dependent" && u::decompose(g.ch).is_some()) {
        return Ok(());
    }
    for g in e.v.iter() {
        if g.ch == '\u{ccb}' {
            e.b.pay(3)?;
        }
        let mut parts = [g.ch; 3];
        let mut n = 1;
        if g.ch == '\u{ccb}'
            && let Some(all) = long_o(e.f)?
        {
            parts = all;
            n = 3;
        } else if category(g.ch).starts_with("Vowel_Dependent") {
            while n < 3 {
                let Some(mut d) = u::decompose(parts[0]) else { break };
                let (Some(a), Some(b)) = (d.next(), d.next()) else { break };
                if e.f.glyph(a)?.is_none() || e.f.glyph(b)?.is_none() {
                    break;
                }
                parts.copy_within(1..n, 2);
                parts[0] = a;
                parts[1] = b;
                n += 1;
            }
        }
        if e.prior + out.len() + n > e.b.max {
            return Err(e.b.err("glyph count"));
        }
        e.b.reserve(&mut out, n)?;
        for &ch in &parts[..n] {
            let mut x = g.clone();
            if n > 1 {
                x.ch = ch;
                x.id = e.f.glyph(ch)?.unwrap_or_default();
            }
            // A later union can conceal a missing byte on one component.
            debug_assert_eq!(x.bytes, g.bytes);
            out.push(x)
        }
    }
    e.b.used -= frames::storage(e.v);
    *e.v = out;
    Ok(())
}

pub(super) fn shape(
    e: &mut Engine<'_, '_>,
    plan: &Plan,
    style: &Style<'_>,
    code: Code,
    old: bool,
    note: &mut Option<Kind>,
) -> Result<()> {
    split(e)?;
    let ch = e.v[0].ch;
    e.b.pay(e.v.len())?;
    if matches!(category(ch), "Virama" | "Nukta" | "Vowel_Dependent" | "Bindu" | "Visarga" | "Cantillation_Mark")
        || ch == 'ൎ' && !e.v.iter().any(|g| consonant(g.ch))
    {
        *note = Some(Kind::Broken);
        if let Some(id) = e.f.glyph('◌')? {
            if e.prior + e.v.len() >= e.b.max {
                return Err(e.b.err("glyph count"));
            }
            e.b.pay(e.v.len())?;
            e.b.reserve(e.v, 1)?;
            let i = usize::from(ch == 'ൎ');
            e.v.insert(i, Slot { ch: '◌', id, ..e.v[0].clone() });
        }
    }
    if plan.first().is_some_and(|x| x.0 < 2) {
        mark_components(e)?;
    }
    apply(e, plan, style, 0..4)?;
    e.b.pay(12 * e.v.len())?;
    let explicit = e.v.get(2).map(|x| x.ch);
    let candidate = matches!(ch, 'र' | 'র' | 'ਰ' | 'ર' | 'ର' | 'ர' | 'ర' | 'ರ')
        && e.v.get(1).is_some_and(|x| halant(x.ch))
        && explicit != Some('\u{200c}')
        && (code == *b"Telu") == (explicit == Some('\u{200d}'))
        && e.v.iter().skip(2).any(|g| base_char(g.ch));
    if candidate {
        e.v[0].mask = REPH;
    }
    apply(e, plan, style, 4..5)?;
    let dot = ch == 'ൎ' && e.v.iter().skip(1).any(|g| base_char(g.ch));
    let formed = e.v[0].rank == 19 || dot;
    let mut base = None;
    let mut below = false;
    for i in (usize::from(formed)..e.v.len()).rev() {
        if !base_char(e.v[i].ch) {
            continue;
        }
        base = Some(i);
        if i == 0 || !halant(e.v[i - 1].ch) || !consonant(e.v[i].ch) {
            break;
        }
        let pair = if old { [i, i - 1] } else { [i - 1, i] };
        let mask = if probe(e, plan, style, pair, 6)? {
            PRE
        } else if probe(e, plan, style, pair, 7)? {
            below = true;
            BELOW
        } else if !below && probe(e, plan, style, pair, 10)? {
            POST
        } else {
            break;
        };
        e.v[i].mask = mask;
    }
    let base = base.unwrap_or(usize::from(formed && e.v.len() > 1));
    // A leading below pair leaves the last virama visible. Do not drag a
    // left sign across that boundary and permanently merge adjacent bytes.
    let mut leading_below = false;
    if !old && !matches!(&code, b"Telu" | b"Knda") {
        for i in 1..base {
            if halant(e.v[i - 1].ch) && consonant(e.v[i].ch) && probe(e, plan, style, [i - 1, i], 7)? {
                leading_below = true;
                break;
            }
        }
    }
    let mut last = base;
    let mut preceding = 0;
    for i in 0..e.v.len() {
        let c = e.v[i].ch;
        let kind = category(c);
        let before = i < base;
        let mut mask = e.v[i].mask;
        let rank = if i == 0 && formed {
            19
        } else if is_sign(c, kind) {
            if leading_below && vowel(c) == 1 { 3 } else { vowel(c) }
        } else if i == base {
            mask = BASE;
            4
        } else if before {
            if e.v.get(i + 2).is_none_or(|x| x.ch != '\u{200c}') {
                mask |= HALF;
            }
            if !old && !matches!(&code, b"Telu" | b"Knda") && halant(c) {
                mask |= BELOW;
            }
            2
        } else if consonant(c) {
            last = i;
            if mask == POST { 12 } else { 8 }
        } else if halant(c) {
            if old {
                if preceding == 8 {
                    mask = BELOW;
                    11
                } else {
                    mask = POST;
                    14
                }
            } else if let Some(next) = e.v.get(i + 1).filter(|x| consonant(x.ch)) {
                mask = next.mask;
                if mask == POST { 12 } else { 8 }
            } else {
                preceding
            }
        } else if matches!(kind, "Nukta" | "Joiner" | "Non_Joiner") {
            preceding
        } else {
            17
        };
        e.v[i].mask = mask;
        e.v[i].rank = rank;
        preceding = rank;
    }
    // Legacy lookups consume consonant + virama. Move the base virama
    // behind the last consonant before applying those lookups.
    if old && last > base && halant(e.v[base + 1].ch) {
        let rank = if e.v[last].mask == POST { 14 } else { 11 };
        e.v[base + 1].rank = rank;
        e.v[base + 1].mask = e.v[last].mask;
    }
    order(e)?;
    apply(e, plan, style, 5..13)?;
    e.b.pay(3 * e.v.len())?;
    let base = e.v.iter().position(|x| x.mask & BASE != 0).unwrap_or(0);
    let reph = match &code {
        b"Orya" | b"Mlym" => 6,
        b"Beng" => 10,
        _ => 16,
    };
    let mut stop = None;
    for (i, g) in e.v.iter().enumerate().take(base) {
        if halant(g.ch) && g.mask != 0 {
            stop = Some(i);
        }
    }
    for (i, g) in e.v.iter_mut().enumerate() {
        if g.rank == 19 {
            g.rank = if stop.is_some() { 3 } else { reph };
        } else if (g.rank == 1 && stop.is_some()) || (i < base && g.rank == 2 && stop.is_some_and(|j| i > j)) {
            g.rank = 3;
        }
    }
    order(e)?;
    apply(e, plan, style, 13..255)
}
