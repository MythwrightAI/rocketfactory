//! One deflate block (RFC 1951, 3.2.3 to 3.2.7): its tokens sent stored, with the fixed codes, or with codes made for
//! them, whichever is fewest bits.

use super::bits::Bits;
use super::huffman::{codes, lengths};
use super::lz77::Token;

/// Each length code from 257: the least length it stands for and its extra bits.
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

/// Each distance code: the least distance it stands for and its extra bits.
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

/// The order the code lengths' own code lengths are sent in.
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

const END: usize = 256;

/// The code of `length` (from 257) and its extra bits' value.
fn length_code(length: u16) -> (usize, u32) {
    let i = LENGTHS.partition_point(|(base, _)| *base <= length) - 1;
    (257 + i, u32::from(length - LENGTHS[i].0))
}

/// The code of `distance` and its extra bits' value.
fn distance_code(distance: u16) -> (usize, u32) {
    let i = DISTANCES.partition_point(|(base, _)| *base <= distance) - 1;
    (i, u32::from(distance - DISTANCES[i].0))
}

/// A code: each symbol's length and its bits, reversed.
struct Code {
    lengths: Vec<u8>,
    codes: Vec<u16>,
}

impl Code {
    fn of(lengths: Vec<u8>) -> Self {
        let codes = codes(&lengths);
        Self { lengths, codes }
    }

    fn send(&self, bits: &mut Bits, symbol: usize) {
        bits.put(u32::from(self.codes[symbol]), u32::from(self.lengths[symbol]));
    }

    /// The bits `frequencies` cost in this code.
    fn cost(&self, frequencies: &[u32]) -> u64 {
        frequencies.iter().zip(&self.lengths).map(|(f, l)| u64::from(*f) * u64::from(*l)).sum()
    }
}

/// The fixed codes (RFC 1951, 3.2.6).
fn fixed() -> (Code, Code) {
    let literals = (0..288).map(|s| match s {
        0..=143 => 8,
        144..=255 => 9,
        256..=279 => 7,
        _ => 8,
    });
    (Code::of(literals.collect()), Code::of(vec![5; 30]))
}

/// `frequencies` with two symbols used at least, as a decoder needs of a code.
fn two_at_least(mut frequencies: Vec<u32>) -> Vec<u32> {
    for symbol in 0..2 {
        if frequencies.iter().filter(|f| **f > 0).count() < 2 && frequencies[symbol] == 0 {
            frequencies[symbol] = 1;
        }
    }
    frequencies
}

/// Sends `tokens`, which stand for `raw`, as one block of whichever kind costs least, the last of the stream when
/// `last` says so. Stored, a block holds at most 65,535 bytes, so a longer one is sent as several.
pub(crate) fn send(bits: &mut Bits, tokens: &[Token], raw: &[u8], last: bool) {
    let mut literals = vec![0u32; 286];
    let mut distances = vec![0u32; 30];
    let mut extra = 0u64;
    for token in tokens {
        if token.length == 0 {
            literals[usize::from(token.value)] += 1;
        } else {
            let (code, _) = length_code(token.length);
            let (far, _) = distance_code(token.value);
            literals[code] += 1;
            distances[far] += 1;
            extra += u64::from(LENGTHS[code - 257].1 + DISTANCES[far].1);
        }
    }
    literals[END] = 1;

    let (fixed_literals, fixed_distances) = fixed();
    let fixed_cost = 3 + fixed_literals.cost(&literals) + fixed_distances.cost(&distances) + extra;
    let dynamic = Dynamic::new(&literals, &distances);
    let dynamic_cost =
        3 + dynamic.header_cost() + dynamic.literals.cost(&literals) + dynamic.distances.cost(&distances) + extra;
    let pieces = raw.len().div_ceil(65_535).max(1) as u64;
    // Each piece: its three bits, the rest of its byte (seven at most), the length and its complement, the bytes.
    let stored_cost = pieces * (3 + 7 + 32) + 8 * raw.len() as u64;

    if stored_cost < fixed_cost.min(dynamic_cost) {
        stored(bits, raw, last);
        return;
    }
    bits.put(u32::from(last), 1);
    let (literal_code, distance_code_) = if fixed_cost <= dynamic_cost {
        bits.put(1, 2);
        (fixed_literals, fixed_distances)
    } else {
        bits.put(2, 2);
        dynamic.send_header(bits);
        (dynamic.literals, dynamic.distances)
    };
    for token in tokens {
        if token.length == 0 {
            literal_code.send(bits, usize::from(token.value));
        } else {
            let (code, more) = length_code(token.length);
            literal_code.send(bits, code);
            bits.put(more, LENGTHS[code - 257].1);
            let (far, more) = distance_code(token.value);
            distance_code_.send(bits, far);
            bits.put(more, DISTANCES[far].1);
        }
    }
    literal_code.send(bits, END);
}

/// `raw` sent stored, in pieces of 65,535 bytes at most (one empty piece for nothing), the last of the stream when
/// `last` says so.
pub(crate) fn stored(bits: &mut Bits, raw: &[u8], last: bool) {
    let count = raw.len().div_ceil(65_535).max(1);
    for i in 0..count {
        let piece = &raw[(i * 65_535).min(raw.len())..((i + 1) * 65_535).min(raw.len())];
        bits.put(u32::from(last && i + 1 == count), 1);
        bits.put(0, 2);
        bits.align();
        let length = piece.len() as u16;
        bits.bytes(&length.to_le_bytes());
        bits.bytes(&(!length).to_le_bytes());
        bits.bytes(piece);
    }
}

/// Codes made for a block, and how their lengths are sent.
struct Dynamic {
    literals: Code,
    distances: Code,
    /// The code lengths, run-length coded: each a symbol 0 to 18 and its extra bits' value.
    runs: Vec<(usize, u32)>,
    lengths_code: Code,
    sent_literals: usize,
    sent_distances: usize,
    sent_lengths: usize,
}

impl Dynamic {
    fn new(literals: &[u32], distances: &[u32]) -> Self {
        let literals = Code::of(lengths(&two_at_least(literals.to_vec()), 15));
        let distances = Code::of(lengths(&two_at_least(distances.to_vec()), 15));
        let sent_literals = literals.lengths.iter().rposition(|l| *l > 0).map_or(257, |i| (i + 1).max(257));
        let sent_distances = distances.lengths.iter().rposition(|l| *l > 0).map_or(1, |i| i + 1);
        let all: Vec<u8> =
            literals.lengths[..sent_literals].iter().chain(&distances.lengths[..sent_distances]).copied().collect();
        let runs = runs(&all);
        let mut frequencies = vec![0u32; 19];
        runs.iter().for_each(|(symbol, _)| frequencies[*symbol] += 1);
        let lengths_code = Code::of(lengths(&two_at_least(frequencies), 7));
        let sent_lengths = ORDER.iter().rposition(|s| lengths_code.lengths[*s] > 0).map_or(4, |i| (i + 1).max(4));
        Self { literals, distances, runs, lengths_code, sent_literals, sent_distances, sent_lengths }
    }

    fn extra_bits(symbol: usize) -> u32 {
        match symbol {
            16 => 2,
            17 => 3,
            18 => 7,
            _ => 0,
        }
    }

    fn header_cost(&self) -> u64 {
        let runs: u64 = self
            .runs
            .iter()
            .map(|(s, _)| u64::from(self.lengths_code.lengths[*s]) + u64::from(Self::extra_bits(*s)))
            .sum();
        14 + 3 * self.sent_lengths as u64 + runs
    }

    fn send_header(&self, bits: &mut Bits) {
        bits.put((self.sent_literals - 257) as u32, 5);
        bits.put((self.sent_distances - 1) as u32, 5);
        bits.put((self.sent_lengths - 4) as u32, 4);
        for symbol in &ORDER[..self.sent_lengths] {
            bits.put(u32::from(self.lengths_code.lengths[*symbol]), 3);
        }
        for &(symbol, more) in &self.runs {
            self.lengths_code.send(bits, symbol);
            bits.put(more, Self::extra_bits(symbol));
        }
    }
}

/// Code lengths run-length coded: 16 repeats the one before 3 to 6 times, 17 sends 3 to 10 zeros, 18 sends 11 to 138.
fn runs(lengths: &[u8]) -> Vec<(usize, u32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lengths.len() {
        let length = lengths[i];
        let same = lengths[i..].iter().take_while(|l| **l == length).count();
        if length == 0 && same >= 3 {
            let n = same.min(138);
            out.push(if n >= 11 { (18, (n - 11) as u32) } else { (17, (n - 3) as u32) });
            i += n;
        } else if length != 0 && same >= 4 {
            out.push((usize::from(length), 0));
            let n = (same - 1).min(6);
            out.push((16, (n - 3) as u32));
            i += 1 + n;
        } else {
            out.push((usize::from(length), 0));
            i += 1;
        }
    }
    out
}
