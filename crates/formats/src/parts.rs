//! A destination that hands a file on in numbered parts as it is written, so that whoever writes it never holds the whole
//! file: an editor's worker exporting to its page (card rocketfactory-91, the open-and-export design's change 4).
//!
//! Part 0 is the file's first `size` bytes, and part `n` the `size` bytes from `n × size`; the last may be shorter. Each
//! part after the first is handed on as soon as it is full. The first is kept to the end and handed last, since a TIFF
//! patches its header there once its directory is written. So at most two parts are held: the first and the one under
//! way. Whoever receives them joins them by their numbers.
//!
//! What a writer of ours asks of a destination is allowed, and nothing more: where it stands (`stream_position`), a
//! seek into the first part and a write wholly within what it holds there (a patch), and a seek back to the end. Any
//! other seek, and a write that is not at the end or within the first part, fails as the destination failing; such a
//! refusal changes nothing, and the file may go on. A part that could not be handed on is different: its bytes are
//! gone, so the failure is final. Every later write, seek and `finish` gives it again, and an `Interrupted` from
//! `hand` is given as another kind, so `write_all` never writes the same bytes twice.

use std::io::{Error, ErrorKind, Result, Seek, SeekFrom, Write};

/// A file handed on in parts of `size` bytes, each to `hand` with its number.
pub struct Parts<F: FnMut(u32, Vec<u8>) -> Result<()>> {
    size: usize,
    hand: F,
    /// Part 0, kept to the end.
    first: Vec<u8>,
    /// The part under way, past the first, and its number.
    current: Vec<u8>,
    number: u32,
    /// The bytes written in all, and where the next write goes.
    end: u64,
    at: u64,
    /// How a part could not be handed on, once one could not: final.
    failed: Option<(ErrorKind, String)>,
}

impl<F: FnMut(u32, Vec<u8>) -> Result<()>> Parts<F> {
    /// Parts of `size` bytes, at least one, each handed to `hand` with its number.
    ///
    /// # Panics
    ///
    /// For a `size` of 0.
    pub fn new(size: usize, hand: F) -> Self {
        assert!(size > 0, "a part holds at least a byte");
        Self { size, hand, first: Vec::new(), current: Vec::new(), number: 1, end: 0, at: 0, failed: None }
    }

    /// Hands on what is left, the part under way and then the first, and gives the number of parts there were.
    ///
    /// Call it only after the writer gave its own `Ok`. A writer that stopped for a reason of its own (its stack
    /// refusing a band, a seek refused) leaves a file cut short, which `finish` cannot tell from a whole one: drop the
    /// `Parts` instead, and tell whoever has the parts that they are no file.
    ///
    /// # Errors
    ///
    /// Whatever `hand` gives, and the failure of any part handed on before, which is final.
    pub fn finish(mut self) -> Result<u32> {
        self.standing()?;
        let parts = if self.current.is_empty() { self.number } else { self.number + 1 };
        if !self.current.is_empty() {
            let last = std::mem::take(&mut self.current);
            self.hand_on(self.number, last)?;
        }
        let first = std::mem::take(&mut self.first);
        self.hand_on(0, first)?;
        Ok(parts)
    }

    /// Hands `part` on as number `number`; where `hand` fails, the failure is kept, final, and given as a kind
    /// `write_all` does not retry.
    fn hand_on(&mut self, number: u32, part: Vec<u8>) -> Result<()> {
        (self.hand)(number, part).map_err(|error| {
            let kind = if error.kind() == ErrorKind::Interrupted { ErrorKind::Other } else { error.kind() };
            let said = format!("part {number} of an export could not be handed on: {error}");
            self.failed = Some((kind, said.clone()));
            Error::new(kind, said)
        })
    }

    /// The failure of a part handed on before, if one failed.
    fn standing(&self) -> Result<()> {
        match &self.failed {
            Some((kind, said)) => Err(Error::new(*kind, said.clone())),
            None => Ok(()),
        }
    }

    fn refused(what: &str) -> Error {
        Error::new(ErrorKind::Unsupported, format!("an export is written in parts, and {what}"))
    }
}

impl<F: FnMut(u32, Vec<u8>) -> Result<()>> Write for Parts<F> {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        self.standing()?;
        if self.at < self.end {
            // A patch: wholly within what the first part holds.
            let at = self.at as usize;
            if at + bytes.len() > self.first.len() {
                return Err(Self::refused("a write back from its end must lie within its first part"));
            }
            self.first[at..at + bytes.len()].copy_from_slice(bytes);
            self.at += bytes.len() as u64;
            return Ok(bytes.len());
        }
        let mut rest = bytes;
        while !rest.is_empty() {
            let (part, number) =
                if self.first.len() < self.size { (&mut self.first, 0) } else { (&mut self.current, self.number) };
            let take = (self.size - part.len()).min(rest.len());
            if part.capacity() == 0 {
                part.reserve_exact(self.size);
            }
            part.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if number > 0 && part.len() == self.size {
                let full = std::mem::take(&mut self.current);
                self.hand_on(self.number, full)?;
                self.number += 1;
            }
        }
        self.end += bytes.len() as u64;
        self.at = self.end;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

impl<F: FnMut(u32, Vec<u8>) -> Result<()>> Seek for Parts<F> {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        self.standing()?;
        let to = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(0) => Some(self.end),
            SeekFrom::Current(0) => Some(self.at),
            _ => None,
        };
        match to {
            Some(at) if at == self.end || at < self.first.len() as u64 => {
                self.at = at;
                Ok(at)
            }
            _ => Err(Self::refused("a seek may go only into its first part, or back to its end")),
        }
    }
}
