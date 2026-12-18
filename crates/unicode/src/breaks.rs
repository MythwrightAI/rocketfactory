//! UAX 29 and UAX 14. Compact the LB9 continuations before looking across boundaries.
use super::*;
pub(super) type Item = u32;
pub(super) fn resolve(s: &mut [Scalar], w: &mut u64) {
    let (mut prev, mut ri, mut emoji, mut indic) = ("", false, 0, 0);
    let mut items = Vec::with_capacity(s.len());
    let mut last = "";
    for (i, x) in s.iter_mut().enumerate() {
        let p = x.p;
        let g = p.grapheme();
        x.cluster = match (prev, g) {
            ("CR", "LF") => false,
            ("" | "Control" | "CR" | "LF", _) | (_, "Control" | "CR" | "LF") => true,
            ("L", "L" | "V" | "LV" | "LVT") | ("LV" | "V", "V" | "T") | ("LVT" | "T", "T") => false,
            (_, "Extend" | "ZWJ" | "SpacingMark") | ("Prepend", _) => false,
            _ => {
                !(indic == 2 && p.conjunct() == "Consonant"
                    || emoji == 2 && p.pictographic()
                    || ri && g == "Regional_Indicator")
            }
        };
        ri = g == "Regional_Indicator" && !ri;
        emoji = if p.pictographic() {
            1
        } else {
            match (emoji, g) {
                (1, "Extend") => 1,
                (1, "ZWJ") => 2,
                _ => 0,
            }
        };
        indic = match p.conjunct() {
            "Consonant" => 1,
            "Linker" if indic != 0 => 2,
            "Extend" => indic,
            _ => 0,
        };
        prev = g;
        let c = class(p);
        if c == "CM" && !matches!(last, "" | "BK" | "CR" | "LF" | "NL" | "SP" | "ZW") {
            continue;
        }
        items.push(i as u32);
        last = c;
    }
    let mut space = 0;
    let mut regional = false;
    let mut numeric = false;
    for i in 0..items.len() {
        let get = |i: usize| items.get(i).map(|&j| &s[j as usize]);
        let at = |i: usize| get(i).map_or("", |x| effective(x.p));
        let a = at(i);
        if a != "SP" {
            space = i
        }
        regional = a == "RI" && !regional;
        let before = numeric;
        numeric = a == "NU" || numeric && matches!(a, "SY" | "IS");
        let end = items.get(i + 1).map_or(s.len(), |&j| j as usize) - 1;
        let op = if a == "CR" && at(i + 1) == "LF" {
            None
        } else if hard(a) {
            Some(Break::Hard)
        } else if end + 1 == s.len() {
            Some(Break::End)
        } else if opportunity(Context { get: &get, i, space, regional, numeric, before, zwj: s[end].p.line() == "ZWJ" })
        {
            Some(Break::Allowed)
        } else {
            None
        };
        s[end].op = op;
        *w += 1;
    }
    *w += s.len() as u64;
}
fn class(p: Properties) -> &'static str {
    match p.line() {
        "AI" | "SG" | "XX" => "AL",
        "SA" => {
            if matches!(p.category(), "Mn" | "Mc") {
                "CM"
            } else {
                "AL"
            }
        }
        "CJ" => "NS",
        "ZWJ" => "CM",
        x => x,
    }
}
fn effective(p: Properties) -> &'static str {
    match class(p) {
        "CM" => "AL",
        x => x,
    }
}
fn hard(x: &str) -> bool {
    matches!(x, "BK" | "CR" | "LF" | "NL")
}
struct Context<'a> {
    get: &'a dyn Fn(usize) -> Option<&'a Scalar>,
    i: usize,
    space: usize,
    regional: bool,
    numeric: bool,
    before: bool,
    zwj: bool,
}
fn opportunity(ctx: Context<'_>) -> bool {
    let Context { get, i, space, regional, numeric, before, zwj } = ctx;
    let at = |j| get(j).map_or("", |x| effective(x.p));
    let east = |j| get(j).is_some_and(|x| matches!(x.p.width(), "F" | "W" | "H"));
    let cat = |j| get(j).map_or("", |x| x.p.category());
    let dotted = |j| get(j).is_some_and(|x| x.ch == '◌');
    let j = i.wrapping_sub(1);
    let (p, a, b, c, z) = (at(j), at(i), at(i + 1), at(i + 2), at(space));
    let alpha = |x: &str| matches!(x, "AL" | "HL");
    let prefix = |x: &str| matches!(x, "PR" | "PO");
    let hangul = |x: &str| matches!(x, "JL" | "JV" | "JT" | "H2" | "H3");
    let syllable = |k| matches!(at(k), "AK" | "AS") || dotted(k);
    // LB6-14
    if hard(b) || matches!(b, "SP" | "ZW") {
        return false;
    }
    if z == "ZW" {
        return true;
    }
    if zwj
        || a == "WJ"
        || b == "WJ"
        || a == "GL"
        || b == "GL" && !matches!(a, "SP" | "BA" | "HY" | "HH")
        || matches!(b, "CL" | "CP" | "EX" | "SY")
        || z == "OP"
    {
        return false;
    }
    // LB15-19
    let left = at(space.wrapping_sub(1));
    if z == "QU" && cat(space) == "Pi" && (hard(left) || matches!(left, "" | "OP" | "QU" | "GL" | "SP" | "ZW"))
        || b == "QU"
            && cat(i + 1) == "Pf"
            && (hard(c) || matches!(c, "" | "SP" | "GL" | "WJ" | "CL" | "QU" | "CP" | "EX" | "IS" | "SY" | "ZW"))
    {
        return false;
    }
    if a == "SP" && b == "IS" && c == "NU" {
        return true;
    }
    if b == "IS" || matches!(z, "CL" | "CP") && b == "NS" || z == "B2" && b == "B2" {
        return false;
    }
    if a == "SP" {
        return true;
    }
    if b == "QU" && (cat(i + 1) != "Pi" || !east(i) || !east(i + 2))
        || a == "QU" && (cat(i) != "Pf" || !east(j) || !east(i + 1))
    {
        return false;
    }
    // LB20-24
    if a == "CB" || b == "CB" {
        return true;
    }
    if matches!(a, "HY" | "HH") && alpha(b) && (hard(p) || matches!(p, "" | "SP" | "ZW" | "CB" | "GL"))
        || matches!(b, "BA" | "HH" | "HY" | "NS" | "IN")
        || a == "BB"
        || p == "HL" && matches!(a, "HY" | "HH") && b != "HL"
        || a == "SY" && b == "HL"
        || alpha(a) && b == "NU"
        || a == "NU" && alpha(b)
        || a == "PR" && matches!(b, "ID" | "EB" | "EM")
        || matches!(a, "ID" | "EB" | "EM") && b == "PO"
        || alpha(a) && prefix(b)
        || prefix(a) && alpha(b)
    {
        return false;
    }
    // LB25-30
    if (numeric || before && matches!(a, "CL" | "CP")) && prefix(b)
        || prefix(a) && (b == "NU" || b == "OP" && (c == "NU" || c == "IS" && at(i + 3) == "NU"))
        || (numeric || matches!(a, "HY" | "IS")) && b == "NU"
        || matches!((a, b), ("JL", "JL" | "JV" | "H2" | "H3") | ("JV" | "H2", "JV" | "JT") | ("JT" | "H3", "JT"))
        || hangul(a) && b == "PO"
        || a == "PR" && hangul(b)
        || alpha(a) && alpha(b)
        || a == "AP" && syllable(i + 1)
        || syllable(i) && matches!(b, "VF" | "VI")
        || syllable(j) && a == "VI" && (b == "AK" || dotted(i + 1))
        || syllable(i) && syllable(i + 1) && c == "VF"
        || a == "IS" && alpha(b)
        || (alpha(a) || a == "NU") && b == "OP" && !east(i + 1)
        || a == "CP" && !east(i) && (alpha(b) || b == "NU")
        || regional && b == "RI"
        || (a == "EB" || cat(i) == "Cn" && get(i).unwrap().p.pictographic()) && b == "EM"
    {
        return false;
    }
    true
}
fn neutral(sc: Script) -> bool {
    matches!(&sc, b"Zyyy" | b"Zinh" | b"Zzzz")
}
fn compatible(x: &Scalar, sc: Script) -> bool {
    let set = script_extensions(x.ch);
    x.p.script() != *b"Zzzz" && !neutral(sc) && (set == [x.p.script()] || set.contains(&sc))
}
pub(super) fn scripts(s: &mut [Scalar], w: &mut u64) {
    let mut next = *b"Zzzz";
    for x in s.iter_mut().rev() {
        if !neutral(x.script) {
            next = x.script
        } else if compatible(x, next) {
            x.script = next
        }
    }
    let mut prior = *b"Zzzz";
    let mut stack = [(' ', prior); 63];
    let (mut depth, mut enabled) = (0, true);
    for x in s {
        *w += 2;
        if !neutral(x.p.script()) {
            prior = x.script
        } else if compatible(x, prior) {
            x.script = prior
        }
        if enabled && let Some((mate, kind)) = bracket(x.ch) {
            if kind == BracketKind::Open {
                if depth == 63 {
                    enabled = false;
                    depth = 0
                } else {
                    stack[depth] = (mate, x.script);
                    depth += 1
                }
            } else {
                for j in (0..depth).rev() {
                    *w += 1;
                    if stack[j].0 == x.ch {
                        if compatible(x, stack[j].1) {
                            x.script = stack[j].1
                        }
                        depth = j;
                        break;
                    }
                }
            }
        }
    }
}
