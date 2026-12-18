//! The `name` table: every record's string held to the table, and six names decoded and kept, each from the record the
//! order below prefers. A name whose record does not decode is left out, and the font says so.

use crate::cursor::Cursor;
use crate::error::{FontError, invalid};
use crate::kept::{Kept, Steps};

/// The names kept, by their ids in the table.
pub(crate) const KEPT: [u16; 6] = [1, 2, 4, 6, 16, 17];

/// A font's names, each where the font gives one that decodes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    names: [Option<Box<str>>; 6],
}

impl Names {
    fn get(&self, id: u16) -> Option<&str> {
        KEPT.iter().position(|it| *it == id).and_then(|i| self.names[i].as_deref())
    }

    /// Its family (name 1).
    #[must_use]
    pub fn family(&self) -> Option<&str> {
        self.get(1)
    }

    /// Its style within the family (name 2).
    #[must_use]
    pub fn subfamily(&self) -> Option<&str> {
        self.get(2)
    }

    /// Its full name (name 4).
    #[must_use]
    pub fn full(&self) -> Option<&str> {
        self.get(4)
    }

    /// Its PostScript name (name 6).
    #[must_use]
    pub fn postscript(&self) -> Option<&str> {
        self.get(6)
    }

    /// Its typographic family, where it differs from the family (name 16).
    #[must_use]
    pub fn typographic_family(&self) -> Option<&str> {
        self.get(16)
    }

    /// Its typographic style (name 17).
    #[must_use]
    pub fn typographic_subfamily(&self) -> Option<&str> {
        self.get(17)
    }
}

/// How a record is preferred: lower first. Windows' Unicode in US English, then Unicode's own platform, then Windows'
/// Unicode in any language, then Macintosh Roman in English. Any other record is not read.
pub(crate) fn rank(platform: u16, encoding: u16, language: u16) -> Option<u8> {
    match (platform, encoding, language) {
        (3, 0 | 1 | 10, 0x0409) => Some(0),
        (0, _, _) => Some(1),
        (3, 0 | 1 | 10, _) => Some(2),
        (1, 0, 0) => Some(3),
        _ => None,
    }
}

/// The names of the `name` table at `at`, and which of the kept ids had a record that did not decode.
pub(crate) fn read(at: Cursor<'_>, kept: &mut Kept, steps: &mut Steps) -> Result<(Names, [bool; 6]), FontError> {
    let place = at.place();
    let mut header = at;
    let format = header.u16("its format")?;
    if format > 1 {
        return invalid(place, "the format", format.into());
    }
    let count = header.u16("its count of records")?;
    let storage = header.u16("its strings' place")?;
    header.holds(count.into(), 12, "its records")?;
    let strings = at.rest_from(storage.into(), "its strings")?;
    // The best record found for each kept id: its rank, and where its string is.
    let mut best: [Option<(u8, Cursor<'_>, bool)>; 6] = [None; 6];
    for _ in 0..count {
        steps.take(1, place)?;
        let platform = header.u16("a record's platform")?;
        let encoding = header.u16("a record's encoding")?;
        let language = header.u16("a record's language")?;
        let id = header.u16("a record's name")?;
        let length = header.u16("a record's length")?;
        let offset = header.u16("a record's place")?;
        let string = strings.part(offset.into(), length.into(), "a name's string")?;
        let (Some(rank), Some(slot)) = (rank(platform, encoding, language), KEPT.iter().position(|it| *it == id))
        else {
            continue;
        };
        if best[slot].is_none_or(|(held, ..)| rank < held) {
            best[slot] = Some((rank, string, platform == 1));
        }
    }
    if format == 1 {
        let tags = header.u16("its count of language tags")?;
        header.holds(tags.into(), 4, "its language tags")?;
        for _ in 0..tags {
            steps.take(1, place)?;
            let length = header.u16("a language tag's length")?;
            let offset = header.u16("a language tag's place")?;
            strings.part(offset.into(), length.into(), "a language tag's string")?;
        }
    }
    let mut names = Names::default();
    let mut left_out = [false; 6];
    for (slot, found) in best.into_iter().enumerate() {
        let Some((_, mut string, roman)) = found else { continue };
        steps.take(string.len() as u64, place)?;
        let bytes = string.take(string.len(), "a name's string")?;
        let decoded = if roman { Some(utf8_len_roman(bytes)) } else { utf8_len_utf16(bytes) };
        match decoded {
            Some(len) => {
                kept.block(len as u64)?;
                let mut text = String::with_capacity(len);
                if roman {
                    text.extend(bytes.iter().map(|b| mac_roman(*b)));
                } else {
                    text.extend(char::decode_utf16(units(bytes)).flatten());
                }
                names.names[slot] = Some(text.into_boxed_str());
            }
            None => left_out[slot] = true,
        }
    }
    Ok((names, left_out))
}

/// The bytes UTF-8 takes for a string of UTF-16, big-endian; `None` where it is not whole UTF-16.
fn utf8_len_utf16(bytes: &[u8]) -> Option<usize> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    char::decode_utf16(units(bytes)).try_fold(0, |len, c| c.ok().map(|c| len + c.len_utf8()))
}

/// The units of a string of UTF-16, big-endian, a last odd byte left out.
fn units(bytes: &[u8]) -> impl Iterator<Item = u16> + Clone + '_ {
    bytes.as_chunks::<2>().0.iter().map(|it| u16::from_be_bytes(*it))
}

/// The bytes UTF-8 takes for a string of Macintosh Roman.
fn utf8_len_roman(bytes: &[u8]) -> usize {
    bytes.iter().map(|b| mac_roman(*b).len_utf8()).sum()
}

/// The character a byte of Macintosh Roman stands for.
pub(crate) fn mac_roman(byte: u8) -> char {
    if byte < 0x80 { char::from(byte) } else { MAC_ROMAN[usize::from(byte - 0x80)] }
}

/// Macintosh Roman's upper half, from 0x80, as Apple's table gives it (0xDB the euro).
pub(crate) const MAC_ROMAN: [char; 128] = [
    'Ä', 'Å', 'Ç', 'É', 'Ñ', 'Ö', 'Ü', 'á', 'à', 'â', 'ä', 'ã', 'å', 'ç', 'é', 'è', //
    'ê', 'ë', 'í', 'ì', 'î', 'ï', 'ñ', 'ó', 'ò', 'ô', 'ö', 'õ', 'ú', 'ù', 'û', 'ü', //
    '†', '°', '¢', '£', '§', '•', '¶', 'ß', '®', '©', '™', '´', '¨', '≠', 'Æ', 'Ø', //
    '∞', '±', '≤', '≥', '¥', 'µ', '∂', '∑', '∏', 'π', '∫', 'ª', 'º', 'Ω', 'æ', 'ø', //
    '¿', '¡', '¬', '√', 'ƒ', '≈', '∆', '«', '»', '…', '\u{a0}', 'À', 'Ã', 'Õ', 'Œ', 'œ', //
    '–', '—', '“', '”', '‘', '’', '÷', '◊', 'ÿ', 'Ÿ', '⁄', '€', '‹', '›', 'ﬁ', 'ﬂ', //
    '‡', '·', '‚', '„', '‰', 'Â', 'Ê', 'Á', 'Ë', 'È', 'Í', 'Î', 'Ï', 'Ì', 'Ó', 'Ô', //
    '\u{f8ff}', 'Ò', 'Ú', 'Û', 'Ù', 'ı', 'ˆ', '˜', '¯', '˘', '˙', '˚', '¸', '˝', '˛', 'ˇ', //
];
