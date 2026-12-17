//! What a font holds that its read does not, named, so a font never draws otherwise than it says without a word.

use std::fmt;

use crate::Tag;

/// Something a font holds that was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// A table, by its tag, and what reading it would change.
    Table {
        /// Its tag.
        tag: Tag,
        /// What it is for.
        kind: Kind,
    },
    /// The tables' checksums: many fonts have them wrong, and nothing is drawn from them.
    Checksums,
    /// The glyphs' names in `post`, which change nothing drawn.
    GlyphNames,
    /// A name whose record does not decode, by its id, left out.
    Name {
        /// The name's id in the table.
        id: u16,
    },
    /// The digital signature in a collection's header, which is not checked.
    Signature,
    /// The outlines' hints: a TrueType glyph's instructions, or a CFF charstring's stems and masks. Outlines are drawn
    /// unhinted, as a design tool draws them.
    Hints,
    /// A TrueType component's rounding of its offset to the grid, which is for hinting: rounding to whole units would
    /// make an accent jump as an axis moves.
    GridRounding,
}

/// What a table not read is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The glyphs' outlines, read by a later commit of this card.
    Outlines,
    /// Which glyphs a text takes and where they go: substitution and positioning, read by a later commit.
    Layout,
    /// How the font varies along its axes, read by a later commit.
    Variations,
    /// Hinting, for small sizes on a pixel grid: outlines are drawn unhinted, as a design tool draws them.
    Hinting,
    /// Colour layers and bitmaps: a glyph is drawn as its outline alone.
    Colour,
    /// Apple's own shaping and its tables beside it, which nothing here reads.
    Apple,
    /// Anything else: baselines, justification, mathematics, metadata.
    Other,
}

impl Kind {
    /// The kind of the table tagged `tag`.
    #[must_use]
    pub fn of(tag: Tag) -> Self {
        match &tag.0 {
            b"glyf" | b"loca" | b"CFF " | b"CFF2" => Self::Outlines,
            b"GDEF" | b"GSUB" | b"GPOS" | b"kern" => Self::Layout,
            b"fvar" | b"avar" | b"gvar" | b"HVAR" | b"VVAR" | b"MVAR" | b"STAT" | b"cvar" => Self::Variations,
            b"fpgm" | b"prep" | b"cvt " | b"gasp" | b"hdmx" | b"LTSH" | b"VDMX" => Self::Hinting,
            b"COLR" | b"CPAL" | b"SVG " | b"sbix" | b"CBDT" | b"CBLC" | b"EBDT" | b"EBLC" | b"EBSC" => Self::Colour,
            b"morx" | b"mort" | b"kerx" | b"trak" | b"feat" | b"ankr" | b"just" | b"opbd" | b"prop" | b"lcar"
            | b"bsln" | b"fdsc" | b"fmtx" | b"gcid" | b"Zapf" => Self::Apple,
            _ => Self::Other,
        }
    }
}

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Table { tag, kind } => write!(
                f,
                "The \"{tag}\" table is not read: {}.",
                match kind {
                    Kind::Outlines => "it holds outlines, which a later part of this reader reads",
                    Kind::Layout => "it says which glyphs a text takes and where, which the shaper will read",
                    Kind::Variations => "it says how the font varies, which a later part of this reader reads",
                    Kind::Hinting => "it hints glyphs for small sizes, and outlines are drawn unhinted",
                    Kind::Colour => "it holds colours or bitmaps, and a glyph is drawn as its outline alone",
                    Kind::Apple => "it is Apple's own shaping, which nothing here reads",
                    Kind::Other => "nothing here reads it",
                }
            ),
            Self::Checksums => f.write_str("The tables' checksums are not checked: nothing is drawn from them."),
            Self::GlyphNames => f.write_str("The glyphs' names are not read: they change nothing drawn."),
            Self::Name { id } => write!(f, "Name {id} is left out: its record is not whole UTF-16."),
            Self::Signature => f.write_str("The collection's digital signature is not checked."),
            Self::Hints => f.write_str("The outlines' hints are not used: outlines are drawn unhinted."),
            Self::GridRounding => f.write_str(
                "A component's offset is not rounded to the grid: that is for hinting, and outlines are drawn unhinted.",
            ),
        }
    }
}
