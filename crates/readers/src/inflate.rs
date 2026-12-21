//! Inflate (RFC 1951) inside zlib's wrapper (RFC 1950), held to the bytes a header says the stream holds.
//!
//! Each code is decoded a bit at a time against its counts of codes of each length, as RFC 1951's canonical codes
//! are defined (the way Mark Adler's `puff` does it): no table is built that a crafted length could overrun. The fixed
//! codes' tables are made once for every stream, so a stream's work is what its own bytes ask for: each bit read once,
//! each byte made once, and the code lengths its dynamic blocks give ([`Inflated::laid`]). The output
//! is never let grow past what the caller expects, so a stream that would inflate to more is refused as soon as it
//! tries, and one that inflates to less is refused at its end. The checksum after it must match what was made.

use std::sync::LazyLock;

use rocketfactory_formats::Adler32;

use crate::ReadError;
use crate::error::{corrupt, invalid};

/// The most bits a code has.
const MOST_BITS: usize = 15;

/// A stream inflated, and what it took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inflated {
    /// What it inflated to.
    pub bytes: Vec<u8>,
    /// The bytes it took, each bit of them read once.
    pub taken: usize,
    /// The code lengths laid into tables: beside the bits read and the bytes made, all the work there was.
    pub laid: u64,
}

/// The zlib stream at the start of `data`, inflated to exactly `expected` bytes and its Adler-32 checked. `format` names
/// the file in a refusal.
///
/// # Errors
///
/// [`ReadError::Corrupt`] for a header, block, code or checksum RFC 1950 and 1951 do not allow, a distance back past
/// what was made, and a stream that makes more or fewer bytes than expected; [`ReadError::Truncated`] where `data`
/// ends within it; a preset dictionary, which nothing here holds, is refused as not allowed.
pub fn zlib(data: &[u8], expected: usize, format: &'static str) -> Result<Inflated, ReadError> {
    let mut bytes = Vec::new();
    let (taken, laid) = zlib_into(data, &mut bytes, expected, format)?;
    Ok(Inflated { bytes, taken, laid })
}

/// The zlib stream at the start of `data`, inflated onto the end of `out`, as [`zlib`] does it, so that streams one
/// after another (a file's strips) are put in one buffer and none is held twice. Gives the bytes it took and the code
/// lengths it laid.
///
/// Every check counts from where this stream begins in `out`, never from `out`'s start: a distance may reach back only
/// into what this stream made, the room left and the final length are this stream's against `expected`, and the
/// checksum is over this stream's bytes. So a stream that reaches back into the one before it is refused, as it is
/// alone. `out` is reserved no more than [`zlib`] reserves; a caller that reserved it whole is not regrown. On a
/// refusal, `out` is cut back to where it stood.
///
/// # Errors
///
/// As [`zlib`].
pub fn zlib_into(
    data: &[u8],
    out: &mut Vec<u8>,
    expected: usize,
    format: &'static str,
) -> Result<(usize, u64), ReadError> {
    let begin = out.len();
    let capacity = expected.min(data.len().saturating_mul(1032));
    out.try_reserve_exact(capacity)?;
    let made = bands(data.iter().copied(), expected, 32768, format, |part| {
        out.try_reserve_exact(part.len())?;
        out.extend_from_slice(part);
        Ok(())
    });
    if made.is_err() {
        out.truncate(begin);
    }
    made
}

/// Deliver up to one band at a time. The caller discards all bands on any failure,
/// including a bad checksum. History and checksums always use the original filtered bytes.
pub(crate) fn bands(
    mut data: impl Iterator<Item = u8>,
    expected: usize,
    band: usize,
    format: &'static str,
    mut emit: impl FnMut(&mut [u8]) -> Result<(), ReadError>,
) -> Result<(usize, u64), ReadError> {
    let mut bits = Bits { data: &mut data, at: 0, held: 0, count: 0, format };
    let [cmf, flg] = bits.bytes("compressed data's header")?;
    if cmf & 0x0f != 8 || cmf >> 4 > 7 || (u16::from(cmf) << 8 | u16::from(flg)) % 31 != 0 {
        return corrupt(format, "compressed data has a header deflate's wrapper does not allow");
    }
    if flg & 0x20 != 0 {
        return invalid(format, "compressed data's preset dictionary", 1u8);
    }
    let mut state = State {
        bits,
        made: 0,
        laid: 0,
        expected,
        format,
        history: crate::error::buffer(expected.min(32768))?,
        out: Vec::new(),
        band,
        emit: &mut emit,
        sum: Adler32::new(),
    };
    loop {
        let last = state.bits.take(1)?;
        match state.bits.take(2)? {
            0 => state.stored()?,
            1 => state.codes(&FIXED.0, &FIXED.1)?,
            2 => {
                let (literals, distances) = state.dynamic()?;
                state.codes(&literals, &distances)?;
            }
            _ => return corrupt(format, "compressed data has a block of the type deflate reserves"),
        }
        if last == 1 {
            break;
        }
    }
    if state.made != expected {
        return corrupt(format, "compressed data inflates to fewer bytes than its header says it holds");
    }
    // The checksum begins on the next whole byte.
    state.bits.align();
    let sum = state.bits.bytes("compressed data's checksum")?;
    state.flush()?;
    if u32::from_be_bytes(sum) != state.sum.value() {
        return corrupt(format, "compressed data's checksum does not match what it inflates to");
    }
    Ok((state.bits.at, state.laid))
}

/// Bits taken from bytes, the lowest first. The bytes it holds are counted back when it is aligned.
struct Bits<'a> {
    data: &'a mut dyn Iterator<Item = u8>,
    at: usize,
    held: u32,
    count: u32,
    format: &'static str,
}

impl Bits<'_> {
    fn byte(&mut self, what: &'static str) -> Result<u8, ReadError> {
        let byte = self.data.next().ok_or(ReadError::Truncated { format: self.format, what })?;
        self.at += 1;
        Ok(byte)
    }

    fn bytes<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N], ReadError> {
        let mut bytes = [0; N];
        for byte in &mut bytes {
            *byte = self.byte(what)?;
        }
        Ok(bytes)
    }

    fn take(&mut self, n: u32) -> Result<u32, ReadError> {
        while self.count < n {
            let byte = self.byte("compressed data")?;
            self.held |= u32::from(byte) << self.count;
            self.count += 8;
        }
        let out = self.held & ((1u64 << n) - 1) as u32;
        self.held = if n == 32 { 0 } else { self.held >> n };
        self.count -= n;
        Ok(out)
    }

    /// Drops what is left of the byte under way.
    fn align(&mut self) {
        self.held = 0;
        self.count = 0;
    }
}

/// A canonical code: how many codes there are of each length, and the symbols in order of their codes.
struct Code {
    counts: [u16; MOST_BITS + 1],
    symbols: [u16; 288],
}

impl Code {
    /// The code of `lengths`, one for each symbol (0 for none). An over-subscribed set is refused; an incomplete one
    /// is let be, and a code it lacks is refused when read.
    fn new(lengths: &[u8], format: &'static str) -> Result<Self, ReadError> {
        let mut counts = [0u16; MOST_BITS + 1];
        for &length in lengths {
            counts[usize::from(length)] += 1;
        }
        let mut left: i32 = 1;
        for &count in &counts[1..] {
            left = (left << 1) - i32::from(count);
            if left < 0 {
                return corrupt(
                    format,
                    "compressed data has a code with more codes of some length than there is room for",
                );
            }
        }
        let mut offsets = [0u16; MOST_BITS + 2];
        for length in 1..=MOST_BITS {
            offsets[length + 1] = offsets[length] + counts[length];
        }
        let mut symbols = [0; 288];
        for (symbol, &length) in lengths.iter().enumerate() {
            if length != 0 {
                symbols[usize::from(offsets[usize::from(length)])] = symbol as u16;
                offsets[usize::from(length)] += 1;
            }
        }
        counts[0] = 0;
        Ok(Self { counts, symbols })
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, ReadError> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for length in 1..=MOST_BITS {
            code |= bits.take(1)? as i32;
            let count = i32::from(self.counts[length]);
            if code - count < first {
                return Ok(self.symbols[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        corrupt(bits.format, "compressed data has a code its tables do not hold")
    }
}

/// What each length symbol from 257 adds: its base and its extra bits.
const LENGTHS: [(u16, u32); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];
/// Each distance symbol's base and extra bits.
const DISTANCES: [(u16, u32); 30] = [
    (1, 0),
    (2, 0),
    (3, 0),
    (4, 0),
    (5, 1),
    (7, 1),
    (9, 2),
    (13, 2),
    (17, 3),
    (25, 3),
    (33, 4),
    (49, 4),
    (65, 5),
    (97, 5),
    (129, 6),
    (193, 6),
    (257, 7),
    (385, 7),
    (513, 8),
    (769, 8),
    (1025, 9),
    (1537, 9),
    (2049, 10),
    (3073, 10),
    (4097, 11),
    (6145, 11),
    (8193, 12),
    (12289, 12),
    (16385, 13),
    (24577, 13),
];

/// The fixed codes, made once: 8, 9, 7 and 8 bits over the literal and length symbols, 5 for every distance.
static FIXED: LazyLock<(Code, Code)> = LazyLock::new(|| {
    let mut lengths = [8u8; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    let code = |lengths: &[u8]| Code::new(lengths, "deflate").expect("the fixed codes' lengths leave no code out");
    (code(&lengths), code(&[5; 30]))
});

struct State<'a, 'o> {
    bits: Bits<'a>,
    history: Vec<u8>,
    out: Vec<u8>,
    band: usize,
    made: usize,
    sum: Adler32,
    emit: &'o mut dyn FnMut(&mut [u8]) -> Result<(), ReadError>,
    laid: u64,
    expected: usize,
    format: &'static str,
}

impl State<'_, '_> {
    fn push(&mut self, byte: u8) -> Result<(), ReadError> {
        if self.history.len() < 32768 {
            self.history.push(byte);
        } else {
            self.history[self.made % 32768] = byte;
        }
        self.made += 1;
        if self.out.len() == self.out.capacity() {
            self.out.try_reserve(1)?;
        }
        self.out.push(byte);
        if self.out.len() == self.band {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), ReadError> {
        if !self.out.is_empty() {
            self.sum = self.sum.update(&self.out);
            (self.emit)(&mut self.out)?;
            self.out.clear();
        }
        Ok(())
    }

    /// The code of `lengths`, counted.
    fn code(&mut self, lengths: &[u8]) -> Result<Code, ReadError> {
        self.laid += lengths.len() as u64;
        Code::new(lengths, self.format)
    }

    /// That `n` more bytes stay within what is expected.
    fn room(&self, n: usize) -> Result<(), ReadError> {
        if n > self.expected - self.made {
            return corrupt(self.format, "compressed data inflates to more bytes than its header says it holds");
        }
        Ok(())
    }

    fn stored(&mut self) -> Result<(), ReadError> {
        self.bits.align();
        let format = self.format;
        let header: [u8; 4] = self.bits.bytes("compressed data")?;
        let length = u16::from_le_bytes([header[0], header[1]]);
        if length != !u16::from_le_bytes([header[2], header[3]]) {
            return corrupt(format, "compressed data has a stored block whose length and its complement disagree");
        }
        let length = usize::from(length);
        self.room(length)?;
        for _ in 0..length {
            let byte = self.bits.byte("compressed data")?;
            self.push(byte)?;
        }
        Ok(())
    }

    fn dynamic(&mut self) -> Result<(Code, Code), ReadError> {
        const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
        let format = self.format;
        let literals = self.bits.take(5)? as usize + 257;
        let distances = self.bits.take(5)? as usize + 1;
        let codes = self.bits.take(4)? as usize + 4;
        if literals > 286 || distances > 30 {
            return corrupt(format, "compressed data has a block with more codes than deflate has symbols");
        }
        let mut lengths = [0u8; 19];
        for &symbol in &ORDER[..codes] {
            lengths[symbol] = self.bits.take(3)? as u8;
        }
        let code = self.code(&lengths)?;
        let mut all = crate::error::buffer(literals + distances)?;
        while all.len() < literals + distances {
            let symbol = code.decode(&mut self.bits)?;
            let (value, times) = match symbol {
                0..=15 => (symbol as u8, 1),
                16 => match all.last() {
                    Some(&previous) => (previous, 3 + self.bits.take(2)? as usize),
                    None => return corrupt(format, "compressed data repeats a length before any is given"),
                },
                17 => (0, 3 + self.bits.take(3)? as usize),
                _ => (0, 11 + self.bits.take(7)? as usize),
            };
            if all.len() + times > literals + distances {
                return corrupt(format, "compressed data repeats lengths past the codes its block declares");
            }
            all.extend(std::iter::repeat_n(value, times));
        }
        if all[256] == 0 {
            return corrupt(format, "compressed data has a block with no code for its end");
        }
        Ok((self.code(&all[..literals])?, self.code(&all[literals..])?))
    }

    fn codes(&mut self, literals: &Code, distances: &Code) -> Result<(), ReadError> {
        let format = self.format;
        loop {
            let symbol = literals.decode(&mut self.bits)?;
            match symbol {
                0..=255 => {
                    self.room(1)?;
                    self.push(symbol as u8)?;
                }
                256 => return Ok(()),
                _ => {
                    let (base, extra) = *LENGTHS.get(usize::from(symbol - 257)).ok_or(ReadError::Corrupt {
                        format,
                        what: "compressed data has a length symbol deflate does not have",
                    })?;
                    let length = usize::from(base) + self.bits.take(extra)? as usize;
                    let symbol = distances.decode(&mut self.bits)?;
                    let (base, extra) = *DISTANCES.get(usize::from(symbol)).ok_or(ReadError::Corrupt {
                        format,
                        what: "compressed data has a distance symbol deflate does not have",
                    })?;
                    let distance = usize::from(base) + self.bits.take(extra)? as usize;
                    if distance > self.made {
                        return corrupt(format, "compressed data reaches back past its start");
                    }
                    self.room(length)?;
                    for _ in 0..length {
                        self.push(self.history[(self.made - distance) % 32768])?;
                    }
                }
            }
        }
    }
}
