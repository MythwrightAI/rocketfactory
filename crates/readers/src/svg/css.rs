//! CSS as a style sheet or a `style` attribute holds it, read by one scanner. It knows what CSS's tokens keep apart:
//! strings and their escapes, a string ended by a line's end, comments, an address written without quotes (`url(…)`) and
//! brackets matched by their kind. Every reading of CSS here steps through it, and a sheet is gone over once: each comment
//! becomes a space, as CSS's tokens part words at one, while its rules are parted and handed on.

/// CSS's whitespace: space, tab, line feed, carriage return and form feed. XML's is the same less the form feed, which
/// XML never holds, so attributes are trimmed by it too. Any other space, U+00A0 among them, is part of a name or a value.
pub(super) const SPACES: [char; 5] = [' ', '\t', '\n', '\r', '\u{c}'];

/// `text` without CSS's whitespace at either end: the one trim of the SVG reader, never one that knows Unicode's spaces.
pub(super) fn trim(text: &str) -> &str {
    text.trim_matches(SPACES)
}

/// `text` without CSS's whitespace at its end.
pub(super) fn trim_end(text: &str) -> &str {
    text.trim_end_matches(SPACES)
}

/// What the scanner stands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum In {
    Text,
    Quoted(u8),
    Address,
    Comment,
}

/// The most brackets followed within one another. One more is counted, but its kind not kept, and the text is not whole.
const MOST_OPEN: usize = 32;

/// The scanner: where it stands, and the brackets open about it, innermost last, each by what closes it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scan {
    within: In,
    escaped: bool,
    open: [u8; MOST_OPEN],
    depth: usize,
    past: usize,
    broken: bool,
    /// Where the name being gone over in plain text begins, with its escapes, if one is.
    name: Option<usize>,
    /// The hexadecimal digits of an escape read so far, up to six; the one space after them is the escape's too.
    hex: u8,
}

/// What a step went over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Went {
    /// A byte of the text, kept.
    Kept,
    /// The opening of a comment, read as a space.
    Comment,
    /// A comment's inside or its end, dropped.
    Dropped,
}

impl Scan {
    pub(super) const fn new() -> Self {
        Self {
            within: In::Text,
            escaped: false,
            open: [0; MOST_OPEN],
            depth: 0,
            past: 0,
            broken: false,
            name: None,
            hex: 0,
        }
    }

    /// How many brackets are open about the next byte.
    pub(super) const fn depth(&self) -> usize {
        self.depth + self.past
    }

    /// Whether the next byte stands in plain text: in no string, address, comment or escape.
    pub(super) fn plain(&self) -> bool {
        self.within == In::Text && !self.escaped
    }

    /// Whether the next byte follows an escape's hexadecimal digits, whose one space after them is the escape's own.
    pub(super) const fn after_hex(&self) -> bool {
        self.hex > 0
    }

    /// Whether all gone over was whole: nothing left open, no string ended at a line's end, no brackets past the most.
    pub(super) fn whole(&self) -> bool {
        self.plain() && self.depth() == 0 && !self.broken
    }

    /// Steps over what begins at byte `at` of `text`: a byte, or the two marks that open or close a comment.
    pub(super) fn step(&mut self, text: &[u8], at: usize) -> (usize, Went) {
        let b = text[at];
        let two = text.get(at + 1).copied();
        if self.escaped {
            self.escaped = false;
            if self.within == In::Text && b.is_ascii_hexdigit() {
                self.hex = 1;
            }
            // A `\` before a line's end escapes nothing, as CSS has it: the name it began ends there.
            if self.within == In::Text && matches!(b, b'\n' | b'\r' | 0x0c) {
                self.name = None;
            }
            return (1, Went::Kept);
        }
        if self.hex > 0 {
            // An escape's digits, and the one space that ends them, are of the name.
            if b.is_ascii_hexdigit() && self.hex < 6 {
                self.hex += 1;
                return (1, Went::Kept);
            }
            self.hex = 0;
            if SPACES.contains(&char::from(b)) {
                return (1, Went::Kept);
            }
        }
        if self.within != In::Text || !(is_name(b) || b == b'\\') {
            if b != b'(' {
                self.name = None;
            }
        } else if self.name.is_none() {
            self.name = Some(at);
        }
        match self.within {
            In::Comment => {
                if b == b'*' && two == Some(b'/') {
                    self.within = In::Text;
                    return (2, Went::Dropped);
                }
                return (1, Went::Dropped);
            }
            In::Quoted(quote) => match b {
                b'\\' => self.escaped = true,
                // A string a line ends is no string, as CSS has it.
                b'\n' | b'\r' | 0x0c => {
                    self.within = In::Text;
                    self.broken = true;
                }
                _ if b == quote => self.within = In::Text,
                _ => {}
            },
            In::Address => match b {
                b'\\' => self.escaped = true,
                b')' => self.within = In::Text,
                _ => {}
            },
            In::Text => match b {
                b'\\' => self.escaped = true,
                b'/' if two == Some(b'*') => {
                    self.within = In::Comment;
                    return (2, Went::Comment);
                }
                b'"' | b'\'' => self.within = In::Quoted(b),
                b'(' if self.name.take().is_some_and(|from| address(text, from, at)) => self.within = In::Address,
                b'(' => {
                    self.name = None;
                    self.push(b')');
                }
                b'[' => self.push(b']'),
                b'{' => self.push(b'}'),
                b')' | b']' | b'}' => self.close(b),
                _ => {}
            },
        }
        (1, Went::Kept)
    }

    fn push(&mut self, closer: u8) {
        if self.past == 0 && self.depth < MOST_OPEN {
            self.open[self.depth] = closer;
            self.depth += 1;
        } else {
            self.past += 1;
            self.broken = true;
        }
    }

    /// A closing bracket: it closes the innermost open where it is of its kind, and is a byte as any other where not.
    fn close(&mut self, closer: u8) {
        if self.past > 0 {
            self.past -= 1;
        } else if self.depth > 0 && self.open[self.depth - 1] == closer {
            self.depth -= 1;
        }
    }
}

/// What a comment is written as: one space, as CSS's tokens part words at one; or two after an escape's hexadecimal
/// digits, which would take one space as their own and join the words the comment parted.
const fn space(after_hex: bool) -> &'static str {
    if after_hex { "  " } else { " " }
}

/// Whether `b` is of a name in CSS: a letter, a digit, `-`, `_`, or any byte of a character past ASCII.
const fn is_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_') || b >= 0x80
}

/// Whether the `(` at `at` opens an address written without quotes, as CSS's tokens have it: the name before it, from
/// `from`, is `url` in any capitals once its escapes are read, and is a name of its own, not an at-rule's (`@url`), a
/// hash's (`#url`) or more of a name or a number; and no quote follows it but spaces.
fn address(text: &[u8], from: usize, at: usize) -> bool {
    if from > 0 && matches!(text[from - 1], b'@' | b'#') {
        return false;
    }
    let (mut read, mut n, mut i) = ([0u8; 3], 0, from);
    while i < at {
        let mut c = u32::from(text[i]);
        i += 1;
        if c == u32::from(b'\\') {
            let Some(&first) = text.get(i).filter(|_| i < at) else { return false };
            if first.is_ascii_hexdigit() {
                c = 0;
                let mut digits = 0;
                while digits < 6 && i < at && text[i].is_ascii_hexdigit() {
                    c = c * 16 + char::from(text[i]).to_digit(16).unwrap_or(0);
                    (i, digits) = (i + 1, digits + 1);
                }
                if i < at && SPACES.contains(&char::from(text[i])) {
                    i += 1;
                }
            } else {
                c = u32::from(first);
                i += 1;
            }
        }
        if n == read.len() || c >= 0x80 {
            return false;
        }
        read[n] = (c as u8).to_ascii_lowercase();
        n += 1;
    }
    if &read[..n] != b"url" {
        return false;
    }
    let after = text[at + 1..].iter().find(|b| !SPACES.contains(&char::from(**b)));
    !matches!(after, Some(b'"' | b'\''))
}

/// Where in `text` (without comments) the first of `stops` stands in plain text outside every bracket, if anywhere.
pub(super) fn find(text: &str, stops: &[u8]) -> Option<usize> {
    let (bytes, mut scan, mut at) = (text.as_bytes(), Scan::new(), 0);
    while at < bytes.len() {
        if scan.plain() && scan.depth() == 0 && stops.contains(&bytes[at]) {
            return Some(at);
        }
        at += scan.step(bytes, at).0;
    }
    None
}

/// `text` without its comments, each a space, put after what `out` holds; whether it was whole, how many declarations it
/// parts into (one more than the `;` outside every bracket), and whether it holds a block outside every bracket, a rule
/// within a list of declarations, which CSS reads and passes over, and then reads on.
pub(super) fn uncomment(text: &str, out: &mut String) -> (bool, u32, bool) {
    let (bytes, mut scan, mut at, mut run, mut parts, mut block) = (text.as_bytes(), Scan::new(), 0, 0, 1u32, false);
    while at < bytes.len() {
        if scan.plain() && scan.depth() == 0 && bytes[at] == b';' {
            parts = parts.saturating_add(1);
        }
        block |= scan.plain() && scan.depth() == 0 && bytes[at] == b'{';
        let hex = scan.after_hex();
        let (took, went) = scan.step(bytes, at);
        match went {
            Went::Kept => {}
            Went::Comment => {
                out.push_str(&text[run..at]);
                out.push_str(space(hex));
            }
            Went::Dropped => run = at + took,
        }
        at += took;
    }
    if scan.plain() || scan.within != In::Comment {
        out.push_str(&text[run.min(text.len())..]);
    }
    (scan.whole(), parts, block)
}

/// A piece of a sheet, by its places in the text without comments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Piece {
    /// A rule: its selectors, its block, how many declarations the block parts into, and whether a block is nested in it.
    Rule { prelude: (usize, usize), block: (usize, usize), declarations: u32, nested: bool },
    /// A rule that begins with `@`, from its `@` to its end.
    At { from: usize, to: usize },
}

/// Parts the sheet `sheet` into its rules in one pass: its text without comments (each a space) is put after what `out`
/// holds, and each rule is handed to `each` with its places in `out` as it ends. Says whether the sheet was whole:
/// nothing left open at its end, and no text left over that made no rule.
pub(super) fn part<E>(
    sheet: &str,
    out: &mut String,
    mut each: impl FnMut(&str, Piece) -> Result<(), E>,
) -> Result<bool, E> {
    let bytes = sheet.as_bytes();
    let (mut scan, mut at, mut run) = (Scan::new(), 0, 0);
    // Where the rule being read begins, and its `{`; its `;` and whether a block is nested in it.
    let (mut start, mut brace): (Option<usize>, Option<usize>) = (None, None);
    let (mut semis, mut nested) = (0u32, false);
    // The place in `out` of byte `at` of the sheet, while it is kept.
    let place = |out: &String, run: usize, at: usize| out.len() + (at - run);
    while at < bytes.len() {
        let (plain, depth, b) = (scan.plain(), scan.depth(), bytes[at]);
        let here = place(out, run, at);
        let hex = scan.after_hex();
        let (took, went) = scan.step(bytes, at);
        match went {
            Went::Kept => {}
            Went::Comment => {
                out.push_str(&sheet[run..at]);
                out.push_str(space(hex));
            }
            Went::Dropped => run = at + took,
        }
        at += took;
        if went != Went::Kept || !plain {
            continue;
        }
        let at_rule = start.is_some_and(|start| out_byte(out, sheet, run, start) == Some(b'@'));
        match (depth, b) {
            (0, b) if start.is_none() && !b.is_ascii_whitespace() => {
                start = Some(here);
                if b == b'{' {
                    brace = Some(here);
                }
            }
            (0, b'{') => brace = Some(here),
            (0, b';') if at_rule && brace.is_none() => {
                out.push_str(&sheet[run..at]);
                run = at;
                each(out, Piece::At { from: start.unwrap_or(here), to: here + 1 })?;
                start = None;
            }
            (1, b';') if brace.is_some() => semis = semis.saturating_add(1),
            (1, b'{') if brace.is_some() => nested = true,
            (1, b'}') if scan.depth() == 0 => {
                out.push_str(&sheet[run..at]);
                run = at;
                let (from, open) = (start.unwrap_or(here), brace.unwrap_or(here));
                let piece = if at_rule {
                    Piece::At { from, to: here + 1 }
                } else {
                    Piece::Rule { prelude: (from, open), block: (open + 1, here), declarations: semis + 1, nested }
                };
                each(out, piece)?;
                (start, brace, semis, nested) = (None, None, 0, false);
            }
            _ => {}
        }
    }
    if scan.within != In::Comment {
        out.push_str(&sheet[run.min(sheet.len())..]);
    }
    let end = out.len();
    // A block left open ends with its sheet, as CSS has it; and so does all else, which is not whole. Only `;` left over
    // after the last rule makes a rule of nothing that CSS drops, and changes nothing.
    let stray = start.is_some_and(|from| {
        brace.is_none() && out[from..].bytes().all(|b| b == b';' || SPACES.contains(&char::from(b)))
    });
    let whole = scan.whole() && (start.is_none() || stray);
    if let (Some(from), Some(open)) = (start, brace) {
        let at_rule = out.as_bytes().get(from) == Some(&b'@');
        let piece = if at_rule {
            Piece::At { from, to: end }
        } else {
            Piece::Rule { prelude: (from, open), block: (open + 1, end), declarations: semis + 1, nested }
        };
        each(out, piece)?;
    }
    Ok(whole)
}

/// The byte at place `place` of the text without comments, whether it is in `out` yet or still in the run being kept.
fn out_byte(out: &str, sheet: &str, run: usize, place: usize) -> Option<u8> {
    out.as_bytes().get(place).copied().or_else(|| sheet.as_bytes().get(run + (place - out.len())).copied())
}

/// Whether `word` is a name CSS allows: no digit first, nor a hyphen and a digit, and no mark but `-` and `_`.
pub(super) fn ident(word: &str) -> bool {
    let first = |c: char| c.is_ascii_alphabetic() || c == '_' || !c.is_ascii();
    let mut chars = word.chars();
    let begun = match chars.next() {
        Some('-') => chars.next().is_some_and(|c| first(c) || c == '-'),
        Some(c) => first(c),
        None => false,
    };
    begun && chars.all(|c| first(c) || c.is_ascii_digit() || c == '-')
}

/// Each `name: value` of a block of declarations (without comments), its name as written, and whether it was said to be
/// `!important`. A part with no colon, or whose name is not one name CSS allows, is no declaration, and is passed over as
/// CSS passes it over; so is a rule nested in the block. A `;` in a string, an address or brackets parts nothing. A name
/// written with an escape is handed on as it is, to be named as a property not read.
pub(super) fn declarations(block: &str) -> impl Iterator<Item = (&str, &str, bool)> {
    // Most blocks hold no string, bracket or escape, and are parted where each `;` is, found as a byte is found.
    let plain = !['"', '\'', '(', '[', '{', '\\'].iter().any(|&mark| block.contains(mark));
    let mut rest = Some(block);
    std::iter::from_fn(move || {
        let text = rest?;
        let end = if plain { text.find(';') } else { find(text, b";") };
        rest = end.map(|end| &text[end + 1..]);
        Some(&text[..end.unwrap_or(text.len())])
    })
    .filter_map(move |one| {
        let (name, value) = one.split_once(':')?;
        let name = trim(name);
        if !(ident(name) || name.contains('\\')) || (!plain && find(one, b"{").is_some()) {
            return None;
        }
        let value = trim(value);
        let (value, important) = match value.strip_suffix("important").map(trim_end) {
            Some(rest) if rest.ends_with('!') => (trim_end(&rest[..rest.len() - 1]), true),
            _ => (value, false),
        };
        Some((name, value, important))
    })
}
