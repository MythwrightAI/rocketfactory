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

const READ: [&[u8; 4]; 18] = [
    b"GDEF", b"GSUB", b"GPOS", b"head", b"maxp", b"hhea", b"hmtx", b"vhea", b"vmtx", b"VORG", b"OS/2", b"post",
    b"kern", b"name", b"cmap", b"loca", b"glyf", b"CFF ",
];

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
        let coords = font.coords(&[]).unwrap();
        let layout = font.layout();
        for t in [layout.substitutions(&coords).unwrap(), layout.positioning(&coords).unwrap()] {
            if name != "Tuffy" {
                assert!(t.lookup_count() > 0, "{name}");
                assert!(t.scripts().any(|script| t.features(script, None).any(|f| f.lookups().len() > 0)));
            }
        }
    }
}

/// Every glyph of `font` drawn, a line each in the words the outside reader's dump uses (`M`, `L`, `Q`, `C`, and `Z`
/// closing each contour), in units.
pub(crate) fn drawn(font: &Font) -> String {
    let mut out = String::new();
    for glyph in 0..font.glyph_count() {
        let mut pen = super::glyphs::Drawing::default();
        font.outline(glyph, &mut pen).expect("drawn");
        out += &format!("{glyph}:");
        for word in &pen.0 {
            out.push(' ');
            out += word;
        }
        out.push('\n');
    }
    out
}

#[test]
fn every_glyph_of_the_five_real_fonts_is_drawn() {
    let limits = FontLimits::DEFAULT;
    for (name, bytes) in FONTS {
        let font = Font::read(&Source::new(Arc::from(bytes), &limits).expect("read"), 0, &limits).expect("read");
        let drawn = drawn(&font);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(folder) = std::env::var_os("RF_DRAWN") {
            std::fs::write(std::path::Path::new(&folder).join(format!("{name}.txt")), &drawn).expect("written");
        }
        assert_eq!(drawn.lines().count(), usize::from(font.glyph_count()), "{name}");
    }
}

/// Each real font's drawing hashed, and every point of it made 37.5 units to an em in `f64` and hashed bit for bit: the
/// same on every target, so native and WebAssembly draw the same outlines to the same numbers.
const PINNED: [(&str, &str); 5] = [
    (
        "sha256:349bb95695397480a5e07cd1faa322e018763cb2db4e30242bb45acb9f6ab7cd",
        "sha256:bc47fe58b81d2940bdcaeba05b87a9a5bdd8c63f0413ae39015e3686d7ca4026",
    ),
    (
        "sha256:3f38fad0594f715d3833d5c9cf2e31248666b91a51b8e94da12e6cad1067d04f",
        "sha256:572ed0d0c71f55f306d0627b96696a96f52f43960bedcd24091c74e84101a848",
    ),
    (
        "sha256:29a68c55b2b4642f0c545b160f2db205cda0aa7176531b153292e0be78584db8",
        "sha256:b6c19675a769f4ce54a856a50ab0b2d195fc41958a34e2f35de6b3a98b95d2be",
    ),
    (
        "sha256:a09f905f183183926db2800a36f2e11f7b98f79857cc45c6c704fb8152cbe300",
        "sha256:f1331022202d5be26022e4c8f1fa34effda7ee83a65423f85ef34edbc250dc8e",
    ),
    (
        "sha256:638cdf6ebb4f13b3aedc704f1b55eaa4b2b63e7dc1a719c9c62b3eebd89046cb",
        "sha256:5ed2dd51bb232082f7f0a02143549190a4c4813da92eb9e894c59545e2ab4aea",
    ),
];

/// A pen that hashes each point made `size` units to an em, its bits as `f64`.
struct Scaled {
    hasher: rocketfactory_core::ContentHasher,
    units: u16,
}

impl Scaled {
    fn points(&mut self, word: &str, points: &[rocketfactory_font::Point]) {
        self.hasher.str(word);
        for point in points {
            for value in [point.x, point.y] {
                self.hasher.u64(value.scaled(37.5, self.units).to_bits());
            }
        }
    }
}

impl rocketfactory_font::Pen for Scaled {
    fn move_to(&mut self, to: rocketfactory_font::Point) {
        self.points("M", &[to]);
    }

    fn line_to(&mut self, to: rocketfactory_font::Point) {
        self.points("L", &[to]);
    }

    fn quad_to(&mut self, control: rocketfactory_font::Point, to: rocketfactory_font::Point) {
        self.points("Q", &[control, to]);
    }

    fn cubic_to(
        &mut self,
        first: rocketfactory_font::Point,
        second: rocketfactory_font::Point,
        to: rocketfactory_font::Point,
    ) {
        self.points("C", &[first, second, to]);
    }

    fn close(&mut self) {
        self.points("Z", &[]);
    }
}

#[test]
fn every_real_glyph_draws_the_same_bits_natively_and_in_webassembly() {
    let limits = FontLimits::DEFAULT;
    let mut said = Vec::new();
    for (name, bytes) in FONTS {
        let font = Font::read(&Source::new(Arc::from(bytes), &limits).expect("read"), 0, &limits).expect("read");
        let drawing = rocketfactory_core::ContentHash::of(drawn(&font).as_bytes()).to_string();
        let mut pen = Scaled { hasher: rocketfactory_core::ContentHasher::new(), units: font.metrics().units_per_em };
        for glyph in 0..font.glyph_count() {
            font.outline(glyph, &mut pen).expect("drawn");
        }
        said.push((name, drawing, pen.hasher.finish().to_string()));
    }
    for (name, drawing, scaled) in &said {
        eprintln!("(\"{drawing}\", \"{scaled}\"), // {name}");
    }
    for ((name, drawing, scaled), (pinned_drawing, pinned_scaled)) in said.iter().zip(PINNED) {
        assert_eq!((drawing.as_str(), scaled.as_str()), (pinned_drawing, pinned_scaled), "{name}");
    }
}
