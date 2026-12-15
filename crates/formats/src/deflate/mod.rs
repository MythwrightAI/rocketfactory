//! Deflate (RFC 1951) and zlib's stream around it (RFC 1950), written here: what PNG's image data and TIFF's and the
//! layered format's compressed strips are.
//!
//! Input is taken a piece at a time and matched a megabyte at a time, each piece against the 32 KiB before it, so a
//! large image is compressed in a bounded window whatever its size. Each block of up to 16,384 tokens is sent
//! whichever way is fewest bits: stored, with the fixed codes, or with codes made for it, their lengths limited by
//! package-merge. No outside crate: the gate admits none for this (decision 0004), and a writer needs no more.

mod bits;
mod block;
mod huffman;
mod lz77;

use bits::Bits;
use lz77::{Effort, WINDOW};

use crate::crc::Adler32;

/// How hard to compress: 0 stores, 1 is fastest, 9 smallest. 6 is zlib's default and this one's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Level(u8);

impl Level {
    /// Stored: no compression, the fastest.
    pub const STORED: Self = Self(0);
    /// The usual balance.
    pub const DEFAULT: Self = Self(6);
    /// The smallest output, the slowest.
    pub const BEST: Self = Self(9);

    /// Level `level`, held to 0 to 9.
    #[must_use]
    pub const fn new(level: u8) -> Self {
        Self(if level > 9 { 9 } else { level })
    }

    /// Its number, 0 to 9.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// zlib's numbers for the level: good, lazy, nice, chain, and whether a match may wait.
    const fn effort(self) -> Effort {
        let (good, lazy, nice, chain, waits) = match self.0 {
            0 | 1 => (4, 4, 8, 4, false),
            2 => (4, 5, 16, 8, false),
            3 => (4, 6, 32, 32, false),
            4 => (4, 4, 16, 16, true),
            5 => (8, 16, 32, 32, true),
            6 => (8, 16, 128, 128, true),
            7 => (8, 32, 128, 256, true),
            8 => (32, 128, 258, 1024, true),
            _ => (32, 258, 258, 4096, true),
        };
        Effort { good, lazy, nice, chain, waits }
    }
}

impl Default for Level {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How much input is matched at once, beside the window before it.
const PIECE: usize = 1 << 20;
/// Tokens in a block at most.
const BLOCK: usize = 16_384;

/// A raw deflate stream, written as input comes.
#[derive(Debug)]
pub struct Deflater {
    level: Level,
    bits: Bits,
    window: Vec<u8>,
    pending: Vec<u8>,
}

impl Deflater {
    /// A stream compressed at `level`.
    #[must_use]
    pub fn new(level: Level) -> Self {
        Self { level, bits: Bits::default(), window: Vec::new(), pending: Vec::new() }
    }

    /// Takes in `data`, compressing each whole piece of it.
    pub fn write(&mut self, mut data: &[u8]) {
        while self.pending.len() + data.len() >= PIECE {
            let (now, later) = data.split_at(PIECE - self.pending.len());
            self.pending.extend_from_slice(now);
            data = later;
            self.piece(false);
        }
        self.pending.extend_from_slice(data);
    }

    /// The bytes of the stream finished so far, taken away.
    pub fn take(&mut self) -> Vec<u8> {
        self.bits.take()
    }

    /// Compresses what is left and ends the stream, giving its last bytes.
    #[must_use]
    pub fn finish(mut self) -> Vec<u8> {
        self.piece(true);
        self.bits.align();
        self.bits.take()
    }

    /// Compresses what is pending, a piece at most.
    fn piece(&mut self, last: bool) {
        let piece = std::mem::take(&mut self.pending);
        if self.level == Level::STORED {
            if !piece.is_empty() || last {
                block::stored(&mut self.bits, &piece, last);
            }
            return;
        }
        let start = self.window.len();
        let mut data = std::mem::take(&mut self.window);
        data.extend_from_slice(&piece);
        let tokens = lz77::tokens(&data, start, self.level.effort());
        let blocks: Vec<&[lz77::Token]> = tokens.chunks(BLOCK).collect();
        if blocks.is_empty() && last {
            block::send(&mut self.bits, &[], &[], true);
        }
        let mut at = start;
        for (i, tokens) in blocks.iter().enumerate() {
            let covered: usize = tokens.iter().map(|t| if t.length == 0 { 1 } else { usize::from(t.length) }).sum();
            block::send(&mut self.bits, tokens, &data[at..at + covered], last && i + 1 == blocks.len());
            at += covered;
        }
        let keep = data.len().saturating_sub(WINDOW);
        self.window = data.split_off(keep);
        self.pending = piece;
        self.pending.clear();
    }
}

/// A zlib stream: a two-byte header, the deflate stream, and the Adler-32 of what went in.
#[derive(Debug)]
pub struct Zlib {
    deflater: Deflater,
    adler: Adler32,
    header: bool,
}

impl Zlib {
    /// A stream compressed at `level`.
    #[must_use]
    pub fn new(level: Level) -> Self {
        Self { deflater: Deflater::new(level), adler: Adler32::new(), header: false }
    }

    /// Takes in `data`.
    pub fn write(&mut self, data: &[u8]) {
        self.adler = self.adler.update(data);
        self.deflater.write(data);
    }

    /// The bytes of the stream finished so far, taken away.
    pub fn take(&mut self) -> Vec<u8> {
        let mut out = self.header();
        out.extend(self.deflater.take());
        out
    }

    /// Ends the stream, giving its last bytes.
    #[must_use]
    pub fn finish(mut self) -> Vec<u8> {
        let mut out = self.header();
        let adler = self.adler.value();
        out.extend(self.deflater.finish());
        out.extend(adler.to_be_bytes());
        out
    }

    /// The header, the first time it is asked for: a 32 KiB window, the level said in two bits, and a check that
    /// makes the pair a multiple of 31.
    fn header(&mut self) -> Vec<u8> {
        if std::mem::replace(&mut self.header, true) {
            return Vec::new();
        }
        let said = match self.deflater.level.get() {
            0 | 1 => 0u16,
            2..=5 => 1,
            6 => 2,
            _ => 3,
        };
        let pair = (0x78u16 << 8) | (said << 6);
        let pair = pair + (31 - pair % 31) % 31;
        pair.to_be_bytes().to_vec()
    }
}

/// `data` as one zlib stream.
#[must_use]
pub fn zlib(data: &[u8], level: Level) -> Vec<u8> {
    let mut stream = Zlib::new(level);
    stream.write(data);
    stream.finish()
}
