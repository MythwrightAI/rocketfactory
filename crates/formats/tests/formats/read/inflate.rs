//! Inflate (RFC 1951) and zlib's stream (RFC 1950), for the tests alone (the module above says why).

use rocketfactory_formats::Adler32;

struct BitsIn<'a> {
    data: &'a [u8],
    at: usize,
    bit: u32,
}

impl BitsIn<'_> {
    fn bit(&mut self) -> u32 {
        let byte = *self.data.get(self.at).expect("the stream ends early");
        let bit = u32::from(byte >> self.bit) & 1;
        self.bit += 1;
        if self.bit == 8 {
            (self.bit, self.at) = (0, self.at + 1);
        }
        bit
    }

    fn bits(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |value, i| value | (self.bit() << i))
    }

    fn align(&mut self) {
        if self.bit > 0 {
            (self.bit, self.at) = (0, self.at + 1);
        }
    }
}

/// A canonical code, read a bit at a time: how many codes of each length, and the symbols in code order.
struct Code {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Code {
    fn new(lengths: &[u8]) -> Self {
        let mut counts = [0u16; 16];
        lengths.iter().for_each(|l| counts[usize::from(*l)] += 1);
        counts[0] = 0;
        // No more codes of a length than its bits hold, given those shorter: an over-full code is refused.
        let mut left: i32 = 1;
        for count in &counts[1..] {
            left = left * 2 - i32::from(*count);
            assert!(left >= 0, "an over-subscribed code: {lengths:?}");
        }
        let mut symbols = Vec::new();
        for length in 1..16u8 {
            symbols.extend((0..lengths.len()).filter(|s| lengths[*s] == length).map(|s| s as u16));
        }
        Self { counts, symbols }
    }

    fn decode(&self, bits: &mut BitsIn<'_>) -> u16 {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for length in 1..16 {
            code |= bits.bit() as i32;
            let count = i32::from(self.counts[length]);
            if code - first < count {
                return self.symbols[(index + code - first) as usize];
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        panic!("no code of 15 bits or fewer matches");
    }
}

const LENGTH_BASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u32; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u32; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// What kinds of block a stream used: stored, fixed, dynamic.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Kinds(pub(crate) [usize; 3]);

/// A raw deflate stream inflated, and how many blocks of each kind it had; it must end where the data ends.
pub(crate) fn inflate(data: &[u8]) -> (Vec<u8>, Kinds) {
    let mut bits = BitsIn { data, at: 0, bit: 0 };
    let mut out = Vec::new();
    let mut kinds = Kinds::default();
    loop {
        let last = bits.bits(1) == 1;
        let kind = bits.bits(2);
        assert!(kind < 3, "block type 3 is reserved");
        kinds.0[kind as usize] += 1;
        if kind == 0 {
            bits.align();
            let length = u16::from_le_bytes([data[bits.at], data[bits.at + 1]]);
            let complement = u16::from_le_bytes([data[bits.at + 2], data[bits.at + 3]]);
            assert_eq!(length, !complement, "a stored block's length and its complement");
            out.extend_from_slice(&data[bits.at + 4..bits.at + 4 + usize::from(length)]);
            bits.at += 4 + usize::from(length);
        } else {
            let (literals, distances) = if kind == 1 { fixed() } else { dynamic(&mut bits) };
            loop {
                let symbol = literals.decode(&mut bits);
                match symbol {
                    0..=255 => out.push(symbol as u8),
                    256 => break,
                    _ => {
                        let i = usize::from(symbol - 257);
                        assert!(i < 29, "length symbol {symbol}");
                        let length = usize::from(LENGTH_BASE[i]) + bits.bits(LENGTH_EXTRA[i]) as usize;
                        let d = usize::from(distances.decode(&mut bits));
                        assert!(d < 30, "distance symbol {d}");
                        let distance = usize::from(DISTANCE_BASE[d]) + bits.bits(DISTANCE_EXTRA[d]) as usize;
                        assert!(distance <= out.len() && distance <= 32_768, "a distance of {distance} back");
                        for _ in 0..length {
                            out.push(out[out.len() - distance]);
                        }
                    }
                }
            }
        }
        if last {
            break;
        }
    }
    bits.align();
    assert_eq!(bits.at, data.len(), "the stream ends where its data does");
    (out, kinds)
}

fn fixed() -> (Code, Code) {
    let literals: Vec<u8> = (0..288)
        .map(|s| {
            if s < 144 {
                8
            } else if s < 256 {
                9
            } else if s < 280 {
                7
            } else {
                8
            }
        })
        .collect();
    (Code::new(&literals), Code::new(&[5; 30]))
}

fn dynamic(bits: &mut BitsIn<'_>) -> (Code, Code) {
    let literals = bits.bits(5) as usize + 257;
    let distances = bits.bits(5) as usize + 1;
    let sent = bits.bits(4) as usize + 4;
    let mut lengths_lengths = [0u8; 19];
    for symbol in &[16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15][..sent] {
        lengths_lengths[*symbol] = bits.bits(3) as u8;
    }
    assert!(lengths_lengths.iter().all(|l| *l <= 7), "a code length's code longer than 7 bits");
    let code = Code::new(&lengths_lengths);
    let mut lengths = Vec::with_capacity(literals + distances);
    while lengths.len() < literals + distances {
        match code.decode(bits) {
            n @ 0..=15 => lengths.push(n as u8),
            16 => {
                let last = *lengths.last().expect("a length to repeat");
                (0..3 + bits.bits(2)).for_each(|_| lengths.push(last));
            }
            17 => (0..3 + bits.bits(3)).for_each(|_| lengths.push(0)),
            _ => (0..11 + bits.bits(7)).for_each(|_| lengths.push(0)),
        }
    }
    assert_eq!(lengths.len(), literals + distances, "code lengths run past their count");
    (Code::new(&lengths[..literals]), Code::new(&lengths[literals..]))
}

/// A zlib stream's data: its header checked, inflated, its Adler-32 checked.
pub(crate) fn unzlib(data: &[u8]) -> (Vec<u8>, Kinds) {
    assert_eq!(data[0], 0x78, "deflate with a 32 KiB window");
    assert_eq!(u16::from_be_bytes([data[0], data[1]]) % 31, 0, "the header's check");
    assert_eq!(data[1] & 0x20, 0, "no preset dictionary");
    let (out, kinds) = inflate(&data[2..data.len() - 4]);
    let adler = u32::from_be_bytes(data[data.len() - 4..].try_into().expect("four"));
    assert_eq!(adler, Adler32::of(&out), "the Adler-32 of what came out");
    (out, kinds)
}
