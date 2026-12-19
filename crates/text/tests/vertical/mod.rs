use super::*;

fn column(f: &Font, text: &str, features: &[Feature]) -> Layout {
    let limits = TextLimits::default();
    let refs = [f];
    let fonts = Fonts::new(&refs, &limits).unwrap();
    let style = Style { size: 1000., features, ..Default::default() };
    Shaped::vertical_rl(text, &fonts, &style, &limits)
        .unwrap()
        .lay_out(&[Frame::Point { origin: [741. / 1.024, 0.] }], Align::Left)
        .unwrap()
}
#[test]
fn argo() {
    // Frozen from Argo crates/argo-text/tests/fixtures/shaping/japanese-vertical.json.
    let json = include_str!("../oracles/japanese-vertical.json");
    let jp = font(include_bytes!("../../../font/tests/fonts/NotoSansJP-Regular.otf"));
    let l = column(&jp, field(json, "text"), &[]);
    assert_eq!(l.glyphs()[0].offset, [-500., 880.]);
    assert_eq!(l.glyphs()[3].offset, [-436., 0.]);
    let rows = json.split_once("\"glyphs\": [").unwrap().1.split_once(']').unwrap().0;
    let mut glyphs = l.glyphs().iter();
    for row in rows.split("\"cluster\": {").skip(1) {
        let g = glyphs.next().unwrap();
        let n = |k| field(row, k).parse::<usize>().unwrap();
        assert_eq!(g.bytes, n("start")..n("end"));
        assert_eq!(g.id as usize, n("glyph_id"));
        assert_eq!(g.advance, n("y_advance_font_units") as f64);
        assert_eq!(((g.x + g.offset[0]) * 1.024).round() as usize, n("x_em_1024"));
        assert_eq!(((g.y + 1160.) * 1.024).round() as usize, n("y_em_1024"));
        assert_eq!(
            g.orientation,
            if (9..12).contains(&g.bytes.start) { Orientation::Turned } else { Orientation::Upright }
        );
    }
    assert!(glyphs.next().is_none());
}
#[test]
fn adjustments() {
    let jp = font(include_bytes!("../../../font/tests/fonts/NotoSansJP-Regular.otf"));
    let l = column(&jp, "ト、", &[]);
    let half = column(&jp, "、「", &[Feature { tag: Tag(*b"vhal"), value: 1, bytes: 0..6 }]);
    assert_eq!(l.glyphs()[0].advance, 950.);
    assert_eq!(half.glyphs()[0].advance, 500.);
    assert_eq!(half.glyphs()[1].offset, [-500., 380.]);
}

#[test]
fn axes_and_tail() {
    let f = mapped("日本");
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let style = Style { size: 10., ..Default::default() };
    let s = Shaped::vertical_rl("日本日本日本", &fonts, &style, &l).unwrap();
    let frame = Frame::Area { origin: [0.; 2], width: 40., height: 30. };
    let a = s.lay_out(&[frame], Align::Left).unwrap();
    assert!(a.is_vertical());
    assert_eq!(a.frames()[0].used_height, 20.);
    for (i, line) in a.lines().iter().enumerate() {
        let x = 35. - 10. * i as f64;
        assert_eq!(line.baseline, [x, 0.]);
        assert_eq!((line.top, line.width, line.height), (x + 5., 30., 10.));
        assert_eq!(a.hit([x, 19.]).unwrap().byte, 9 * i + 6);
    }
    assert!(a.notes().iter().any(|n| n.kind == Kind::MissingVertical));
    let s = Shaped::vertical_rl("日\r\n", &fonts, &style, &l).unwrap();
    let first = s.lay_out(&[area(9., 30.), area(10., 30.)], Align::Right).unwrap();
    assert_eq!(first.frames()[0].bytes, 0..0);
    assert_eq!(first.overflow(), Some(5));
    assert_eq!(first.hit([9., 29.]).unwrap().position, [9., 29.]);
    let rest = s.resume(&first, &[POINT]).unwrap();
    assert_eq!(rest.lines()[1].bytes, 5..5);
    assert_eq!(rest.lines()[1].baseline, [3., 40.]);
    same(&rest, &s.lay_out(&[area(9., 30.), area(10., 30.), POINT], Align::Right).unwrap());
    assert_eq!(first.aligned(Align::Center).unwrap().lines()[0].baseline, [9., 19.]);
}

fn points(o: Outline) -> Vec<Position> {
    use Command::*;
    o.commands
        .into_iter()
        .flat_map(|c| match c {
            Move(p) | Line(p) => vec![p],
            Quad(a, b) => vec![a, b],
            Cubic(a, b, c) => vec![a, b, c],
            Close => vec![],
        })
        .collect()
}
#[test]
fn mixed_and_turned_marks() {
    let ar = font(include_bytes!("../../../font/tests/fonts/NotoSansArabic-Regular.ttf"));
    let jp = font(include_bytes!("../../../font/tests/fonts/NotoSansJP-Regular.otf"));
    let l = TextLimits::default();
    let list = [&jp, &ar];
    let fonts = Fonts::new(&list, &l).unwrap();
    let style = Style { size: 1000., ..Default::default() };
    let make = |t| Shaped::vertical_rl(t, &fonts, &style, &l).unwrap();
    assert_eq!(make("日A").height(), 1448.);
    let s = make("日本بَ\n日");
    assert_eq!(s.height(), 2112.);
    let a = s.lay_out(&[POINT], Align::Left).unwrap();
    assert_eq!(a.lines()[1].baseline, [-2109., 40.]);
    let text = "بَ";
    let frame = [Frame::Point { origin: [0., 0.] }];
    let h = Shaped::new(text, &fonts, &style, &l).unwrap().lay_out(&frame, Align::Left).unwrap();
    let v = make(text).lay_out(&frame, Align::Left).unwrap();
    let m = ar.metrics();
    let shift = -500. * (m.ascender + m.descender) as f64 / m.units_per_em as f64;
    assert_eq!(v.glyphs().len(), h.glyphs().len());
    assert!(v.glyphs().len() >= 2);
    for (a, b) in h.glyphs().iter().zip(v.glyphs()) {
        assert_eq!((a.id, a.advance), (b.id, b.advance));
        assert_eq!(b.offset, [shift - a.offset[1], a.offset[0]]);
    }
    for (a, b) in h.outlines(&fonts).unwrap().into_iter().zip(v.outlines(&fonts).unwrap()) {
        let rotated: Vec<_> = points(a).into_iter().map(|[x, y]| [shift - y, x]).collect();
        assert_eq!(points(b), rotated);
    }
}

// Repack the written layout seed with vertical metrics and a format 12 cmap.
fn words(w: &[u16]) -> Vec<u8> {
    w.iter().flat_map(|v| v.to_be_bytes()).collect()
}
fn written(chars: &str, sub: bool, pair: Option<i16>) -> Font {
    let mut seed = include_bytes!("../../../font/fuzz/corpus/font/layout.ttf").to_vec();
    if let Some(adjustment) = pair {
        replace_lookup(&mut seed, b"GPOS", 2, 0, &[1, 12, 8, 0, 1, 18, 1, 1, 2, 1, 2, adjustment as u16]);
    } else {
        replace_lookup(
            &mut seed,
            b"GPOS",
            4,
            0,
            &[1, 12, 18, 1, 24, 36, 1, 1, 1, 1, 1, 2, 1, 0, 6, 1, 0, 0, 1, 4, 1, 0, 100],
        );
    }
    let mut tables = std::collections::BTreeMap::new();
    for r in seed[12..].as_chunks::<16>().0.iter().take(seed[5] as usize) {
        let n = |i| u32::from_be_bytes(r[i..i + 4].try_into().unwrap()) as usize;
        tables.insert(<[u8; 4]>::try_from(&r[..4]).unwrap(), seed[n(8)..n(8) + n(12)].to_vec());
    }
    let mut v = tables[b"hhea"].clone();
    v[4..10].copy_from_slice(&words(&[500, (-500i16) as u16, 0]));
    v[34..].copy_from_slice(&5u16.to_be_bytes());
    tables.insert(*b"vhea", v);
    tables.insert(*b"vmtx", words(&[1000, 0, 700, 0, 1000, 0, 1000, 0, 0, 0, 0, 0, 0]));
    tables.insert(*b"VORG", words(&[1, 0, 880, 1, 1, 400]));
    let n = chars.chars().count() as u16;
    let mut map = words(&[0, 1, 3, 10, 0, 12, 12, 0, 0, 16 + 12 * n, 0, 0, 0, n]);
    for (i, c) in chars.chars().enumerate() {
        map.extend(words(&[0, c as u16, 0, c as u16, 0, i as u16 + 1]));
    }
    tables.insert(*b"cmap", map);
    if pair.is_some() {
        tables.get_mut(b"GPOS").unwrap()[32..36].copy_from_slice(b"vkrn");
    }
    // vert performs 2 -> 3. A reverse lookup undoes it before another 3.
    // vrt2 would replace 3 by 4.
    let mut g = tables[b"GSUB"][..22].to_vec();
    g.extend(words(&[0, 0xffff, 2, 0, 1]));
    g[6..10].copy_from_slice(&words(&[32, 60]));
    g.extend(words(&[2, 0x7665, 0x7274, 14, 0x7672, 0x7432, 22, 0, 2, 0, 1, 0, 1, 2]));
    g.extend(words(&[
        3, 8, 28, 56, 1, 0, 1, 8, 1, 6, 1, 1, 1, 2, 8, 0, 1, 8, 1, 14, 0, 1, 14, 1, 2, 1, 1, 3, 1, 0, 1, 8, 1, 6, 1, 1,
        1, 3,
    ]));
    if !sub {
        tables.remove(b"GSUB");
    } else {
        tables.insert(*b"GSUB", g);
    }
    let mut data = words(&[1, 0, tables.len() as u16, 128, 3, 16 * tables.len() as u16 - 128]);
    data.resize(12 + 16 * tables.len(), 0);
    for (i, (tag, bytes)) in tables.into_iter().enumerate() {
        data.resize(data.len().next_multiple_of(4), 0);
        let offset = data.len() as u32;
        let p = 12 + 16 * i;
        data[p..p + 4].copy_from_slice(&tag);
        data[p + 8..p + 12].copy_from_slice(&offset.to_be_bytes());
        data[p + 12..p + 16].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
        data.extend(bytes);
    }
    font(&data)
}

#[test]
fn mark_and_pair() {
    let f = written("\u{301}日月本", false, None);
    let l = column(&f, "日\u{301}本", &[]);
    let [base, mark, zero] = l.glyphs() else { panic!() };
    assert_eq!(base.offset, [-260., 880.]);
    assert_eq!(mark.offset[0], base.offset[0]);
    assert_eq!(mark.y + mark.offset[1], base.y + 780.);
    assert_eq!((mark.advance, zero.advance), (0., 0.));
    assert!(l.carets().iter().all(|c| c.position[0] == base.x));
    let f = written("\u{301}日月本", false, Some(-80));
    let l = column(&f, "日日", &[]);
    assert_eq!((l.glyphs()[0].advance, l.glyphs()[1].advance), (920., 1000.));
}

#[test]
fn isolated_trial() {
    let f = written("A（）", true, None);
    let text = "（（";
    let a = column(&f, text, &[Feature { tag: Tag(*b"vrt2"), value: 1, bytes: 0..6 }]);
    assert_eq!(a.glyphs().iter().map(|g| g.id).collect::<Vec<_>>(), [2, 3]);
    assert!(a.glyphs().iter().all(|g| g.orientation == Orientation::Upright));
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let style = Style { size: 1000., ..Default::default() };
    let make = |limits| Shaped::vertical_rl(text, &fonts, &style, &limits);
    let s = make(l).unwrap();
    let frames = [area(1000., 1000.), POINT];
    let p = s.lay_out(&frames[..1], Align::Left).unwrap();
    let q = s.resume(&p, &frames[1..]).unwrap();
    same(&q, &s.lay_out(&frames, Align::Left).unwrap());
    assert_eq!(q.glyphs().iter().map(|g| g.id).collect::<Vec<_>>(), [3, 3]);
    let off = column(&f, text, &[Feature { tag: Tag(*b"vert"), value: 0, bytes: 0..6 }]);
    assert!(off.glyphs().iter().all(|g| g.orientation == Orientation::Turned));
    assert!(s.steps() >= 168, "both isolated probes must be charged");
    println!("trial {} {} resume {} {}", s.steps(), s.peak(), q.steps, q.peak);
    for limits in [TextLimits { steps: s.steps() - 1, ..l }, TextLimits { memory: s.peak() - 1, ..l }] {
        assert!(make(limits).is_err());
    }
    make(TextLimits { steps: s.steps(), memory: s.peak(), ..l }).unwrap();
    let f = written("A日", true, None);
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let text = "日".repeat(40);
    let make = |limits| Shaped::vertical_rl(&text, &fonts, &style, &limits);
    let frames = [area(1000., 1000.); 40];
    let s = make(l).unwrap();
    let p = s.lay_out(&frames[..1], Align::Left).unwrap();
    let q = s.resume(&p, &frames[1..]).unwrap();
    println!("long {} {}", s.steps(), q.steps);
    same(&q, &s.lay_out(&frames, Align::Left).unwrap());
    let exact = make(TextLimits { steps: q.steps, ..l }).unwrap();
    let first = exact.lay_out(&frames[..1], Align::Left).unwrap();
    same(&q, &exact.resume(&first, &frames[1..]).unwrap());
    let limited = make(TextLimits { steps: q.steps - 1, ..l }).unwrap();
    let prefix = limited.lay_out(&frames[..1], Align::Left).unwrap();
    assert!(limited.resume(&prefix, &frames[1..]).is_err());
    same(&prefix, &p);
}

#[test]
fn selectors_and_mirror() {
    let f = written("A（", true, None);
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let style = Style { size: 1000., direction: Direction::Rtl, ..Default::default() };
    let a = Shaped::vertical_rl("（", &fonts, &style, &l)
        .unwrap()
        .lay_out(&[Frame::Point { origin: [0., 0.] }], Align::Left)
        .unwrap();
    let g = &a.glyphs()[0];
    assert!(g.mirror);
    assert_eq!(g.orientation, Orientation::Upright);
    let b = column(&f, "（", &[]);
    for ([x, y], [u, v]) in
        points(a.outlines(&fonts).unwrap().remove(0)).into_iter().zip(points(b.outlines(&fonts).unwrap().remove(0)))
    {
        assert_eq!([x, y], [u - 741. / 1.024, 1000. - v]);
    }
    let a = column(&f, "日\u{fe0f}👩‍🚀、", &[]);
    assert_eq!(a.glyphs().iter().map(|g| g.bytes.clone()).collect::<Vec<_>>(), [0..6, 6..17, 17..20]);
    assert!(a.glyphs().iter().all(|g| g.orientation == Orientation::Upright));
}

#[test]
fn signed_steps_vrt2_and_kinsoku() {
    let f = written("A日", false, None);
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let st = Style { size: 1000., ..Default::default() };
    let a = column(&f, "日", &[]);
    let [x, y] = points(a.outlines(&fonts).unwrap().remove(0))[0];

    assert_eq!([x, y], [741. / 1.024 - 260. + 50., 880.]);
    let f = written("A日", false, Some(-1200));
    let a = column(&f, "日日", &[]);
    assert_eq!(a.glyphs()[0].advance, -200.);
    assert_eq!(a.lines()[0].width, 1000.);
    let f = written("A（", true, None);
    let mut d = f.storage().to_vec();
    let t = f.tables().iter().find(|r| r.tag == Tag(*b"GSUB")).unwrap().offset as usize;
    d[t + 34..t + 38].copy_from_slice(b"vrt2");
    d[t + 40..t + 44].copy_from_slice(b"zzzz");
    let only = font(&d);
    let a = column(&only, "（", &[Feature { tag: Tag(*b"vrt2"), value: 1, bytes: 0..3 }]);
    assert_eq!(a.glyphs()[0].orientation, Orientation::Turned);
    assert_eq!(a.glyphs()[0].id, 2);
    let jp = font(include_bytes!("../../../font/tests/fonts/NotoSansJP-Regular.otf"));
    let list = [&jp];
    let fonts = Fonts::new(&list, &l).unwrap();
    for t in ["日本、語。「日本」", "語日「本日」日本。", "（日本語）ABC、テスト。"] {
        let s = Shaped::vertical_rl(t, &fonts, &st, &l).unwrap();
        for h in [2000., 3000., 4000., 5000.] {
            let a = s.lay_out(&[area(30000., h)], Align::Left).unwrap();
            for w in a.lines().windows(2) {
                if w[0].end == End::Wrap {
                    assert!(!t[w[1].bytes.clone()].starts_with(['、', '。', '」']));
                    assert!(!t[w[0].bytes.clone()].ends_with('「'));
                }
            }
        }
    }
}

#[test]
fn centred_before_positioning() {
    let f = written("A日", false, Some(-80));
    let mut bytes = f.storage().to_vec();
    // Keep the directory ordered but hide both origin sources.
    for entry in bytes[12..].as_chunks_mut::<16>().0.iter_mut().take(f.tables().len()) {
        match &entry[..4] {
            b"VORG" => entry[3] = b'H',
            b"vhea" | b"vmtx" => entry[0] = b'w',
            _ => {}
        }
    }
    let a = column(&font(&bytes), "日日", &[]);
    let [first, second] = a.glyphs() else { panic!() };
    assert_eq!((first.advance, second.y), (920., 920.));
    // (1000 em + 800 ascent - 200 descent) / 2, even on the tightened sign.
    assert_eq!((first.offset[1], second.offset[1]), (800., 800.));
}

#[test]
fn upright_cursive() {
    let f = written("A日月", false, None);
    let mut bytes = f.storage().to_vec();
    let start = f.tables().iter().find(|t| t.tag == Tag(*b"GPOS")).unwrap().offset as usize;
    bytes[start + 32..start + 36].copy_from_slice(b"curs");
    // Exit (600,100) on 日 and entry (50,0) on 月.
    replace_lookup(&mut bytes, b"GPOS", 3, 0, &[1, 14, 2, 0, 22, 28, 0, 1, 2, 2, 3, 1, 600, 100, 1, 50, 0]);
    let f = font(&bytes);
    let a = column(&f, "日月", &[]);
    assert_eq!(a.lines()[0].advance, 2000.);
    assert_eq!(a.glyphs()[1].y + a.glyphs()[1].offset[1], 1880.);
    assert!(a.notes().iter().any(|n| n.kind == Kind::Feature(Tag(*b"curs")) && n.bytes == (0..6)));
}

#[test]
fn fallback_vertical_trial() {
    let primary = written("AB", false, None);
    let fallback = written("A（", true, None);
    let limits = TextLimits::default();
    let list = [&primary, &fallback];
    let fonts = Fonts::new(&list, &limits).unwrap();
    let s = Shaped::vertical_rl("A（", &fonts, &Style::default(), &limits).unwrap();
    let a = s.lay_out(&[POINT], Align::Left).unwrap();
    let g = &a.glyphs()[1];
    assert_eq!((g.face, g.id, g.orientation, g.bytes.clone()), (1, 3, Orientation::Upright, 1..4));
}

#[test]
fn resumed_shared_baseline() {
    let f = mapped("A日");
    let l = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &l).unwrap();
    let style = Style { size: 10., ..Default::default() };
    for vertical in [false, true] {
        let (s, count) = if vertical {
            (Shaped::vertical_rl("日日日\n日日日", &fonts, &style, &l).unwrap(), 12)
        } else {
            (Shaped::new("AAAAAA\nAAAAAA", &fonts, &style, &l).unwrap(), 24)
        };
        let axis = usize::from(vertical);
        let mut origin = [0.; 2];
        let frame = |origin| {
            if vertical {
                Frame::Area { origin, width: 10., height: 100. }
            } else {
                Frame::Area { origin, width: 100., height: 15. }
            }
        };
        let first = s.lay_out(&[frame(origin)], Align::Left).unwrap();
        origin[axis] = 150.;
        let both = s.resume(&first, &[frame(origin)]).unwrap();
        assert_eq!(both.lines().len(), 2);
        let cross = 1 - axis;
        assert_eq!(both.lines()[0].baseline[cross], both.lines()[1].baseline[cross]);
        // Two stops per visible character, plus the two edges of the newline.
        assert_eq!(both.carets().len(), count + 2);
        let start = &both.carets()[both.lines()[1].carets.start];
        assert_eq!(both.hit(start.position).unwrap().byte, first.overflow().unwrap());
        for c in both.carets() {
            let hit = both.hit(c.position).unwrap();
            assert_eq!(both.lines()[hit.line].frame, c.line);
            assert_eq!(hit.position, c.position);
        }
        let overlap = s.resume(&first, &[frame([0.; 2])]).unwrap();
        assert_eq!(overlap.hit(first.carets()[0].position).unwrap().line, 0);
    }
}
