//! Where a writer puts its file: any destination written to in order, and, for the formats whose lengths come before
//! what they measure, moved about in to fill those in once known. A file, or a `Cursor` over a `Vec<u8>` in memory.

use std::io::{Seek, SeekFrom, Write};

use crate::WriteError;

/// A destination, with how far into the file it is.
pub(crate) struct Out<'a, W> {
    to: &'a mut W,
    start: u64,
    at: u64,
}

impl<'a, W: Write> Out<'a, W> {
    /// Writing from where `to` stands, which counts as the file's start.
    pub(crate) const fn new(to: &'a mut W, start: u64) -> Self {
        Self { to, start, at: 0 }
    }

    /// Bytes written so far: where the next goes.
    pub(crate) const fn at(&self) -> u64 {
        self.at
    }

    /// Writes `bytes` next.
    pub(crate) fn put(&mut self, bytes: &[u8]) -> Result<(), WriteError> {
        self.to.write_all(bytes).map_err(WriteError::io)?;
        self.at += bytes.len() as u64;
        Ok(())
    }
}

impl<W: Write + Seek> Out<'_, W> {
    /// Writes `bytes` at `at`, over what is there or past the end, and comes back to the end.
    pub(crate) fn patch(&mut self, at: u64, bytes: &[u8]) -> Result<(), WriteError> {
        self.to.seek(SeekFrom::Start(self.start + at)).map_err(WriteError::io)?;
        self.to.write_all(bytes).map_err(WriteError::io)?;
        self.at = self.at.max(at + bytes.len() as u64);
        self.to.seek(SeekFrom::Start(self.start + self.at)).map_err(WriteError::io)?;
        Ok(())
    }

    /// Writes a four-byte big-endian length placeholder, giving where it is.
    pub(crate) fn section(&mut self) -> Result<u64, WriteError> {
        let at = self.at;
        self.put(&[0; 4])?;
        Ok(at)
    }

    /// Fills in the length of the section begun at `at`: what was written after its four bytes.
    pub(crate) fn close(&mut self, at: u64) -> Result<(), WriteError> {
        let asked = self.at - at - 4;
        let most = u64::from(u32::MAX);
        let length = u32::try_from(asked).map_err(|_| WriteError::FileTooLarge { format: "a section", asked, most })?;
        self.patch(at, &length.to_be_bytes())
    }

    /// Pads with zeros what was written since `from` to a multiple of `to` bytes.
    pub(crate) fn pad(&mut self, from: u64, to: u64) -> Result<(), WriteError> {
        let written = self.at - from;
        self.put(&vec![0; ((to - written % to) % to) as usize])
    }
}

/// Where `to` stands, which a writer counts as its file's start.
pub(crate) fn start<W: Seek>(to: &mut W) -> Result<u64, WriteError> {
    to.stream_position().map_err(WriteError::io)
}
