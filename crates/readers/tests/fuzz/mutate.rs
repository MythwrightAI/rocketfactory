//! Mutations, each made with its format's structure in mind: a file's numbers are found where its format puts them,
//! and those are what is changed most, to the values readers get wrong (none, one, the most, the most a type holds,
//! one past what remains); its checksums are made again after, so a mutation reaches past the check that would stop
//! it. Bytes are also flipped, put in, taken out and cut, as any fuzzer does.

use rocketfactory_formats::Crc32;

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

    pub(crate) fn chance(&mut self, of: u64) -> bool {
        self.next().is_multiple_of(of)
    }
}

/// A number in a file: where it is, how many bytes, and in which order.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Field {
    pub(crate) at: usize,
    pub(crate) bytes: usize,
    pub(crate) big: bool,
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
        65_535,
        65_536,
        1 << 20,
        1 << 24,
        u64::from(u32::MAX),
        (random.next() & most).min(most),
    ];
    choices[random.below(choices.len())] & most
}

fn read(data: &[u8], field: Field) -> u64 {
    let bytes = &data[field.at..field.at + field.bytes];
    let ordered = |i: usize| if field.big { bytes[i] } else { bytes[field.bytes - 1 - i] };
    (0..field.bytes).fold(0, |v, i| v << 8 | u64::from(ordered(i)))
}

fn write(data: &mut [u8], field: Field, value: u64) {
    for i in 0..field.bytes {
        let byte = (value >> (8 * (field.bytes - 1 - i))) as u8;
        let at = if field.big { field.at + i } else { field.at + field.bytes - 1 - i };
        data[at] = byte;
    }
}

/// One field of `fields` set to an interesting value.
pub(crate) fn field(data: &mut [u8], fields: &[Field], random: &mut Random) {
    if fields.is_empty() {
        return;
    }
    let field = fields[random.below(fields.len())];
    if field.at + field.bytes > data.len() {
        return;
    }
    let held = read(data, field);
    let value = interesting(random, field.bytes, held, (data.len() - field.at) as u64);
    write(data, field, value);
}

/// A mutation of bytes alone, at random.
pub(crate) fn havoc(data: &mut Vec<u8>, random: &mut Random) {
    if data.is_empty() {
        data.push(random.next() as u8);
        return;
    }
    let at = random.below(data.len());
    match random.below(7) {
        0 => data[at] ^= 1 << random.below(8),
        1 => data[at] = [0, 0xff, 0x7f, 0x80, 1][random.below(5)],
        2 => data[at] = random.next() as u8,
        3 => {
            let n = 1 + random.below(16);
            data.splice(at..at, (0..n).map(|_| random.next() as u8));
        }
        4 => {
            let end = (at + 1 + random.below(64)).min(data.len());
            data.drain(at..end);
        }
        5 => data.truncate(at),
        _ => {
            let end = (at + 1 + random.below(64)).min(data.len());
            let copy = data[at..end].to_vec();
            let to = random.below(data.len());
            data.splice(to..to, copy);
        }
    }
}

/// A PNG's chunks: where each begins, its length and its type.
fn png_chunks(data: &[u8]) -> Vec<(usize, usize, [u8; 4])> {
    let mut out = Vec::new();
    let mut at = 8;
    while at + 12 <= data.len() {
        let length = u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]) as usize;
        let kind = [data[at + 4], data[at + 5], data[at + 6], data[at + 7]];
        if length > data.len() - at - 12 {
            break;
        }
        out.push((at, length, kind));
        at += 12 + length;
    }
    out
}

/// Every PNG chunk's checksum made again for its type and data.
fn png_checksums(data: &mut [u8]) {
    for (at, length, _) in png_chunks(data) {
        let crc = Crc32::new().update(&data[at + 4..at + 8 + length]).value();
        data[at + 8 + length..at + 12 + length].copy_from_slice(&crc.to_be_bytes());
    }
}

/// A mutation of a PNG made with its chunks in mind.
pub(crate) fn png(data: &mut Vec<u8>, random: &mut Random) {
    let chunks = png_chunks(data);
    match random.below(6) {
        // A number: a chunk's length, or one of the header's.
        0 | 1 => {
            let mut fields: Vec<Field> =
                chunks.iter().map(|(at, _, _)| Field { at: *at, bytes: 4, big: true }).collect();
            if let Some(&(at, _, _)) = chunks.first() {
                for (offset, bytes) in [(8, 4), (12, 4), (16, 1), (17, 1), (18, 1), (19, 1), (20, 1)] {
                    fields.push(Field { at: at + offset, bytes, big: true });
                }
            }
            field(data, &fields, random);
        }
        // A byte within a chunk's data, the image data's compressed stream most of all.
        2 => {
            let idat: Vec<_> = chunks.iter().filter(|c| &c.2 == b"IDAT" && c.1 > 0).collect();
            let pool =
                if idat.is_empty() || random.chance(4) { chunks.iter().filter(|c| c.1 > 0).collect() } else { idat };
            if let Some(&&(at, length, _)) = pool.get(random.below(pool.len())) {
                let i = at + 8 + random.below(length);
                data[i] = if random.chance(2) { data[i] ^ (1 << random.below(8)) } else { random.next() as u8 };
            }
        }
        // A chunk taken out, given twice, or a new one of a type no reader knows put in.
        3 => {
            if let Some(&(at, length, _)) = chunks.get(random.below(chunks.len())) {
                let chunk = data[at..at + 12 + length].to_vec();
                if random.chance(2) {
                    data.drain(at..at + 12 + length);
                } else {
                    data.splice(at..at, chunk);
                }
            }
        }
        4 => {
            if let Some(&(at, _, _)) = chunks.get(1 + random.below(chunks.len().saturating_sub(1))) {
                let kinds: [&[u8; 4]; 7] = [b"iCCP", b"gAMA", b"cHRM", b"sRGB", b"zzZZ", b"QQQQ", b"tEXt"];
                let kind = kinds[random.below(kinds.len())];
                let body: Vec<u8> = (0..random.below(40)).map(|_| random.next() as u8).collect();
                let mut chunk = (body.len() as u32).to_be_bytes().to_vec();
                chunk.extend(kind);
                chunk.extend(&body);
                chunk.extend([0; 4]);
                data.splice(at..at, chunk);
            }
        }
        _ => havoc(data, random),
    }
    // Most mutations keep the checksums whole, so the reader goes past them.
    if !random.chance(8) {
        png_checksums(data);
    }
}

/// A TIFF's numbers: its header's directory place, the entry count, and each entry's tag, type, count and value.
fn tiff_fields(data: &[u8]) -> Vec<Field> {
    let big = data.starts_with(b"MM");
    let mut fields = vec![Field { at: 4, bytes: 4, big }];
    if data.len() < 8 {
        return fields;
    }
    let get = |at: usize, n: usize| -> Option<u64> {
        let bytes = data.get(at..at + n)?;
        Some(if big {
            bytes.iter().fold(0, |v, b| v << 8 | u64::from(*b))
        } else {
            bytes.iter().rev().fold(0, |v, b| v << 8 | u64::from(*b))
        })
    };
    let within = |at: u64| usize::try_from(at).ok().filter(|at| *at <= data.len());
    let Some(ifd) = get(4, 4).and_then(within) else { return fields };
    let Some(count) = get(ifd, 2) else { return fields };
    fields.push(Field { at: ifd, bytes: 2, big });
    for i in 0..count.min(64) as usize {
        let at = ifd + 2 + i * 12;
        if at + 12 > data.len() {
            break;
        }
        for (offset, bytes) in [(0, 2), (2, 2), (4, 4), (8, 4), (8, 2)] {
            fields.push(Field { at: at + offset, bytes, big });
        }
        // The values an entry points at, for the entries whose values are strips' places and lengths.
        let (tag, kind, n, value) = (get(at, 2), get(at + 2, 2), get(at + 4, 4), get(at + 8, 4));
        if let (Some(273 | 279), Some(4), Some(n), Some(value)) = (tag, kind, n, value)
            && n > 1
            && let Some(value) = within(value)
        {
            for j in 0..n.min(8) as usize {
                fields.push(Field { at: value + j * 4, bytes: 4, big });
            }
        }
    }
    fields
}

/// A mutation of a TIFF made with its directory in mind.
pub(crate) fn tiff(data: &mut Vec<u8>, random: &mut Random) {
    match random.below(5) {
        0..=2 => {
            let fields: Vec<Field> = tiff_fields(data).into_iter().filter(|f| f.at + f.bytes <= data.len()).collect();
            field(data, &fields, random);
        }
        // An entry made one number of four bytes, whatever it was, so a field kept in two can say more than two hold.
        3 => {
            let big = data.starts_with(b"MM");
            let entries: Vec<usize> = tiff_fields(data)
                .into_iter()
                .skip(2)
                .step_by(5)
                .map(|f| f.at)
                .filter(|at| at + 12 <= data.len())
                .collect();
            if !entries.is_empty() {
                let at = entries[random.below(entries.len())];
                let value = interesting(random, 4, 0, data.len() as u64);
                for (offset, bytes, value) in [(2, 2, 4), (4, 4, 1), (8, 4, value)] {
                    write(data, Field { at: at + offset, bytes, big }, value);
                }
            }
        }
        _ => havoc(data, random),
    }
}

/// The layered format's numbers: its header's, its sections' lengths, and in the layer information each record's
/// edges, channel ids and lengths, blend key, flags, extra data's lengths, and each channel's compression word.
fn psd_fields(data: &[u8]) -> (Vec<Field>, Vec<usize>) {
    let mut rects = Vec::new();
    let mut fields: Vec<Field> = [(4, 2), (12, 2), (14, 4), (18, 4), (22, 2), (24, 2)]
        .iter()
        .map(|&(at, bytes)| Field { at, bytes, big: true })
        .collect();
    let get = |at: usize| -> Option<usize> {
        let b = data.get(at..at + 4)?;
        usize::try_from(u32::from_be_bytes([b[0], b[1], b[2], b[3]])).ok().filter(|length| *length <= data.len())
    };
    let mut at = 26;
    for _ in 0..2 {
        fields.push(Field { at, bytes: 4, big: true });
        let Some(length) = get(at) else { return (fields, rects) };
        at += 4 + length;
    }
    // The layer and mask information, and within it the layer information.
    fields.push(Field { at, bytes: 4, big: true });
    let mut info = at + 4;
    fields.push(Field { at: info, bytes: 4, big: true });
    if data.get(info..info + 4).is_some_and(|l| l == [0, 0, 0, 0]) {
        // A 16-bit file's layers are in a tagged block after the global mask: its length and then the information.
        let global = info + 4;
        fields.push(Field { at: global, bytes: 4, big: true });
        let Some(length) = get(global) else { return (fields, rects) };
        let block = global + 4 + length;
        fields.push(Field { at: block + 8, bytes: 4, big: true });
        info = block + 12 - 4;
    }
    let mut at = info + 4;
    fields.push(Field { at, bytes: 2, big: true });
    let Some(count) = data.get(at..at + 2).map(|b| i16::from_be_bytes([b[0], b[1]]).unsigned_abs() as usize) else {
        return (fields, rects);
    };
    at += 2;
    for _ in 0..count.min(32) {
        rects.push(at);
        for i in 0..4 {
            fields.push(Field { at: at + i * 4, bytes: 4, big: true });
        }
        at += 16;
        let Some(channels) = data.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize) else {
            return (fields, rects);
        };
        fields.push(Field { at, bytes: 2, big: true });
        at += 2;
        for _ in 0..channels.min(8) {
            fields.push(Field { at, bytes: 2, big: true });
            fields.push(Field { at: at + 2, bytes: 4, big: true });
            at += 6;
        }
        // The blend key, opacity, clipping and flags, and the extra data's length.
        fields.push(Field { at: at + 4, bytes: 4, big: true });
        for i in 8..11 {
            fields.push(Field { at: at + i, bytes: 1, big: true });
        }
        fields.push(Field { at: at + 12, bytes: 4, big: true });
        let Some(extra) = get(at + 12) else { return (fields, rects) };
        // Within the extra data: the mask's length and fields, the blending ranges' length, the name's length.
        let e = at + 16;
        fields.push(Field { at: e, bytes: 4, big: true });
        if let Some(mask) = get(e) {
            if mask >= 16 {
                rects.push(e + 4);
                fields.extend((0..4).map(|i| Field { at: e + 4 + i * 4, bytes: 4, big: true }));
            }
            fields.extend((16..mask.min(20)).map(|i| Field { at: e + 4 + i, bytes: 1, big: true }));
            fields.push(Field { at: e + 4 + mask, bytes: 4, big: true });
            if let Some(ranges) = get(e + 4 + mask) {
                fields.push(Field { at: e + 8 + mask + ranges, bytes: 1, big: true });
            }
        }
        at += 16 + extra;
    }
    // The first channels' compression words.
    for i in 0..8 {
        fields.push(Field { at: at + i * 2, bytes: 2, big: true });
    }
    (fields, rects)
}

/// A mutation of a layered document made with its sections in mind.
pub(crate) fn psd(data: &mut Vec<u8>, random: &mut Random) {
    let (fields, rects) = psd_fields(data);
    match random.below(6) {
        0..=2 => {
            let fields: Vec<Field> = fields.into_iter().filter(|f| f.at + f.bytes <= data.len()).collect();
            field(data, &fields, random);
        }
        // A layer's or a mask's four edges at once: the whole plane, or all of one side of it and little or none of
        // the other, which no change of one edge comes to.
        3 => {
            let rects: Vec<usize> = rects.into_iter().filter(|at| at + 16 <= data.len()).collect();
            if !rects.is_empty() {
                let at = rects[random.below(rects.len())];
                let little = random.below(3) as i32;
                let edges = match random.below(5) {
                    0 => [i32::MIN, i32::MIN, i32::MAX, i32::MAX],
                    1 => [i32::MIN, 0, i32::MAX, little],
                    2 => [0, i32::MIN, little, i32::MAX],
                    3 => [0, 0, 1 << random.below(21), little],
                    _ => [0, 0, little, 1 << random.below(21)],
                };
                for (i, edge) in edges.into_iter().enumerate() {
                    data[at + i * 4..at + i * 4 + 4].copy_from_slice(&edge.to_be_bytes());
                }
            }
        }
        4 => {
            // A key of a kind of layer or block nothing reads, or that a block is read by, put where a blend key or a tagged block's key is.
            let keys: [&[u8; 4]; 12] = [
                b"lsct", b"Lr32", b"pass", b"SoLd", b"levl", b"8B64", b"knko", b"brst", b"lyid", b"Layr", b"Mtrn",
                b"Lr16",
            ];
            let key = keys[random.below(keys.len())];
            let found = data.windows(4).enumerate().filter(|(_, w)| *w == b"8BIM").map(|(i, _)| i).nth(random.below(8));
            if let Some(at) = found.filter(|at| at + 8 <= data.len()) {
                data[at + 4..at + 8].copy_from_slice(key);
            }
        }
        _ => havoc(data, random),
    }
}

/// Where a piece of a text begins and where it ends.
type Piece = (usize, usize);

/// The numbers of a text, those within its quotes too, and its things between braces, each with what is inside them.
fn pieces(data: &[u8]) -> (Vec<Piece>, Vec<Piece>) {
    let (mut numbers, mut things, mut open) = (Vec::new(), Vec::new(), Vec::new());
    let mut at = 0;
    while at < data.len() {
        let long = data[at..].iter().take_while(|b| b.is_ascii_digit() || matches!(b, b'-' | b'.')).count();
        match data[at] {
            _ if long > 0 => {
                numbers.push((at, at + long));
                at += long;
                continue;
            }
            b'{' => open.push(at),
            b'}' => things.extend(open.pop().map(|from| (from, at + 1))),
            _ => {}
        }
        at += 1;
    }
    (numbers, things)
}

/// A mutation of a timeline's document that leaves it JSON, mostly: a number in the place of another, a thing said
/// twice, left out, or put where another was.
pub(crate) fn timeline(data: &mut Vec<u8>, random: &mut Random) {
    let (numbers, things) = pieces(data);
    let any = |random: &mut Random, of: &[Piece]| of.get(random.below(of.len())).copied();
    match random.below(8) {
        0..=3 => {
            let Some((from, to)) = any(random, &numbers) else { return };
            let held: i64 = std::str::from_utf8(&data[from..to]).ok().and_then(|it| it.parse().ok()).unwrap_or(1);
            let other = any(random, &numbers).map(|(from, to)| data[from..to].to_vec()).unwrap_or_default();
            let near =
                [held.wrapping_add(1), held.wrapping_sub(1), held.wrapping_neg(), held.wrapping_mul(2), held / 2];
            // The most a clock, a track, a source's rate, an id and a whole number may be, and one past each.
            let most = [20, 24, 25, 36, 41, 52, 62, 63].map(|bits| (1_u64 << bits) as i64);
            let new = match random.below(6) {
                0 => near[random.below(near.len())].to_string(),
                1 => most[random.below(most.len())].wrapping_sub(random.below(3) as i64 - 1).to_string(),
                2 => random.below(4).to_string(),
                3 => held.wrapping_add(random.below(4_001) as i64 - 2_000).to_string(),
                4 => ["1e308", "-1e-320", "1e999", "0.1", "-0.0", "1001", "30000"][random.below(7)].to_owned(),
                _ => {
                    data.splice(from..to, other);
                    return;
                }
            };
            data.splice(from..to, new.into_bytes());
        }
        // Once more, after itself.
        4 => {
            let Some((from, to)) = any(random, &things).filter(|(from, to)| to - from < 4_096) else { return };
            let again = [b",", &data[from..to]].concat();
            data.splice(to..to, again);
        }
        // Left out, with the comma after it or before.
        5 => {
            let Some((mut from, mut to)) = any(random, &things) else { return };
            if data.get(to) == Some(&b',') {
                to += 1;
            } else if from > 0 && data[from - 1] == b',' {
                from -= 1;
            }
            data.drain(from..to);
        }
        6 => {
            let (Some(one), Some((from, to))) = (any(random, &things), any(random, &things)) else { return };
            let other = data[one.0..one.1].to_vec();
            if other.len() < 4_096 {
                data.splice(from..to, other);
            }
        }
        _ => havoc(data, random),
    }
}

/// Words an SVG reader has to take care with: ones that begin or end what it reads, refer to what it is in, or are
/// numbers at the ends of what a number is.
const WORDS: &[&str] = &[
    "<use href=\"#a\"/>",
    "<g id=\"a\">",
    "</g>",
    "<g transform=\"scale(0)\">",
    "<rect width=\"9\" height=\"9\"/>",
    "<symbol id=\"a\" viewBox=\"0 0 1 1\">",
    "<style>*{fill:red}",
    "<script>",
    "<!--",
    "-->",
    "<![CDATA[",
    "]]>",
    "<!DOCTYPE svg [",
    "<?x ",
    "&#x41;",
    "&lt;",
    "&",
    "\"",
    "'",
    "{",
    "}",
    "/*",
    "@media{",
    "url(#a)",
    "#a",
    "%",
    "em",
    "mm",
    "e",
    "-",
    ".",
    ",",
    "a5 5 0 1 1 9 9",
    "A0 1 0 00",
    "z",
    "M",
    "t",
    "matrix(1e300 0 0 1e300 0 0)",
    "skewX(90)",
    "rotate(1e18)",
    "\u{feff}",
    "é",
];
const NUMBERS: &[&str] = &[
    "0",
    "-0",
    "-1",
    "1e-320",
    "1e999",
    "-1e308",
    "4294967296",
    "4294967297",
    "1e9",
    "0.0000001",
    "1e",
    ".",
    "1e+",
    "16777216",
    "00000000000000000000000000000000000001",
];

/// A mutation of an SVG: a number in it made another, a word put in, an element written again and again, a value put in
/// another's place, a name made another's, or its bytes alone.
pub(crate) fn svg(data: &mut Vec<u8>, random: &mut Random) {
    // Where a run of the bytes `of` begins and ends, one at random.
    let run = |data: &[u8], random: &mut Random, of: &dyn Fn(u8) -> bool| {
        let starts: Vec<usize> = (0..data.len()).filter(|&i| of(data[i]) && (i == 0 || !of(data[i - 1]))).collect();
        let start = *starts.get(random.below(starts.len()))?;
        Some((start, (start..data.len()).find(|&i| !of(data[i])).unwrap_or(data.len())))
    };
    let number = |b: u8| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+');
    match random.below(8) {
        0 | 1 => {
            if let Some((from, to)) = run(data, random, &number) {
                data.splice(from..to, NUMBERS[random.below(NUMBERS.len())].bytes());
            }
        }
        2 | 3 => {
            let at = random.below(data.len() + 1);
            data.splice(at..at, WORDS[random.below(WORDS.len())].bytes());
        }
        4 => {
            // From one "<" to another: an element, or part of some.
            if let Some((from, to)) = run(data, random, &|b| b != b'<') {
                let from = from.saturating_sub(1);
                let part: Vec<u8> = data[from..to].to_vec();
                let times = 1 << random.below(8);
                if part.len() * times < 1 << 16 {
                    let at = if random.chance(2) {
                        to
                    } else {
                        run(data, random, &|b| b != b'<').map_or(to, |(at, _)| at.saturating_sub(1))
                    };
                    data.splice(at..at, part.repeat(times));
                }
            }
        }
        5 => {
            let values = [run(data, random, &|b| b != b'"'), run(data, random, &|b| b != b'"')];
            if let [Some((from, to)), Some((other, end))] = values {
                let other = data[other..end].to_vec();
                data.splice(from..to, other);
            }
        }
        6 => {
            let names =
                [run(data, random, &|b| b.is_ascii_alphabetic()), run(data, random, &|b| b.is_ascii_alphabetic())];
            if let [Some((from, to)), Some((other, end))] = names {
                let other = data[other..end].to_vec();
                data.splice(from..to, other);
            }
        }
        _ => havoc(data, random),
    }
}

/// A box of a movie: where it begins, its header's length, its size, and the boxes it is within.
#[derive(Clone, Debug)]
struct Boxed {
    at: usize,
    header: usize,
    size: usize,
    within: Vec<usize>,
}

/// What comes before the boxes within a box of each name, for those that hold boxes.
fn holds(name: &[u8]) -> Option<usize> {
    match name {
        b"moov" | b"trak" | b"mdia" | b"minf" | b"dinf" | b"stbl" | b"edts" | b"udta" | b"mvex" => Some(0),
        b"stsd" | b"dref" => Some(8),
        b"avc1" | b"hvc1" | b"av01" | b"encv" => Some(78),
        b"mp4a" | b"enca" => Some(28),
        _ => None,
    }
}

/// A movie's boxes, as far as they are whole, each with the boxes it is within.
fn movie_boxes(data: &[u8]) -> Vec<Boxed> {
    fn walk(data: &[u8], from: usize, to: usize, within: &[usize], out: &mut Vec<Boxed>) {
        let mut at = from;
        while at + 8 <= to && out.len() < 4_096 {
            let small = u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]) as usize;
            let (size, header) = match small {
                0 => (to - at, 8),
                1 if at + 16 <= to => {
                    (u64::from_be_bytes(data[at + 8..at + 16].try_into().unwrap_or([0; 8])) as usize, 16)
                }
                small => (small, 8),
            };
            if size < header || at.saturating_add(size) > to {
                return;
            }
            let me = out.len();
            out.push(Boxed { at, header, size, within: within.to_vec() });
            if let Some(before) = holds(&data[at + 4..at + 8]) {
                let inner = [within, &[me]].concat();
                walk(data, at + header + before, at + size, &inner, out);
            }
            at += size;
        }
    }
    let mut out = Vec::new();
    walk(data, 0, data.len(), &[], &mut out);
    out
}

/// The sizes of `boxes` changed by `by`, as each says its size in 32 bits.
fn resize(data: &mut [u8], boxes: &[Boxed], within: &[usize], by: isize) {
    for &n in within {
        let at = boxes[n].at;
        let small = u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        if small > 1 {
            let new = (small as isize + by).max(0) as u32;
            data[at..at + 4].copy_from_slice(&new.to_be_bytes());
        }
    }
}

/// A mutation of a movie that keeps its boxes, mostly: a size, a count or an entry set to an edge value, and a box
/// given twice, taken out, or moved past the one after it, the boxes it is within made to hold it.
pub(crate) fn mp4(data: &mut Vec<u8>, random: &mut Random) {
    let boxes = movie_boxes(data);
    if boxes.is_empty() {
        havoc(data, random);
        return;
    }
    let pick = boxes[random.below(boxes.len())].clone();
    match random.below(10) {
        // Its size, or any number it holds: a leaf's every word.
        0..=4 => {
            let leaf = holds(&data[pick.at + 4..pick.at + 8]).is_none();
            let mut fields = vec![Field { at: pick.at, bytes: 4, big: true }];
            if leaf {
                let body = pick.at + pick.header;
                fields.extend((body..pick.at + pick.size - 3).step_by(4).map(|at| Field { at, bytes: 4, big: true }));
                fields.extend((body..pick.at + pick.size - 7).step_by(8).map(|at| Field { at, bytes: 8, big: true }));
            }
            field(data, &fields, random);
        }
        5 => {
            let again = data[pick.at..pick.at + pick.size].to_vec();
            let end = pick.at + pick.size;
            resize(data, &boxes, &pick.within, pick.size as isize);
            data.splice(end..end, again);
        }
        6 => {
            resize(data, &boxes, &pick.within, -(pick.size as isize));
            data.drain(pick.at..pick.at + pick.size);
        }
        7 => {
            let next = boxes.iter().find(|it| it.at == pick.at + pick.size && it.within == pick.within);
            if let Some(next) = next {
                let (a, b) = (data[pick.at..pick.at + pick.size].to_vec(), data[next.at..next.at + next.size].to_vec());
                data.splice(pick.at..next.at + next.size, [b, a].concat());
            }
        }
        _ => havoc(data, random),
    }
}
