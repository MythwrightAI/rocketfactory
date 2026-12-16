//! What a read gives, held to what each font was written to say.

use std::sync::Arc;

use rocketfactory_core::{ContentHash, Refusal};
use rocketfactory_font::{Axis, CmapUsed, FontError, FontLimits, Kind, Metrics, Outlines, Source, Tag, Unread};

use super::write::{self, END, GLYPHS, Segment, Table, by_delta, cmap, cmap4, font, plain, with};
use super::{read, refused};

fn unread_table(tag: &[u8; 4], kind: Kind) -> Unread {
    Unread::Table { tag: Tag(*tag), kind }
}

#[test]
fn a_plain_face_reads_what_it_was_written_with() {
    let font = read(&font(&plain())).expect("read");
    assert_eq!(font.glyph_count(), GLYPHS);
    assert_eq!(font.outlines(), Outlines::TrueType);
    assert_eq!(font.cmap_used(), CmapUsed { platform: 3, encoding: 1, format: 4 });
    let metrics = font.metrics();
    assert_eq!((metrics.units_per_em, metrics.ascender, metrics.descender, metrics.line_gap), (1000, 800, -200, 100));
    assert_eq!((metrics.weight, metrics.underline, metrics.vertical, metrics.italic_angle), (None, None, None, 0));
    let advances: Vec<_> = (0..GLYPHS).map(|g| font.advance(g, Axis::Horizontal).expect("asked")).collect();
    assert_eq!(advances, [500, 510, 520, 530, 530, 530, 530, 530].map(Some));
    assert_eq!(font.advance(0, Axis::Vertical), Ok(None));
    assert_eq!(font.vertical_origin(3), Ok(None));
    let glyphs: Vec<_> = "@ABCDEFGH".chars().map(|c| font.glyph(c).expect("asked")).collect();
    assert_eq!(glyphs, [None, Some(1), Some(2), Some(3), Some(4), Some(5), Some(6), Some(7), None]);
    assert_eq!(font.glyph('\u{FFFF}'), Ok(None));
    assert_eq!(
        (font.names().family(), font.names().subfamily(), font.names().full()),
        (Some("Plain"), Some("Regular"), None)
    );
    assert_eq!(
        font.unread(),
        [unread_table(b"glyf", Kind::Outlines), unread_table(b"loca", Kind::Outlines), Unread::Checksums]
    );
}

#[test]
fn a_glyph_past_the_count_is_refused_by_every_query_that_takes_one() {
    let font = read(&font(&plain())).expect("read");
    let past = FontError::NoSuchGlyph { glyph: GLYPHS, glyphs: GLYPHS };
    assert_eq!(font.advance(GLYPHS, Axis::Horizontal), Err(past));
    assert_eq!(font.advance(u16::MAX, Axis::Vertical), Err(FontError::NoSuchGlyph { glyph: u16::MAX, glyphs: GLYPHS }));
    assert_eq!(font.vertical_origin(GLYPHS), Err(past));
    assert_eq!(past.to_string(), "The font has no glyph 8: it has 8, counted from 0.");
}

#[test]
fn the_latin_seed_maps_by_delta_and_by_the_glyph_array_and_names_what_it_does_not_read() {
    let font = read(&write::latin()).expect("read");
    assert_eq!(font.cmap_used(), CmapUsed { platform: 3, encoding: 1, format: 4 });
    let glyphs: Vec<_> = "Gabc\u{2000}\u{2001}\u{2002}".chars().map(|c| font.glyph(c).expect("asked")).collect();
    assert_eq!(glyphs, [Some(7), Some(1), None, Some(3), Some(6), Some(7), None]);
    let variants: Vec<_> = [
        ('A', '\u{FE00}'),
        ('C', '\u{FE00}'),
        ('D', '\u{FE00}'),
        ('E', '\u{FE00}'),
        ('A', '\u{E0100}'),
        ('B', '\u{E0100}'),
        ('A', '\u{FE01}'),
    ]
    .into_iter()
    .map(|(c, selector)| font.glyph_variant(c, selector).expect("asked"))
    .collect();
    assert_eq!(variants, [Some(1), Some(3), Some(7), None, Some(5), None, None]);
    assert_eq!(
        *font.metrics(),
        Metrics {
            units_per_em: 1000,
            ascender: 750,
            descender: -250,
            line_gap: 200,
            x_height: Some(500),
            cap_height: Some(700),
            underline: Some((-100, 50)),
            strikeout: Some((300, 50)),
            italic_angle: -12 << 16,
            weight: Some(450),
            vertical: None,
        }
    );
    let names = font.names();
    assert_eq!(names.family(), Some("Latin \u{a5}"), "Windows' English is preferred to Macintosh Roman");
    assert_eq!(names.subfamily(), Some("Book"));
    assert_eq!(names.full(), Some("Latin Book"), "Unicode's own platform is preferred to Windows' other languages");
    assert_eq!(names.postscript(), None, "a lone surrogate leaves the name out");
    assert_eq!((names.typographic_family(), names.typographic_subfamily()), (Some("Latin"), None));
    assert_eq!(
        font.unread(),
        [
            unread_table(b"COLR", Kind::Colour),
            unread_table(b"fpgm", Kind::Hinting),
            unread_table(b"glyf", Kind::Outlines),
            unread_table(b"kern", Kind::Layout),
            unread_table(b"loca", Kind::Outlines),
            unread_table(b"morx", Kind::Apple),
            Unread::Checksums,
            Unread::GlyphNames,
            Unread::Name { id: 6 },
        ]
    );
    for unread in font.unread() {
        let said = unread.to_string();
        assert!(said.ends_with('.') && said.starts_with(char::is_uppercase), "{said}");
    }
}

#[test]
fn the_wide_seed_maps_past_the_first_plane_by_format_12() {
    let font = read(&write::wide()).expect("read");
    assert_eq!(font.cmap_used(), CmapUsed { platform: 3, encoding: 10, format: 12 });
    let glyphs: Vec<_> = "@AGabc\u{1F600}\u{1F601}\u{1F602}".chars().map(|c| font.glyph(c).expect("asked")).collect();
    assert_eq!(glyphs, [None, Some(1), Some(7), Some(1), None, Some(3), Some(6), Some(7), None]);
}

#[test]
fn the_roman_seed_maps_unicode_through_macintosh_roman() {
    let font = read(&write::roman()).expect("read");
    assert_eq!(font.cmap_used(), CmapUsed { platform: 1, encoding: 0, format: 0 });
    let glyphs: Vec<_> = "AB\u{2022}\u{a5}\u{20ac}".chars().map(|c| font.glyph(c).expect("asked")).collect();
    assert_eq!(glyphs, [Some(1), None, Some(2), None, None]);
    let metrics = font.metrics();
    assert_eq!((metrics.weight, metrics.strikeout, metrics.x_height), (Some(700), Some((260, 45)), None));
    assert_eq!((metrics.ascender, metrics.descender, metrics.line_gap), (800, -200, 100), "OS/2 0 uses hhea's line");
}

#[test]
fn the_vertical_seed_reads_its_advances_origins_and_trimmed_map() {
    let font = read(&write::vertical()).expect("read");
    assert_eq!(font.cmap_used(), CmapUsed { platform: 3, encoding: 1, format: 6 });
    let glyphs: Vec<_> =
        "\u{3040}\u{3041}\u{3042}\u{3043}\u{3044}\u{3045}".chars().map(|c| font.glyph(c).expect("asked")).collect();
    assert_eq!(glyphs, [None, Some(1), Some(2), None, Some(4), None]);
    let down: Vec<_> = (0..GLYPHS).map(|g| font.advance(g, Axis::Vertical).expect("asked")).collect();
    assert_eq!(down, [1000, 900, 900, 900, 900, 900, 900, 900].map(Some));
    let origins: Vec<_> = (0..GLYPHS).map(|g| font.vertical_origin(g).expect("asked")).collect();
    assert_eq!(origins, [880, 880, 860, 880, 880, 870, 880, 880].map(Some));
    let metrics = font.metrics();
    assert_eq!(metrics.vertical, Some((500, -500, 0)));
    assert_eq!((metrics.ascender, metrics.underline, metrics.x_height), (800, Some((-80, 40)), None));
}

#[test]
fn a_symbol_font_maps_its_codes_from_u_f000() {
    let symbol = with(plain(), cmap(&[(3, 0, cmap4(&[by_delta(0xF041, 0xF042, 0x0FC0), END]))]));
    let font = read(&font(&symbol)).expect("read");
    assert_eq!(font.cmap_used(), CmapUsed { platform: 3, encoding: 0, format: 4 });
    let glyphs: Vec<_> = "AB\u{F041}C\u{141}".chars().map(|c| font.glyph(c).expect("asked")).collect();
    assert_eq!(glyphs, [Some(1), Some(2), Some(1), None, None]);
}

#[test]
fn a_segment_of_the_glyph_array_with_a_delta_adds_it_to_each_entry_and_keeps_zero_missing() {
    let ranged = Segment { start: 0x30, end: 0x33, delta: 2, glyphs: Some(vec![1, 0, 3, 5]) };
    let font = read(&font(&with(plain(), cmap(&[(3, 1, cmap4(&[ranged, END]))])))).expect("read");
    let glyphs: Vec<_> = "/0123".chars().map(|c| font.glyph(c).expect("asked")).collect();
    assert_eq!(glyphs, [None, Some(3), None, Some(5), Some(7)]);
}

#[test]
fn the_faces_of_a_collection_share_its_bytes_and_hash_and_are_told_apart() {
    let bytes: Arc<[u8]> = Arc::from(write::pair());
    let source = Source::new(Arc::clone(&bytes), &FontLimits::DEFAULT).expect("read");
    assert_eq!((source.faces(), source.signed()), (2, false));
    let limits = FontLimits::DEFAULT;
    let regular = rocketfactory_font::Font::read(&source, 0, &limits).expect("read");
    let bold = rocketfactory_font::Font::read(&source, 1, &limits).expect("read");
    assert_eq!((regular.names().subfamily(), bold.names().subfamily()), (Some("Regular"), Some("Bold")));
    assert_eq!((regular.metrics().ascender, bold.metrics().ascender), (800, 820));
    assert_eq!(bold.glyph('C'), Ok(Some(3)));
    assert_eq!(regular.id().source, source.hash());
    assert_eq!((regular.id().face, bold.id().face), (0, 1));
    assert_ne!(regular.id(), bold.id());
    assert_eq!(source.hash(), ContentHash::of(&bytes));
    assert_eq!(
        rocketfactory_font::Font::read(&source, 2, &limits).unwrap_err(),
        FontError::NoSuchFace { face: 2, faces: 2 }
    );
    let again = Source::new(Arc::from(write::pair()), &limits).expect("read");
    assert_eq!(
        rocketfactory_font::Font::read(&again, 1, &limits).expect("read").id(),
        bold.id(),
        "the same bytes are the same face"
    );
    assert_ne!(read(&font(&plain())).expect("read").id().source, source.hash());
}

#[test]
fn only_a_font_on_the_allowlist_is_read() {
    assert_eq!(refused(b"\x89PNG\r\n\x1a\n and the rest"), FontError::NotAFont);
    for head in [&b"true\0\x0b\0\0"[..], b"wOFF\0\x01\0\0", b"\0\x01\0", b""] {
        assert_eq!(refused(head), FontError::NotAllowed(Refusal::NotAllowed), "{head:?}");
    }
    let cff = with(write::without(write::without(plain(), b"glyf"), b"loca"), Table(*b"CFF ", vec![1, 0, 4, 1]));
    let font = read(&write::sfnt(u32::from_be_bytes(*b"OTTO"), &cff)).expect("read");
    assert_eq!(font.outlines(), Outlines::Cff);
    assert_eq!(font.unread()[0], unread_table(b"CFF ", Kind::Outlines));
}

#[test]
fn a_name_only_in_macintosh_roman_is_decoded_by_its_own_table() {
    let roman = write::name(&[(1, 0, 0, 1, b"Caf\x8e \xb4 \xdb \xf0".to_vec()), (1, 0, 0, 2, Vec::new())]);
    let font = read(&font(&with(plain(), roman))).expect("read");
    assert_eq!(font.names().family(), Some("Caf\u{e9} \u{a5} \u{20ac} \u{f8ff}"));
    assert_eq!(font.names().subfamily(), Some(""), "an empty name is a name");
    assert_eq!(
        font.unread(),
        [unread_table(b"glyf", Kind::Outlines), unread_table(b"loca", Kind::Outlines), Unread::Checksums]
    );
}
