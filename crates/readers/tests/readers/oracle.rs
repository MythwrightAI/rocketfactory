//! CSS read twice: by the reader, and by a tokeniser and parser of CSS Syntax written from the specification alone, by
//! a seat of the council (rocketfactory-68, round four), kept here as a seeded test (rocketfactory-100). Sheets and
//! styles made of random pieces are read by both. Where the oracle can tell whether the rectangle is red, the reader
//! says the same, or names what it leaves out: never a picture other than CSS's with nothing said.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_readers::svg::{SvgLimits, read};
use rocketfactory_vector::Item;

#[derive(Clone, Debug, PartialEq)]
enum T {
    Ws,
    Str,
    BadStr,
    Url,
    BadUrl,
    Ident(String),
    Func,
    At,
    Hash(String, bool),
    Num,
    P(char),
}

fn name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}
fn name_char(c: char) -> bool {
    name_start(c) || c.is_ascii_digit() || c == '-'
}
fn ws(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t')
}

struct Lex {
    s: Vec<char>,
    i: usize,
}
impl Lex {
    fn p(&self, k: usize) -> Option<char> {
        self.s.get(self.i + k).copied()
    }
    fn esc(&self, k: usize) -> bool {
        self.p(k) == Some('\\') && self.p(k + 1) != Some('\n')
    }
    fn starts_ident(&self, k: usize) -> bool {
        match self.p(k) {
            Some('-') => self.p(k + 1).is_some_and(|c| name_start(c) || c == '-') || self.esc(k + 1),
            Some('\\') => self.esc(k),
            Some(c) => name_start(c),
            None => false,
        }
    }
    fn escape(&mut self) -> char {
        // After the backslash.
        let mut hex = String::new();
        while hex.len() < 6 && self.p(0).is_some_and(|c| c.is_ascii_hexdigit()) {
            hex.push(self.p(0).unwrap());
            self.i += 1;
        }
        if hex.is_empty() {
            let c = self.p(0).unwrap_or('\u{fffd}');
            self.i += 1;
            return c;
        }
        if self.p(0).is_some_and(ws) {
            self.i += 1;
        }
        char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).filter(|c| *c != '\0').unwrap_or('\u{fffd}')
    }
    fn name(&mut self) -> String {
        let mut n = String::new();
        loop {
            match self.p(0) {
                Some(c) if name_char(c) => {
                    n.push(c);
                    self.i += 1;
                }
                Some('\\') if self.esc(0) => {
                    self.i += 1;
                    n.push(self.escape());
                }
                _ => return n,
            }
        }
    }
    fn bad_url(&mut self) -> T {
        loop {
            match self.p(0) {
                None => return T::BadUrl,
                Some(')') => {
                    self.i += 1;
                    return T::BadUrl;
                }
                Some('\\') if self.esc(0) => {
                    self.i += 1;
                    self.escape();
                }
                _ => self.i += 1,
            }
        }
    }
    fn url(&mut self) -> T {
        while self.p(0).is_some_and(ws) {
            self.i += 1;
        }
        loop {
            match self.p(0) {
                None => return T::Url,
                Some(')') => {
                    self.i += 1;
                    return T::Url;
                }
                Some(c) if ws(c) => {
                    while self.p(0).is_some_and(ws) {
                        self.i += 1;
                    }
                    return match self.p(0) {
                        None => T::Url,
                        Some(')') => {
                            self.i += 1;
                            T::Url
                        }
                        _ => self.bad_url(),
                    };
                }
                Some('"' | '\'' | '(') => return self.bad_url(),
                Some('\\') => {
                    if self.esc(0) {
                        self.i += 1;
                        self.escape();
                    } else {
                        return self.bad_url();
                    }
                }
                _ => self.i += 1,
            }
        }
    }
    fn next(&mut self) -> Option<T> {
        while self.p(0) == Some('/') && self.p(1) == Some('*') {
            self.i += 2;
            loop {
                match (self.p(0), self.p(1)) {
                    (None, _) => break,
                    (Some('*'), Some('/')) => {
                        self.i += 2;
                        break;
                    }
                    _ => self.i += 1,
                }
            }
        }
        let c = self.p(0)?;
        if ws(c) {
            while self.p(0).is_some_and(ws) {
                self.i += 1;
            }
            return Some(T::Ws);
        }
        if c == '"' || c == '\'' {
            self.i += 1;
            loop {
                match self.p(0) {
                    None => return Some(T::Str),
                    Some(q) if q == c => {
                        self.i += 1;
                        return Some(T::Str);
                    }
                    Some('\n') => return Some(T::BadStr),
                    Some('\\') => {
                        self.i += 1;
                        match self.p(0) {
                            None => {}
                            Some('\n') => self.i += 1,
                            _ => {
                                self.escape();
                            }
                        }
                    }
                    _ => self.i += 1,
                }
            }
        }
        if c == '#' && (self.p(1).is_some_and(name_char) || self.esc(1)) {
            self.i += 1;
            let id = self.starts_ident(0);
            return Some(T::Hash(self.name(), id));
        }
        let digit = |k: usize| self.p(k).is_some_and(|c| c.is_ascii_digit());
        if digit(0)
            || (c == '.' && digit(1))
            || (matches!(c, '+' | '-') && (digit(1) || (self.p(1) == Some('.') && digit(2))))
        {
            self.i += 1;
            while self.p(0).is_some_and(|c| c.is_ascii_digit())
                || (self.p(0) == Some('.') && self.p(1).is_some_and(|c| c.is_ascii_digit()))
            {
                self.i += 1;
            }
            if self.starts_ident(0) {
                self.name();
            }
            return Some(T::Num);
        }
        if c == '@' {
            self.i += 1;
            if self.starts_ident(0) {
                self.name();
                return Some(T::At);
            }
            return Some(T::P('@'));
        }
        if self.starts_ident(0) {
            let n = self.name();
            if self.p(0) == Some('(') {
                self.i += 1;
                if n.eq_ignore_ascii_case("url") {
                    let mut k = 0;
                    while self.p(k).is_some_and(ws) {
                        k += 1;
                    }
                    if matches!(self.p(k), Some('"' | '\'')) {
                        return Some(T::Func);
                    }
                    return Some(self.url());
                }
                return Some(T::Func);
            }
            return Some(T::Ident(n));
        }
        self.i += 1;
        Some(T::P(c))
    }
}
fn lex(s: &str) -> Vec<T> {
    let mut l = Lex { s: s.chars().collect(), i: 0 };
    std::iter::from_fn(|| l.next()).collect()
}

/// Past the component value at `i`.
fn component(t: &[T], i: usize) -> usize {
    let close = match &t[i] {
        T::P('(') | T::Func => ')',
        T::P('[') => ']',
        T::P('{') => '}',
        _ => return i + 1,
    };
    let mut i = i + 1;
    while i < t.len() {
        if t[i] == T::P(close) {
            return i + 1;
        }
        i = component(t, i);
    }
    i
}

/// Does the prelude match the rect (class c, id i), and its closeness; `None` where this oracle cannot tell.
fn matches(prelude: &[T]) -> Option<Option<(u8, u8, u8)>> {
    let (mut best, mut unsure) = (None, false);
    if prelude.iter().any(|t| matches!(t, T::P(';') | T::Str | T::BadStr | T::Url | T::BadUrl | T::Num | T::At)) {
        // A `;`, a string and so on outside brackets is never a selector; within them it may be.
        unsure = prelude.iter().any(|t| matches!(t, T::P('(' | '[') | T::Func));
        if !unsure {
            return Some(None);
        }
    }
    let mut at = 0;
    let mut lists = vec![Vec::new()];
    while at < prelude.len() {
        let end = component(prelude, at);
        if prelude[at] == T::P(',') {
            lists.push(Vec::new());
        } else {
            if end > at + 1 || matches!(prelude[at], T::P(':')) {
                unsure = true;
            }
            lists.last_mut().unwrap().extend(prelude[at..end].iter().cloned());
        }
        at = end;
    }
    for one in lists {
        let mut one = &one[..];
        while one.first() == Some(&T::Ws) {
            one = &one[1..];
        }
        while one.last() == Some(&T::Ws) {
            one = &one[..one.len() - 1];
        }
        if one.is_empty() {
            return Some(None);
        }
        if unsure {
            continue;
        }
        let compounds: Vec<&[T]> = one.split(|t| *t == T::Ws).collect();
        let (mut all, mut close) = (true, (0u8, 0u8, 0u8));
        for (n, compound) in compounds.iter().enumerate() {
            let last = n + 1 == compounds.len();
            let mut k = 0;
            match compound.first() {
                Some(T::Ident(name)) => {
                    k = 1;
                    close.2 += 1;
                    all &= name == if last { "rect" } else { "svg" };
                }
                Some(T::P('*')) => k = 1,
                _ => {}
            }
            while k < compound.len() {
                match (&compound[k], compound.get(k + 1)) {
                    (T::P('.'), Some(T::Ident(name))) => {
                        all &= last && name == "c";
                        close.1 += 1;
                        k += 2;
                    }
                    (T::Hash(name, true), _) => {
                        all &= last && name == "i";
                        close.0 += 1;
                        k += 1;
                    }
                    _ => return Some(None),
                }
            }
        }
        if compounds.len() > 2 {
            all = false;
        }
        if all {
            best = best.max(Some(close));
        }
    }
    if unsure { None } else { Some(best) }
}

type Key = (bool, bool, (u8, u8, u8), usize);

/// Declarations of `fill` in a block, the last to hold kept in `best`.
fn block(t: &[T], own: bool, close: (u8, u8, u8), order: &mut usize, best: &mut Option<(Key, bool)>) {
    let mut i = 0;
    while i < t.len() {
        match &t[i] {
            T::Ws | T::P(';') => i += 1,
            T::At => {
                while i < t.len() && t[i] != T::P(';') {
                    let block = t[i] == T::P('{');
                    i = component(t, i);
                    if block {
                        break;
                    }
                }
            }
            first => {
                let from = i;
                while i < t.len() && t[i] != T::P(';') {
                    i = component(t, i);
                }
                let T::Ident(name) = first else { continue };
                let mut rest: Vec<&T> = t[from + 1..i].iter().collect();
                while rest.first() == Some(&&T::Ws) {
                    rest.remove(0);
                }
                if rest.first() != Some(&&T::P(':')) || !name.eq_ignore_ascii_case("fill") {
                    continue;
                }
                rest.remove(0);
                let mut rest: Vec<&T> = rest.into_iter().filter(|t| **t != T::Ws).collect();
                let mut important = false;
                if let [.., T::P('!'), T::Ident(word)] = rest[..]
                    && word.eq_ignore_ascii_case("important")
                {
                    important = true;
                    rest.truncate(rest.len() - 2);
                }
                let red = match rest[..] {
                    [T::Hash(hex, _)]
                        if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) =>
                    {
                        hex.starts_with('f') && !hex.ends_with('f')
                    }
                    [T::Ident(word)] if word.eq_ignore_ascii_case("red") => true,
                    [T::Ident(word)] if ["blue", "none"].iter().any(|known| word.eq_ignore_ascii_case(known)) => false,
                    _ => continue,
                };
                *order += 1;
                let key = (important, own, close, *order);
                if best.is_none_or(|(held, _)| key > held) {
                    *best = Some((key, red));
                }
            }
        }
    }
}

/// Whether the rect is red, as CSS has it; `None` where this oracle cannot tell.
fn css(sheet: &str, style: &str) -> Option<bool> {
    let t = lex(sheet);
    let (mut i, mut order, mut best) = (0, 0, None);
    while i < t.len() {
        match &t[i] {
            T::Ws => i += 1,
            T::At => {
                while i < t.len() {
                    let (end, block) = (t[i] == T::P(';'), t[i] == T::P('{'));
                    i = component(&t, i);
                    if end || block {
                        break;
                    }
                }
            }
            _ => {
                let from = i;
                while i < t.len() && t[i] != T::P('{') {
                    i = component(&t, i);
                }
                if i == t.len() {
                    break;
                }
                let (open, end) = (i, component(&t, i));
                let closed = end > open + 1 && t[end - 1] == T::P('}');
                let inner = &t[open + 1..if closed { end - 1 } else { end }];
                i = end;
                if let Some(close) = matches(&t[from..open])? {
                    block(inner, false, close, &mut order, &mut best);
                }
            }
        }
    }
    block(&lex(style), true, (0, 0, 0), &mut order, &mut best);
    Some(best.is_some_and(|(_, red)| red))
}

/// The rectangle red or not as the reader draws it, and what it names that changes the picture.
fn ours(sheet: &str, style: &str) -> (bool, Vec<String>) {
    let style = style.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('\n', "&#10;");
    let text = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><style><![CDATA[{sheet}]]></style>\
         <rect id='i' class='c' width='9' height='9' style=\"{style}\"/></svg>"
    );
    let svg =
        read(text.as_bytes(), WorkingSpace::LinearSrgb, &SvgLimits::DEFAULT).unwrap_or_else(|e| panic!("{e}: {text}"));
    let red = svg.drawing.items.iter().any(|item| {
        matches!(item, Item::Shape(shape) if shape.fill.is_some_and(|fill| fill.colour.r > 0.5 && fill.colour.b < 0.5))
    });
    (red, svg.left_out.iter().filter(|left| left.drawn).map(|left| left.what.clone()).collect())
}

/// What the random sheets and styles are made of: CSS's marks, words that open, close or name, and spaces CSS does not
/// have.
const PIECES: &[&str] = &[
    "\"",
    "'",
    "\\",
    "\n",
    "/*",
    "*/",
    "/",
    "*",
    "url(",
    "url( ",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    ";",
    ":",
    ",",
    " ",
    "@",
    "@font-face",
    "@charset ",
    "@media x",
    "rect",
    "fill",
    "#f00",
    "#00f",
    "red",
    "a",
    "-",
    "--a:",
    "1",
    ".",
    ".c",
    "#i",
    "!",
    "!important",
    "fill:#f00",
    "fill:#f00;",
    "rect{fill:#f00}",
    ".c{fill:#00f}",
    "font-family:",
    "x{",
    "g ",
    "rect{",
    "FILL:red",
    "fill:blue",
    "<!--",
    "\u{e9}",
    "\u{a0}",
    "\u{2003}",
];

/// Cases a run reads, natively and in WebAssembly alike.
const CASES: u64 = 6_000;

#[test]
fn the_reader_draws_as_css_or_names_what_it_leaves_out_on_seeded_sheets_and_styles() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let (mut sure, mut red, mut wrong) = (0u64, 0u64, Vec::new());
    for round in 0..CASES {
        let mut text = String::new();
        for _ in 0..1 + random(9) {
            text.push_str(PIECES[random(PIECES.len())]);
        }
        let (sheet, style) = match round % 4 {
            0 => (format!("{text} rect{{fill:#f00}}"), String::new()),
            1 => (format!("rect{{{text};fill:#f00}}"), String::new()),
            2 => (text, String::new()),
            _ => (String::new(), format!("{text};fill:#f00")),
        };
        if sheet.contains("]]>") {
            continue;
        }
        let Some(css) = css(&sheet, &style) else { continue };
        sure += 1;
        red += u64::from(css);
        let (ours, said) = ours(&sheet, &style);
        if said.is_empty() && ours != css {
            wrong.push(format!("{sheet:?} | {style:?}: CSS red {css}, ours {ours}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} drawn other than CSS draws them, with nothing named:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    // The oracle tells most cases, red and not.
    assert!(sure >= CASES * 9 / 10 && red > sure / 10 && red < sure * 9 / 10, "{sure} told of {CASES}, {red} red");
}

/// The council's own cases, each drawn as CSS draws it or named.
#[test]
fn the_councils_cases_are_drawn_as_css_draws_them_or_named() {
    for (sheet, style) in [
        ("rect{fill:\u{a0}#f00}", ""),
        ("\u{a0}rect{fill:#f00}", ""),
        (".c\u{a0}{fill:#f00}", ""),
        ("", "fill:\u{a0}red"),
        ("", "fill:red\u{2003}"),
        ("", "a{b:c}fill:#f00"),
        ("", "@x{a:b}fill:#f00"),
        ("", "@x{a:b}fill:#f00;"),
        ("rect{a{b:c}fill:#f00}", ""),
        ("rect{fill:#f00};", ""),
        ("rect{).c@url([);fill:#f00}", ""),
        ("", ";!<!--@url(::x{);fill:#f00"),
        ("rect{@url(.c/*)@charset ;fill:#f00}", ""),
        ("", "@font-face@rect{fill:#f00}fill:blue!important;fill:#f00"),
        // The council on 334ac4a: a `\` before a line's end escapes nothing, so `url(` after it is an address (A); a
        // comment after an escape's hexadecimal digits parts what follows from it, both ways (B).
        ("rect{font-family:\\\nurl(/*);fill:#f00;b:*/)}", ""),
        ("rect{font-family:\\75/**/rl(x';)');fill:#f00}", ""),
        ("rect{font-family:\\55/**/url(/*);fill:#f00;b:*/)}", ""),
        // The same in a `style` attribute, which is read apart from a sheet.
        ("", "font-family:\\\nurl(/*);fill:#f00;b:*/)"),
        ("", "font-family:\\75/**/rl(x';)');fill:#f00"),
        ("", "font-family:\\55/**/url(/*);fill:#f00;b:*/)"),
    ] {
        let css = css(sheet, style).expect("the oracle tells each");
        let (ours, said) = ours(sheet, style);
        assert!(ours == css || !said.is_empty(), "{sheet:?} | {style:?}: CSS red {css}, ours {ours}, nothing named");
    }
}
