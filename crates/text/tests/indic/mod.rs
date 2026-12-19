//! Written GSUB faces adapted from the independent row 26 probe.
use super::*;
const SIGN0: u16 = 24;
fn w16(o: &mut Vec<u8>, v: u16) {
    o.extend_from_slice(&v.to_be_bytes())
}
fn w32(o: &mut Vec<u8>, v: u32) {
    o.extend_from_slice(&v.to_be_bytes())
}

/// One ligature lookup: (first glyph, rest of the components, the ligature).
type Lig = (u16, Vec<u16>, u16);

fn ligatures(ligs: &[Lig]) -> Vec<u8> {
    let mut firsts: Vec<u16> = ligs.iter().map(|l| l.0).collect();
    firsts.sort();
    firsts.dedup();
    // subtable
    let mut sub = Vec::new();
    let head = 6 + 2 * firsts.len();
    let mut sets: Vec<Vec<u8>> = Vec::new();
    for f in &firsts {
        let mine: Vec<&Lig> = ligs.iter().filter(|l| l.0 == *f).collect();
        let mut set = Vec::new();
        w16(&mut set, mine.len() as u16);
        let mut at = 2 + 2 * mine.len();
        let mut bodies = Vec::new();
        for l in &mine {
            w16(&mut set, at as u16);
            let mut b = Vec::new();
            w16(&mut b, l.2);
            w16(&mut b, l.1.len() as u16 + 1);
            for c in &l.1 {
                w16(&mut b, *c)
            }
            at += b.len();
            bodies.push(b);
        }
        for b in bodies {
            set.extend(b)
        }
        sets.push(set);
    }
    let sets_len: usize = sets.iter().map(Vec::len).sum();
    w16(&mut sub, 1);
    w16(&mut sub, (head + sets_len) as u16);
    w16(&mut sub, firsts.len() as u16);
    let mut at = head;
    for s in &sets {
        w16(&mut sub, at as u16);
        at += s.len();
    }
    for s in &sets {
        sub.extend(s)
    }
    w16(&mut sub, 1);
    w16(&mut sub, firsts.len() as u16);
    for f in &firsts {
        w16(&mut sub, *f)
    }
    let mut l = Vec::new();
    w16(&mut l, 4);
    w16(&mut l, 0);
    w16(&mut l, 1);
    w16(&mut l, 8);
    l.extend(sub);
    l
}

fn gsub(script: &[u8; 4], features: &[(&[u8; 4], Vec<Lig>)]) -> Vec<u8> {
    let n = features.len();
    let mut scripts = Vec::new();
    w16(&mut scripts, 1);
    scripts.extend_from_slice(script);
    w16(&mut scripts, 8);
    w16(&mut scripts, 4); // default LangSys
    w16(&mut scripts, 0);
    w16(&mut scripts, 0);
    w16(&mut scripts, 0xFFFF);
    w16(&mut scripts, n as u16);
    for i in 0..n {
        w16(&mut scripts, i as u16)
    }
    let mut feats = Vec::new();
    w16(&mut feats, n as u16);
    for (i, f) in features.iter().enumerate() {
        feats.extend_from_slice(f.0);
        w16(&mut feats, (2 + 6 * n + 6 * i) as u16);
    }
    for i in 0..n {
        w16(&mut feats, 0);
        w16(&mut feats, 1);
        w16(&mut feats, i as u16);
    }
    let bodies: Vec<Vec<u8>> = features.iter().map(|f| ligatures(&f.1)).collect();
    let mut looks = Vec::new();
    w16(&mut looks, n as u16);
    let mut at = 2 + 2 * n;
    for b in &bodies {
        w16(&mut looks, at as u16);
        at += b.len();
    }
    for b in &bodies {
        looks.extend(b)
    }
    let mut t = Vec::new();
    w16(&mut t, 1);
    w16(&mut t, 0);
    w16(&mut t, 10);
    w16(&mut t, (10 + scripts.len()) as u16);
    w16(&mut t, (10 + scripts.len() + feats.len()) as u16);
    t.extend(scripts);
    t.extend(feats);
    t.extend(looks);
    t
}

fn sfnt(map: &[(u32, u16)], gsub: Vec<u8>) -> Vec<u8> {
    let mut map = map.to_vec();
    map.sort();
    let mut cmap = Vec::new();
    w16(&mut cmap, 0);
    w16(&mut cmap, 1);
    w16(&mut cmap, 3);
    w16(&mut cmap, 10);
    w32(&mut cmap, 12);
    w16(&mut cmap, 12);
    w16(&mut cmap, 0);
    w32(&mut cmap, 16 + 12 * map.len() as u32);
    w32(&mut cmap, 0);
    w32(&mut cmap, map.len() as u32);
    for (c, g) in &map {
        w32(&mut cmap, *c);
        w32(&mut cmap, *c);
        w32(&mut cmap, *g as u32);
    }

    let seed = super::font(include_bytes!("../../../font/fuzz/corpus/font/plain.ttf"));
    let mut tables = std::collections::BTreeMap::new();
    for t in seed.tables() {
        let start = t.offset as usize;
        tables.insert(t.tag.0, seed.storage()[start..start + t.length as usize].to_vec());
    }
    tables.insert(*b"cmap", cmap);
    tables.insert(*b"GSUB", gsub);
    tables.get_mut(b"maxp").unwrap()[4..6].copy_from_slice(&80u16.to_be_bytes());
    tables.insert(*b"glyf", vec![0; 4]);
    tables.insert(*b"loca", vec![0; 81 * 4]);
    tables.get_mut(b"hhea").unwrap()[34..36].copy_from_slice(&80u16.to_be_bytes());
    tables.insert(*b"hmtx", [1, 244, 0, 0].repeat(80));
    let mut data = vec![0, 1, 0, 0, 0, tables.len() as u8, 0, 128, 0, 3, 0, 16 * tables.len() as u8 - 128];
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
    data
}
struct Script {
    name: &'static str,
    new: &'static [u8; 4],
    old: &'static [u8; 4],
    /// ra, virama, ka, ga, ya, pre (or a vowel sign), aa, a syllable modifier, nukta
    c: [u32; 9],
}

const SCRIPTS: [Script; 9] = [
    Script {
        name: "Devanagari",
        new: b"dev2",
        old: b"deva",
        c: [0x930, 0x94D, 0x915, 0x917, 0x92F, 0x93F, 0x93E, 0x902, 0x93C],
    },
    Script {
        name: "Bengali",
        new: b"bng2",
        old: b"beng",
        c: [0x9B0, 0x9CD, 0x995, 0x997, 0x9AF, 0x9BF, 0x9BE, 0x982, 0x9BC],
    },
    Script {
        name: "Gurmukhi",
        new: b"gur2",
        old: b"guru",
        c: [0xA30, 0xA4D, 0xA15, 0xA17, 0xA2F, 0xA3F, 0xA3E, 0xA02, 0xA3C],
    },
    Script {
        name: "Gujarati",
        new: b"gjr2",
        old: b"gujr",
        c: [0xAB0, 0xACD, 0xA95, 0xA97, 0xAAF, 0xABF, 0xABE, 0xA82, 0xABC],
    },
    Script {
        name: "Odia",
        new: b"ory2",
        old: b"orya",
        c: [0xB30, 0xB4D, 0xB15, 0xB17, 0xB2F, 0xB47, 0xB3E, 0xB02, 0xB3C],
    },
    Script {
        name: "Tamil",
        new: b"tml2",
        old: b"taml",
        c: [0xBB0, 0xBCD, 0xB95, 0xB9A, 0xBAF, 0xBC6, 0xBBE, 0xB82, 0],
    },
    Script {
        name: "Telugu",
        new: b"tel2",
        old: b"telu",
        c: [0xC30, 0xC4D, 0xC15, 0xC17, 0xC2F, 0xC3F, 0xC3E, 0xC02, 0],
    },
    Script {
        name: "Kannada",
        new: b"knd2",
        old: b"knda",
        c: [0xCB0, 0xCCD, 0xC95, 0xC97, 0xCAF, 0xCBF, 0xCBE, 0xC82, 0xCBC],
    },
    Script {
        name: "Malayalam",
        new: b"mlm2",
        old: b"mlym",
        c: [0xD30, 0xD4D, 0xD15, 0xD17, 0xD2F, 0xD46, 0xD3E, 0xD02, 0],
    },
];

#[derive(Clone, Copy)]
struct Opt {
    half: bool,
    old: bool,
    dflt: bool,
    pref: bool,
    rphf: bool,
    circle: bool,
    blwf_ra: bool,
    below_ka: bool,
}

fn build(s: &Script, o: Opt) -> Vec<u8> {
    build_with(s, o, &[])
}

fn build_with(s: &Script, o: Opt, extra: &[char]) -> Vec<u8> {
    let mut map: Vec<(u32, u16)> = s.c.iter().take(8).enumerate().map(|(i, c)| (*c, i as u16 + 1)).collect();
    if !extra.is_empty() {
        // The signs get glyphs of their own, the two the cases use included.
        map.retain(|(c, _)| !extra.iter().any(|e| *e as u32 == *c));
        for (k, c) in extra.iter().enumerate() {
            map.push((*c as u32, SIGN0 + k as u16));
        }
    }
    map.push((0x200D, 9));
    map.push((0x200C, 10));
    if o.circle {
        map.push((0x25CC, 11));
    }
    map.push((0x20, 16));
    if s.name == "Malayalam" {
        map.push((0xD4E, 17));
    }
    if s.c[8] != 0 {
        map.push((s.c[8], 20));
    }
    let mut f: Vec<(&[u8; 4], Vec<Lig>)> = Vec::new();
    if o.rphf {
        f.push((b"rphf", vec![(1, vec![2], 12)]));
    }
    if o.pref {
        f.push((b"pref", vec![(2, vec![1], 18)]));
    }
    let mut below: Vec<Lig> = if o.old { vec![(4, vec![2], 13)] } else { vec![(2, vec![4], 13)] };
    if o.below_ka {
        below.push(if o.old { (3, vec![2], 13) } else { (2, vec![3], 13) });
    }
    if o.blwf_ra {
        below.push(if o.old { (1, vec![2], 21) } else { (2, vec![1], 21) });
    }
    f.push((b"blwf", below));
    if o.half {
        f.push((b"half", vec![(3, vec![2], 15), (4, vec![2], 19)]));
    }
    f.push((b"pstf", if o.old { vec![(5, vec![2], 14)] } else { vec![(2, vec![5], 14)] }));
    let tag = if o.dflt {
        b"DFLT"
    } else if o.old {
        s.old
    } else {
        s.new
    };
    f.sort_by_key(|x| x.0);
    sfnt(&map, gsub(tag, &f))
}

const DEFAULT: Opt = Opt {
    old: false,
    half: false,
    pref: false,
    rphf: true,
    circle: true,
    dflt: false,
    below_ka: false,
    blwf_ra: false,
};
fn input(s: &Script, indices: &[usize]) -> String {
    indices.iter().map(|&i| char::from_u32(s.c[i]).unwrap()).collect()
}
fn draw(f: &Font, t: &str) -> Layout {
    let lim = TextLimits::default();
    shape(t, &Fonts::new(&[f], &lim).unwrap(), &Style::default(), &lim).unwrap()
}
fn visible(l: &Layout) -> Vec<u16> {
    l.glyphs().iter().filter(|x| !x.hidden).map(|g| g.id).collect()
}
fn ids(s: &str) -> Vec<u16> {
    s.split_whitespace().map(|x| x.parse().unwrap()).collect()
}
#[test]
fn both_tags() {
    let mut rows = include_str!("pairs.txt").lines();
    for s in &SCRIPTS {
        for old in [false, true] {
            let (tag, rest) = rows.next().unwrap().split_once(' ').unwrap();
            assert_eq!(tag.as_bytes(), if old { s.old } else { s.new });
            let (a, b) = rest.split_once(" / ").unwrap();
            for (half, text, expected) in
                [(false, input(s, &[0, 1, 2, 1, 3, 1, 4, 6, 7]), a), (true, input(s, &[2, 1, 3, 1, 2, 5]), b)]
            {
                let f = font(&build(s, Opt { old, half, ..DEFAULT }));
                let out = draw(&f, &text);
                println!(
                    "{tag} {text} {:?} {:?}",
                    visible(&out),
                    out.glyphs().iter().map(|g| g.bytes.clone()).collect::<Vec<_>>()
                );
                assert_eq!(visible(&out), ids(expected), "{tag} {text}");
                let spans: Vec<_> = out.glyphs().iter().map(|g| g.bytes.clone()).collect();
                let ranges = match (half, tag) {
                    (true, "gur2" | "tml2") => vec![0..12, 0..12, 0..12, 12..18, 12..18],
                    (true, "taml" | "knd2" | "knda") => vec![0..6, 6..12, 12..18, 12..18],
                    _ => vec![0..text.len(); spans.len()],
                };
                assert_eq!(spans, ranges, "{tag} {text}");
            }
        }
    }
    assert!(rows.next().is_none());
}
#[test]
fn all_signs() {
    let mut count = 0;
    for s in &SCRIPTS {
        for old in [false, true] {
            let mut signs = vec![];
            let mut expected = vec![];
            for line in include_str!("signs.txt").lines() {
                let mut cells = line.splitn(5, ' ');
                if cells.next() != Some(s.name) || cells.next() != Some(if old { "old" } else { "new" }) {
                    continue;
                }
                let c = u32::from_str_radix(&cells.next().unwrap()[2..], 16).unwrap();
                assert_eq!(cells.next().unwrap(), format!("g{}", 24 + signs.len()));
                signs.push(char::from_u32(c).unwrap());
                expected.push(ids(cells.next().unwrap()));
            }
            let f = font(&build_with(s, Opt { old, ..DEFAULT }, &signs));
            for (c, want) in signs.into_iter().zip(expected) {
                let mut t = match s.name {
                    "Telugu" => format!("{}\u{200d}", input(s, &[0, 1])),
                    "Malayalam" => "ൎ".into(),
                    _ => input(s, &[0, 1]),
                };
                t.push_str(&input(s, &[2, 1, 3, 1, 4]));
                t.push(c);
                let a = draw(&f, &t);
                assert_eq!(visible(&a), want, "{} old={old} {c:?}", s.name);
                assert!(a.glyphs().iter().all(|g| g.bytes == (0..t.len())), "{t} {:?}", a.glyphs());
                if s.name == "Telugu" {
                    assert!(a.glyphs().iter().any(|g| g.hidden && matches!(g.id, 0 | 9)));
                }
                count += 1;
            }
        }
    }
    assert_eq!(count, 282);
}

#[test]
fn noto() {
    let f = font(include_bytes!("../../../font/tests/fonts/NotoSansDevanagari-Regular.ttf"));
    for (t, want) in [
        ("र्कि", "590 56 785"),
        ("र्का", "56 31 506"),
        ("क्कि", "555 232 56"),
        ("क्‍कि", "555 232 56"),
        ("क्‌कि", "56 103 545 56"),
        ("द्र्य", "306 103 81"),
        ("र्की", "56 646"),
        ("र्कों", "56 31 515"),
        ("अ", "5"),
        ("क़", "221"),
        ("ि", "32 789"),
    ] {
        let a = draw(&f, t);
        assert_eq!(visible(&a), ids(want), "{t}");
        if t == "द्र्य" {
            assert!(a.glyphs().iter().all(|g| g.bytes == (0..15)));
        }
    }
    let limits = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &limits).unwrap();
    for chunk in ["भारत में आपका स्वागत है। ", "नमस्ते भारत। ", "कर्म कि ", "क"]
    {
        let t = chunk.repeat(80);
        let s = Shaped::new(&t, &fonts, &Style::default(), &limits).unwrap();
        println!(
            "{} scalars {} steps {} peak {} per scalar",
            t.chars().count(),
            s.steps(),
            s.peak(),
            s.steps() / t.chars().count() as u64
        );
    }
}
#[test]
fn groups() {
    scope_examples();
    let face = font(&build(&SCRIPTS[0], Opt { half: true, ..DEFAULT }));
    let blocked = draw(&face, "क्‌क");
    assert_eq!(visible(&blocked), [3, 2, 3]);
    assert!(blocked.glyphs().iter().any(|g| g.hidden && g.id == 10));
    for s in &SCRIPTS {
        let f = font(&build(s, Opt { pref: true, ..DEFAULT }));
        assert_eq!(visible(&draw(&f, &input(s, &[2, 1, 0]))), [18, 3], "{}", s.name);
        assert_eq!(visible(&draw(&f, &input(s, &[2, 1, 4, 1, 3]))), [3, 2, 5, 13], "{}", s.name);
        let t = input(s, &[0, 1, 2]);
        let dflt = font(&build(s, Opt { dflt: true, ..DEFAULT }));
        let a = draw(&dflt, &t);
        assert_eq!(visible(&a), [1, 2, 3]);
        assert!(a.notes().iter().any(|x| matches!(x.kind, Kind::Generic(_))));
        let off = font(&build(s, Opt { rphf: false, ..DEFAULT }));
        assert_eq!(visible(&draw(&off, &t)), [1, 2, 3]);
        let no = font(&build(s, Opt { circle: false, ..DEFAULT }));
        let broken = input(s, &[6]);
        for (face, expected) in [(&f, "11 7"), (&no, "7")] {
            let l = draw(face, &broken);
            assert_eq!(visible(&l), ids(expected), "{}", s.name);
            assert!(l.notes().iter().any(|n| n.kind == Kind::Broken));
        }
    }
    let f = font(&build(&SCRIPTS[0], DEFAULT));
    assert_eq!(visible(&draw(&f, "र्र्क")), [1, 2, 12, 3]);
    let f = font(&build(&SCRIPTS[8], Opt { rphf: false, ..DEFAULT }));
    for (t, want) in [("ൎ", "11 17"), ("ൎ ", "11 17 16"), ("ൎക്ഗ്യാം", "3 17 13 14 7 8")] {
        let a = draw(&f, t);
        assert_eq!(visible(&a), ids(want), "{t}");
        assert!(a.glyphs().iter().all(|g| g.bytes == (0..t.len())));
    }
}
#[test]
fn fallback_and_spans() {
    let f = font(&build(&SCRIPTS[7], DEFAULT));
    let a = draw(&f, "ರ್ಕ");
    assert_eq!(visible(&a), [3, 12]);
    assert!(a.glyphs().iter().all(|g| g.bytes == (0..9)));
    let primary = mapped("ರ್");
    let lim = TextLimits::default();
    let faces = [&primary, &f];
    let fonts = Fonts::new(&faces, &lim).unwrap();
    let split = shape("ರ್ಕ", &fonts, &Style::default(), &lim).unwrap();
    assert_eq!(
        split.glyphs().iter().map(|g| (g.face, g.bytes.clone())).collect::<Vec<_>>(),
        [(0, 0..6), (0, 0..6), (1, 6..9)]
    );
    assert!(split.notes().iter().any(|n| n.kind == Kind::Split));
    let f = font(&build(&SCRIPTS[5], Opt { half: true, ..DEFAULT }));
    let list = [&f];
    let fonts = Fonts::new(&list, &lim).unwrap();
    for (r, want) in [(0..3, "3 2 6 3"), (3..6, "15 6 3")] {
        let features = [Feature { tag: Tag(*b"half"), value: 0, bytes: r }];
        let a = shape("க்கெ", &fonts, &Style { features: &features, ..Default::default() }, &lim).unwrap();
        assert_eq!(visible(&a), ids(want));
    }
    let a = draw(&f, "க்கெ");
    assert_eq!(a.glyphs().iter().map(|g| g.bytes.clone()).collect::<Vec<_>>(), [0..6, 6..12, 6..12]);
}
#[test]
fn continuation() {
    let f = font(&build(&SCRIPTS[5], Opt { half: true, ..DEFAULT }));
    let lim = TextLimits::default();
    let list = [&f];
    let fonts = Fonts::new(&list, &lim).unwrap();
    let text = "க்கெ".repeat(64);
    let frames = [area(1., 22.); 64];
    for make in [Shaped::new, Shaped::vertical_rl] {
        let prepare = |l| make(&text, &fonts, &Style::default(), &l).unwrap();
        let frames = if prepare(lim).lay_out(&[POINT], Align::Left).unwrap().is_vertical() {
            [area(22., 1.); 64]
        } else {
            frames
        };
        let s = prepare(lim);
        let first = s.lay_out(&frames[..1], Align::Left).unwrap();
        assert_eq!(first.overflow(), Some(12));
        assert!(first.notes().iter().any(|n| n.kind == Kind::Overwide));
        let end = s.resume(&first, &frames[1..]).unwrap();
        assert_eq!(end.overflow(), None);
        same(&end, &s.lay_out(&frames, Align::Left).unwrap());
        assert_eq!(first.hit(first.carets()[0].position).unwrap().byte, 0);
        println!("steps {} resume {} peak {}", s.steps(), end.steps, end.peak);
        {
            let mut extra = vec![area(0., 0.); 960];
            extra.extend_from_slice(&frames[1..]);
            let end = s.resume(&first, &extra).unwrap();
            assert!(end.steps > s.steps());
            let q = prepare(TextLimits { steps: end.steps - 1, ..lim });
            let prefix = q.lay_out(&frames[..1], Align::Left).unwrap();
            assert!(q.resume(&prefix, &extra).is_err());
            same(&prefix, &first);
        }
    }
}

#[test]
fn chain_limits() {
    let f = font(&build(&SCRIPTS[0], Opt { half: true, ..DEFAULT }));
    let t = format!("{}क", "क्".repeat(160));
    let limits = TextLimits::default();
    let faces = [&f];
    let fonts = Fonts::new(&faces, &limits).unwrap();
    let make = |l| shape(&t, &fonts, &Style::default(), &l);
    let a = make(limits).unwrap();
    println!("chain {} scalars {} steps {} bytes", t.chars().count(), a.steps, a.peak);
    assert_eq!(a.glyphs().len(), 161);
    let exact = TextLimits { steps: a.steps, memory: a.peak, ..limits };
    assert_eq!(make(exact).unwrap().glyphs(), a.glyphs());
    for smaller in [TextLimits { steps: a.steps - 1, ..limits }, TextLimits { memory: a.peak - 1, ..limits }] {
        assert!(matches!(make(smaller), Err(Error::Limit { .. })));
    }
    let too_long = format!("{}क", "क्".repeat(3000));
    assert!(matches!(shape(&too_long, &fonts, &Style::default(), &limits), Err(Error::Limit { .. })));
    let probe = draw(&f, "क्ग");
    assert!(probe.steps >= 190, "pair probes must spend work");
    assert!(shape("ि", &fonts, &Style::default(), &TextLimits { glyphs: 1, ..limits }).is_err());
}

#[test]
fn inside_rtl() {
    let ar = font(include_bytes!("../../../font/tests/fonts/NotoSansArabic-Regular.ttf"));
    let deva = font(include_bytes!("../../../font/tests/fonts/NotoSansDevanagari-Regular.ttf"));
    let limits = TextLimits::default();
    let list = [&ar, &deva];
    let fonts = Fonts::new(&list, &limits).unwrap();
    for prepare in [Shaped::new, Shaped::vertical_rl] {
        let s = prepare("بकिت", &fonts, &Style::default(), &limits).unwrap();
        let a = s.lay_out(&[POINT], Align::Left).unwrap();
        let g = a.glyphs();
        assert_eq!(g[0].bytes, 8..10);
        let middle: Vec<_> = g.iter().filter(|x| x.face == 1).collect();
        assert_eq!(middle.iter().map(|x| x.id).collect::<Vec<_>>(), [545, 56]);
        assert!(middle.iter().all(|x| x.bytes == (2..8) && x.face == 1));
        assert_eq!(g.last().unwrap().bytes, 0..2);
        assert!(a.carets().iter().all(|c| c.byte != 5));
        if a.is_vertical() {
            assert!(g.iter().all(|x| x.orientation == Orientation::Turned));
        }
    }
}

#[test]
fn controls_and_deletions() {
    let f = font(&build(&SCRIPTS[6], DEFAULT));
    let a = draw(&f, "ర్‍క్గ్యాం");
    assert_eq!(visible(&a), [3, 7, 13, 14, 12, 8]);
    assert!(a.glyphs().iter().all(|x| x.bytes == (0..30)));
    let f = font(&build(&SCRIPTS[8], Opt { circle: false, ..DEFAULT }));
    assert_eq!(visible(&draw(&f, "ൎ ")), [17, 16]);
    let s = &SCRIPTS[0];
    let mut data = sfnt(&[(0x915, 3), (0x93f, 6)], gsub(s.new, &[(b"pres", vec![(3, vec![6], 7)])]));
    // Empty multiple substitution deletes ka. A hidden slot still owns the source.
    replace_lookup(&mut data, b"GSUB", 2, 0, &[1, 8, 1, 14, 1, 1, 3, 0]);
    let a = draw(&font(&data), "कि");
    assert_eq!(visible(&a), [6]);
    assert!(a.glyphs().iter().any(|x| x.hidden && x.id == 0 && x.bytes == (0..6)));
}
fn scope_examples() {
    for (s, (text, expected)) in SCRIPTS.iter().zip([
        ("र्कि", "6 3 12"),
        ("কো", "24 3 7"),
        ("ਕਿ", "6 3"),
        ("કિ", "6 3"),
        ("କୋ", "6 3 7"),
        ("கொ", "6 3 7"),
        ("క్క", "3 13"),
        ("ಕ್ಕ", "3 13"),
        ("കെ", "24 3"),
    ]) {
        for old in [true, false] {
            let signs: &[char] = match s.name {
                "Bengali" => &['ে', 'ো'],
                "Tamil" => &['ொ'],
                "Odia" => &['ୋ'],
                "Malayalam" => &['െ'],
                _ => &[],
            };
            let f =
                font(&build_with(s, Opt { old, below_ka: matches!(s.name, "Telugu" | "Kannada"), ..DEFAULT }, signs));
            let a = draw(&f, text);
            assert_eq!(visible(&a), ids(expected));
            assert!(a.glyphs().iter().all(|g| g.bytes == (0..text.len())));
        }
    }
}
#[test]
fn peer_split() {
    // Bengali ka + o. A premature ligature leaves the whole sign left of ka.
    let map = [(0x995, 3), (0x9cb, 6), (0x9c7, 7), (0x9be, 8)];
    for tag in [b"bng2", b"beng"] {
        for feature in [b"ccmp", b"locl"] {
            let make = |map: &[(u32, u16)]| font(&sfnt(map, gsub(tag, &[(feature, vec![(7, vec![8], 6)])])));
            let face = make(&map);
            let parts = make(&[map[0], map[2], map[3]]);
            for f in [&face, &parts] {
                for text in ["কো", "ক\u{9c7}\u{9be}"] {
                    let l = draw(f, text);
                    assert_eq!(visible(&l), [7, 3, 8]);
                    assert!(l.glyphs().iter().all(|g| g.bytes == (0..text.len())));
                }
            }
            // Missing right component keeps the covered single vowel.
            assert_eq!(visible(&draw(&make(&map[..3]), "কো")), [3, 6]);
            // Other substitutions in this same lookup still work.
            let other = font(&sfnt(&[(0x995, 3), (0x9cd, 4)], gsub(tag, &[(feature, vec![(3, vec![4], 10)])])));
            assert_eq!(visible(&draw(&other, "ক্")), [10]);
        }
    }
    // Kannada short o has two components at the same placement rank.
    // The font may combine them without moving either across the base.
    let map = [(0xc95, 3), (0xcca, 6), (0xcc6, 7), (0xcc2, 8)];
    let face = font(&sfnt(&map, gsub(b"knd2", &[(b"ccmp", vec![(7, vec![8], 10)])])));
    assert_eq!(visible(&draw(&face, "ಕೊ")), [3, 10]);
}

#[test]
fn peer_kannada_three_parts() {
    // Parts-only cmap. Short o components go before gaBelow, length after.
    let map = [(0xc95, 3), (0xccd, 2), (0xc97, 4), (0xcc6, 7), (0xcc2, 8), (0xcd5, 9)];
    let text = "\u{c95}\u{ccd}\u{c97}\u{cc6}\u{cc2}\u{cd5}";
    for feature in [b"ccmp", b"locl"] {
        for (lig, want) in [
            (vec![], vec![3, 7, 8, 13, 9]),
            (vec![(7, vec![8, 9], 10)], vec![3, 7, 8, 13, 9]),
            (vec![(8, vec![9], 10)], vec![3, 7, 8, 13, 9]),
            (vec![(7, vec![8], 10)], vec![3, 10, 13, 9]),
        ] {
            let face = font(&sfnt(&map, gsub(b"knd2", &[(feature, lig), (b"blwf", vec![(2, vec![4], 13)])])));
            assert_eq!(visible(&draw(&face, text)), want);
        }
    }
}

#[test]
fn peer_kannada_input_forms() {
    let map = [(0xc95, 3), (0xccd, 2), (0xc97, 4), (0xcc6, 7), (0xcc2, 8), (0xcd5, 9), (0xcca, 11), (0xccb, 12)];
    let mut failures = 0;
    let without_short = [map[0], map[1], map[2], map[3], map[4], map[5], map[7]];
    for cmap in [&map[..], &map[..7], &map[..6], &without_short[..]] {
        for feature in [b"ccmp", b"locl"] {
            let face = font(&sfnt(
                cmap,
                gsub(b"knd2", &[(feature, vec![(7, vec![8, 9], 10)]), (b"blwf", vec![(2, vec![4], 13)])]),
            ));
            for tail in ["\u{cc6}\u{cc2}\u{cd5}", "\u{cca}\u{cd5}", "\u{ccb}"] {
                let text = format!("\u{c95}\u{ccd}\u{c97}{tail}");
                let l = draw(&face, &text);
                let got = visible(&l);
                assert!(l.glyphs().iter().all(|g| g.bytes == (0..text.len())));
                println!("map={cmap:?} {feature:?} tail bytes={} {got:?}", tail.len());
                failures += usize::from(got != [3, 7, 8, 13, 9]);
            }
        }
    }
    assert_eq!(failures, 0);
    // Without a length mark the first face must yield the whole grapheme.
    let make = |m: &[(u32, u16)]| font(&sfnt(m, gsub(b"knd2", &[(b"ccmp", vec![(7, vec![8, 9], 10)])])));
    let missing = make(&map[..5]);
    let covered = make(&map[..6]);
    let limits = TextLimits::default();
    let faces = [&missing, &covered];
    let fonts = Fonts::new(&faces, &limits).unwrap();
    let l = shape("\u{c95}\u{ccb}", &fonts, &Style::default(), &limits).unwrap();
    assert_eq!(visible(&l), [3, 7, 8, 9]);
    assert!(l.glyphs().iter().all(|g| g.face == 1 && g.bytes == (0..6)));
}

#[test]
fn other_split_vowels() {
    // All two-component dependent vowels outside Bengali and Kannada in Unicode 17.
    // Telugu ai stays together after the base. The other signs straddle the base.
    let mut cases = 0;
    for (i, signs) in [(4, "ୈୋୌ"), (5, "ொோௌ"), (6, "ై"), (8, "ൊോൌ")] {
        let s = &SCRIPTS[i];
        let ka = char::from_u32(s.c[2]).unwrap();
        for c in signs.chars() {
            let mut d = rocketfactory_unicode::decompose(c).unwrap();
            let a = d.next().unwrap();
            let b = d.next().unwrap();
            assert_eq!(d.next(), None);
            let map = [(ka as u32, 3), (a as u32, 7), (b as u32, 8), (c as u32, 6)];
            for tag in [s.new, s.old] {
                for feature in [b"locl", b"ccmp"] {
                    for n in [3, 4] {
                        let f = font(&sfnt(&map[..n], gsub(tag, &[(feature, vec![(7, vec![8], 6)])])));
                        for text in [format!("{ka}{c}"), format!("{ka}{a}{b}")] {
                            let l = draw(&f, &text);
                            let want: &[u16] = if i == 6 { &[3, 6] } else { &[7, 3, 8] };
                            assert_eq!(visible(&l), want, "{} {text} {tag:?} {feature:?} {n}", s.name);
                            assert!(l.glyphs().iter().all(|g| g.bytes == (0..text.len())));
                            cases += 1;
                        }
                    }
                }
            }
            println!("{} U+{:04X} 16 cases passed", s.name, c as u32);
        }
    }
    assert_eq!(cases, 160);
}
