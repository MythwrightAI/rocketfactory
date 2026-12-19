//! Seeded horizontal shaping over the checked font corpus on both targets.
use rocketfactory_font::{Font, FontLimits, Source, Tag};
use rocketfactory_text::*;
const BUDGET: usize = 1_000;
pub(crate) const FONT: &[&[u8]] = &[
    include_bytes!("../../../font/fuzz/corpus/font/cff.otf"),
    include_bytes!("../../../font/fuzz/corpus/font/cid.otf"),
    include_bytes!("../../../font/fuzz/corpus/font/collection.ttc"),
    include_bytes!("../../../font/fuzz/corpus/font/composite.ttf"),
    include_bytes!("../../../font/fuzz/corpus/font/latin.ttf"),
    include_bytes!("../../../font/fuzz/corpus/font/plain.ttf"),
    include_bytes!("../../../font/fuzz/corpus/font/roman.ttf"),
    include_bytes!("../../../font/fuzz/corpus/font/vertical.ttf"),
    include_bytes!("../../../font/fuzz/corpus/font/wide.ttf"),
    include_bytes!("../../../font/fuzz/corpus/font/variable.ttf"),
    include_bytes!("../../../font/fuzz/corpus/font/blend.otf"),
    include_bytes!("../../../font/fuzz/corpus/font/layout.ttf"),
];
#[test]
fn seeded() {
    let mut seed = 993u32;
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as usize
    };
    let limits = TextLimits::default();
    let fl = FontLimits::default();
    let real: &[&[u8]] = &[
        include_bytes!("../../../font/tests/fonts/Tuffy.ttf"),
        include_bytes!("../../../font/tests/fonts/NotoSansArabic-Regular.ttf"),
    ];
    let mut faces = Vec::new();
    for bytes in FONT.iter().chain(real) {
        let s = Source::new((*bytes).into(), &fl).unwrap();
        for i in 0..s.faces() {
            faces.push(Font::read(&s, i, &fl).unwrap())
        }
    }
    let alphabet: Vec<_> =
        "\0AVaBfi لاشَ\u{202b}\u{2066}\u{2069}\u{200c}\u{200d}\u{301}()\n\u{fe0f}אבกิำ한日（、）".chars().collect();
    for i in 0..BUDGET {
        let f = &faces[i % faces.len()];
        let slots = [f, &faces[next() % faces.len()]];
        let fonts = Fonts::new(&slots, &limits).unwrap();
        let text: String = (0..next() % 48 + 1).map(|_| alphabet[next() % alphabet.len()]).collect();
        let c = f.coords(&[]).unwrap();
        let mut features = Vec::new();
        for table in [f.layout().substitutions(&c).unwrap(), f.layout().positioning(&c).unwrap()] {
            for script in table.scripts().chain([Tag(*b"DFLT")]) {
                for feature in table.features(script, None) {
                    if !features.iter().any(|x: &Feature| x.tag == feature.tag) {
                        features.push(Feature { tag: feature.tag, value: 1, bytes: 0..text.len() })
                    }
                }
            }
        }
        let style = Style { features: &features, ..Default::default() };
        let prepare = if i % 2 == 0 { Shaped::vertical_rl } else { Shaped::new };
        let shaped = prepare(&text, &fonts, &style, &limits).unwrap();
        let frames = [
            Frame::Area { origin: [0.; 2], width: (i % 79) as f64, height: shaped.height() * (i % 4) as f64 },
            Frame::Point { origin: [3., 5.] },
        ];
        let whole = shaped.lay_out(&frames, Align::Start).unwrap();
        let prefix = shaped.lay_out(&frames[..1], Align::Start).unwrap();
        let resumed = shaped.resume(&prefix, &frames[1..]).unwrap();
        assert_eq!(whole.glyphs(), resumed.glyphs());
        assert_eq!(whole.lines(), resumed.lines());
        assert_eq!(whole.carets(), resumed.carets());
        assert_eq!(whole.notes(), resumed.notes());
        assert_eq!(whole.overflow(), None);
        assert_eq!(whole.outlines(&fonts).unwrap().len(), whole.glyphs().len());
        match shape(&text, &fonts, &style, &limits) {
            Ok(l) => {
                let mut spans: Vec<_> = l.glyphs().iter().map(|g| (g.bytes.start, g.bytes.end, g.face)).collect();
                spans.sort_unstable();
                spans.dedup();
                let mut at = 0;
                for (a, b, _) in spans {
                    assert_eq!(at, a);
                    assert!(text.get(a..b).is_some() && a < b);
                    at = b
                }
                assert_eq!(at, text.len());
                assert_eq!(l.outlines(&fonts).unwrap().len(), l.glyphs().len())
            }
            Err(e) => assert!(matches!(e, Error::Limit { .. }) && e.to_string().ends_with('.'), "{e}"),
        }
    }
}
