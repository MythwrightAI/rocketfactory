//! Why a font was not read, or a query not answered, in a sentence: each refusal is a variant of where it comes from, so
//! two refusals are never told apart by comparing numbers that may happen to be the same.

use std::fmt;

use rocketfactory_core::Refusal;

use crate::Tag;

/// Where in a font a refusal comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    /// The file as a whole, hashed for its identity.
    File,
    /// The header of a collection of faces.
    Collection,
    /// A face's directory of tables.
    Directory,
    /// One table, by its tag.
    Table(Tag),
    /// One glyph of a table of outlines, by the table's tag and the glyph.
    Glyph(Tag, u16),
}

impl fmt::Display for Where {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File => f.write_str("its bytes, hashed for its identity,"),
            Self::Collection => f.write_str("its collection's header"),
            Self::Directory => f.write_str("its directory of tables"),
            Self::Table(tag) => write!(f, "its \"{tag}\" table"),
            Self::Glyph(tag, glyph) => write!(f, "glyph {glyph} of its \"{tag}\" table"),
        }
    }
}

/// Why a font was not read. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontError {
    /// Coordinates belong to a different face.
    OtherFace,
    /// The file begins with no signature on the allowlist.
    NotAllowed(Refusal),
    /// The file is on the allowlist, and is not a font.
    NotAFont,
    /// A part ends past the bytes it was given.
    Truncated {
        /// Where.
        place: Where,
        /// What ends early, as the end of a sentence.
        what: &'static str,
    },
    /// A value the format does not allow.
    Invalid {
        /// Where.
        place: Where,
        /// What it is, as a person names it.
        what: &'static str,
        /// The value the font gives.
        value: u64,
    },
    /// A value the format allows that nothing here reads yet.
    NotYet {
        /// Where.
        place: Where,
        /// What it is.
        what: &'static str,
        /// The value the font gives.
        value: u64,
    },
    /// A table every font of its kind needs is not there.
    Missing {
        /// The table.
        table: Tag,
    },
    /// A table the font may have once is there twice.
    Twice {
        /// The table.
        table: Tag,
    },
    /// The file's bytes, its faces or a face's tables are more than [`FontLimits`](crate::FontLimits) allows.
    PastLimit {
        /// What is counted: "bytes", "faces" or "tables".
        what: &'static str,
        /// How many the font asks for; `None` where it cannot be counted.
        asked: Option<u64>,
        /// The most allowed.
        limit: u64,
    },
    /// Reading the font would take more steps than it is allowed, from its size and the limits.
    Work {
        /// Where the steps ran out.
        place: Where,
        /// The steps it was allowed.
        limit: u64,
    },
    /// A glyph made of components is among its own components, found within the depth components may nest to: a loop
    /// longer than that depth is refused as too deep (`Depth`) before the walk comes back round to it.
    Cycle {
        /// The glyph, in its table.
        place: Where,
    },
    /// A glyph's components, or a charstring's subroutines, are nested deeper than the format here allows.
    Depth {
        /// The glyph, in its table.
        place: Where,
        /// What is nested: "components" or "subroutines".
        what: &'static str,
        /// The most levels allowed.
        limit: u32,
    },
    /// What the read keeps beside the file would be more bytes than [`FontLimits::kept`](crate::FontLimits::kept).
    Kept {
        /// The bytes it would keep; `None` where they cannot be counted.
        asked: Option<u64>,
        /// The most allowed.
        limit: u64,
    },
    /// A face was asked for that the file does not have.
    NoSuchFace {
        /// The face asked for, from 0.
        face: u32,
        /// The faces the file has.
        faces: u32,
    },
    /// A glyph was asked for that the font does not have.
    NoSuchGlyph {
        /// The glyph asked for.
        glyph: u16,
        /// The glyphs the font has.
        glyphs: u16,
    },
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAllowed(refusal) => write!(f, "{refusal}"),
            Self::NotAFont => f.write_str("The file was not read as a font: it is of another format on the allowlist."),
            Self::Truncated { place, what } => {
                write!(f, "The font was not read: in {place}, {what} runs past the bytes it was given.")
            }
            Self::Invalid { place, what, value } => {
                write!(f, "The font was not read: in {place}, {what} is {value}, which the format does not allow.")
            }
            Self::NotYet { place, what, value } => write!(
                f,
                "The font was not read: in {place}, {what} is {value}, which the format allows and nothing here reads yet."
            ),
            Self::Missing { table } => {
                write!(f, "The font was not read: it has no \"{table}\" table, which a font of its kind needs.")
            }
            Self::Twice { table } => write!(f, "The font was not read: it has two \"{table}\" tables."),
            Self::PastLimit { what, asked: Some(asked), limit } => {
                write!(f, "The font was not read: it has {asked} {what}, and at most {limit} are allowed.")
            }
            Self::PastLimit { what, asked: None, limit } => write!(
                f,
                "The font was not read: it has more {what} than can be counted, and at most {limit} are allowed."
            ),
            Self::Work { place, limit } => write!(
                f,
                "The font was not read: reading {place} would take more than the {limit} steps allowed for a font of \
                 its size."
            ),
            Self::Kept { asked: Some(asked), limit } => write!(
                f,
                "The font was not read: what is kept of it would come to {asked} bytes, and at most {limit} are allowed."
            ),
            Self::Kept { asked: None, limit } => write!(
                f,
                "The font was not read: what is kept of it would come to more bytes than can be counted, and at most \
                 {limit} are allowed."
            ),
            Self::Cycle { place } => {
                write!(f, "The font was not read: {place} is made of components among which it is itself.")
            }
            Self::Depth { place, what, limit } => {
                write!(f, "The font was not read: {place} nests its {what} more than {limit} deep, the most allowed.")
            }
            Self::OtherFace => f.write_str("These coordinates belong to another face."),
            Self::NoSuchFace { face, faces } => {
                write!(f, "The file has no face {face}: it has {faces}, counted from 0.")
            }
            Self::NoSuchGlyph { glyph, glyphs } => {
                write!(f, "The font has no glyph {glyph}: it has {glyphs}, counted from 0.")
            }
        }
    }
}

impl std::error::Error for FontError {}

/// A [`FontError::Invalid`].
pub(crate) const fn invalid<T>(place: Where, what: &'static str, value: u64) -> Result<T, FontError> {
    Err(FontError::Invalid { place, what, value })
}

/// A [`FontError::NotYet`].
pub(crate) const fn not_yet<T>(place: Where, what: &'static str, value: u64) -> Result<T, FontError> {
    Err(FontError::NotYet { place, what, value })
}

/// A [`FontError::PastLimit`] where `asked` passes `limit`, or `asked`.
pub(crate) fn within(what: &'static str, asked: Option<u64>, limit: u64) -> Result<u64, FontError> {
    match asked {
        Some(asked) if asked <= limit => Ok(asked),
        asked => Err(FontError::PastLimit { what, asked, limit }),
    }
}
