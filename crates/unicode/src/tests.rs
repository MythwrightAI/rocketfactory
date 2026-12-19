use super::*;
fn auto(text: &str) -> Analysis {
    analyze(text, Direction::Auto, &Limits::default()).unwrap()
}
#[test]
fn charges_and_refusals() {
    assert_eq!(BLOCK, rocketfactory_core::BLOCK);
    let mut limits = Limits::default();
    let s = "α\nβ";
    limits.bytes = s.len();
    analyze(s, Direction::Auto, &limits).unwrap();
    let a = auto(s);
    let line = |r| a.line(r, &limits).unwrap_err();
    assert_eq!(line(1..2), Error::Boundary);
    assert_eq!(line(0..6), Error::Outside);
    assert_eq!(line(Range { start: 3, end: 0 }), Error::Reversed);
    assert_eq!(line(0..5), Error::Paragraph);
    assert_eq!(a.kept, 3 * size_of::<Scalar>() + BLOCK);
    assert_eq!(a.peak, a.kept + 3 * size_of::<bidi::Node>() + BLOCK);
    limits.memory = a.peak;
    analyze(s, Direction::Auto, &limits).unwrap();
    limits.memory -= 1;
    assert_eq!(analyze(s, Direction::Auto, &limits).unwrap_err(), Error::Memory);
    limits.memory = a.kept + 3 * BLOCK + 2 * (size_of::<Run>() + 6);
    let l = a.line(0..3, &limits).unwrap();
    assert_eq!(l.peak, limits.memory);
    limits.memory -= 1;
    assert_eq!(a.line(0..3, &limits).unwrap_err(), Error::Memory);
    limits.bytes = 4;
    assert_eq!(analyze(s, Direction::Auto, &limits).unwrap_err(), Error::Length);
    assert_eq!(auto("").peak, 0);
}
#[test]
fn breaks_for_layout() {
    let a = auto("א\u{b}\u{c}a\u{2028}");
    assert_eq!(a.paragraphs().collect::<Vec<_>>(), [(0..8, 1)]);
    assert_eq!(a.hard_lines().collect::<Vec<_>>(), [(0..3, 1), (3..4, 1), (4..8, 1), (8..8, 1)]);
    assert_eq!(auto("א\r\n").hard_lines().collect::<Vec<_>>(), [(0..4, 1), (4..4, 0)]);
    for ch in ['\u{1c}', '\u{1d}', '\u{1e}'] {
        let a = auto(&format!("a{ch}א"));
        assert!(!a.breaks().any(|x| x.0 == 2));
        assert_eq!(a.layout_breaks(false).next(), Some((2, Break::Hard)));
        assert_eq!(a.paragraphs().collect::<Vec<_>>(), [(0..2, 0), (2..4, 1)]);
        for (r, _) in a.paragraphs() {
            a.line(r, &Limits::default()).unwrap();
        }
    }
    for (s, paragraphs) in [("a\n", 2), ("a\r\n", 2), ("a\u{b}", 1), ("a\u{c}", 1), ("a\u{2028}", 1)] {
        let a = auto(s);
        assert_eq!(a.layout_breaks(false).collect::<Vec<_>>(), [(s.len(), Break::Hard)]);
        assert_eq!(a.paragraphs().count(), paragraphs);
        assert!(a.line(s.len()..s.len(), &Limits::default()).unwrap().runs.is_empty());
    }
    for s in ["", "a"] {
        assert_eq!(auto(s).layout_breaks(false).collect::<Vec<_>>(), [(s.len(), Break::End)]);
    }
    let a = auto(" \u{308}");
    assert_eq!(a.breaks().next(), Some((1, Break::Allowed)));
    assert_eq!(a.layout_breaks(false).count(), 1);
    let a = auto("日 ぁ");
    assert_eq!(a.layout_breaks(false).count(), 2);
    assert_eq!(a.layout_breaks(true).count(), 1);
    for s in ["ภาษาไทย", "ພາສາລາວ"] {
        let a = auto(s);
        assert_eq!(a.dictionary_spans().next().unwrap().0, 0..s.len());
        assert_eq!(a.layout_breaks(false).count(), 1);
        assert!(auto(&format!("{s} {s}")).layout_breaks(false).any(|(_, b)| b == Break::Allowed));
    }
}
#[test]
fn distinct_bracket_overflow() {
    for n in [125, 126, 256] {
        let open = "\u{202e}\u{202d}".repeat(n / 2) + "\u{202e}";
        let a = auto(&(open + "a"));
        assert_eq!(a.s.last().unwrap().level, Some(125));
    }
    for n in [63, 64] {
        let opens = "(".repeat(n);
        let later = auto(&format!("{opens}a(א)"));
        assert_eq!(later.s.last().unwrap().script, *b"Hebr");
        let a = auto(&format!("aא(א)a{opens}\naא(א)a"));
        assert_eq!(a.s[4].level, Some(if n == 63 { 1 } else { 0 }));
        assert_eq!(a.s[a.s.len() - 2].level, Some(1));
        let a = auto(&format!("a(א)a{opens}א)\na(א)"));
        assert_eq!(&a.s[3].script, b"Latn");
        assert_eq!(&a.s[6 + n].script, if n == 63 { b"Latn" } else { b"Hebr" });
        assert_eq!(&a.s.last().unwrap().script, b"Latn");
    }
}
#[test]
fn owned_mirrors_runs_and_wrapping() {
    let a = auto(&String::from("א(א) a"));
    assert_eq!(a.s[1].mirror, Some(')'));
    assert_eq!(a.s[1].mirroring(1), Mirroring::Character(')'));
    assert_eq!(a.s[1].mirroring(2), Mirroring::None);
    assert_eq!(auto("⅀").s[0].mirroring(1), Mirroring::Glyph);
    assert_eq!(a.line(0..7, &Limits::default()).unwrap().levels.last(), Some(&Some(1)));
    for s in ["\u{200d}\u{200c}", "\u{202c}א\u{200d}a"] {
        let a = analyze(s, Direction::Rtl, &Limits::default()).unwrap();
        let l = a.line(0..s.len(), &Limits::default()).unwrap();
        assert_eq!(l.runs.iter().map(|r| r.bytes.len()).sum::<usize>(), s.len());
        assert_eq!(l.runs.iter().find(|r| r.bytes.start == 0).unwrap().level, 1);
    }
    assert_eq!(auto("aーア").s[1].script, *b"Kana");
    assert_eq!(auto("aー").s[1].script, *b"Zyyy");
    assert_eq!(auto("a\u{378}").s[1].script, *b"Zzzz");
}
#[test]
fn all_scalars_and_defaults() {
    assert_eq!(compose('क', '़'), None);
    assert_eq!(properties('\u{600}').bidi(), "AN");
    assert_eq!(properties('\u{88f}').bidi(), "AL");
    for c in (0..=0x10ffff).filter_map(char::from_u32) {
        let p = properties(c);
        assert!(!script_extensions(c).is_empty());
        assert!(
            [
                p.category(),
                p.bidi(),
                p.grapheme(),
                p.conjunct(),
                p.line(),
                p.width(),
                p.joining(),
                p.joining_group(),
                p.indic_syllabic(),
                p.indic_positional(),
                p.vertical()
            ]
            .iter()
            .all(|v| !v.is_empty())
        );
    }
    assert_eq!(properties('\u{590}').bidi(), "R");
    assert_eq!(properties('あ').vertical(), "U");
    assert_eq!(properties('क').indic_syllabic(), "Consonant");
    assert_eq!(properties('ب').joining(), "D");
    assert_eq!(properties('\u{301}').combining(), 230);
}
#[test]
fn seeded_strings_and_ranges() {
    let mut state = 321u32;
    let mut next = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        state as usize
    };
    let values = [
        '\n', '\r', 'a', 'א', '1', ' ', '(', ')', '\u{202e}', '\u{2068}', '\u{2069}', '\u{200c}', '\u{308}', '\u{2067}',
    ];
    for _ in 0..2048 {
        let s = (0..next() % 64)
            .map(|_| {
                if next() % 3 == 0 {
                    char::from_u32((next() % 0x110000) as u32).unwrap_or(' ')
                } else {
                    values[next() % values.len()]
                }
            })
            .collect::<String>();
        let a = auto(&s);
        assert_eq!(a.graphemes().map(|r| r.len()).sum::<usize>(), s.len());
        for (r, _) in a.paragraphs() {
            let l = a.line(r.clone(), &Limits::default()).unwrap();
            assert_eq!(l.runs.iter().map(|x| x.bytes.len()).sum::<usize>(), r.len());
        }
        let _ = a.line(next() % (s.len() + 2)..next() % (s.len() + 2), &Limits::default());
    }
}

#[test]
fn overflow_isolate_keeps_the_level_run_whole() {
    // 62 LREs reach level 124. The LRI would need level 126.
    let text = "\u{202a}".repeat(62) + "\u{05d0}\u{2066}1\u{2069}";
    let a = analyze(&text, Direction::Ltr, &Limits::default()).unwrap();
    let levels = a.s[62..].iter().map(|x| x.level).collect::<Vec<_>>();
    assert_eq!(levels, [Some(125), Some(125), Some(126), Some(124)]);
}
