//! Each rule broken on purpose, one at a time, and refused for its own reason: the variant and the place, never the
//! number in the sentence. Beside each limit, the value just inside it is read.

use rocketfactory_font::{FontError, FontLimits, Tag, Where};

use super::write::{
    self, END, GLYPHS, Os2, Segment, Table, by_delta, cmap, cmap0, cmap4, cmap6, cmap12, cmap14, font, head,
    line_header, maxp, name, os2, plain, post, vorg, with, without,
};
use super::{read, read_with, refused};

fn table(tag: &[u8; 4]) -> Where {
    Where::Table(Tag(*tag))
}

/// Whether `error` is of `variant`'s kind and from `place`, whatever its numbers and words.
fn from(error: &FontError, place: Where) -> bool {
    match error {
        FontError::Truncated { place: at, .. }
        | FontError::Invalid { place: at, .. }
        | FontError::NotYet { place: at, .. }
        | FontError::Work { place: at, .. } => *at == place,
        FontError::Missing { table } | FontError::Twice { table } => Where::Table(*table) == place,
        _ => false,
    }
}

fn invalid_at(tables: &[Table], place: Where, what: &str) {
    let error = refused(&font(tables));
    assert!(matches!(error, FontError::Invalid { what: said, .. } if said == what) && from(&error, place), "{error:?}");
    let sentence = error.to_string();
    assert!(sentence.ends_with('.') && sentence.starts_with("The font was not read: in "), "{sentence}");
}

fn cut_at(tables: &[Table], place: Where) {
    let error = refused(&font(tables));
    assert!(matches!(error, FontError::Truncated { .. }) && from(&error, place), "{error:?}");
}

/// `plain` with `table` cut to `len` bytes.
fn cut(tag: &[u8; 4], len: usize) -> Vec<Table> {
    let mut tables = plain();
    let table = tables.iter_mut().find(|it| &it.0 == tag).expect("there");
    table.1.truncate(len);
    tables
}

/// `plain` with the u16 at `at` of `tag` set to `value`.
fn set16(mut tables: Vec<Table>, tag: &[u8; 4], at: usize, value: u16) -> Vec<Table> {
    let table = tables.iter_mut().find(|it| &it.0 == tag).expect("there");
    table.1[at..at + 2].copy_from_slice(&value.to_be_bytes());
    tables
}

#[test]
fn the_files_bytes_faces_and_tables_are_held_to_their_limits() {
    let bytes = font(&plain());
    let len = bytes.len() as u64;
    let limits = FontLimits { bytes: len, ..FontLimits::DEFAULT };
    assert!(read_with(&bytes, &limits).is_ok());
    let error = read_with(&bytes, &FontLimits { bytes: len - 1, ..limits }).unwrap_err();
    assert_eq!(error, FontError::PastLimit { what: "bytes", asked: Some(len), limit: len - 1 });
    let tables = plain().len() as u16;
    assert!(read_with(&bytes, &FontLimits { tables, ..limits }).is_ok());
    let error = read_with(&bytes, &FontLimits { tables: tables - 1, ..limits }).unwrap_err();
    assert_eq!(error, FontError::PastLimit { what: "tables", asked: Some(tables.into()), limit: (tables - 1).into() });
    let pair = write::pair();
    assert!(read_with(&pair, &FontLimits { faces: 2, ..FontLimits::DEFAULT }).is_ok());
    let error = read_with(&pair, &FontLimits { faces: 1, ..FontLimits::DEFAULT }).unwrap_err();
    assert_eq!(error, FontError::PastLimit { what: "faces", asked: Some(2), limit: 1 });
    assert_eq!(error.to_string(), "The font was not read: it has 2 faces, and at most 1 are allowed.");
}

#[test]
fn a_collections_header_is_refused_where_it_breaks_its_rules() {
    let pair = write::pair();
    let with_count = |count: u32| {
        let mut bytes = pair.clone();
        bytes[8..12].copy_from_slice(&count.to_be_bytes());
        bytes
    };
    assert_eq!(
        refused(&with_count(0)),
        FontError::Invalid { place: Where::Collection, what: "the count of faces", value: 0 }
    );
    assert_eq!(
        refused(&pair[..14]),
        FontError::Truncated { place: Where::Collection, what: "the places of its faces" }
    );
    assert_eq!(
        refused(&with_count(u32::MAX)),
        FontError::PastLimit { what: "faces", asked: Some(u32::MAX.into()), limit: 256 }
    );
    let mut version = pair.clone();
    version[4..6].copy_from_slice(&3u16.to_be_bytes());
    assert_eq!(refused(&version), FontError::Invalid { place: Where::Collection, what: "the major version", value: 3 });
    for place in [pair.len() as u32, pair.len() as u32 - 2, u32::MAX] {
        let mut bytes = pair.clone();
        bytes[16..20].copy_from_slice(&place.to_be_bytes());
        assert!(matches!(refused(&bytes), FontError::Truncated { place: Where::Directory, .. }), "{place}");
    }
}

#[test]
fn a_directory_is_refused_where_a_record_breaks_its_rules() {
    let bytes = font(&plain());
    // Record 0 is cmap's, the first by tag: its tag, checksum, place and length, sixteen bytes from byte 12.
    let record = |field: usize, value: u32| {
        let mut bytes = bytes.clone();
        bytes[12 + field..16 + field].copy_from_slice(&value.to_be_bytes());
        bytes
    };
    let placed = |place: u32, length: u32| {
        let mut bytes = record(8, place);
        bytes[24..28].copy_from_slice(&length.to_be_bytes());
        bytes
    };
    let len = bytes.len() as u32;
    let cmap_place = Where::Table(Tag(*b"cmap"));
    for (place, length) in [(len, 1), (len - 4, 5), (u32::MAX, u32::MAX), (0, len + 1), (1, u32::MAX)] {
        let error = refused(&placed(place, length));
        assert_eq!(
            error,
            FontError::Truncated { place: cmap_place, what: "the table its directory gives" },
            "{place} {length}"
        );
    }
    let start = u32::from_be_bytes(bytes[20..24].try_into().expect("four"));
    assert!(read(&placed(start, len - start)).is_ok(), "a table that ends at the file's end is read");
    let error = refused(&record(0, u32::from_be_bytes(*b"cm\x01p")));
    assert_eq!(
        error,
        FontError::Invalid {
            place: Where::Directory,
            what: "a table's tag",
            value: u32::from_be_bytes(*b"cm\x01p").into()
        }
    );
    let mut twice = bytes.clone();
    twice[28..32].copy_from_slice(b"cmap");
    assert_eq!(refused(&twice), FontError::Twice { table: Tag(*b"cmap") });
    let mut version = bytes.clone();
    version[0..4].copy_from_slice(b"true");
    assert_eq!(refused(&version), FontError::NotAllowed(rocketfactory_core::Refusal::NotAllowed));
    let mut count = bytes.clone();
    count[4..6].copy_from_slice(&200u16.to_be_bytes());
    assert_eq!(refused(&count), FontError::PastLimit { what: "tables", asked: Some(200), limit: 128 });
    count[4..6].copy_from_slice(&100u16.to_be_bytes());
    assert_eq!(refused(&count), FontError::Truncated { place: Where::Directory, what: "the records of its tables" });
    // A face of a collection whose version is no font's.
    let mut pair = write::pair();
    pair[20..24].copy_from_slice(&0x0002_0000u32.to_be_bytes());
    assert_eq!(refused(&pair), FontError::Invalid { place: Where::Directory, what: "the version", value: 0x0002_0000 });
}

#[test]
fn each_table_a_face_needs_is_refused_by_name_when_it_is_missing() {
    for tag in [b"head", b"maxp", b"hhea", b"hmtx", b"cmap", b"glyf", b"loca"] {
        assert_eq!(refused(&font(&without(plain(), tag))), FontError::Missing { table: Tag(*tag) }, "{tag:?}");
    }
    let none = without(without(plain(), b"glyf"), b"loca");
    assert_eq!(refused(&font(&none)), FontError::Missing { table: Tag(*b"glyf") });
    let otto = u32::from_be_bytes(*b"OTTO");
    assert_eq!(refused(&write::sfnt(otto, &none)), FontError::Missing { table: Tag(*b"CFF ") });
    let both = with(plain(), Table(*b"CFF ", vec![1, 0, 4, 1]));
    assert_eq!(
        refused(&font(&both)),
        FontError::Invalid { place: Where::Directory, what: "the count of kinds of outlines it has", value: 2 }
    );
    assert_eq!(
        refused(&write::sfnt(otto, &plain())),
        FontError::Invalid {
            place: Where::Directory,
            what: "the version, for the outlines it has",
            value: otto.into()
        }
    );
    let cff = with(none, Table(*b"CFF ", vec![1, 0, 4, 1]));
    assert_eq!(
        refused(&font(&cff)),
        FontError::Invalid {
            place: Where::Directory,
            what: "the version, for the outlines it has",
            value: 0x0001_0000
        }
    );
    assert_eq!(
        refused(&font(&with(plain(), line_header(*b"vhea", 0x0001_0000, (1, 1, 1), 1)))),
        FontError::Missing { table: Tag(*b"vmtx") }
    );
    assert_eq!(
        refused(&font(&with(plain(), Table(*b"vmtx", vec![0; 32])))),
        FontError::Missing { table: Tag(*b"vhea") }
    );
}

#[test]
fn head_is_held_to_its_magic_its_units_per_em_and_its_forms() {
    for (units, read_as) in [(15, false), (16, true), (16_384, true), (16_385, false), (0, false), (u16::MAX, false)] {
        let bytes = font(&with(plain(), head(units)));
        match read(&bytes) {
            Ok(font) => assert!(read_as && font.metrics().units_per_em == units),
            Err(error) => assert!(
                !read_as
                    && error
                        == FontError::Invalid { place: table(b"head"), what: "the units per em", value: units.into() }
            ),
        }
    }
    invalid_at(&set16(plain(), b"head", 0, 2), table(b"head"), "the major version");
    invalid_at(&set16(plain(), b"head", 12, 0x5F0E), table(b"head"), "the magic number");
    invalid_at(&set16(plain(), b"head", 50, 2), table(b"head"), "the form of its glyphs' places");
    invalid_at(&set16(plain(), b"head", 52, 1), table(b"head"), "the form of its glyphs' data");
    cut_at(&cut(b"head", 53), table(b"head"));
}

#[test]
fn maxp_and_the_horizontal_metrics_are_held_to_the_glyph_count() {
    invalid_at(&with(plain(), maxp(0)), table(b"maxp"), "the count of glyphs");
    let mut version = maxp(GLYPHS);
    version.1[0..4].copy_from_slice(&0x0002_0000u32.to_be_bytes());
    invalid_at(&with(plain(), version), table(b"maxp"), "the version");
    cut_at(&cut(b"maxp", 5), table(b"maxp"));
    for long in [0, GLYPHS + 1, u16::MAX] {
        invalid_at(
            &with(plain(), line_header(*b"hhea", 0x0001_0000, (1, 1, 1), long)),
            table(b"hhea"),
            "the count of advances",
        );
    }
    assert!(
        read(&font(&with(
            with(plain(), line_header(*b"hhea", 0x0001_0000, (1, 1, 1), GLYPHS)),
            write::advances(*b"hmtx", &[1; 8], 0)
        )))
        .is_ok()
    );
    invalid_at(&set16(plain(), b"hhea", 32, 1), table(b"hhea"), "the form of its metrics");
    invalid_at(&set16(plain(), b"hhea", 0, 2), table(b"hhea"), "the version");
    let hmtx_len = 4 * 4 + 2 * 4;
    cut_at(&cut(b"hmtx", hmtx_len - 1), table(b"hmtx"));
    assert!(read(&font(&cut(b"hmtx", hmtx_len))).is_ok());
}

#[test]
fn the_vertical_tables_are_held_like_the_horizontal_ones() {
    let vertical = |vhea: Table, vmtx: Table| font(&with(with(plain(), vhea), vmtx));
    let good = line_header(*b"vhea", 0x0001_1000, (1, 1, 1), 2);
    let error =
        refused(&vertical(line_header(*b"vhea", 0x0001_2000, (1, 1, 1), 2), write::advances(*b"vmtx", &[1, 1], 6)));
    assert_eq!(error, FontError::Invalid { place: table(b"vhea"), what: "the version", value: 0x0001_2000 });
    let error = refused(&vertical(good.clone(), write::advances(*b"vmtx", &[1, 1], 5)));
    assert_eq!(error, FontError::Truncated { place: table(b"vmtx"), what: "the metrics its glyphs need" });
    for origins in [vec![(3, 1), (3, 2)], vec![(4, 1), (3, 2)], vec![(GLYPHS, 1)]] {
        let error = refused(&font(&with(plain(), vorg(0, &origins))));
        assert_eq!(
            error,
            FontError::Invalid {
                place: table(b"VORG"),
                what: "a glyph past the count, or out of order",
                value: origins.last().expect("one").0.into()
            }
        );
    }
    assert!(read(&font(&with(plain(), vorg(0, &[(0, 1), (GLYPHS - 1, 2)])))).is_ok());
    let mut more = vorg(0, &[(1, 1)]);
    more.1[6..8].copy_from_slice(&2u16.to_be_bytes());
    assert_eq!(
        refused(&font(&with(plain(), more))),
        FontError::Truncated { place: table(b"VORG"), what: "its origins" }
    );
    let mut major = vorg(0, &[]);
    major.1[0..2].copy_from_slice(&2u16.to_be_bytes());
    invalid_at(&with(plain(), major), table(b"VORG"), "the major version");
}

#[test]
fn os2_and_post_are_held_to_their_versions_and_lengths() {
    let typo = Os2 { version: 2, weight: 400, strikeout: (1, 1), use_typo: false, typo: (0, 0, 0), heights: (1, 1) };
    let mut six = os2(typo);
    six.1[0..2].copy_from_slice(&6u16.to_be_bytes());
    invalid_at(&with(plain(), six), table(b"OS/2"), "the version");
    let mut short = os2(typo);
    short.1.truncate(95);
    cut_at(&with(plain(), short), table(b"OS/2"));
    let mut five = os2(Os2 { version: 5, ..typo });
    assert!(read(&font(&with(plain(), five.clone()))).is_ok());
    five.1.truncate(99);
    cut_at(&with(plain(), five), table(b"OS/2"));
    invalid_at(&with(plain(), post(0x0004_0000, 0, (0, 0), GLYPHS)), table(b"post"), "the version");
    let mut short = post(0x0003_0000, 0, (0, 0), GLYPHS);
    short.1.truncate(31);
    cut_at(&with(plain(), short), table(b"post"));
}

#[test]
fn name_is_held_to_its_format_and_every_string_to_its_storage() {
    let mut format = name(&[]);
    format.1[0..2].copy_from_slice(&2u16.to_be_bytes());
    invalid_at(&with(plain(), format), table(b"name"), "the format");
    // A record not kept still has its string held to the table.
    let mut past = name(&[(3, 1, 0x409, 300, write::utf16("ab"))]);
    past.1.truncate(past.1.len() - 1);
    cut_at(&with(plain(), past), table(b"name"));
    let mut storage = name(&[]);
    storage.1[4..6].copy_from_slice(&7u16.to_be_bytes());
    cut_at(&with(plain(), storage), table(b"name"));
    let mut count = name(&[]);
    count.1[2..4].copy_from_slice(&1u16.to_be_bytes());
    cut_at(&with(plain(), count), table(b"name"));
}

fn with_cmap(subtables: &[(u16, u16, Vec<u8>)]) -> Vec<Table> {
    with(plain(), cmap(subtables))
}

#[test]
fn cmap_is_refused_without_a_subtable_it_can_read() {
    let mut version = cmap(&[(3, 1, cmap4(&[END]))]);
    version.1[0..2].copy_from_slice(&1u16.to_be_bytes());
    invalid_at(&with(plain(), version), table(b"cmap"), "the version");
    invalid_at(
        &with_cmap(&[(2, 0, cmap4(&[END])), (3, 5, cmap4(&[END]))]),
        table(b"cmap"),
        "the count of subtables that map Unicode",
    );
    let mut format2 = cmap4(&[END]);
    format2[0..2].copy_from_slice(&2u16.to_be_bytes());
    let error = refused(&font(&with_cmap(&[(3, 1, format2)])));
    assert_eq!(error, FontError::NotYet { place: table(b"cmap"), what: "the format of the subtable used", value: 2 });
    let mut past = cmap(&[(3, 1, cmap4(&[END]))]);
    past.1[8..12].copy_from_slice(&1000u32.to_be_bytes());
    cut_at(&with(plain(), past), table(b"cmap"));
    // A subtable passed over is still held to lie within the table.
    let mut other = cmap(&[(1, 0, cmap4(&[END])), (3, 1, cmap4(&[END]))]);
    other.1[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    cut_at(&with(plain(), other), table(b"cmap"));
}

#[test]
fn a_format_4_segment_is_refused_where_any_character_would_map_past_the_glyph_count() {
    // The ends map to 3 and 2, both below the count, and the character 5 maps to 8: a run that wraps past 65,535.
    invalid_at(
        &with_cmap(&[(3, 1, cmap4(&[by_delta(0, 0xFFFF, 3)]))]),
        table(b"cmap"),
        "the last glyph a segment's characters map to, past the count",
    );
    invalid_at(
        &with_cmap(&[(3, 1, cmap4(&[by_delta(0x41, 0x48, 0xFFC0), END]))]),
        table(b"cmap"),
        "the last glyph a segment's characters map to, past the count",
    );
    assert!(
        read(&font(&with_cmap(&[(3, 1, cmap4(&[by_delta(0x41, 0x47, 0xFFC0), END]))]))).is_ok(),
        "the last glyph is 7"
    );
    // The ends of the glyph array are in range and an entry between them is not.
    let middle = Segment { start: 0x30, end: 0x32, delta: 0, glyphs: Some(vec![1, GLYPHS, 2]) };
    invalid_at(&with_cmap(&[(3, 1, cmap4(&[middle, END]))]), table(b"cmap"), "a character's glyph, past the count");
    let added = Segment { start: 0x30, end: 0x31, delta: 6, glyphs: Some(vec![1, 2]) };
    invalid_at(&with_cmap(&[(3, 1, cmap4(&[added, END]))]), table(b"cmap"), "a character's glyph, past the count");
    let wrapped = Segment { start: 0x30, end: 0x30, delta: 0xFFFF, glyphs: Some(vec![1]) };
    let font_read = read(&font(&with_cmap(&[(3, 1, cmap4(&[wrapped, END]))])))
        .expect("an entry plus its delta wraps to 0, the missing glyph");
    assert_eq!(font_read.glyph('0'), Ok(None));
}

#[test]
fn format_4_is_refused_where_its_segments_break_their_order_or_its_array() {
    let cmap_place = table(b"cmap");
    for doubled in [0u16, 3] {
        let mut sub = cmap4(&[END]);
        sub[6..8].copy_from_slice(&doubled.to_be_bytes());
        invalid_at(&with_cmap(&[(3, 1, sub)]), cmap_place, "twice the count of segments");
    }
    invalid_at(
        &with_cmap(&[(3, 1, cmap4(&[by_delta(0x42, 0x41, 0), END]))]),
        cmap_place,
        "the first character of a segment that ends before it",
    );
    invalid_at(
        &with_cmap(&[(3, 1, cmap4(&[by_delta(0x41, 0x42, 0xFFC0), by_delta(0x42, 0x43, 0), END]))]),
        cmap_place,
        "the first character of a segment out of order or overlapping the one before",
    );
    invalid_at(&with_cmap(&[(3, 1, cmap4(&[by_delta(0x41, 0x42, 0xFFC0)]))]), cmap_place, "the last segment's end");
    let mut short = cmap4(&[by_delta(0x41, 0x42, 0xFFC0), END]);
    short.truncate(short.len() - 2);
    cut_at(&with_cmap(&[(3, 1, short)]), cmap_place);
    let mut far = cmap4(&[Segment { start: 0x30, end: 0x30, delta: 0, glyphs: Some(vec![1]) }, END]);
    let ranges = 14 + 3 * 4 + 2;
    far[ranges..ranges + 2].copy_from_slice(&0xFFF0u16.to_be_bytes());
    let error = refused(&font(&with_cmap(&[(3, 1, far)])));
    assert_eq!(error, FontError::Truncated { place: cmap_place, what: "a character's place in the glyph array" });
}

#[test]
fn formats_0_6_and_12_hold_every_glyph_and_character_to_their_bounds() {
    let cmap_place = table(b"cmap");
    let mut bytes = [0u8; 256];
    bytes[255] = GLYPHS as u8;
    invalid_at(&with_cmap(&[(3, 1, cmap0(&bytes))]), cmap_place, "a character's glyph, past the count");
    bytes[255] = GLYPHS as u8 - 1;
    assert!(read(&font(&with_cmap(&[(3, 1, cmap0(&bytes))]))).is_ok());
    invalid_at(&with_cmap(&[(3, 1, cmap6(0xFFFF, &[1, 1]))]), cmap_place, "the last code of a trimmed subtable");
    assert!(read(&font(&with_cmap(&[(3, 1, cmap6(0xFFFE, &[1, 1]))]))).is_ok(), "the last code is U+FFFF");
    invalid_at(&with_cmap(&[(3, 1, cmap6(0x30, &[1, GLYPHS]))]), cmap_place, "a character's glyph, past the count");
    let mut long = cmap6(0x30, &[1]);
    long[8..10].copy_from_slice(&2u16.to_be_bytes());
    cut_at(&with_cmap(&[(3, 1, long)]), cmap_place);

    let twelve = |groups: &[(u32, u32, u32)]| with_cmap(&[(3, 10, cmap12(groups))]);
    invalid_at(&twelve(&[(0x42, 0x41, 1)]), cmap_place, "the last character of a group");
    invalid_at(&twelve(&[(0x10_FFFF, 0x11_0000, 1)]), cmap_place, "the last character of a group");
    assert!(read(&font(&twelve(&[(0x10_FFFE, 0x10_FFFF, 1)]))).is_ok());
    invalid_at(
        &twelve(&[(0x41, 0x42, 1), (0x42, 0x43, 1)]),
        cmap_place,
        "the first character of a group out of order or overlapping the one before",
    );
    invalid_at(
        &twelve(&[(0x41, 0x42, u32::from(GLYPHS) - 1)]),
        cmap_place,
        "the last glyph a group's characters map to, past the count",
    );
    invalid_at(
        &twelve(&[(0, 0x10_FFFF, u32::MAX)]),
        cmap_place,
        "the last glyph a group's characters map to, past the count",
    );
    for count in [2u32, u32::MAX] {
        let mut sub = cmap12(&[(0x41, 0x42, 1)]);
        sub[12..16].copy_from_slice(&count.to_be_bytes());
        cut_at(&with_cmap(&[(3, 10, sub)]), cmap_place);
    }
}

#[test]
fn format_14_holds_its_selectors_sequences_and_glyphs() {
    let cmap_place = table(b"cmap");
    let fourteen = |selectors: &[write::Selector]| with_cmap(&[(0, 5, cmap14(selectors)), (3, 1, cmap4(&[END]))]);
    invalid_at(
        &fourteen(&[(0xFE01, None, None), (0xFE00, None, None)]),
        cmap_place,
        "a selector past U+10FFFF, or out of order",
    );
    invalid_at(&fourteen(&[(0x11_0000, None, None)]), cmap_place, "a selector past U+10FFFF, or out of order");
    invalid_at(
        &fourteen(&[(0xFE00, Some(vec![(0x41, 2), (0x43, 0)]), None)]),
        cmap_place,
        "the first character of a range of default sequences",
    );
    invalid_at(
        &fourteen(&[(0xFE00, Some(vec![(0x10_FFFF, 1)]), None)]),
        cmap_place,
        "the first character of a range of default sequences",
    );
    invalid_at(
        &fourteen(&[(0xFE00, None, Some(vec![(0x42, 1), (0x41, 1)]))]),
        cmap_place,
        "the character of a sequence",
    );
    invalid_at(
        &fourteen(&[(0xFE00, None, Some(vec![(0x42, GLYPHS)]))]),
        cmap_place,
        "a sequence's glyph, past the count",
    );
    let mut format = cmap14(&[]);
    format[0..2].copy_from_slice(&15u16.to_be_bytes());
    invalid_at(
        &with_cmap(&[(0, 5, format), (3, 1, cmap4(&[END]))]),
        cmap_place,
        "the format of the subtable of variation sequences",
    );
    let mut past = cmap14(&[(0xFE00, None, Some(vec![(0x42, 1)]))]);
    past[14..18].copy_from_slice(&0x0010_0000u32.to_be_bytes());
    cut_at(&with_cmap(&[(0, 5, past), (3, 1, cmap4(&[END]))]), cmap_place);
}

#[test]
fn every_refusal_is_one_sentence() {
    let mut said = Vec::new();
    for tables in [
        with(plain(), maxp(0)),
        cut(b"head", 10),
        without(plain(), b"cmap"),
        with(plain(), post(0x0004_0000, 0, (0, 0), 0)),
    ] {
        said.push(refused(&font(&tables)).to_string());
    }
    said.push(FontError::Work { place: table(b"cmap"), limit: 9 }.to_string());
    said.push(FontError::Kept { asked: None, limit: 9 }.to_string());
    said.push(FontError::NotYet { place: table(b"cmap"), what: "x", value: 2 }.to_string());
    said.push(FontError::NoSuchFace { face: 2, faces: 1 }.to_string());
    said.push(FontError::PastLimit { what: "faces", asked: None, limit: 1 }.to_string());
    for sentence in said {
        assert!(
            sentence.ends_with('.') && sentence.starts_with(char::is_uppercase) && !sentence.contains('\n'),
            "{sentence}"
        );
    }
}
