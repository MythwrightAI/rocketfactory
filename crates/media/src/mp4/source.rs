//! Bytes a movie is read from, at any place: a file larger than memory is read as one in memory is.

use std::fmt;

/// Bytes a file is read from, at any place. A slice of bytes is one.
pub trait ByteSource {
    /// The bytes there are. It is asked once, before anything is read, and what is read is held to it.
    fn len(&self) -> u64;

    /// Whether there are no bytes at all.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Fills `buf` with the bytes from `offset`.
    ///
    /// # Errors
    ///
    /// [`SourceError`] where the bytes are not there or cannot be read. The read is not tried again.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError>;
}

/// A source's bytes were not there, or could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceError;

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The bytes asked for are not there, or could not be read.")
    }
}

impl std::error::Error for SourceError {}

impl ByteSource for [u8] {
    fn len(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        let at = usize::try_from(offset).map_err(|_| SourceError)?;
        let end = at.checked_add(buf.len()).ok_or(SourceError)?;
        buf.copy_from_slice(self.get(at..end).ok_or(SourceError)?);
        Ok(())
    }
}
