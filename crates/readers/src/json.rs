//! JSON read as it is asked for: no tree is made of it, so a file costs what is kept of it and no more. What is kept is
//! charged before it is, against a most of its own: a thing of a few letters may take a hundred bytes to hold.
//!
//! Whoever reads says what comes next, and anything else is refused with its line: a key not known, one said twice, a
//! number that is not what it should be. Nothing is passed over, so there is no walk into what nothing asked for, and how
//! deep it goes is how deep its reader does. The whole is known to be UTF-8 before the first of it is read.

use std::collections::BTreeSet;

use crate::ReadError;
use crate::kept::Kept;

/// What a node of a sorted map holds beside its entries: twelve edges, its parent, its counts, and some to spare.
const NODE: usize = 16 * size_of::<usize>() + 64;

/// The most there may be of what a file says.
pub(crate) struct Most {
    /// Bytes of a text, its escapes undone.
    pub(crate) text: usize,
    /// Keys of an object, whose names may be the file's own.
    pub(crate) names: usize,
    /// Bytes of all that is kept of it.
    pub(crate) kept: u64,
}

/// A place in a file of JSON.
pub(crate) struct Json<'a> {
    text: &'a str,
    at: usize,
    format: &'static str,
    most: Most,
    /// What was kept until here.
    kept: Kept,
}

impl<'a> Json<'a> {
    pub(crate) fn new(bytes: &'a [u8], format: &'static str, most: Most) -> Result<Self, ReadError> {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| ReadError::Corrupt { format, what: "there are bytes that are no UTF-8" })?;
        Ok(Self { text, at: 0, format, kept: Kept::new(most.kept, "bytes of what it says"), most })
    }

    /// Charges a block about to be kept, of a thing and `more` bytes beside it ([`Kept::keeps`]).
    pub(crate) fn keeps<T>(&mut self, more: usize) -> Result<(), ReadError> {
        self.kept.keeps::<T>(more)
    }

    /// Charges a block of `bytes` about to be kept, and what the allocator may round it up to: every block kept is
    /// charged through this, so none is charged without it.
    pub(crate) fn block(&mut self, bytes: usize) -> Result<(), ReadError> {
        self.kept.block(bytes)
    }

    /// The bytes charged so far.
    pub(crate) const fn kept(&self) -> u64 {
        self.kept.kept()
    }

    /// Charges `bytes` about to be kept.
    pub(crate) fn charge(&mut self, bytes: usize) -> Result<(), ReadError> {
        self.kept.charge(bytes)
    }

    /// Charges what a sorted map of `K` to `V` holding `len` entries needs before one more is put in it: a node of its
    /// tree at the first entry and at every fifth after, since no node but the first holds fewer than five. The size of
    /// a node is the standard library's own and not published, so it is estimated high: room for eleven entries, twelve
    /// edges, and as much again as a pointer and its counts take.
    pub(crate) fn node<K, V>(&mut self, len: usize) -> Result<(), ReadError> {
        if len.is_multiple_of(5) { self.block(NODE + 11 * (size_of::<K>() + size_of::<V>())) } else { Ok(()) }
    }

    /// Charges a name of `len` bytes, kept behind a shared pointer: a block of its counts beside its bytes.
    pub(crate) fn name(&mut self, len: usize) -> Result<(), ReadError> {
        self.kept.name(len)
    }

    /// The refusal of what is here, as the end of a sentence.
    pub(crate) fn wrong<T>(&self, what: &'static str) -> Result<T, ReadError> {
        if self.at >= self.text.len() {
            return Err(ReadError::Truncated { format: self.format, what: "text" });
        }
        let line = self.text.as_bytes()[..self.at].iter().filter(|&&b| b == b'\n').count() as u64 + 1;
        Err(ReadError::Text { format: self.format, line, what })
    }

    /// The next byte that is no space.
    fn next(&mut self) -> Option<u8> {
        let rest = &self.text.as_bytes()[self.at..];
        let spaces = rest.iter().take_while(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t')).count();
        self.at += spaces;
        rest.get(spaces).copied()
    }

    fn take(&mut self, byte: u8, what: &'static str) -> Result<(), ReadError> {
        if self.next() != Some(byte) {
            return self.wrong(what);
        }
        self.at += 1;
        Ok(())
    }

    /// Whether another follows in a list that ends with `end`, the commas between them taken.
    fn more(&mut self, first: bool, end: u8) -> Result<bool, ReadError> {
        match self.next() {
            Some(b) if b == end => {
                self.at += 1;
                Ok(false)
            }
            Some(b',') if !first => {
                self.at += 1;
                // A comma is between two things, and never before an end.
                if self.next() == Some(end) { self.wrong("a comma has nothing after it") } else { Ok(true) }
            }
            Some(_) if first => Ok(true),
            _ => self.wrong("a comma or an end is missing"),
        }
    }

    /// An object, each of its keys given to `each` to read the value of, or to refuse the key with [`Json::unknown`].
    pub(crate) fn object(
        &mut self,
        mut each: impl FnMut(&mut Self, &str) -> Result<(), ReadError>,
    ) -> Result<(), ReadError> {
        self.take(b'{', "an object should begin")?;
        let mut seen: BTreeSet<String> = BTreeSet::new();
        while self.more(seen.is_empty(), b'}')? {
            if seen.len() == self.most.names {
                return self.wrong("an object has too many keys");
            }
            let key = self.string()?;
            if seen.contains(&key) {
                return self.wrong("a key is said twice");
            }
            self.take(b':', "a key has no value")?;
            each(self, &key)?;
            seen.insert(key);
        }
        Ok(())
    }

    /// A list of at most `most` things, `each` reading one of them at a time.
    pub(crate) fn list<T>(
        &mut self,
        most: usize,
        mut each: impl FnMut(&mut Self) -> Result<T, ReadError>,
    ) -> Result<Vec<T>, ReadError> {
        self.take(b'[', "a list should begin")?;
        let mut all = Vec::new();
        while self.more(all.is_empty(), b']')? {
            if all.len() == most {
                return self.wrong("there are more things in a list than there may be");
            }
            // The room a list grows into is charged as it is taken, the whole of each new room, so what was let go of on
            // the way is counted too.
            if all.len() == all.capacity() {
                let room = (2 * all.capacity()).max(4).min(most);
                self.block(room.saturating_mul(size_of::<T>()))?;
                all.try_reserve_exact(room - all.len())?;
            }
            all.push(each(self)?);
        }
        Ok(all)
    }

    pub(crate) fn unknown<T>(&self) -> Result<T, ReadError> {
        self.wrong("there is a key that nothing here knows")
    }

    /// Whether a list begins here, where one thing or a list of them may be.
    pub(crate) fn begins_list(&mut self) -> bool {
        self.next() == Some(b'[')
    }

    pub(crate) fn string(&mut self) -> Result<String, ReadError> {
        self.take(b'"', "a text should begin")?;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let plain = rest.bytes().take_while(|&b| b != b'"' && b != b'\\' && b >= b' ').count();
            if out.len() + plain > self.most.text {
                return self.wrong("a text is too long");
            }
            out.try_reserve(plain)?;
            out.push_str(&rest[..plain]);
            self.at += plain;
            match self.text.as_bytes().get(self.at) {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    let ch = self.escaped()?;
                    out.try_reserve(ch.len_utf8())?;
                    out.push(ch);
                }
                _ => return self.wrong("a text has a character that must be escaped"),
            }
        }
    }

    fn escaped(&mut self) -> Result<char, ReadError> {
        let wrong = "a text has an escape that is none";
        let Some(&kind) = self.text.as_bytes().get(self.at + 1) else {
            self.at = self.text.len();
            return self.wrong(wrong);
        };
        let plain = match kind {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let first = self.unit(self.at)?;
                // A character past the first plane is two, and either half by itself is no character.
                let code = if (0xd800..0xdc00).contains(&first) {
                    let second = self.unit(self.at + 6)?;
                    if !(0xdc00..0xe000).contains(&second) {
                        return self.wrong(wrong);
                    }
                    self.at += 6;
                    0x1_0000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                } else {
                    first
                };
                let Some(c) = char::from_u32(code) else { return self.wrong(wrong) };
                self.at += 6;
                return Ok(c);
            }
            _ => return self.wrong(wrong),
        };
        self.at += 2;
        Ok(plain)
    }

    /// The four digits of `\uXXXX` at a place.
    fn unit(&self, at: usize) -> Result<u32, ReadError> {
        let digits = self.text.as_bytes().get(at..at + 6).filter(|it| it[..2] == *b"\\u");
        let digits = digits.map(|it| &it[2..]).filter(|it| it.iter().all(u8::is_ascii_hexdigit));
        let Some(digits) = digits else { return self.wrong("a text has an escape that is none") };
        Ok(digits.iter().fold(0, |code, &b| code * 16 + (b as char).to_digit(16).unwrap_or(0)))
    }

    /// The letters, digits and signs of a number or a word that are next.
    fn word(&mut self) -> &'a str {
        self.next();
        let rest = &self.text[self.at..];
        let word = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'+' | b'.')).count();
        &rest[..word]
    }

    pub(crate) fn flag(&mut self) -> Result<bool, ReadError> {
        let on = match self.word() {
            "true" => true,
            "false" => false,
            _ => return self.wrong("a true or a false should be"),
        };
        self.at += if on { 4 } else { 5 };
        Ok(on)
    }

    /// A whole number, as JSON writes one, that 64 bits hold.
    pub(crate) fn whole(&mut self) -> Result<i64, ReadError> {
        let word = self.word();
        let value = if is_whole(word) { word.parse().ok() } else { None };
        let Some(value) = value else { return self.wrong("a whole number should be, or there is one past 64 bits") };
        self.at += word.len();
        Ok(value)
    }

    /// The text of a number, with a part or without, as JSON writes one. A number is read as narrow as it is kept, so it
    /// is rounded once.
    fn digits(&mut self) -> Result<&'a str, ReadError> {
        let word = self.word();
        let (number, power) = word.split_once(['e', 'E']).map_or((word, None), |(n, power)| (n, Some(power)));
        let (whole, part) = number.split_once('.').map_or((number, None), |(whole, part)| (whole, Some(part)));
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let signed = |text: &str| digits(text.strip_prefix(['-', '+']).unwrap_or(text));
        if !is_whole(whole) || !part.is_none_or(digits) || !power.is_none_or(signed) {
            return self.wrong("a number should be");
        }
        self.at += word.len();
        Ok(word)
    }

    pub(crate) fn number(&mut self) -> Result<f64, ReadError> {
        // What is too large for it comes out without an end, and is refused where it is used.
        self.digits().map(|it| it.parse().unwrap_or(f64::INFINITY))
    }

    pub(crate) fn narrow(&mut self) -> Result<f32, ReadError> {
        self.digits().map(|it| it.parse().unwrap_or(f32::INFINITY))
    }

    /// Whether a null is here, taken where it is.
    pub(crate) fn null(&mut self) -> bool {
        let null = self.word() == "null";
        if null {
            self.at += 4;
        }
        null
    }

    /// Passes over a value nothing here reads, however deep, keeping nothing of it but which brackets are open, each
    /// charged as it is. What it costs is its bytes. It is held to JSON's form, as the rest is: every bracket closed by
    /// its own, every text and number whole.
    pub(crate) fn skip(&mut self) -> Result<(), ReadError> {
        let mut open: Vec<u8> = Vec::new();
        // Whether a value has just ended, after which only a comma, a colon or an end may come.
        let mut ended = false;
        loop {
            let Some(byte) = self.next() else { return self.wrong("a value should be") };
            match byte {
                b'{' | b'[' if !ended => {
                    self.keeps::<u8>(0)?;
                    open.try_reserve(1)?;
                    open.push(if byte == b'{' { b'}' } else { b']' });
                    self.at += 1;
                    continue;
                }
                b'}' | b']' if open.last() == Some(&byte) => {
                    open.pop();
                    self.at += 1;
                    ended = true;
                }
                b',' | b':' if ended && !open.is_empty() => {
                    self.at += 1;
                    ended = false;
                    continue;
                }
                b'"' if !ended => {
                    self.pass_text()?;
                    ended = true;
                }
                _ if !ended => {
                    let word = self.word();
                    if !matches!(word, "true" | "false" | "null") {
                        self.digits()?;
                    } else {
                        self.at += word.len();
                    }
                    ended = true;
                }
                _ => return self.wrong("a comma or an end is missing"),
            }
            if open.is_empty() {
                return Ok(());
            }
        }
    }

    /// Passes over a text, as [`Json::string`] reads one, keeping none of it.
    fn pass_text(&mut self) -> Result<(), ReadError> {
        self.take(b'"', "a text should begin")?;
        loop {
            let rest = &self.text.as_bytes()[self.at..];
            self.at += rest.iter().take_while(|&&b| b != b'"' && b != b'\\' && b >= b' ').count();
            match self.text.as_bytes().get(self.at) {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(());
                }
                Some(b'\\') => {
                    self.escaped()?;
                }
                _ => return self.wrong("a text has a character that must be escaped"),
            }
        }
    }

    /// That nothing but space is left.
    pub(crate) fn end(&mut self) -> Result<(), ReadError> {
        if self.next().is_some() { self.wrong("there is more after its end") } else { Ok(()) }
    }
}

fn is_whole(word: &str) -> bool {
    let digits = word.strip_prefix('-').unwrap_or(word).as_bytes();
    digits.iter().all(u8::is_ascii_digit) && matches!(digits, [b'0'] | [b'1'..=b'9', ..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use rocketfactory_timeline::BLOCK;

    fn json(text: &str) -> Json<'_> {
        Json::new(text.as_bytes(), "a test", Most { text: 99, names: 99, kept: 1 << 20 }).expect("JSON")
    }

    /// The room a list grows into is charged whole, each time it grows: four, then eight, for five things.
    #[test]
    fn a_list_is_charged_the_room_it_grows_into() {
        let mut it = json("[1,2,3,4,5]");
        assert_eq!(it.list(99, Json::whole).expect("a list").len(), 5);
        assert_eq!(it.kept(), ((4 + 8) * 8 + 2 * BLOCK) as u64);
    }

    /// A map is charged a node for its first entry and at every fifth after: three for eleven.
    #[test]
    fn a_map_is_charged_a_node_at_its_first_entry_and_every_fifth_after() {
        let mut it = json("");
        (0..11).try_for_each(|n| it.node::<u64, u64>(n)).expect("charged");
        assert_eq!(it.kept(), 3 * (NODE + 11 * 16 + BLOCK) as u64);
    }

    /// A name is a block of its own, its shared pointer's counts beside its bytes, charged with its rounding: an empty
    /// one too.
    #[test]
    fn a_name_is_charged_its_block() {
        let mut it = json("");
        it.name(0).expect("charged");
        assert_eq!(it.kept(), (2 * size_of::<usize>() + BLOCK) as u64);
        it.name(9).expect("charged");
        assert_eq!(it.kept(), (2 * (2 * size_of::<usize>() + BLOCK) + 9) as u64);
    }
}
