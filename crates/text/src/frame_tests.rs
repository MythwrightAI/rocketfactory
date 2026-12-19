use super::*;

#[test]
fn forced_lines() {
    use rocketfactory_font::{FontLimits, Source};
    let read = |data: &[u8]| {
        let lim = FontLimits::default();
        Font::read(&Source::new(data.into(), &lim).unwrap(), 0, &lim).unwrap()
    };
    let fonts = [
        read(include_bytes!("../../font/tests/fonts/NotoSansArabic-Regular.ttf")),
        read(include_bytes!("../../font/tests/fonts/LiberationSans-Regular.ttf")),
    ];
    let refs = [&fonts[0], &fonts[1]];
    let limits = TextLimits::default();
    let list = Fonts::new(&refs, &limits).unwrap();
    let s = Shaped::new("ABC (سلام) 123 \u{2067}اب\u{2069}   \nבב", &list, &Style::default(), &limits).unwrap();
    let h = &s.held;
    let mut safe = false;
    let mut unsafe_cut = false;
    for w in [15., 43., 500.] {
        let l = s.lay_out(&[Frame::Area { origin: [0.; 2], width: w, height: 10000. }], Align::Left).unwrap();
        for line in l.lines() {
            let (mut test, mut b) = h.start(None, Align::Left).unwrap();
            b.bytes = line.bytes.clone();
            let a = h.cs().partition_point(|c| c.byte < line.bytes.start as u32);
            let z = h.cs().partition_point(|c| c.byte < line.bytes.end as u32);
            s.trial(a..z, &mut test, &mut b, true).unwrap();
            let mut normal = h.start(None, Align::Left).unwrap();
            normal.1.bytes = line.bytes.clone();
            s.trial(a..z, &mut normal.0, &mut normal.1, false).unwrap();
            safe |= normal.1.left > b.left;
            unsafe_cut |= h.cs()[z].unsafe_before && normal.1.left == b.left;
            assert_eq!(normal.0.glyphs, test.glyphs);
        }
    }
    assert!(safe && unsafe_cut);
    let mut m = Measure::default();
    for v in [-5., 7., -2.] {
        m.add(v).unwrap()
    }
    assert_eq!((m.pen, m.width()), (0., 7.));
}

#[test]
fn paragraph_edges_and_gate() {
    use rocketfactory_font::{FontLimits, Source};
    let lim = FontLimits::default();
    let data = include_bytes!("../../font/tests/fonts/Ubuntu[wdth,wght].ttf");
    let f = Font::read(&Source::new(data.as_slice().into(), &lim).unwrap(), 0, &lim).unwrap();
    let refs = [&f];
    let limits = TextLimits::default();
    let fonts = Fonts::new(&refs, &limits).unwrap();
    for direction in [Direction::Ltr, Direction::Rtl] {
        let style = Style { direction, ..Default::default() };
        let mut s = Shaped::new(
            "AV\u{2067}VA  \nVA\u{202a}AV  \nAV\u{2067}VA  \u{2028}VA\u{202a}AV  \u{c}quick quick Ty aaa Wa b quick office",
            &fonts,
            &style,
            &limits,
        )
        .unwrap();
        let h = &s.held;
        assert!(h.margin.is_some());
        let p = s.lay_out(&[Frame::Point { origin: [0.; 2] }], Align::Left).unwrap();
        for line in p.lines() {
            let r = h.cs().partition_point(|c| c.byte < line.bytes.start as u32)
                ..h.cs().partition_point(|c| c.byte < line.bytes.end as u32);
            let trial = |force| {
                let (mut l, mut b) = h.start(None, Align::Left).unwrap();
                b.bytes = line.bytes.clone();
                s.trial(r.clone(), &mut l, &mut b, force).unwrap();
                (format!("{:?}", l.glyphs), b.left)
            };
            let normal = trial(false);
            let forced = trial(true);
            assert_eq!(normal.0, forced.0);
            assert!(normal.1 > forced.1);
        }
        let frames = [Frame::Area { origin: [0.; 2], width: 45., height: 1000. }];
        let signature = |s: &Shaped<'_>| {
            let l = s.lay_out(&frames, Align::Left).unwrap();
            format!("{:?}{:?}{:?}{:?}", l.lines(), l.glyphs(), l.carets(), l.notes())
        };
        let gated = signature(&s);
        drop(p);
        Arc::get_mut(&mut s.held).unwrap().margin = None;
        assert_eq!(gated, signature(&s));
        for sep in ['\u{b}', '\u{c}', '\u{2028}'] {
            let text = format!("VA{sep}AV");
            let s = Shaped::new(&text, &fonts, &style, &limits).unwrap();
            assert!(s.held.margin.is_some());
            assert!(!s.held.cs()[3].unsafe_before);
            let point = Frame::Point { origin: [0.; 2] };
            let l = s.lay_out(&[point], Align::Left).unwrap();
            for (line, t) in l.lines().iter().zip(["VA", "AV"]) {
                let single = lay_out(t, &fonts, &style, &limits, point, Align::Left).unwrap();
                assert_eq!(line.width, single.lines()[0].width);
            }
        }
    }
}

#[test]
fn suffix_members() {
    use rocketfactory_font::{FontLimits, Source};
    let lim = FontLimits::default();
    let data = include_bytes!("../../font/tests/fonts/Tuffy.ttf");
    let f = Font::read(&Source::new(data.as_slice().into(), &lim).unwrap(), 0, &lim).unwrap();
    let refs = [&f];
    let limits = TextLimits::default();
    let fonts = Fonts::new(&refs, &limits).unwrap();
    for c in [
        9, 10, 11, 12, 13, 28, 29, 30, 32, 133, 5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198, 8200, 8201, 8202, 8203,
        8232, 8233, 8287, 12288,
    ] {
        let ch = char::from_u32(c).unwrap();
        for t in [format!("{ch}"), format!("{ch}{ch}"), format!("a{ch}"), format!("a{ch}b")] {
            let s = Shaped::new(&t, &fonts, &Style::default(), &limits).unwrap();
            for (cluster, scalar) in s.held.cs().iter().zip(t.chars()) {
                assert_eq!(cluster.whitespace, scalar == ch, "{c}");
            }
        }
    }
}
