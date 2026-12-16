//! Fonts written from values, for the tests: each table from the numbers it is to say, and a face or a collection from
//! its tables, so what a read gives can be held to what the font was made to say. The fuzzer's kept seeds are written
//! here too, and a test holds each kept file to what this writes now.

/// A table: its tag and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Table(pub(crate) [u8; 4], pub(crate) Vec<u8>);

/// The version of a face with TrueType outlines.
pub(crate) const TRUETYPE: u32 = 0x0001_0000;

pub(crate) fn u16s(out: &mut Vec<u8>, values: &[u16]) {
    for value in values {
        out.extend_from_slice(&value.to_be_bytes());
    }
}

pub(crate) fn u32s(out: &mut Vec<u8>, values: &[u32]) {
    for value in values {
        out.extend_from_slice(&value.to_be_bytes());
    }
}

fn u24(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes()[1..]);
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// The directory of `tables`, sorted by tag, placed from `start` on, and the tables' bytes after it, each padded to
/// four bytes.
fn directory(version: u32, tables: &[Table], places: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    let count = tables.len() as u16;
    let entry = if count == 0 { 0 } else { 15 - count.leading_zeros() as u16 };
    u32s(&mut out, &[version]);
    u16s(&mut out, &[count, 16 << entry, entry, (count * 16).saturating_sub(16 << entry)]);
    let mut order: Vec<usize> = (0..tables.len()).collect();
    order.sort_by_key(|&i| tables[i].0);
    for i in order {
        out.extend_from_slice(&tables[i].0);
        u32s(&mut out, &[checksum(&tables[i].1), places[i], tables[i].1.len() as u32]);
    }
    out
}

fn padded(bytes: &[u8]) -> usize {
    bytes.len().div_ceil(4) * 4
}

/// A single face of `tables`.
pub(crate) fn sfnt(version: u32, tables: &[Table]) -> Vec<u8> {
    let mut at = 12 + 16 * tables.len() as u32;
    let mut places = Vec::new();
    for table in tables {
        places.push(at);
        at += padded(&table.1) as u32;
    }
    let mut out = directory(version, tables, &places);
    for table in tables {
        out.extend_from_slice(&table.1);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    out
}

/// A TrueType face of `tables`.
pub(crate) fn font(tables: &[Table]) -> Vec<u8> {
    sfnt(TRUETYPE, tables)
}

/// A collection of `faces`, each its version and tables: a table two faces have alike is written once and shared.
pub(crate) fn collection(faces: &[(u32, Vec<Table>)]) -> Vec<u8> {
    let header = 12 + 4 * faces.len();
    let directories: usize = faces.iter().map(|(_, tables)| 12 + 16 * tables.len()).sum();
    let mut kept: Vec<&Table> = Vec::new();
    let mut at = (header + directories) as u32;
    let mut place_of = Vec::new();
    for (_, tables) in faces {
        for table in tables {
            if !kept.contains(&table) {
                kept.push(table);
                place_of.push(at);
                at += padded(&table.1) as u32;
            }
        }
    }
    let mut out = b"ttcf".to_vec();
    u16s(&mut out, &[1, 0]);
    u32s(&mut out, &[faces.len() as u32]);
    let mut directory_at = header as u32;
    for (_, tables) in faces {
        u32s(&mut out, &[directory_at]);
        directory_at += 12 + 16 * tables.len() as u32;
    }
    for (version, tables) in faces {
        let places: Vec<u32> =
            tables.iter().map(|table| place_of[kept.iter().position(|it| *it == table).expect("kept")]).collect();
        out.extend(directory(*version, tables, &places));
    }
    for table in kept {
        out.extend_from_slice(&table.1);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    out
}

/// `head`, with its units per em and long places of glyphs.
pub(crate) fn head(units_per_em: u16) -> Table {
    let mut out = Vec::new();
    u16s(&mut out, &[1, 0]);
    u32s(&mut out, &[0x0001_0000, 0, 0x5F0F_3CF5]);
    u16s(&mut out, &[0x000B, units_per_em]);
    out.extend_from_slice(&[0; 16]);
    u16s(&mut out, &[0, 0xFF38, 1000, 800, 0, 8, 2, 1, 0]);
    Table(*b"head", out)
}

/// `maxp` of `glyphs`, version 1.0.
pub(crate) fn maxp(glyphs: u16) -> Table {
    let mut out = Vec::new();
    u32s(&mut out, &[0x0001_0000]);
    u16s(&mut out, &[glyphs]);
    out.extend_from_slice(&[0; 26]);
    Table(*b"maxp", out)
}

/// `hhea` or `vhea`: the line's three numbers and the count of advances of their own.
pub(crate) fn line_header(tag: [u8; 4], version: u32, line: (i16, i16, i16), long: u16) -> Table {
    let mut out = Vec::new();
    u32s(&mut out, &[version]);
    u16s(&mut out, &[line.0 as u16, line.1 as u16, line.2 as u16, 1000]);
    out.extend_from_slice(&[0; 20]);
    u16s(&mut out, &[0, long]);
    Table(tag, out)
}

/// `hmtx` or `vmtx`: an advance and a bearing for each of `advances`, then a bearing for each of `more` glyphs.
pub(crate) fn advances(tag: [u8; 4], advances: &[u16], more: u16) -> Table {
    let mut out = Vec::new();
    for (i, advance) in advances.iter().enumerate() {
        u16s(&mut out, &[*advance, i as u16]);
    }
    for i in 0..more {
        u16s(&mut out, &[i]);
    }
    Table(tag, out)
}

/// What `OS/2` is made to say.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Os2 {
    pub(crate) version: u16,
    pub(crate) weight: u16,
    pub(crate) strikeout: (i16, i16),
    pub(crate) use_typo: bool,
    pub(crate) typo: (i16, i16, i16),
    pub(crate) heights: (i16, i16),
}

pub(crate) fn os2(it: Os2) -> Table {
    let length = match it.version {
        0 => 78,
        1 => 86,
        2..=4 => 96,
        _ => 100,
    };
    let mut out = vec![0; length];
    let mut put = |at: usize, value: u16| out[at..at + 2].copy_from_slice(&value.to_be_bytes());
    put(0, it.version);
    put(4, it.weight);
    put(26, it.strikeout.1 as u16);
    put(28, it.strikeout.0 as u16);
    put(62, if it.use_typo { 0x80 } else { 0x40 });
    put(68, it.typo.0 as u16);
    put(70, it.typo.1 as u16);
    put(72, it.typo.2 as u16);
    if length >= 96 {
        put(86, it.heights.0 as u16);
        put(88, it.heights.1 as u16);
    }
    Table(*b"OS/2", out)
}

/// `post` of `version`, with an italic angle and an underline; version 2 names its `glyphs` all `.notdef`.
pub(crate) fn post(version: u32, angle: i32, underline: (i16, i16), glyphs: u16) -> Table {
    let mut out = Vec::new();
    u32s(&mut out, &[version, angle as u32]);
    u16s(&mut out, &[underline.0 as u16, underline.1 as u16]);
    out.extend_from_slice(&[0; 20]);
    if version == 0x0002_0000 {
        u16s(&mut out, &[glyphs]);
        u16s(&mut out, &vec![0; usize::from(glyphs)]);
    }
    Table(*b"post", out)
}

/// A name record: platform, encoding, language, id and its string's bytes.
pub(crate) type Name = (u16, u16, u16, u16, Vec<u8>);

pub(crate) fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

/// `name`, format 0, its strings in the order of the records.
pub(crate) fn name(records: &[Name]) -> Table {
    let mut out = Vec::new();
    let count = records.len() as u16;
    u16s(&mut out, &[0, count, 6 + 12 * count]);
    let mut at = 0u16;
    for (platform, encoding, language, id, string) in records {
        u16s(&mut out, &[*platform, *encoding, *language, *id, string.len() as u16, at]);
        at += string.len() as u16;
    }
    for (.., string) in records {
        out.extend_from_slice(string);
    }
    Table(*b"name", out)
}

/// A segment of `cmap` format 4: its characters, and either a delta or the glyph of each character.
#[derive(Clone, Debug)]
pub(crate) struct Segment {
    pub(crate) start: u16,
    pub(crate) end: u16,
    pub(crate) delta: u16,
    pub(crate) glyphs: Option<Vec<u16>>,
}

/// A segment of characters mapped by a delta.
pub(crate) const fn by_delta(start: u16, end: u16, delta: u16) -> Segment {
    Segment { start, end, delta, glyphs: None }
}

/// The segment that only marks the end.
pub(crate) const END: Segment = by_delta(0xFFFF, 0xFFFF, 1);

pub(crate) fn cmap4(segments: &[Segment]) -> Vec<u8> {
    let n = segments.len() as u16;
    let mut out = Vec::new();
    u16s(&mut out, &[4, 0, 0, 2 * n, 0, 0, 0]);
    u16s(&mut out, &segments.iter().map(|it| it.end).collect::<Vec<_>>());
    u16s(&mut out, &[0]);
    u16s(&mut out, &segments.iter().map(|it| it.start).collect::<Vec<_>>());
    u16s(&mut out, &segments.iter().map(|it| it.delta).collect::<Vec<_>>());
    let mut array: Vec<u16> = Vec::new();
    for (i, segment) in segments.iter().enumerate() {
        match &segment.glyphs {
            Some(glyphs) => {
                u16s(&mut out, &[2 * (n - i as u16) + 2 * array.len() as u16]);
                array.extend(glyphs);
            }
            None => u16s(&mut out, &[0]),
        }
    }
    u16s(&mut out, &array);
    let length = (out.len() as u16).to_be_bytes();
    out[2..4].copy_from_slice(&length);
    out
}

pub(crate) fn cmap12(groups: &[(u32, u32, u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    u16s(&mut out, &[12, 0]);
    u32s(&mut out, &[16 + 12 * groups.len() as u32, 0, groups.len() as u32]);
    for (first, last, glyph) in groups {
        u32s(&mut out, &[*first, *last, *glyph]);
    }
    out
}

pub(crate) fn cmap0(glyphs: &[u8; 256]) -> Vec<u8> {
    let mut out = Vec::new();
    u16s(&mut out, &[0, 262, 0]);
    out.extend_from_slice(glyphs);
    out
}

pub(crate) fn cmap6(first: u16, glyphs: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    u16s(&mut out, &[6, 10 + 2 * glyphs.len() as u16, 0, first, glyphs.len() as u16]);
    u16s(&mut out, glyphs);
    out
}

/// A selector of `cmap` format 14: its default sequences as ranges, and its own glyphs.
pub(crate) type Selector = (u32, Option<Vec<(u32, u8)>>, Option<Vec<(u32, u16)>>);

pub(crate) fn cmap14(selectors: &[Selector]) -> Vec<u8> {
    let mut tables = Vec::new();
    let mut records = Vec::new();
    let head = 10 + 11 * selectors.len() as u32;
    for (selector, default, other) in selectors {
        u24(&mut records, *selector);
        match default {
            Some(ranges) => {
                u32s(&mut records, &[head + tables.len() as u32]);
                u32s(&mut tables, &[ranges.len() as u32]);
                for (first, more) in ranges {
                    u24(&mut tables, *first);
                    tables.push(*more);
                }
            }
            None => u32s(&mut records, &[0]),
        }
        match other {
            Some(mappings) => {
                u32s(&mut records, &[head + tables.len() as u32]);
                u32s(&mut tables, &[mappings.len() as u32]);
                for (character, glyph) in mappings {
                    u24(&mut tables, *character);
                    u16s(&mut tables, &[*glyph]);
                }
            }
            None => u32s(&mut records, &[0]),
        }
    }
    let mut out = Vec::new();
    u16s(&mut out, &[14]);
    u32s(&mut out, &[head + tables.len() as u32, selectors.len() as u32]);
    out.extend(records);
    out.extend(tables);
    out
}

/// `cmap` of `subtables`, each its platform, encoding and bytes, in the order given.
pub(crate) fn cmap(subtables: &[(u16, u16, Vec<u8>)]) -> Table {
    let mut out = Vec::new();
    u16s(&mut out, &[0, subtables.len() as u16]);
    let mut at = 4 + 8 * subtables.len() as u32;
    for (platform, encoding, bytes) in subtables {
        u16s(&mut out, &[*platform, *encoding]);
        u32s(&mut out, &[at]);
        at += bytes.len() as u32;
    }
    for (.., bytes) in subtables {
        out.extend_from_slice(bytes);
    }
    Table(*b"cmap", out)
}

/// `VORG`: a default origin, and the glyphs whose differ.
pub(crate) fn vorg(default: i16, origins: &[(u16, i16)]) -> Table {
    let mut out = Vec::new();
    u16s(&mut out, &[1, 0, default as u16, origins.len() as u16]);
    for (glyph, origin) in origins {
        u16s(&mut out, &[*glyph, *origin as u16]);
    }
    Table(*b"VORG", out)
}

/// `glyf` and `loca` (long places) for glyphs each a box or nothing.
pub(crate) fn outlines(glyphs: &[Option<(i16, i16, i16, i16)>]) -> [Table; 2] {
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    for glyph in glyphs {
        u32s(&mut loca, &[glyf.len() as u32]);
        if let Some((x0, y0, x1, y1)) = *glyph {
            u16s(&mut glyf, &[1, x0 as u16, y0 as u16, x1 as u16, y1 as u16, 3, 0]);
            glyf.extend_from_slice(&[1; 4]);
            let (w, h) = (x1 - x0, y1 - y0);
            u16s(&mut glyf, &[x0 as u16, w as u16, 0, (-w) as u16, y0 as u16, 0, h as u16, 0]);
        }
    }
    u32s(&mut loca, &[glyf.len() as u32]);
    [Table(*b"glyf", glyf), Table(*b"loca", loca)]
}

/// The glyphs of the plain face: eight, the first nothing and the others boxes.
pub(crate) const GLYPHS: u16 = 8;

/// A plain face's tables: eight glyphs, `A` to `G` mapped to 1 to 7 by `cmap` format 4, named `Plain Regular`.
pub(crate) fn plain() -> Vec<Table> {
    let boxes: Vec<Option<(i16, i16, i16, i16)>> =
        (0..GLYPHS).map(|i| (i > 0).then_some((50, 0, 450 + 10 * i as i16, 700))).collect();
    let [glyf, loca] = outlines(&boxes);
    vec![
        head(1000),
        maxp(GLYPHS),
        line_header(*b"hhea", 0x0001_0000, (800, -200, 100), 4),
        advances(*b"hmtx", &[500, 510, 520, 530], GLYPHS - 4),
        cmap(&[(3, 1, cmap4(&[by_delta(0x41, 0x47, 0xFFC0), END]))]),
        glyf,
        loca,
        name(&[(3, 1, 0x409, 1, utf16("Plain")), (3, 1, 0x409, 2, utf16("Regular"))]),
    ]
}

/// `tables` with `table` in place of the one of its tag, or added.
pub(crate) fn with(mut tables: Vec<Table>, table: Table) -> Vec<Table> {
    tables.retain(|it| it.0 != table.0);
    tables.push(table);
    tables
}

/// `tables` without the one tagged `tag`.
pub(crate) fn without(mut tables: Vec<Table>, tag: &[u8; 4]) -> Vec<Table> {
    tables.retain(|it| &it.0 != tag);
    tables
}

/// The seed `latin.ttf`: `cmap` format 4 with segments by delta and by the glyph array, chosen over another format 4,
/// beside format 14; `OS/2` 4 using its typographic metrics, `post` 2, names on three platforms, one that does not
/// decode, and tables not read of four kinds.
pub(crate) fn latin() -> Vec<u8> {
    let ranged = Segment { start: 0x61, end: 0x63, delta: 0, glyphs: Some(vec![1, 0, 3]) };
    let four = cmap4(&[by_delta(0x41, 0x47, 0xFFC0), ranged, by_delta(0x2000, 0x2001, 0xE006), END]);
    let fourteen =
        cmap14(&[(0xFE00, Some(vec![(0x41, 2)]), Some(vec![(0x44, 7)])), (0xE0100, None, Some(vec![(0x41, 5)]))]);
    let names = name(&[
        (1, 0, 0, 1, b"Latin \xb4".to_vec()),
        (3, 1, 0x409, 1, utf16("Latin \u{a5}")),
        (3, 1, 0x409, 2, utf16("Book")),
        (0, 3, 0, 4, utf16("Latin Book")),
        (3, 1, 0x407, 4, utf16("Latin Buch")),
        (3, 1, 0x409, 6, vec![0xD8, 0x00, 0x00, 0x41]),
        (3, 1, 0x409, 16, utf16("Latin")),
        (3, 1, 0x409, 9, utf16("not kept")),
    ]);
    let typo = Os2 {
        version: 4,
        weight: 450,
        strikeout: (300, 50),
        use_typo: true,
        typo: (750, -250, 200),
        heights: (500, 700),
    };
    let mut tables = plain();
    for table in [
        cmap(&[(0, 3, four.clone()), (0, 5, fourteen), (3, 1, four)]),
        names,
        os2(typo),
        post(0x0002_0000, -12 << 16, (-100, 50), GLYPHS),
        Table(*b"fpgm", vec![0xB0, 0x00]),
        Table(*b"COLR", vec![0; 14]),
        Table(*b"kern", vec![0; 4]),
        Table(*b"morx", vec![0; 8]),
    ] {
        tables = with(tables, table);
    }
    font(&tables)
}

/// The seed `wide.ttf`: `cmap` format 12, chosen over format 4, with characters past the first plane.
pub(crate) fn wide() -> Vec<u8> {
    let twelve = cmap12(&[(0x41, 0x47, 1), (0x61, 0x61, 1), (0x63, 0x63, 3), (0x1_F600, 0x1_F601, 6)]);
    let four = cmap4(&[by_delta(0x41, 0x41, 0xFFC1), END]);
    font(&with(plain(), cmap(&[(3, 1, four), (3, 10, twelve)])))
}

/// The seed `roman.ttf`: `cmap` format 0 on Macintosh Roman, the only subtable, and `OS/2` 0.
pub(crate) fn roman() -> Vec<u8> {
    let mut roman = [0u8; 256];
    roman[0x41] = 1;
    roman[0xA5] = 2;
    let typo = Os2 { version: 0, weight: 700, strikeout: (260, 45), use_typo: false, typo: (0, 0, 0), heights: (0, 0) };
    font(&with(with(plain(), cmap(&[(1, 0, cmap0(&roman))])), os2(typo)))
}

/// The seed `vertical.ttf`: vertical metrics, `VORG`, and `cmap` format 6.
pub(crate) fn vertical() -> Vec<u8> {
    let mut tables = plain();
    for table in [
        cmap(&[(3, 1, cmap6(0x3041, &[1, 2, 0, 4]))]),
        line_header(*b"vhea", 0x0001_1000, (500, -500, 0), 2),
        advances(*b"vmtx", &[1000, 900], GLYPHS - 2),
        vorg(880, &[(2, 860), (5, 870)]),
        os2(Os2 { version: 1, weight: 400, strikeout: (250, 40), use_typo: false, typo: (0, 0, 0), heights: (0, 0) }),
        post(0x0003_0000, 0, (-80, 40), GLYPHS),
    ] {
        tables = with(tables, table);
    }
    font(&tables)
}

/// The seed `collection.ttc`: two faces sharing all but their names and their horizontal header.
pub(crate) fn pair() -> Vec<u8> {
    let regular = plain();
    let bold = with(
        with(plain(), name(&[(3, 1, 0x409, 1, utf16("Plain")), (3, 1, 0x409, 2, utf16("Bold"))])),
        line_header(*b"hhea", 0x0001_0000, (820, -210, 90), 4),
    );
    collection(&[(TRUETYPE, regular), (TRUETYPE, bold)])
}
