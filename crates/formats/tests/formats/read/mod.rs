//! Readers of what the writers wrote, for the tests alone: they live in this test binary, never in the library, and
//! are given only bytes a writer here made in the same test, never a file from outside (AGENTS.md: no parser reads a
//! file from outside until the gate fuzzes it). Each panics, with what it found, where the bytes are not
//! what the specification says, which fails the test. They read the specifications' own terms independently of the
//! writers' code, and a scratch check against independent readers stands beside them (decision next-the-writers-come-first-streaming-with-a-deflate-of-their-own).

pub(super) mod inflate;
pub(super) mod layered;
pub(super) mod png;
pub(super) mod tiff;

/// A big-endian reader over bytes.
pub(super) struct Bytes<'a> {
    pub(super) data: &'a [u8],
    pub(super) at: usize,
}

impl<'a> Bytes<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    pub(super) fn take(&mut self, n: usize) -> &'a [u8] {
        assert!(self.at + n <= self.data.len(), "{n} bytes asked at {} of {}", self.at, self.data.len());
        let out = &self.data[self.at..self.at + n];
        self.at += n;
        out
    }

    pub(super) fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }

    pub(super) fn u16(&mut self) -> u16 {
        u16::from_be_bytes(self.take(2).try_into().expect("two"))
    }

    pub(super) fn i16(&mut self) -> i16 {
        i16::from_be_bytes(self.take(2).try_into().expect("two"))
    }

    pub(super) fn u32(&mut self) -> u32 {
        u32::from_be_bytes(self.take(4).try_into().expect("four"))
    }

    pub(super) fn i32(&mut self) -> i32 {
        i32::from_be_bytes(self.take(4).try_into().expect("four"))
    }
}
