//! CFF's Standard Encoding, the one `seac` names its two glyphs by: a code from 0 to 255 to the string id of the glyph's
//! name, 0 where the code names none. Codes 32 to 126 are string ids 1 to 95; the rest of the table names the 54 glyphs
//! from `exclamdown` (96) to `germandbls` (149), each at its code.

/// The codes past 126 that name a glyph, each with its string id, from 96 up.
const HIGH: [u8; 54] = [
    161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175, 177, 178, 179, 180, 182, 183, 184, 185,
    186, 187, 188, 189, 191, 193, 194, 195, 196, 197, 198, 199, 200, 202, 203, 205, 206, 207, 208, 225, 227, 232, 233,
    234, 235, 241, 245, 248, 249, 250, 251,
];

/// The string id code `code` names in the Standard Encoding, 0 for none.
pub(crate) fn sid(code: u8) -> u16 {
    match code {
        32..=126 => u16::from(code) - 31,
        _ => HIGH.iter().position(|it| *it == code).map_or(0, |i| 96 + i as u16),
    }
}

/// The predefined charset ISOAdobe names glyph `i` by string id `i`, for its 229 glyphs.
pub(crate) const ISO_ADOBE: u16 = 229;

/// The string ids below this are the format's own standard strings; the font's String INDEX gives those from it.
pub(crate) const STANDARD_STRINGS: u32 = 391;
