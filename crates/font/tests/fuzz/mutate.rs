//! Mutations made with a font's structure in mind: the directory's records, a collection's places of faces, and the
//! numbers inside each table are found where the format puts them, and changed most, to the values a reader gets wrong
//! (none, one, the most, one past what remains); records are swapped, doubled and given other tags. Bytes are also
//! flipped, put in, taken out and cut, as any fuzzer does.

/// The same numbers on every machine and every target: SplitMix64.
pub(crate) struct Random(u64);

impl Random {
    pub(crate) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number below `n` (0 for none).
    pub(crate) fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
}

/// The values a reader is most likely to get wrong for a field of `bytes`, beside a value near what it held.
fn interesting(random: &mut Random, bytes: usize, held: u64, remaining: u64) -> u64 {
    let most = if bytes >= 8 { u64::MAX } else { (1u64 << (bytes * 8)) - 1 };
    let choices = [
        0,
        1,
        2,
        most,
        most >> 1,
        (most >> 1) + 1,
        held.wrapping_add(1),
        held.wrapping_sub(1),
        held.wrapping_mul(2),
        held / 2,
        remaining,
        remaining + 1,
        16,
        255,
        256,
        0xFFFF,
        0x10_FFFF,
        0x11_0000,
        16_384,
        16_385,
    ];
    choices[random.below(choices.len())] & most
}

fn get(bytes: &[u8], at: usize, n: usize) -> Option<u64> {
    bytes.get(at..at.checked_add(n)?).map(|it| it.iter().fold(0, |v, b| (v << 8) | u64::from(*b)))
}

fn put(bytes: &mut [u8], at: usize, n: usize, value: u64) {
    if let Some(field) = at.checked_add(n).and_then(|end| bytes.get_mut(at..end)) {
        for (i, b) in field.iter_mut().enumerate() {
            *b = (value >> (8 * (n - 1 - i))) as u8;
        }
    }
}

/// Where each face's directory begins.
fn directories(bytes: &[u8]) -> Vec<usize> {
    if bytes.starts_with(b"ttcf") {
        let count = get(bytes, 8, 4).unwrap_or(0).min(64) as usize;
        (0..count).filter_map(|i| get(bytes, 12 + 4 * i, 4)).map(|at| at as usize).collect()
    } else {
        vec![0]
    }
}

/// Every record of every face: where it is in the file, and its table's place and length.
fn records(bytes: &[u8]) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for directory in directories(bytes) {
        let count = get(bytes, directory.saturating_add(4), 2).unwrap_or(0) as usize;
        for i in 0..count.min(256) {
            let record = directory.saturating_add(12 + 16 * i);
            if let (Some(place), Some(length)) =
                (get(bytes, record.saturating_add(8), 4), get(bytes, record.saturating_add(12), 4))
            {
                out.push((record, place as usize, length as usize));
            }
        }
    }
    out
}

const TAGS: [&[u8; 4]; 14] = [
    b"head", b"maxp", b"hhea", b"hmtx", b"vhea", b"vmtx", b"VORG", b"OS/2", b"post", b"name", b"cmap", b"glyf",
    b"loca", b"CFF ",
];

/// One mutation of a font.
pub(crate) fn font(bytes: &mut Vec<u8>, random: &mut Random) {
    let records = records(bytes);
    let len = bytes.len() as u64;
    match random.below(10) {
        // A record's place or length.
        0 if !records.is_empty() => {
            let (record, ..) = records[random.below(records.len())];
            let at = record.saturating_add(8 + 4 * random.below(2));
            let held = get(bytes, at, 4).unwrap_or(0);
            put(bytes, at, 4, interesting(random, 4, held, len));
        }
        // A record's tag: another's, so a table is given twice or is missing.
        1 if !records.is_empty() => {
            let (record, ..) = records[random.below(records.len())];
            let tag = TAGS[random.below(TAGS.len())];
            if let Some(field) = record.checked_add(4).and_then(|end| bytes.get_mut(record..end)) {
                field.copy_from_slice(tag);
            }
        }
        // Two records' tables swapped.
        2 if records.len() > 1 => {
            let (a, ..) = records[random.below(records.len())];
            let (b, ..) = records[random.below(records.len())];
            for at in [8, 12] {
                let (a, b) = (a.saturating_add(at), b.saturating_add(at));
                let (x, y) = (get(bytes, a, 4).unwrap_or(0), get(bytes, b, 4).unwrap_or(0));
                put(bytes, a, 4, y);
                put(bytes, b, 4, x);
            }
        }
        // The count of tables, or of faces and their places.
        3 => {
            let directories = directories(bytes);
            let at = if bytes.starts_with(b"ttcf") && random.below(2) == 0 {
                8 + 4 * random.below(directories.len() + 1)
            } else {
                directories.get(random.below(directories.len())).copied().unwrap_or(0).saturating_add(4)
            };
            let n = if at < 12 + 4 * directories.len() && bytes.starts_with(b"ttcf") { 4 } else { 2 };
            let held = get(bytes, at, n).unwrap_or(0);
            put(bytes, at, n, interesting(random, n, held, len));
        }
        // A number inside a table: a u16 or a u32 at an even place, most often near its start.
        4..=7 if !records.is_empty() => {
            let (_, place, length) = records[random.below(records.len())];
            if length >= 2 {
                // A place and a length are the file's own, so they may sum past what a 32-bit place can say.
                let reach = if random.below(3) == 0 { length } else { length.min(64) };
                let at = place.saturating_add(2 * random.below(reach / 2));
                let n = if random.below(3) == 0 { 4 } else { 2 };
                let held = get(bytes, at, n).unwrap_or(0);
                let remaining = place.saturating_add(length).saturating_sub(at) as u64;
                put(bytes, at, n, interesting(random, n, held, remaining));
            }
        }
        // A byte of the outlines set to a value a reader gets wrong, anywhere in them: a glyph's counts and flags, a
        // component's glyph and arguments, a charstring's operators and operands, a subroutine's number.
        8 if random.below(2) == 0 && !records.is_empty() => {
            let outlines: Vec<_> = records
                .iter()
                .filter(|(record, ..)| {
                    bytes
                        .get(*record..record.saturating_add(4))
                        .is_some_and(|tag| [b"glyf", b"loca", b"CFF "].iter().any(|it| tag == *it))
                })
                .copied()
                .collect();
            let chosen = if outlines.is_empty() { &records } else { &outlines };
            let (_, place, length) = chosen[random.below(chosen.len())];
            if length >= 1 {
                let at = place.saturating_add(random.below(length));
                let held = get(bytes, at, 1).unwrap_or(0);
                let remaining = place.saturating_add(length).saturating_sub(at) as u64;
                put(bytes, at, 1, interesting(random, 1, held, remaining));
            }
        }
        // A byte flipped.
        8 if !bytes.is_empty() => {
            let at = random.below(bytes.len());
            bytes[at] ^= 1 << random.below(8);
        }
        // Bytes put in, taken out, or the file cut.
        _ => match random.below(3) {
            0 => {
                let at = random.below(bytes.len() + 1);
                let n = 1 + random.below(8);
                bytes.splice(at..at, std::iter::repeat_n(random.below(256) as u8, n));
            }
            1 if !bytes.is_empty() => {
                let at = random.below(bytes.len());
                let end = (at + 1 + random.below(8)).min(bytes.len());
                bytes.drain(at..end);
            }
            _ => bytes.truncate(random.below(bytes.len() + 1)),
        },
    }
}
