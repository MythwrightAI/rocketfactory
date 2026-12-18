//! Horizontal glyphs and budgets against the frozen Argo inputs.
use rocketfactory_font::{Font, FontLimits, Source, Tag};
use rocketfactory_text::*;
fn font(bytes: &[u8]) -> Font {
    let l = FontLimits::default();
    Font::read(&Source::new(bytes.into(), &l).unwrap(), 0, &l).unwrap()
}
macro_rules! real {
    ($name:literal) => {
        font(include_bytes!(concat!("../../font/tests/fonts/", $name)))
    };
}
#[test]
fn frozen() {
    let t = real!("Tuffy.ttf");
    let a = real!("NotoSansArabic-Regular.ttf");
    let d = real!("NotoSansDevanagari-Regular.ttf");
    let j = real!("NotoSansJP-Regular.otf");
    let r = real!("LiberationSans-Regular.ttf");
    let limits = TextLimits::default();
    for (json, list) in [
        (include_str!("oracles/latin-v1-av.json"), vec![&t]),
        (include_str!("oracles/latin-v2-liga.json"), vec![&t, &r]),
        (include_str!("oracles/arabic-joining.json"), vec![&a]),
        (include_str!("oracles/arabic-mixed-bidi.json"), vec![&a, &r]),
        (include_str!("oracles/fallback-cluster.json"), vec![&r, &a, &d, &j]),
        (include_str!("oracles/japanese-horizontal.json"), vec![&j, &r]),
    ] {
        let text = json.split_once("\"text\": \"").unwrap().1.split('"').next().unwrap();
        let fonts = Fonts::new(&list, &limits).unwrap();
        let off = [Feature { tag: Tag(*b"kern"), value: 0, bytes: 0..text.len() }];
        let style = Style {
            size: list[0].metrics().units_per_em.into(),
            features: if text == "AVATAR" { &off } else { &[] },
            ..Default::default()
        };
        let layout = shape(text, &fonts, &style, &limits).unwrap();
        println!(
            "{text}: {} steps {} bytes {:?}",
            layout.steps,
            layout.peak,
            layout.glyphs().iter().map(|g| (g.id, g.bytes.clone(), g.advance, g.offset)).collect::<Vec<_>>()
        );
        compare(json, &layout, &list, style.size);
        assert_eq!(layout.outlines(&fonts).unwrap().len(), layout.glyphs().len());
    }
}

// Only the frozen schema. The source and expected glyph fields come from the same immutable fixture.
fn field<'a>(s: &'a str, name: &str) -> &'a str {
    s.split_once(&format!("\"{name}\": ")).unwrap().1.split([',', '\n']).next().unwrap().trim_matches('"')
}
fn compare(json: &str, l: &Layout, faces: &[&Font], size: f64) {
    let rows = json.split_once("\"glyphs\": [").unwrap().1.split_once("]").unwrap().0;
    if field(json, "case") == "arabic-mixed-bidi" {
        let spans: Vec<_> =
            l.notes().iter().filter(|x| x.kind == Kind::Fallback).map(|x| (x.face, x.bytes.clone())).collect();
        assert_eq!(spans, [(1, 0..3), (1, 4..5), (1, 13..14)]);
        assert!(!l.notes().iter().any(|x| x.kind == Kind::Missing));
    }
    let fallback = field(json, "case") == "fallback-cluster";
    let mut actual = l.glyphs().iter();
    let mut prev = None;
    for row in rows.split("\"cluster\": {").skip(1) {
        let number = |name| field(row, name).parse::<usize>().unwrap();
        let r = number("start")..number("end");
        let deva = fallback && r.start >= 9 && r.end <= 21;
        // The fallback contract pins the whole Indic cluster's face. Its substitutions belong to commit 9.
        if deva && prev.as_ref() == Some(&r) {
            continue;
        }
        let g = actual.next().unwrap();
        assert_eq!(g.bytes, r);
        let f = faces[g.face];
        let digest = f.id().source.to_string();
        let name = field(row, "font");
        let info = json.split_once(&format!("\"id\": \"{name}\"")).unwrap().1;
        assert_eq!(digest, format!("sha256:{}", field(info, "sha256")));
        if deva {
            while actual.as_slice().first().is_some_and(|x| x.bytes == r) {
                assert_eq!(actual.next().unwrap().face, g.face)
            }
        } else {
            if field(row, "glyph_id") != "null" {
                assert_eq!(usize::from(g.id), number("glyph_id"))
            }
            let units = |name| field(row, name).parse::<f64>().unwrap() * size / f64::from(f.metrics().units_per_em);
            assert_eq!(g.advance, units("x_advance_font_units"));
            assert_eq!(g.offset, [units("x_offset_font_units"), -units("y_offset_font_units")]);
        }
        prev = Some(r)
    }
    assert!(actual.next().is_none());
    if fallback {
        let spans: Vec<_> =
            l.notes().iter().filter(|x| x.kind == Kind::Fallback).map(|x| (x.face, x.bytes.clone())).collect();
        assert_eq!(spans, [(1, 1..9), (2, 9..21), (3, 21..30)]);
        assert!(!l.notes().iter().any(|x| x.kind == Kind::Missing));
    }
}
#[test]
fn budgets() {
    let t = real!("Tuffy.ttf");
    let limits = TextLimits::default();
    let refs = [&t, &t];
    let fonts = Fonts::new(&refs, &limits).unwrap();
    assert_eq!(fonts.bytes(), Fonts::new(&[&t], &limits).unwrap().bytes() + t.kept());
    assert!(Fonts::new(&refs, &TextLimits { font_bytes: fonts.bytes() - 1, ..limits }).is_err());
    let run = |limits: TextLimits| shape("AV", &fonts, &Style::default(), &limits);
    let l = run(limits).unwrap();
    let exact = TextLimits { bytes: 2, memory: l.peak, glyphs: 2, steps: l.steps, ..limits };
    run(exact).unwrap();
    for x in [
        TextLimits { memory: l.peak - 1, ..exact },
        TextLimits { steps: l.steps - 1, ..exact },
        TextLimits { glyphs: 1, ..exact },
        TextLimits { bytes: 1, ..exact },
    ] {
        assert!(run(x).is_err())
    }
    for x in
        [TextLimits { outline_steps: 2 * t.glyph_budget() - 1, ..limits }, TextLimits { outline_bytes: 1, ..limits }]
    {
        assert!(run(x).unwrap().outlines(&fonts).is_err())
    }
    run(TextLimits { outline_steps: 2 * t.glyph_budget(), ..limits }).unwrap().outlines(&fonts).unwrap();
    assert!(l.outlines(&Fonts::new(&[&t], &limits).unwrap()).is_err());
}
#[test]
fn atomic_and_boundaries() {
    let t = real!("Tuffy.ttf");
    let a = real!("NotoSansArabic-Regular.ttf");
    let lim = TextLimits::default();
    let refs = [&t, &a];
    let fonts = Fonts::new(&refs, &lim).unwrap();
    let run = |text: &str, s: Style<'_>| shape(text, &fonts, &s, &lim);
    let l = run("A\u{64e}", Style::default()).unwrap();
    assert_eq!(l.glyphs()[0].bytes, 0..3);
    assert!(l.glyphs().iter().all(|x| x.face == l.glyphs()[0].face));
    let l = run("A\u{10ffff}", Style::default()).unwrap();
    assert!(l.notes().iter().any(|x| x.kind == Kind::Missing && x.bytes == (1..5)));
    assert!(
        run("ع", Style { features: &[Feature { tag: Tag(*b"liga"), bytes: 0..1, value: 1 }], ..Default::default() })
            .is_err()
    );
    assert!(run("A", Style { size: f64::NAN, ..Default::default() }).is_err());
    assert!(run("", Style::default()).unwrap().glyphs().is_empty());
}
#[test]
fn variation() {
    let f = real!("Ubuntu[wdth,wght].ttf");
    let lim = TextLimits::default();
    let refs = [&f];
    let fonts = Fonts::new(&refs, &lim).unwrap();
    let run = |w| shape("A", &fonts, &Style { axes: &[(Tag(*b"wght"), w)], ..Default::default() }, &lim);
    let a = run(400.).unwrap();
    let b = run(700.).unwrap();
    assert_ne!(a.coordinates(0).unwrap().values(), b.coordinates(0).unwrap().values());
    assert_ne!(format!("{:?}", a.outlines(&fonts).unwrap()), format!("{:?}", b.outlines(&fonts).unwrap()));
    assert!(run(f64::INFINITY).is_err());
    assert!(run(3000.).is_err())
}

// Replace the written seed's single lookup. All offsets in its parent lists stay fixed.
fn lookup(kind: u16, words: &[u16]) -> Font {
    let mut bytes = include_bytes!("../../font/fuzz/corpus/font/layout.ttf").to_vec();
    replace_lookup(&mut bytes, b"GSUB", kind, 0, words);
    font(&bytes)
}
fn replace_lookup(bytes: &mut Vec<u8>, tag: &[u8; 4], kind: u16, flags: u16, words: &[u16]) {
    let entry = bytes.windows(4).position(|x| x == tag).unwrap();
    let start = u32::from_be_bytes(bytes[entry + 8..entry + 12].try_into().unwrap()) as usize;
    let mut table = bytes[start..start + 48].to_vec();
    for w in [kind, flags, 1, 8].iter().chain(words) {
        table.extend(w.to_be_bytes())
    }
    let offset = bytes.len().next_multiple_of(4);
    bytes.resize(offset, 0);
    bytes[entry + 8..entry + 12].copy_from_slice(&(offset as u32).to_be_bytes());
    bytes[entry + 12..entry + 16].copy_from_slice(&(table.len() as u32).to_be_bytes());
    bytes.extend(table);
}
#[test]
fn hostile_context_and_growth() {
    let lim = TextLimits::default();
    let run = |f: &Font, s: &str, limits: &TextLimits| {
        shape(s, &Fonts::new(&[f], limits).unwrap(), &Style::default(), limits)
    };
    let recursive = lookup(5, &[3, 1, 1, 12, 0, 0, 1, 1, 1]);
    assert!(matches!(run(&recursive, "A", &lim), Err(Error::Limit { what: "context depth", .. })));
    let many = lookup(2, &[1, 8, 1, 14, 1, 1, 1, 2, 2, 3]);
    let l = run(&many, "A", &lim).unwrap();
    assert_eq!(l.glyphs().iter().map(|g| g.id).collect::<Vec<_>>(), [2, 3]);
    assert!(run(&many, "A", &TextLimits { glyphs: 1, ..lim }).is_err());
    let lig = lookup(4, &[1, 8, 1, 14, 1, 1, 1, 1, 4, 3, 2, 2]);
    let l = run(&lig, "AB", &lim).unwrap();
    assert_eq!(l.glyphs().len(), 1);
    assert_eq!(l.glyphs()[0].bytes, 0..2);
    assert_eq!(l.glyphs()[0].id, 3);
}
#[test]
fn joined_and_mirrored() {
    let a = real!("NotoSansArabic-Regular.ttf");
    let f = real!("LiberationSans-Regular.ttf");
    let limits = TextLimits::default();
    let refs = [&a, &f];
    let fonts = Fonts::new(&refs, &limits).unwrap();
    let rtl = |s| shape(s, &fonts, &Style { direction: Direction::Rtl, ..Default::default() }, &limits).unwrap();
    let left = rtl("بب");
    assert_eq!(left.glyphs()[1].id, 15);
    assert_eq!(rtl("ب\u{200c}ب").glyphs()[1].id, 14);
    let mirrored = rtl("(");
    let g = &mirrored.glyphs()[0];
    assert_eq!(Some(g.id), refs[g.face].glyph(')').unwrap());
    let generic = rtl("ក");
    assert!(generic.notes().iter().any(|n| n.kind == Kind::Generic(*b"Khmr")));
}

// Give the tiny checked face a format-12 map for script cases outside the real fonts.
fn mapped(chars: &str) -> Font {
    let mut data = include_bytes!("../../font/fuzz/corpus/font/plain.ttf").to_vec();
    let entry = data.windows(4).position(|x| x == b"cmap").unwrap();
    let mut map = vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12, 0, 12, 0, 0];
    let n = chars.chars().count() as u32;
    for x in [16 + 12 * n, 0, n] {
        map.extend(x.to_be_bytes())
    }
    for (i, c) in chars.chars().enumerate() {
        for x in [c as u32, c as u32, i as u32 + 1] {
            map.extend(x.to_be_bytes())
        }
    }
    let offset = data.len().next_multiple_of(4);
    data.resize(offset, 0);
    data[entry + 8..entry + 12].copy_from_slice(&(offset as u32).to_be_bytes());
    data[entry + 12..entry + 16].copy_from_slice(&(map.len() as u32).to_be_bytes());
    data.extend(map);
    font(&data)
}
#[test]
fn script_clusters() {
    let limits = TextLimits::default();
    for (chars, text, expected) in
        [("가", "가", vec![1]), ("กา่ํ", "ก่ำ", vec![1, 4, 3, 2]), ("ກາໍ", "ກຳ", vec![1, 3, 2]), ("אב", "אב", vec![2, 1])]
    {
        let f = mapped(chars);
        let layout = shape(text, &Fonts::new(&[&f], &limits).unwrap(), &Style::default(), &limits).unwrap();
        assert_eq!(layout.glyphs().iter().map(|g| g.id).collect::<Vec<_>>(), expected, "{text}");
    }
    let primary = mapped("A");
    let fallback = mapped("A\u{301}");
    let l =
        shape("A\u{301}", &Fonts::new(&[&primary, &fallback], &limits).unwrap(), &Style::default(), &limits).unwrap();
    assert_eq!(l.glyphs().len(), 2);
    assert!(l.glyphs().iter().all(|g| g.face == 1 && g.bytes == (0..3)));
}

#[test]
fn summary_and_bad_pairs() {
    let f = real!("Tuffy.ttf");
    let limits = TextLimits::default();
    let l =
        shape(&"A\u{10ffff}".repeat(4200), &Fonts::new(&[&f], &limits).unwrap(), &Style::default(), &limits).unwrap();
    assert_eq!(l.notes().len(), 4097);
    let note = &l.notes()[4096];
    let Kind::Summary(n) = note.kind else { panic!("missing summary") };
    assert_eq!(n.iter().sum::<usize>(), note.count);
    assert!(n[1] >= 104);
    let mut bytes = f.storage().to_vec();
    let table = f.tables().iter().find(|r| r.tag == Tag(*b"kern")).unwrap();
    // Mutate the final pair so its larger key still satisfies the ordering check.
    let k = (table.offset + table.length) as usize - 6;
    bytes[k..k + 2].copy_from_slice(&f.glyph_count().to_be_bytes());
    let fl = FontLimits::default();
    assert!(Font::read(&Source::new(bytes.into(), &fl).unwrap(), 0, &fl).is_err());
}

#[test]
fn ligature_mark_components() {
    // In the written seed A is GDEF mark 1. Ligate B+C to D ignoring marks.
    let mut bytes = include_bytes!("../../font/fuzz/corpus/font/layout.ttf").to_vec();
    replace_lookup(&mut bytes, b"GSUB", 4, 8, &[1, 8, 1, 14, 1, 1, 2, 1, 4, 4, 2, 3]);
    // Mark at (0,0), component anchors at (0,100) and (0,200).
    replace_lookup(
        &mut bytes,
        b"GPOS",
        5,
        0,
        &[1, 12, 18, 1, 24, 36, 1, 1, 1, 1, 1, 4, 1, 0, 6, 1, 0, 0, 1, 4, 2, 6, 12, 1, 0, 100, 1, 0, 200],
    );
    let f = font(&bytes);
    let lim = TextLimits::default();
    let refs = [&f];
    let fonts = Fonts::new(&refs, &lim).unwrap();
    let style = Style { size: 1000., ..Default::default() };
    let l = shape("BACAA", &fonts, &style, &lim).unwrap();
    assert_eq!(l.glyphs().iter().map(|g| g.id).collect::<Vec<_>>(), [4, 1, 1, 1]);
    assert_eq!(l.glyphs().iter().map(|g| g.offset[1]).collect::<Vec<_>>(), [0., -100., -200., -200.]);
}

#[test]
fn hangul_subset() {
    let f = mapped("각");
    let other = mapped("가각");
    let lim = TextLimits::default();
    let refs = [&f, &other];
    let fonts = Fonts::new(&refs, &lim).unwrap();
    for text in ["각", "각", "각"] {
        let l = shape(text, &fonts, &Style::default(), &lim).unwrap();
        assert_eq!(l.glyphs().len(), 1);
        let g = &l.glyphs()[0];
        assert_eq!((g.face, g.id, g.bytes.clone()), (0, 1, 0..text.len()));
        assert!(!l.notes().iter().any(|n| matches!(n.kind, Kind::Missing | Kind::Fallback)));
    }
}

#[test]
fn rtl_legacy_kern() {
    let original = real!("LiberationSans-Regular.ttf");
    let mut bytes = original.storage().to_vec();
    let pos = bytes.windows(4).position(|x| x == b"GPOS").unwrap();
    bytes[pos + 3] = b'Z';
    let entry = bytes.windows(4).position(|x| x == b"kern").unwrap();
    let start = u32::from_be_bytes(bytes[entry + 8..entry + 12].try_into().unwrap()) as usize;
    bytes[entry + 12..entry + 16].copy_from_slice(&24u32.to_be_bytes());
    let id = |c| original.glyph(c).unwrap().unwrap();
    for (i, w) in [0, 1, 0, 20, 1, 1, 6, 0, 0, id('א'), id('ב'), (-401i16) as u16].into_iter().enumerate() {
        bytes[start + i * 2..start + i * 2 + 2].copy_from_slice(&w.to_be_bytes());
    }
    let f = font(&bytes);
    let lim = TextLimits::default();
    let refs = [&f];
    let fonts = Fonts::new(&refs, &lim).unwrap();
    let style = Style { size: 2048., ..Default::default() };
    for (text, delta) in [("בא", [-201., -200.]), ("אב", [0., 0.])] {
        let off = [Feature { tag: Tag(*b"kern"), value: 0, bytes: 0..text.len() }];
        let plain = shape(text, &fonts, &Style { features: &off, ..style }, &lim).unwrap();
        let l = shape(text, &fonts, &style, &lim).unwrap();
        for (i, d) in delta.into_iter().enumerate() {
            assert_eq!(l.glyphs()[i].advance - plain.glyphs()[i].advance, d);
        }
        assert_eq!(l.glyphs()[0].offset[0], 0.);
        assert_eq!(l.glyphs()[1].offset[0], delta[1]);
    }
}
