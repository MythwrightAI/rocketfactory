//! Why a file was not read, in a sentence. A file refused leaves nothing behind: no stack is made of part of one.

use std::fmt;

use rocketfactory_core::Refusal;
use rocketfactory_formats::limits::Refused;
use rocketfactory_raster::StackError;
use rocketfactory_timeline::TimelineError;
use rocketfactory_vector::FillError;

/// Why a file was not read. Its [`Display`](fmt::Display) is one sentence, for a person.
#[derive(Clone, Debug, PartialEq)]
pub enum ReadError {
    /// The allocator refused a buffer.
    Memory,
    /// The file begins with no signature on the allowlist.
    NotAllowed(Refusal),
    /// A value its format does not allow, one nothing here reads yet, or a limit passed.
    Refused(Refused),
    /// A charged read would exceed the caller's remaining budget.
    Budget {
        /// Total bytes requested by this read, or none if the sum overflows.
        asked: Option<u64>,
        /// Bytes available when this read began.
        left: u64,
    },
    /// The file ends within something it declares.
    Truncated {
        /// The format, as a person names it.
        format: &'static str,
        /// What it ends within.
        what: &'static str,
    },
    /// The file breaks a rule of its format that no single number shows: a checksum, a stream, an order.
    Corrupt {
        /// The format.
        format: &'static str,
        /// What is wrong, as the end of a sentence.
        what: &'static str,
    },
    /// A part its format names by four letters, which its format allows and nothing here reads yet.
    Unread {
        /// The format.
        format: &'static str,
        /// What the part is.
        what: &'static str,
        /// Its name, as the file gives it.
        name: [u8; 4],
    },
    /// The file is of another kind than was asked for, though one read here.
    NotOfKind {
        /// What was asked for.
        wanted: &'static str,
    },
    /// A text breaks a rule of its format.
    Text {
        /// The format.
        format: &'static str,
        /// The line it is on, from 1.
        line: u64,
        /// What is wrong, as the end of a sentence.
        what: &'static str,
    },
    /// Something in the file would change the picture and is not read.
    LeftOut {
        /// The format.
        format: &'static str,
        /// What it is, as a person says it.
        what: String,
    },
    /// A drawing read could not be drawn.
    Drawing(FillError),
    /// A box its format names by four letters is where it may not be, twice where it may be once, or missing.
    Named {
        /// The format.
        format: &'static str,
        /// The box's name.
        name: [u8; 4],
        /// What is wrong with it, as the end of a sentence.
        what: &'static str,
    },
    /// The file's source ended, or could not be read, at a byte it was asked for.
    Source {
        /// The first byte asked for.
        at: u64,
    },
    /// The stack refused what the file asked of it.
    Stack(StackError),
    /// What the file says is no timeline there may be.
    Timeline(TimelineError),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Memory => f.write_str("There is not enough memory to read this file."),
            Self::NotAllowed(refusal) => write!(f, "{refusal}"),
            Self::Refused(refused) => write!(f, "{refused}"),
            Self::Budget { asked, left } => {
                write!(f, "The file was not read: this read needs ")?;
                match asked {
                    Some(bytes) => write!(f, "{bytes} bytes")?,
                    None => write!(f, "more bytes than can be counted")?,
                }
                write!(f, ", and the caller's budget has {left} bytes left.")
            }
            Self::Truncated { format, what } => {
                write!(f, "The file was not read: it ends within its {what}, so it is not a whole {format} file.")
            }
            Self::Corrupt { format, what } => write!(f, "The file was not read: in {format}, {what}."),
            Self::Unread { format, what, name } => write!(
                f,
                "The file was not read: it has a {what} named \"{}\", which {format} allows but nothing here reads yet.",
                name.escape_ascii()
            ),
            Self::NotOfKind { wanted } => write!(f, "The file was not read: it is not {wanted}."),
            Self::Text { format, line, what } => {
                write!(f, "The file was not read: in {format}, on line {line}, {what}.")
            }
            Self::Named { format, name, what } => {
                write!(f, "The file was not read: in {format}, the box \"{}\" {what}.", name.escape_ascii())
            }
            Self::Source { at } => write!(f, "The file was not read: it ended, or could not be read, at byte {at}."),
            Self::Timeline(error) => write!(f, "The file was not read: {error}"),
            Self::LeftOut { format, what } => write!(
                f,
                "The file was not read as a picture: it has {what}, which {format} allows but nothing here reads yet, and \
                 the picture would be another without it."
            ),
            Self::Drawing(error) => write!(f, "The file was read and not drawn: {error}"),
            Self::Stack(error) => write!(f, "The file was not read: {error}"),
        }
    }
}

impl std::error::Error for ReadError {}

impl ReadError {
    /// One more of `what` than `limit` allows, at which the count stopped.
    pub(crate) const fn past(what: &'static str, limit: u64) -> Self {
        Self::Refused(Refused::Limit(Refusal::PastLimit { what, asked: Some(limit.saturating_add(1)), limit }))
    }
}

impl From<Refusal> for ReadError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(Refused::Limit(refusal))
    }
}

impl From<Refused> for ReadError {
    fn from(refused: Refused) -> Self {
        Self::Refused(refused)
    }
}

impl From<StackError> for ReadError {
    fn from(error: StackError) -> Self {
        if error == StackError::Memory { Self::Memory } else { Self::Stack(error) }
    }
}

/// A [`ReadError::Corrupt`] of `format`.
pub(crate) const fn corrupt<T>(format: &'static str, what: &'static str) -> Result<T, ReadError> {
    Err(ReadError::Corrupt { format, what })
}

/// A value `format` does not allow.
pub(crate) fn invalid<T>(format: &'static str, what: &'static str, value: impl Into<u64>) -> Result<T, ReadError> {
    Err(ReadError::Refused(Refused::Invalid { format, what, value: value.into() }))
}

/// A value `format` allows that nothing here reads yet.
pub(crate) fn not_yet<T>(format: &'static str, what: &'static str, value: impl Into<u64>) -> Result<T, ReadError> {
    Err(ReadError::Refused(Refused::NotYet { format, what, value: value.into() }))
}

/// A part named `name` that `format` allows and nothing here reads yet.
pub(crate) const fn unread<T>(format: &'static str, what: &'static str, name: [u8; 4]) -> Result<T, ReadError> {
    Err(ReadError::Unread { format, what, name })
}

/// That `asked` stays within `limit`.
pub(crate) fn within(what: &'static str, asked: Option<u64>, limit: u64) -> Result<u64, ReadError> {
    match asked {
        Some(asked) if asked <= limit => Ok(asked),
        asked => Err(ReadError::Refused(Refused::Limit(Refusal::PastLimit { what, asked, limit }))),
    }
}

impl From<std::collections::TryReserveError> for ReadError {
    fn from(_: std::collections::TryReserveError) -> Self {
        Self::Memory
    }
}

/// Reserve only after the caller has checked the format's limits.
pub(crate) fn buffer<T>(len: usize) -> Result<Vec<T>, ReadError> {
    let mut out = Vec::new();
    out.try_reserve_exact(len)?;
    Ok(out)
}

pub(crate) fn text(len: usize) -> Result<String, ReadError> {
    let mut out = String::new();
    out.try_reserve_exact(len)?;
    Ok(out)
}

pub(crate) fn copy(bytes: &[u8]) -> Result<Vec<u8>, ReadError> {
    let mut out = buffer(bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(out)
}

pub(crate) fn copied(value: &str) -> Result<String, ReadError> {
    let mut out = text(value.len())?;
    out.push_str(value);
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_buffer_larger_than_addressable_memory_is_refused_in_a_sentence() {
        let error = super::buffer::<u16>(usize::MAX).unwrap_err();
        assert_eq!(error, super::ReadError::Memory);
        assert_eq!(error.to_string(), "There is not enough memory to read this file.");
    }
}
