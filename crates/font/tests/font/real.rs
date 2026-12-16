//! The five real fonts, read whole: each held to what was read of it apart from this crate (tests/fonts/README.md), and
//! its figures said, the steps a byte and the bytes kept that the limits are set from.

use std::sync::Arc;

use rocketfactory_font::{Axis, Font, FontLimits, Kind, Outlines, Source, Unread};

/// The five fonts, by name.
pub(crate) const FONTS: [(&str, &[u8]); 5] = [
    ("Liberation Sans", include_bytes!("../fonts/LiberationSans-Regular.ttf")),
    ("Tuffy", include_bytes!("../fonts/Tuffy.ttf")),
    ("Noto Sans Arabic", include_bytes!("../fonts/NotoSansArabic-Regular.ttf")),
    ("Noto Sans Devanagari", include_bytes!("../fonts/NotoSansDevanagari-Regular.ttf")),
    ("Noto Sans JP", include_bytes!("../fonts/NotoSansJP-Regular.otf")),
];

/// Tables, units per em, glyphs, the line, and a character the font maps.
type Facts = (usize, u16, u16, (i16, i16, i16), char);

/// What was read of each apart from this crate: tables, units per em, glyphs, the line (`OS/2`'s where the font says
/// to use it, Tuffy and the first two Noto fonts, else `hhea`'s), and a character it maps.
const FACTS: [Facts; 5] = [
    (19, 2048, 2620, (1854, -434, 67), 'A'),
    (17, 2048, 1502, (1597, -505, 0), 'A'),
    (13, 1000, 1399, (1374, -738, 0), '\u{628}'),
    (13, 1000, 845, (896, -408, 0), '\u{915}'),
    (17, 1000, 17_936, (1160, -288, 0), '\u{3042}'),
];

const READ: [&[u8; 4]; 11] =
    [b"head", b"maxp", b"hhea", b"hmtx", b"vhea", b"vmtx", b"VORG", b"OS/2", b"post", b"name", b"cmap"];

#[test]
fn the_five_real_fonts_read_what_was_read_of_them_apart_and_say_their_figures() {
    let limits = FontLimits::DEFAULT;
    eprintln!("| Font | Bytes | Source's steps | Face's steps | Steps a byte | Kept | Peak | Source kept |");
    for ((name, bytes), (tables, units, glyphs, line, c)) in FONTS.into_iter().zip(FACTS) {
        let source = Source::new(Arc::from(bytes), &limits).expect("read");
        let font = Font::read(&source, 0, &limits).expect("read");
        assert_eq!(source.faces(), 1);
        assert_eq!(font.names().family(), Some(name));
        assert_eq!(font.tables().len(), tables, "{name}");
        let metrics = font.metrics();
        assert_eq!((metrics.units_per_em, font.glyph_count()), (units, glyphs), "{name}");
        assert_eq!(font.outlines(), if name == "Noto Sans JP" { Outlines::Cff } else { Outlines::TrueType });
        let glyph = font.glyph(c).expect("asked").expect("mapped");
        assert!(glyph > 0 && glyph < glyphs);
        assert!(font.advance(glyph, Axis::Horizontal).expect("asked").is_some_and(|advance| advance > 0));
        assert_eq!((metrics.ascender, metrics.descender, metrics.line_gap), line, "{name}");
        assert_eq!(
            font.unread().contains(&Unread::GlyphNames),
            name != "Noto Sans JP",
            "{name}: post 2 names its glyphs"
        );
        let not_read: Vec<_> =
            font.tables().iter().filter(|record| !READ.contains(&&record.tag.0)).map(|record| record.tag).collect();
        let said: Vec<_> = font
            .unread()
            .iter()
            .filter_map(|unread| match unread {
                Unread::Table { tag, kind } => {
                    assert_eq!(*kind, Kind::of(*tag));
                    Some(*tag)
                }
                _ => None,
            })
            .collect();
        assert_eq!(said, not_read, "{name}: every table not read is said, and no other");
        assert!(font.steps() <= limits.budget(bytes.len() as u64));
        eprintln!(
            "| {name} | {} | {} | {} | {:.4} | {} | {} | {} |",
            bytes.len(),
            source.steps(),
            font.steps(),
            font.steps() as f64 / bytes.len() as f64,
            font.kept(),
            font.peak(),
            source.kept()
        );
    }
}

#[test]
fn the_cff_font_has_vertical_metrics_and_origins_and_the_others_their_layout_tables() {
    let limits = FontLimits::DEFAULT;
    let read =
        |bytes: &[u8]| Font::read(&Source::new(Arc::from(bytes), &limits).expect("read"), 0, &limits).expect("read");
    let japanese = read(FONTS[4].1);
    let glyph = japanese.glyph('\u{3042}').expect("asked").expect("mapped");
    assert_eq!(japanese.advance(glyph, Axis::Vertical), Ok(Some(1000)));
    assert!(japanese.vertical_origin(glyph).expect("asked").is_some());
    assert!(japanese.metrics().vertical.is_some());
    for (name, bytes) in FONTS {
        let font = read(bytes);
        let layout =
            font.unread().iter().filter(|unread| matches!(unread, Unread::Table { kind: Kind::Layout, .. })).count();
        assert!(layout >= 3 || name == "Tuffy", "{name}: GDEF, GSUB and GPOS are said as not read yet");
    }
}
