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
        // Frozen in Argo argo-text/tests/fixtures/shaping/indic-deva.json.
        (include_str!("oracles/indic-deva.json"), vec![&d]),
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
        if field(json, "case") == "arabic-mixed-bidi" {
            let p = lay_out(text, &fonts, &style, &limits, POINT, Align::Start).unwrap();
            compare(json, &p, &list, style.size);
            assert_eq!(p.lines().len(), 1);
            assert_eq!(p.lines()[0].base, 0);
            assert_eq!((p.lines()[0].width * 1024. / style.size).round(), 6989.);
        }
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
    for row in rows.split("\"cluster\": {").skip(1) {
        let number = |name| field(row, name).parse::<usize>().unwrap();
        let r = number("start")..number("end");
        let g = actual.next().unwrap();
        assert_eq!(g.bytes, r);
        let f = faces[g.face];
        let digest = f.id().source.to_string();
        let name = field(row, "font");
        let info = json.split_once(&format!("\"id\": \"{name}\"")).unwrap().1;
        assert_eq!(digest, format!("sha256:{}", field(info, "sha256")));
        if field(row, "glyph_id") != "null" {
            assert_eq!(usize::from(g.id), number("glyph_id"))
        }
        let units = |name| field(row, name).parse::<f64>().unwrap() * size / f64::from(f.metrics().units_per_em);
        assert_eq!(g.advance, units("x_advance_font_units"));
        assert_eq!(g.offset, [units("x_offset_font_units"), -units("y_offset_font_units")]);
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
    let work: u64 = l.glyphs().iter().map(|g| t.outline_work(g.id, l.coordinates(g.face).unwrap()).unwrap()).sum();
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
    for x in [TextLimits { outline_steps: work - 1, ..limits }, TextLimits { outline_bytes: 1, ..limits }] {
        assert!(run(x).unwrap().outlines(&fonts).is_err())
    }
    run(TextLimits { outline_steps: work, ..limits }).unwrap().outlines(&fonts).unwrap();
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

#[test]
fn outline_work() {
    use rocketfactory_font::{Pen, Point};
    struct Count(u64);
    impl Pen for Count {
        fn move_to(&mut self, _: Point) {
            self.0 += 1
        }
        fn line_to(&mut self, _: Point) {
            self.0 += 1
        }
        fn quad_to(&mut self, _: Point, _: Point) {
            self.0 += 1
        }
        fn cubic_to(&mut self, _: Point, _: Point, _: Point) {
            self.0 += 1
        }
        fn close(&mut self) {
            self.0 += 1
        }
    }
    let t = real!("Tuffy.ttf");
    let lim = TextLimits::default();
    let refs = [&t];
    let fonts = Fonts::new(&refs, &lim).unwrap();
    for n in [1025, 4096] {
        let l = shape(&"A".repeat(n), &fonts, &Style::default(), &lim).unwrap();
        assert_eq!(l.outlines(&fonts).unwrap().len(), n);
    }
    for bytes in [
        include_bytes!("../../font/fuzz/corpus/font/composite.ttf").as_slice(),
        include_bytes!("../../font/fuzz/corpus/font/variable.ttf"),
        include_bytes!("../../font/fuzz/corpus/font/cff.otf"),
        include_bytes!("../../font/fuzz/corpus/font/cid.otf"),
        include_bytes!("../../font/fuzz/corpus/font/blend.otf"),
        include_bytes!("../../font/tests/fonts/Ubuntu[wdth,wght].ttf"),
    ] {
        let f = font(bytes);
        assert!(f.outline_work(0, &t.coords(&[]).unwrap()).is_err());
        for edge in [0, 1, 2] {
            let axes: Vec<_> = f.axes().iter().map(|a| (a.tag, [a.min, a.default, a.max][edge].to_f64())).collect();
            let coords = f.coords(&axes).unwrap();
            assert!(f.outline_work(f.glyph_count(), &coords).is_err());
            for id in 0..f.glyph_count() {
                let work = f.outline_work(id, &coords).unwrap();
                let mut pen = Count(0);
                f.outline_at(id, &coords, &mut pen).unwrap();
                assert!(work >= pen.0 && work > 0);
            }
        }
    }
}

fn area(width: f64, height: f64) -> Frame {
    Frame::Area { origin: [4., 9.], width, height }
}
const POINT: Frame = Frame::Point { origin: [3., 40.] };
fn same(a: &Layout, b: &Layout) {
    assert_eq!(a.frames(), b.frames());
    assert_eq!(a.lines(), b.lines());
    assert_eq!(a.carets(), b.carets());
    assert_eq!(a.glyphs(), b.glyphs());
    assert_eq!(a.notes(), b.notes());
    assert_eq!(a.overflow(), b.overflow());
}
#[test]
fn every_prefix() {
    let a = real!("NotoSansArabic-Regular.ttf");
    let t = real!("LiberationSans-Regular.ttf");
    let l = TextLimits::default();
    let list = [&a, &t];
    let fonts = Fonts::new(&list, &l).unwrap();
    for text in [
        "",
        "\r\n",
        "A\n\n",
        "ABC (سلام) 123",
        "سلام \u{2066}hey 123\u{2069} (45)",
        "\u{202b}\u{202c}",
        "a \u{308}b\u{1c}c\u{2028}",
        "אA ב 123\n\u{b}",
    ] {
        let s = Shaped::new(text, &fonts, &Style::default(), &l).unwrap();
        let h = s.height();
        let fs = [area(30., h.next_down()), area(12., h), area(24., h * 2.), area(0., h), POINT];
        let whole = s.lay_out(&fs, Align::Start).unwrap();
        assert!(whole.overflow().is_none());
        assert_eq!(whole.frames()[0].bytes, 0..0);
        assert_eq!(whole.frames()[0].lines, 0..0);
        let mut cursor = 0;
        for line in whole.lines() {
            assert_eq!(line.bytes.start, cursor);
            cursor = line.bytes.end;
            assert!(!line.carets.is_empty());
        }
        assert_eq!(cursor, text.len());
        for i in 0..=fs.len() {
            let p = s.lay_out(&fs[..i], Align::Start).unwrap();
            let q = s.resume(&p, &fs[i..]).unwrap();
            same(&whole, &q);
        }
        same(&whole, &whole.aligned(Align::Center).unwrap().aligned(Align::Start).unwrap());
    }
}
#[test]
fn empty_tail() {
    let f = mapped("A");
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    for text in ["A\r\n", "A\u{b}", "A\u{c}", "A\u{1e}", "A\u{2028}", "A\u{2029}"] {
        let s = Shaped::new(text, &fonts, &Style::default(), &l).unwrap();
        let first = s.lay_out(&[area(100., s.height())], Align::Left).unwrap();
        assert_eq!(first.overflow(), Some(text.len()), "{text:?}");
        assert_eq!(first.lines()[0].end, End::Hard);
        let rest = s.resume(&first, &[POINT]).unwrap();
        assert_eq!(rest.lines().len(), 2);
        assert_eq!(rest.lines()[1].bytes, text.len()..text.len());
        assert_eq!(rest.overflow(), None);
        assert_eq!(rest.carets().last().unwrap().position, [3., 40.]);
    }
}
#[test]
fn frame_bounds() {
    let f = mapped("A");
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let make = || Shaped::new("AA", &fonts, &Style::default(), &l).unwrap();
    let s = make();
    let empty = area(1., 0.);
    let prefix = s.lay_out(&[empty; 1024], Align::End).unwrap();
    assert_eq!(prefix.overflow(), Some(0));
    assert!(s.resume(&prefix, &[empty]).is_err());
    assert!(make().resume(&prefix, &[]).is_err());
    for bad in [
        area(-1., 0.),
        area(f64::NAN, 1.),
        area(1., f64::INFINITY),
        area(16777217., 1.),
        Frame::Point { origin: [f64::NAN, 0.] },
    ] {
        assert!(s.lay_out(&[bad], Align::Center).is_err())
    }
    assert!(s.lay_out(&[POINT, empty], Align::End).is_err());
    let done = s.lay_out(&[POINT], Align::End).unwrap();
    assert!(s.resume(&done, &[empty]).is_err());
    let narrow = s.lay_out(&[area(0., s.height())], Align::Right).unwrap();
    assert_eq!(narrow.overflow(), Some(1));
    assert!(narrow.notes().iter().any(|n| n.kind == Kind::Overwide));
    assert_eq!(narrow.lines()[0].baseline[0] + narrow.lines()[0].width, 4.);
}
#[test]
fn strut_and_carets() {
    let f = real!("LiberationSans-Regular.ttf");
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let s = Shaped::new("A\u{308}AV אב אב\nA", &fonts, &Style::default(), &l).unwrap();
    let h = s.height();
    let two = s.lay_out(&[area(19., h * 2.); 2], Align::Start).unwrap();
    let tall = s.lay_out(&[area(19., h * 4.)], Align::Start).unwrap();
    assert_eq!(two.overflow(), tall.overflow());
    for (a, b) in two.lines().iter().zip(tall.lines()) {
        assert_eq!(a.bytes, b.bytes);
        assert_eq!(a.advance, b.advance);
        assert_eq!(a.glyphs, b.glyphs);
    }
    assert!(two.carets().iter().all(|c| c.byte != 1));
    let p = s.lay_out(&[POINT], Align::Left).unwrap();
    assert_eq!(p.lines()[1].baseline[1], 40. + h);
    assert!(
        p.carets()
            .iter()
            .any(|c| p.carets().iter().any(|d| c.byte == d.byte && d.line == c.line && d.position != c.position))
    );
    let g = p.glyphs().last().unwrap();
    assert_eq!(g.y, p.lines()[1].baseline[1]);
    let paths = p.outlines(&fonts).unwrap();
    let first = |i: usize| match paths[i].commands[0] {
        Command::Move(pos) => pos,
        _ => panic!(),
    };
    assert!(first(paths.len() - 1)[1].is_finite());
}
#[test]
fn ligature_cuts() {
    let f = lookup(4, &[1, 8, 1, 14, 1, 1, 1, 1, 4, 3, 2, 2]);
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let wide = lay_out("AB", &fonts, &Style::default(), &l, POINT, Align::Left).unwrap();
    assert_eq!(wide.glyphs().len(), 1);
    assert_eq!(wide.carets().iter().filter(|c| c.approximate && c.byte == 1).count(), 2);
    let narrow = lay_out("AB", &fonts, &Style::default(), &l, area(0., 100.), Align::Left).unwrap();
    assert_eq!(narrow.glyphs().iter().map(|g| g.id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(narrow.lines().len(), 2);
}

#[test]
fn retreat_limit() {
    // Six Bs collapse to a single narrow glyph. Five provisional shares fit.
    let f = lookup(4, &[1, 8, 1, 14, 1, 1, 2, 1, 4, 3, 6, 2, 2, 2, 2, 2]);
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let style = Style { size: 1000., ..Default::default() };
    let s = Shaped::new("BBBBBB", &fonts, &style, &l).unwrap();
    let full = s.lay_out(&[POINT], Align::Start).unwrap();
    assert_eq!(full.glyphs().len(), 1);
    let line = s.lay_out(&[area(full.lines()[0].width * 0.9, s.height())], Align::Start).unwrap();
    assert_eq!(line.overflow(), Some(3));
    assert_eq!(line.glyphs().len(), 3);
    let n = line.notes().iter().find(|n| n.kind == Kind::Overwide).unwrap();
    assert_eq!(n.bytes, 0..3);
}

#[test]
fn thread_budgets() {
    let f = real!("Tuffy.ttf");
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let text = "AV".repeat(128);
    let make = |lim| Shaped::new(&text, &fonts, &Style::default(), &lim);
    let s = make(l).unwrap();
    let fs = [area(1., s.height()); 256];
    let p = s.lay_out(&fs, Align::Start).unwrap();
    assert_eq!(p.lines().len(), 256);
    assert!(p.steps > s.steps());
    let exact = TextLimits { steps: p.steps, memory: p.peak, ..l };
    same(&p, &make(exact).unwrap().lay_out(&fs, Align::Start).unwrap());
    for lim in [TextLimits { steps: p.steps - 1, ..l }, TextLimits { memory: p.peak - 1, ..l }] {
        let q = make(lim).unwrap();
        assert!(q.lay_out(&fs, Align::Start).is_err());
        let prefix = q.lay_out(&fs[..1], Align::Start).unwrap();
        let old = prefix.overflow();
        let _ = q.resume(&prefix, &fs[1..]);
        assert_eq!(prefix.overflow(), old);
    }
    let p = s.lay_out(&fs[..20], Align::Start).unwrap();
    let q = s.resume(&p, &[]).unwrap();
    // Account the cloned buffers directly. Comparing peak and retained alone
    // cannot detect the same erroneous charge in both.
    let face_storage =
        size_of::<(rocketfactory_font::FaceId, rocketfactory_font::Coords)>() + 2 * rocketfactory_core::BLOCK;
    let mut own = size_of::<Layout>() + face_storage;
    for bytes in [
        size_of_val(p.lines()),
        size_of_val(p.frames()),
        size_of_val(p.glyphs()),
        size_of_val(p.carets()),
        size_of_val(p.notes()),
    ] {
        if bytes > 0 {
            own += bytes + rocketfactory_core::BLOCK;
        }
    }
    assert_eq!(q.kept(), s.kept() + own);
    assert_eq!(q.peak, p.kept() + own);
    assert_eq!(q.peak, q.kept() + p.kept() - s.kept());
    same(&p, &q);
    println!(
        "20 short lines, held {} new {} work {} layout peak {} kept {} work {}",
        s.kept(),
        s.peak(),
        s.steps(),
        p.peak,
        p.kept(),
        p.steps
    );
}

#[test]
fn held_and_outline_limits() {
    let t = real!("Tuffy.ttf");
    let l = TextLimits::default();
    let list = [&t];
    let fonts = Fonts::new(&list, &l).unwrap();
    let make = |limits| {
        let s = Shaped::new(&String::from("A\nV"), &fonts, &Style::default(), &limits).unwrap();
        s.lay_out(&[POINT], Align::Left).unwrap()
    };
    let a = make(l);
    assert!(a.glyphs()[1].hidden);
    let sum: u64 = a
        .glyphs()
        .iter()
        .map(|g| if g.hidden { 1 } else { t.outline_work(g.id, a.coordinates(0).unwrap()).unwrap() })
        .sum();
    assert!(
        matches!(make(TextLimits{outline_steps:sum-1,..l}).outlines(&fonts),Err(Error::Limit{what:"outline steps",bytes,..}) if bytes==(2..3))
    );
    let mut lo = 0;
    let mut hi = l.outline_bytes;
    while hi - lo > 1 {
        let mid = (hi + lo) / 2;
        if make(TextLimits { outline_bytes: mid, ..l }).outlines(&fonts).is_ok() { hi = mid } else { lo = mid }
    }
    assert!(make(TextLimits { outline_bytes: lo, ..l }).outlines(&fonts).is_err());
    assert_eq!(make(TextLimits { outline_steps: sum, outline_bytes: hi, ..l }).outlines(&fonts).unwrap().len(), 3);
}

#[test]
fn paragraph_survives_resume() {
    let f = real!("LiberationSans-Regular.ttf");
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    // A fresh Auto paragraph starting at the digit would have a different base.
    let s = Shaped::new("א123", &fonts, &Style::default(), &l).unwrap();
    let p = s.lay_out(&[area(0., s.height())], Align::Start).unwrap();
    assert_eq!(p.overflow(), Some(2));
    let tail = s.resume(&p, &[area(100., s.height())]).unwrap();
    let line = &tail.lines()[1];
    assert_eq!(line.base, 1);
    assert_eq!(line.bytes, 2..5);
    assert_eq!(line.baseline[0] + line.width, 104.);
    assert!(tail.glyphs()[line.glyphs.clone()].iter().all(|g| g.level == 2));
    let end = tail.aligned(Align::End).unwrap();
    assert_eq!(end.lines()[1].baseline[0], 4.);
    let empty = Shaped::new("", &fonts, &Style::default(), &l).unwrap();
    assert_eq!(empty.lay_out(&[], Align::Left).unwrap().overflow(), Some(0));
    let p = empty.lay_out(&[POINT], Align::Left).unwrap();
    assert_eq!(p.lines().len(), 1);
    assert_eq!(p.overflow(), None);
}

#[test]
fn summary_across_frames() {
    let f = mapped("A");
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let s = Shaped::new(&"A?".repeat(4200), &fonts, &Style::default(), &l).unwrap();
    let fs = [area(0., s.height()); 2];
    let p = s.lay_out(&fs[..1], Align::Left).unwrap();
    let q = s.resume(&p, &fs[1..]).unwrap();
    same(&s.lay_out(&fs, Align::Left).unwrap(), &q);
    let Kind::Summary(counts) = q.notes().last().unwrap().kind else { panic!("expected summary") };
    assert_eq!(counts[8], 2);
    assert_eq!(counts[1], 104);
}

#[test]
fn hanging_spaces_fit_align_and_resume() {
    let face = real!("LiberationSans-Regular.ttf");
    let limits = TextLimits::default();
    let list = [&face];
    let fonts = Fonts::new(&list, &limits).unwrap();
    // Exact 16 px advances behind the probe's rounded 26.695 and 60.059.
    for (text, width, expected) in [
        ("aaa bbb ccc", 26.6953125, &["aaa ", "bbb ", "ccc"][..]),
        ("aaa bbb ccc", 60.05859375, &["aaa bbb ", "ccc"]),
        ("abc אבג דהו abc", 45., &["abc ", "אבג ", "דהו ", "abc"]),
        ("אבג דהו זחט", 40., &["אבג ", "דהו ", "זחט"]),
        ("a          b", 12., &["a          ", "b"]),
        ("aaa   \nbbb", 32., &["aaa   \n", "bbb"]),
    ] {
        for direction in [Direction::Ltr, Direction::Rtl] {
            let style = Style { size: 16., direction, ..Default::default() };
            let s = Shaped::new(text, &fonts, &style, &limits).unwrap();
            let frames = [area(width, s.height()), area(width, s.height() * 5.)];
            for align in [Align::Right, Align::Center, Align::End, Align::Left] {
                let l = s.lay_out(&frames, align).unwrap();
                let parts: Vec<_> = l.lines().iter().map(|line| &text[line.bytes.clone()]).collect();
                assert_eq!(parts, expected);
                let prefix = s.lay_out(&frames[..1], align).unwrap();
                assert_eq!(prefix.overflow(), Some(expected[0].len()));
                same(&l, &s.resume(&prefix, &frames[1..]).unwrap());
                same(&l, &s.lay_out(&frames, Align::Start).unwrap().aligned(align).unwrap());
                for line in l.lines() {
                    let glyphs = &l.glyphs()[line.glyphs.clone()];
                    let stops = &l.carets()[line.carets.clone()];
                    let end = line.bytes.start + text[line.bytes.clone()].trim_end().len();
                    for byte in end..line.bytes.end {
                        if text.as_bytes()[byte] == b' ' {
                            assert!(glyphs.iter().any(|g| g.bytes == (byte..byte + 1) && g.advance > 0.));
                            for at in [byte, byte + 1] {
                                assert!(stops.iter().any(|c| c.byte == at));
                            }
                        }
                    }
                    let mut visible = glyphs.iter().filter(|g| g.bytes.start < end);
                    let first = visible.next().unwrap();
                    let last = visible.next_back().unwrap_or(first);
                    let span = last.x + last.advance - first.x;
                    assert_eq!(line.width, span);
                    let slack = width - span;
                    let shift = match align {
                        Align::Right => slack,
                        Align::Center => slack / 2.,
                        Align::End if line.base == 0 => slack,
                        _ => 0.,
                    };
                    assert_eq!(first.x, 4. + shift);
                }
            }
        }
    }
}

#[path = "vertical/mod.rs"]
mod vertical;
#[test]
fn hard_line_round_trip() {
    let ubuntu = real!("Ubuntu[wdth,wght].ttf");
    let lib = real!("LiberationSans-Regular.ttf");
    let arabic = real!("NotoSansArabic-Regular.ttf");
    let limits = TextLimits::default();
    for (face, size, text) in [
        (&ubuntu, 16., "quick quick Ty aaa Wa b quick office"),
        (&ubuntu, 16., "office cafe\u{301} cafe\u{301} ffl office"),
        (&lib, 11.3, "דה שלום"),
        (&lib, 11.3, "office office שלום שלום דה אבג office"),
        (&arabic, 16., "لا لا ب بسم لا كتاب بسم"),
        (&arabic, 12., "الله ب محمد سلام لا"),
    ] {
        let refs = [face];
        let fonts = Fonts::new(&refs, &limits).unwrap();
        for direction in [Direction::Ltr, Direction::Rtl] {
            let style = Style { size, direction, ..Default::default() };
            let s = Shaped::new(text, &fonts, &style, &limits).unwrap();
            let p = s.lay_out(&[POINT], Align::Left).unwrap();
            let w = p.lines()[0].width;
            for width in [w.next_down(), w, w.next_up()] {
                let l = s.lay_out(&[area(width, 500.)], Align::Left).unwrap();
                assert_eq!(l.lines().len() == 1, width >= w, "{text} {width}");
                if width >= w {
                    assert_eq!(l.lines()[0].width.to_bits(), w.to_bits());
                    assert_eq!(l.notes(), p.notes());
                }
            }
            let multi = format!("{text}\r\n{text}\n{text}");
            let s = Shaped::new(&multi, &fonts, &style, &limits).unwrap();
            let p = s.lay_out(&[POINT], Align::Left).unwrap();
            let w = p.lines().iter().map(|line| line.width).fold(0., f64::max);
            let frames = [area(w, s.height()); 3];
            let l = s.lay_out(&frames, Align::Left).unwrap();
            assert_eq!(l.overflow(), None);
            for (a, b) in p.lines().iter().zip(l.lines()) {
                assert_eq!((&a.bytes, a.width.to_bits()), (&b.bytes, b.width.to_bits()));
            }
            let first = s.lay_out(&frames[..1], Align::Left).unwrap();
            same(&l, &s.resume(&first, &frames[1..]).unwrap());
        }
    }
}

#[test]
fn measured_suffix() {
    let f = real!("LiberationSans-Regular.ttf");
    let limits = TextLimits::default();
    let refs = [&f];
    let fonts = Fonts::new(&refs, &limits).unwrap();
    let run = |text: &str, frame| lay_out(text, &fonts, &Style::default(), &limits, frame, Align::Left).unwrap();
    let width = |text: &str| run(text, POINT).lines()[0].width;
    let w = width("aaa bbb");
    for tail in [" \u{200b}", "\u{200b} "] {
        let t = format!("aaa bbb{tail}ccc");
        let l = run(&t, area(w, 500.));
        assert_eq!(l.lines()[0].bytes.end, t.len() - 3);
    }
    for ch in ['\u{a0}', '\u{2007}', '\u{202f}'] {
        for end in ["", "\n"] {
            let t = format!("aaa bbb{ch}{end}");
            assert!(width(&t) > w);
            assert_eq!(run(&t, area(w, 500.)).lines()[0].bytes, 0..4);
        }
        assert_eq!(run(&format!("aaa{ch}bbb"), area(width("aaa"), 500.)).lines()[0].bytes, 0..3);
    }
    for stop in ['\u{2060}', '\u{200d}', '\u{301}'] {
        assert!(width(&format!("aaa {stop}")) > width("aaa"));
    }
}

#[test]
fn signed_fit() {
    let mut bytes = include_bytes!("../../font/fuzz/corpus/font/layout.ttf").to_vec();
    replace_lookup(&mut bytes, b"GPOS", 1, 0, &[1, 8, 4, (-1600i16) as u16, 1, 1, 2]);
    let f = font(&bytes);
    let limits = TextLimits::default();
    let refs = [&f];
    let fonts = Fonts::new(&refs, &limits).unwrap();
    let s = Shaped::new("CBC", &fonts, &Style::default(), &limits).unwrap();
    let p = s.lay_out(&[POINT], Align::Left).unwrap();
    assert!(p.glyphs()[1].advance < 0.);
    let w = p.lines()[0].width;
    assert!(w > p.lines()[0].advance.abs());
    assert_eq!(s.lay_out(&[area(w, s.height())], Align::Left).unwrap().overflow(), None);
}

#[path = "indic/mod.rs"]
mod indic;

#[test]
fn rare_break_partial_frame() {
    let f = real!("NotoSansArabic-Regular.ttf");
    let limits = TextLimits::default();
    let faces = [&f];
    let fonts = Fonts::new(&faces, &limits).unwrap();
    let style = Style { direction: Direction::Rtl, ..Default::default() };
    let sample = "بسم الله الرحمن الرحيم كتاب محمد سلام على العالم لا إله إلا الله والسلام عليكم ";
    let mut text: String = sample.chars().cycle().take(23798).collect();
    text.push('\u{2028}');
    let s = Shaped::new(&text, &fonts, &style, &limits).unwrap();
    let frame = area(300., 10. * s.height());
    let result = s.lay_out(&[frame], Align::Left);
    println!("preparation {} partial {:?}", s.steps(), result.as_ref().map(|x| (x.steps, x.peak, x.overflow())));
    let l = result.unwrap();
    assert_eq!(l.lines().len(), 10);
    assert_eq!(l.overflow(), Some(l.lines()[9].bytes.end));
    assert_eq!(l.overflow(), Some(816));
    assert!(l.steps < 1_000_000);
    let prefix = s.lay_out(&[area(300., 5. * s.height())], Align::Left).unwrap();
    let resumed = s.resume(&prefix, &[area(300., 5. * s.height())]).unwrap();
    assert_eq!(resumed.overflow(), l.overflow());
}
#[test]
fn rare_break_context() {
    let f = real!("Ubuntu[wdth,wght].ttf");
    let limits = TextLimits::default();
    let faces = [&f];
    let fonts = Fonts::new(&faces, &limits).unwrap();
    for ch in ['\u{b}', '\u{c}', '\u{2028}'] {
        let t = format!("VA{ch}AV");
        let s = Shaped::new(&t, &fonts, &Style::default(), &limits).unwrap();
        let p = s.lay_out(&[POINT], Align::Left).unwrap();
        println!(
            "{ch:?} prep {} point {} {:?}",
            s.steps(),
            p.steps,
            p.lines().iter().map(|l| l.width).collect::<Vec<_>>()
        );
        assert_eq!(p.lines().len(), 2);
        assert!(p.steps < 200);
        for (i, line) in p.lines().iter().enumerate() {
            let separate =
                lay_out(&t[line.bytes.clone()], &fonts, &Style::default(), &limits, POINT, Align::Left).unwrap();
            assert_eq!(line.width, separate.lines()[0].width, "{ch:?} line {i}");
        }
        let width = p.lines().iter().map(|l| l.width).fold(0., f64::max);
        let frames = [area(width, s.height()); 2];
        let whole = s.lay_out(&frames, Align::Left).unwrap();
        assert_eq!(whole.overflow(), None);
        let first = s.lay_out(&frames[..1], Align::Left).unwrap();
        same(&whole, &s.resume(&first, &frames[1..]).unwrap());
    }

    let f = real!("LiberationSans-Regular.ttf");
    let faces = [&f];
    let fonts = Fonts::new(&faces, &limits).unwrap();
    for prepare in [Shaped::new, Shaped::vertical_rl] {
        // Form feed ends a line inside the RTL paragraph. L1 resets it
        // and the space before it, but the embedding continues to PDF.
        let t = "א\u{202a}A \u{c}B\u{202c}\u{2028}";
        let s = prepare(t, &fonts, &Style::default(), &limits).unwrap();
        let l = s.lay_out(&[POINT], Align::Start).unwrap();
        assert_eq!(l.lines().iter().map(|x| x.base).collect::<Vec<_>>(), [1, 1, 1]);
        let level = |c| l.glyphs().iter().find(|g| g.bytes.start == t.find(c).unwrap()).unwrap().level;
        assert_eq!((level(' '), level('\u{c}'), level('B')), (1, 1, 2));
    }
}

#[test]
fn rare_break_limits() {
    let f = real!("Ubuntu[wdth,wght].ttf");
    let limits = TextLimits::default();
    let faces = [&f];
    let fonts = Fonts::new(&faces, &limits).unwrap();
    let t = "VA\u{b}\u{c}AV\u{2028}".repeat(128);
    let prepare = |limits| Shaped::new(&t, &fonts, &Style::default(), &limits);
    let s = prepare(limits).unwrap();
    println!("{} scalars {} steps {} peak", t.chars().count(), s.steps(), s.peak());
    let exact = TextLimits { steps: s.steps(), memory: s.peak(), ..limits };
    prepare(exact).unwrap();
    for small in [TextLimits { steps: s.steps() - 1, ..limits }, TextLimits { memory: s.peak() - 1, ..limits }] {
        assert!(prepare(small).is_err());
    }
    let p = s.lay_out(&[POINT], Align::Left).unwrap();
    assert_eq!(p.lines().len(), 385);
    let w = p.lines()[0].width;
    let wide = s.lay_out(&[area(w, 1e5)], Align::Left).unwrap();
    let narrow = s.lay_out(&[area(w.next_down(), 1e5)], Align::Left).unwrap();
    assert_eq!(wide.lines().len(), 385);
    assert!(narrow.lines().len() > 385);
    assert_eq!(p.overflow(), None);
}
