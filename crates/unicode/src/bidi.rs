//! UAX 9. Link isolating run sequences in place. Indices are paragraph local.
use super::*;
use Class::*;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Class {
    #[default]
    L,
    R,
    AL,
    EN,
    ES,
    ET,
    AN,
    CS,
    Nsm,
    BN,
    B,
    S,
    WS,
    ON,
    Lre,
    Lro,
    Rle,
    Rlo,
    Pdf,
    Lri,
    Rli,
    Fsi,
    Pdi,
}
impl Class {
    pub(super) fn of(v: &str) -> Self {
        match v {
            "L" => L,
            "R" => R,
            "AL" => AL,
            "EN" => EN,
            "ES" => ES,
            "ET" => ET,
            "AN" => AN,
            "CS" => CS,
            "NSM" => Nsm,
            "BN" => BN,
            "B" => B,
            "S" => S,
            "WS" => WS,
            "ON" => ON,
            "LRE" => Lre,
            "LRO" => Lro,
            "RLE" => Rle,
            "RLO" => Rlo,
            "PDF" => Pdf,
            "LRI" => Lri,
            "RLI" => Rli,
            "FSI" => Fsi,
            "PDI" => Pdi,
            _ => unreachable!(),
        }
    }
    fn isolate(self) -> bool {
        matches!(self, Lri | Rli | Fsi)
    }
    fn strong(self) -> Option<Self> {
        match self {
            L => Some(L),
            R | EN | AN => Some(R),
            _ => None,
        }
    }
}
fn side(l: u8) -> Class {
    if l.is_multiple_of(2) { L } else { R }
}
const NONE: u32 = u32::MAX;
#[derive(Default, Clone, Copy)]
pub(super) struct Node {
    next: u32,
    prev: u32,
    mate: u32,
    pair: u32,
    t: Class,
    level: u8,
    first: Option<Class>,
    sos: u8,
    eos: u8,
}
pub(super) fn resolve(s: &mut [Scalar], a: &mut [Node], dir: Direction, w: &mut u64) {
    let n = s.len();
    *w += 4 * n as u64;
    let mut top = NONE;
    let mut first = None;
    for (i, x) in s.iter().enumerate() {
        a[i] = Node { next: NONE, prev: NONE, mate: NONE, pair: NONE, t: x.class, ..Node::default() };
        match x.class {
            L | R | AL => {
                let f = if top == NONE { &mut first } else { &mut a[top as usize].first };
                f.get_or_insert(x.class);
            }
            Pdi if top != NONE => {
                let j = top as usize;
                top = a[j].prev;
                a[j].mate = i as u32;
                a[i].mate = j as u32;
            }
            c if c.isolate() => {
                a[i].prev = top;
                top = i as u32;
            }
            _ => {}
        }
    }
    let base = match dir {
        Direction::Auto => u8::from(matches!(first, Some(R | AL))),
        Direction::Ltr => 0,
        Direction::Rtl => 1,
    };
    let mut stack = [(base, None, false); 126];
    let (mut depth, mut overflow, mut over_iso, mut valid) = (0, 0, 0, 0);
    let mut last = NONE;
    let mut was_iso = false;
    for (i, x) in s.iter_mut().enumerate() {
        x.base = base;
        let (l, ov, _) = stack[depth];
        let c = x.class;
        let mut removed = false;
        let mut level = l;
        let mut t = ov.unwrap_or(c);
        match c {
            Lre | Rle | Lro | Rlo | Lri | Rli | Fsi => {
                let iso = c.isolate();
                removed = !iso;
                let right = matches!(c, Rle | Rlo | Rli) || c == Fsi && matches!(a[i].first, Some(R | AL));
                let new = l + if (l % 2 == 1) == right { 2 } else { 1 };
                if new <= 125 && overflow == 0 && over_iso == 0 {
                    depth += 1;
                    stack[depth] = (
                        new,
                        match c {
                            Lro => Some(L),
                            Rlo => Some(R),
                            _ => None,
                        },
                        iso,
                    );
                    if iso {
                        valid += 1
                    }
                } else if iso {
                    over_iso += 1
                } else if over_iso == 0 {
                    overflow += 1
                }
            }
            Pdi => {
                if over_iso > 0 {
                    // An overflow isolate opens no level. BD13 keeps the intervening
                    // text in this run, so the PDI must follow its immediate predecessor.
                    a[i].mate = NONE;
                    over_iso -= 1
                } else if valid > 0 {
                    overflow = 0;
                    while !stack[depth].2 {
                        depth -= 1;
                    }
                    depth -= 1;
                    valid -= 1;
                }
                level = stack[depth].0;
                t = stack[depth].1.unwrap_or(Pdi);
            }
            Pdf => {
                removed = true;
                if over_iso == 0 {
                    if overflow > 0 {
                        overflow -= 1
                    } else if depth > 0 && !stack[depth].2 {
                        depth -= 1
                    }
                }
            }
            BN => removed = true,
            B => {
                level = base;
                t = B;
            }
            _ => {}
        }
        if removed {
            continue;
        }
        x.level = Some(level);
        a[i].level = level;
        a[i].t = t;
        let prev = if last == NONE { base } else { a[last as usize].level };
        a[i].sos = prev.max(level);
        a[i].eos = level.max(base);
        if last != NONE && !was_iso {
            a[last as usize].eos = prev.max(level)
        }
        let p = if c == Pdi && a[i].mate != NONE {
            a[i].mate
        } else if prev == level && last != NONE && !was_iso {
            last
        } else {
            NONE
        };
        a[i].prev = p;
        if p != NONE {
            a[p as usize].next = i as u32;
        }
        last = i as u32;
        was_iso = c.isolate() && over_iso == 0;
    }
    for i in 0..n {
        if s[i].level.is_some() && a[i].prev == NONE {
            sequence(s, a, i, w)
        }
    }
}
fn sequence(s: &mut [Scalar], a: &mut [Node], start: usize, w: &mut u64) {
    let sos = side(a[start].sos);
    let mut prev = sos;
    let mut strong = sos;
    let mut end = start;
    let mut i = start;
    // W1-W3
    while i < a.len() {
        *w += 1;
        let mut t = a[i].t;
        if t == Nsm {
            t = prev
        }
        if t == EN && strong == AL {
            t = AN
        }
        if matches!(t, L | R | AL) {
            strong = t
        }
        prev = if t.isolate() || t == Pdi { ON } else { t };
        a[i].t = if t == AL { R } else { t };
        end = i;
        i = a[i].next as usize;
    }
    let eos = side(a[end].eos);
    // W4
    i = start;
    prev = sos;
    while i < a.len() {
        let j = a[i].next as usize;
        let next = a.get(j).map_or(eos, |x| x.t);
        let t = a[i].t;
        if prev == next && (t == CS && matches!(prev, EN | AN) || t == ES && prev == EN) {
            a[i].t = prev
        }
        prev = t;
        i = j;
    }
    // W5-W7
    let mut after = false;
    i = end;
    while i < a.len() {
        if a[i].t == ET {
            if after {
                a[i].t = EN
            }
        } else {
            after = a[i].t == EN
        }
        i = a[i].prev as usize;
    }
    i = start;
    prev = sos;
    strong = sos;
    while i < a.len() {
        *w += 4;
        let mut t = a[i].t;
        if t == ET && prev == EN {
            t = EN
        }
        prev = t;
        if matches!(t, ES | ET | CS) {
            t = ON
        }
        if matches!(t, L | R) {
            strong = t
        }
        if t == EN && strong == L {
            t = L
        }
        a[i].t = t;
        i = a[i].next as usize;
    }
    let embedding = side(a[start].level);
    if pairs(s, a, start, w) {
        i = start;
        strong = sos;
        while i < a.len() {
            let close = a[i].pair as usize;
            if close < a.len() {
                let mut j = a[i].next as usize;
                let mut found = None;
                while j != close {
                    *w += 1;
                    if let Some(v) = a[j].t.strong() {
                        found = Some(v);
                        if v == embedding {
                            break;
                        }
                    }
                    j = a[j].next as usize;
                }
                if let Some(v) = found {
                    let result = if v == embedding { embedding } else { strong };
                    for k in [i, close] {
                        a[k].t = result;
                        let mut j = a[k].next as usize;
                        while j < a.len() && s[j].class == Nsm {
                            a[j].t = result;
                            j = a[j].next as usize;
                        }
                    }
                }
            }
            strong = a[i].t.strong().unwrap_or(strong);
            i = a[i].next as usize;
        }
    }
    // N1-N2 and implicit levels
    i = start;
    prev = sos;
    while i < a.len() {
        let mut j = i;
        while j < a.len() && a[j].t.strong().is_none() {
            j = a[j].next as usize;
        }
        let next = a.get(j).and_then(|x| x.t.strong()).unwrap_or(eos);
        while i != j {
            a[i].t = if prev == next { prev } else { embedding };
            i = a[i].next as usize;
        }
        if i < a.len() {
            prev = next;
            i = a[i].next as usize;
        }
    }
    i = start;
    while i < a.len() {
        *w += 3;
        let x = a[i];
        s[i].level = Some(
            x.level
                + match (embedding, x.t) {
                    (L, EN | AN) => 2,
                    (L, R) | (R, L | EN | AN) => 1,
                    _ => 0,
                },
        );
        i = x.next as usize;
    }
}
// Tentative pairs are never applied on BD16 overflow.
fn pairs(s: &[Scalar], a: &mut [Node], mut i: usize, w: &mut u64) -> bool {
    let mut stack = [(0, ' '); 63];
    let mut depth = 0;
    while i < a.len() {
        if a[i].t == ON
            && let Some((other, kind)) = bracket(s[i].ch)
        {
            if kind == BracketKind::Open {
                if depth == 63 {
                    return false;
                }
                stack[depth] = (i, other);
                depth += 1;
            } else {
                let canonical = |c| if c == '\u{232a}' { '\u{3009}' } else { c };
                for j in (0..depth).rev() {
                    *w += 1;
                    if canonical(stack[j].1) == canonical(s[i].ch) {
                        a[stack[j].0].pair = i as u32;
                        depth = j;
                        break;
                    }
                }
            }
        }
        i = a[i].next as usize;
    }
    true
}
