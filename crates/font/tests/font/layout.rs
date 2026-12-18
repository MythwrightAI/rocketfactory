//! Small layouts with explicit table-relative offsets. Glyphs 0..8.
use super::{
    FontError, FontLimits, read, read_with, refused,
    write::{Table, font, plain, u16s, with},
};
use rocketfactory_font::{
    Point, Tag,
    layout::{Part, Subtable},
};
const DEF: &[u16] = &[1, 2, 14, 0, 0, 0, 22, 1, 1, 1, 3, 1, 1, 0, 8, 1, 1, 1];
const SINGLE: &[u16] = &[1, 6, 1, 1, 1, 1];
const MARK: &[u16] = &[1, 12, 12, 1, 18, 24, 1, 1, 1, 1, 0, 10, 1, 4, 1, 5, 6];
const HEADER: &[u16] =
    &[1, 0, 10, 30, 44, 1, 0x4446, 0x4c54, 8, 4, 0, 0, 65535, 1, 0, 1, 0x6c69, 0x6761, 8, 0, 1, 0, 1, 4];
fn table(tag: &[u8; 4], words: &[u16]) -> Table {
    let mut bytes = vec![];
    u16s(&mut bytes, words);
    Table(*tag, bytes)
}
fn lookup(sub: bool, kind: u16, words: &[u16]) -> Table {
    table(if sub { b"GSUB" } else { b"GPOS" }, &[HEADER, &[kind, 0, 1, 8], words].concat())
}
fn file(t: Table) -> Vec<u8> {
    font(&with(plain(), t))
}
pub(super) fn seed() -> Vec<u8> {
    // NO_VARIATION_INDEX needs no store, even in a shared anchor.
    let mark = [&MARK[..14], &[3, 5, 6, 10, 0, 65535, 65535, 0x8000]].concat();
    font(&with(with(with(plain(), table(b"GDEF", DEF)), lookup(true, 1, SINGLE)), lookup(false, 4, &mark)))
}
fn inspect(sub: bool, kind: u16, words: &[u16], test: impl FnOnce(Subtable<'_>)) {
    let f = read(&file(lookup(sub, kind, words))).unwrap();
    let c = f.coords(&[]).unwrap();
    let l = f.layout();
    let t = if sub { l.substitutions(&c) } else { l.positioning(&c) }.unwrap();
    let feature = t.features(Tag(*b"DFLT"), None).next().unwrap();
    assert_eq!(feature.tag, Tag(*b"liga"));
    assert_eq!(feature.lookups().collect::<Vec<_>>(), [0]);
    assert!(t.lookup(1).is_none());
    test(t.lookup(0).unwrap().subtables().next().unwrap());
}
#[test]
fn mark_filtering_needs_a_defined_set() {
    let mut words = [HEADER, &[1, 16, 1, 10, 0], SINGLE].concat();
    let make = |w: &[u16]| font(&with(with(plain(), table(b"GDEF", DEF)), table(b"GSUB", w)));
    let f = read(&make(&words)).unwrap();
    let l = f.layout();
    assert_eq!(l.glyph_class(1), 3);
    assert!(l.in_mark_set(0, 1));
    assert!(!l.in_mark_set(1, 1));
    let c = f.coords(&[]).unwrap();
    assert_eq!(l.substitutions(&c).unwrap().lookup(0).unwrap().mark_set(), Some(0));
    refused(&file(table(b"GSUB", &words)));
    words[28] = 1;
    assert!(refused(&make(&words)).to_string().contains("mark filtering set"));
}
#[test]
fn substitution_outputs_and_extensions() {
    // Two parents, one coverage. The second array has one output too many.
    let shared = [HEADER, &[1, 0, 2, 10, 18, 2, 18, 1, 2, 2, 10, 2, 2, 3, 1, 1, 1]].concat();
    assert!(refused(&file(table(b"GSUB", &shared))).to_string().contains("coverage"));
    refused(&file(lookup(true, 1, &[1, 6, 0, 2, 1, 1, 2, 1])));
    for w in [SINGLE, &[2, 8, 1, 2, 1, 1, 1]] {
        inspect(true, 1, w, |s| assert_eq!(s.replacement(1), Some(2)));
    }
    for k in [2, 3] {
        inspect(true, k, &[1, 8, 1, 14, 1, 1, 1, 2, 2, 3], |s| {
            assert_eq!(s.sequence(1).unwrap().collect::<Vec<_>>(), [2, 3])
        });
    }
    inspect(true, 4, &[1, 8, 1, 14, 1, 1, 1, 1, 4, 3, 2, 2], |s| {
        let (out, rest) = s.ligatures(1).next().unwrap();
        assert_eq!((out, rest.collect::<Vec<_>>()), (3, vec![2]));
    });
    inspect(true, 7, &[&[1, 1, 0, 8][..], SINGLE].concat(), |s| assert_eq!(s.replacement(1), Some(2)));
    inspect(true, 8, &[1, 12, 0, 0, 1, 2, 1, 1, 1], |s| assert_eq!(s.replacement(1), Some(2)));
    for (k, w) in [
        (7, &[1, 7, 0, 8][..]),
        (1, &[1, 6, 7, 1, 1, 1]),
        (1, &[1, 6, 65534, 2, 1, 1, 2, 0]),
        (1, &[2, 8, 1, 8, 1, 1, 1]),
        (1, &[1, 6, 0, 1, 2, 1, 1]),
    ] {
        refused(&file(lookup(true, k, w)));
    }
}
#[test]
fn class_past_context_sets_has_no_rule() {
    for (sub, k) in [(true, 5), (false, 7)] {
        inspect(sub, k, &[2, 10, 16, 1, 0, 1, 1, 1, 1, 1, 1, 9], |s| assert_eq!(s.rules(1).len(), 0));
        inspect(sub, k + 1, &[2, 14, 0, 20, 0, 1, 0, 1, 1, 1, 1, 1, 1, 9], |s| assert_eq!(s.rules(1).len(), 0));
    }
}
#[test]
fn nested_actions_checked_but_never_followed() {
    for (sub, k) in [(true, 5), (false, 7)] {
        // One rule set with one rule, selected by coverage or by class zero.
        for w in [
            &[1, 8, 1, 14, 1, 1, 1, 1, 4, 2, 1, 2, 1, 0][..],
            &[2, 10, 16, 1, 24, 1, 1, 1, 1, 2, 1, 2, 1, 4, 2, 1, 2, 1, 0],
        ] {
            inspect(sub, k, w, |s| {
                let r = s.rules(1).next().unwrap();
                assert!(r.matches(Part::Input, 0, 2));
                assert!(!r.matches(Part::Input, 0, 1));
                assert_eq!(r.actions().next(), Some((1, 0)));
            });
        }
        let words = [3, 2, 1, 14, 14, 1, 0, 1, 1, 1];
        inspect(sub, k, &words, |s| {
            let r = s.rules(1).next().unwrap();
            assert!(r.matches(Part::Input, 0, 1));
            assert_eq!(r.actions().next(), Some((1, 0)));
        });
        for i in [5, 6] {
            let mut bad = words;
            bad[i] += 1;
            refused(&file(lookup(sub, k, &bad)));
        }
        inspect(sub, k + 1, &[3, 1, 20, 1, 20, 1, 20, 1, 0, 0, 1, 1, 1], |s| {
            let r = s.rules(1).next().unwrap();
            assert!(r.matches(Part::Lookahead, 0, 1) && r.matches(Part::Backtrack, 0, 1));
            assert_eq!(r.actions().next(), Some((0, 0)));
        });
    }
}
#[test]
fn pair_class_has_to_fit_the_matrix() {
    let mut words = [2, 18, 4, 0, 24, 24, 1, 1, 9, 1, 1, 1, 1, 1, 1, 0];
    for w in [&words[..], &[1, 12, 4, 0, 1, 18, 1, 1, 1, 1, 2, 9]] {
        inspect(false, 2, w, |s| assert_eq!(s.pair(1, 2).unwrap()[0].advance, Point::units(9, 0)));
    }
    words[15] = 1;
    words[7] = 2;
    assert!(refused(&file(lookup(false, 2, &words))).to_string().contains("PairPos first"));
    words[7] = 1;
    words[6] = 2;
    assert!(refused(&file(lookup(false, 2, &words))).to_string().contains("PairPos second"));
    // All cells empty. Even the last cell in this matrix takes no bytes.
    words[2] = 0;
    words[6] = 65535;
    words[7] = 65535;
    words[15] = 65534;
    inspect(false, 2, &words, |s| assert_eq!(s.pair(1, 1).unwrap()[0].advance, Point::units(0, 0)));
    words[2] = 0x80;
    refused(&file(lookup(false, 2, &words)));
}
#[test]
fn pair_set_checked_under_both_value_formats() {
    let mut words = [HEADER, &[2, 0, 2, 10, 22, 1, 24, 4, 0, 1, 30, 1, 12, 4, 4, 1, 18, 1, 1, 1, 1, 2, 9]].concat();
    refused(&file(table(b"GPOS", &words)));
    words.push(0);
    read(&file(table(b"GPOS", &words))).unwrap();
}
#[test]
fn anchors_and_matrix_edges() {
    // Two headers sharing marks, coverage and the target matrix.
    let mut shared =
        [HEADER, &[4, 0, 2, 10, 22, 1, 24, 24, 2, 30, 42, 1, 12, 12, 1, 18, 30, 1, 1, 1, 1, 1, 6, 1, 5, 6, 1, 0, 0]]
            .concat();
    assert!(refused(&file(table(b"GPOS", &shared))).to_string().contains("mark class"));
    shared[HEADER.len() + 21] = 0;
    read(&file(table(b"GPOS", &shared))).unwrap();
    shared[HEADER.len() + 8] = 1;
    shared[HEADER.len() + 14] = 2;
    shared.pop();
    refused(&file(table(b"GPOS", &shared)));
    inspect(false, 3, &[1, 10, 1, 16, 0, 1, 1, 1, 1, 5, 6], |s| {
        assert_eq!(s.cursive(1), Some([Some(Point::units(5, 6)), None]))
    });
    for k in [4, 6] {
        inspect(false, k, MARK, |s| assert_eq!(s.mark(1, 1, 0), Some([Point::units(5, 6); 2])));
        for i in [10, 12, 13] {
            let mut bad = MARK.to_vec();
            bad[i] += 1;
            refused(&file(lookup(false, k, &bad)));
        }
    }
    inspect(false, 5, &[1, 12, 12, 1, 18, 24, 1, 1, 1, 1, 0, 14, 1, 4, 1, 4, 1, 5, 6], |s| {
        assert!(s.mark(1, 1, 0).is_some());
        assert!(s.mark(1, 1, 1).is_none());
    });
}
#[test]
fn gdef_store_checks_both_indices() {
    let mut def = table(b"GDEF", &[1, 3, 0, 0, 0, 0, 0, 0, 18]);
    def.1.extend(super::variations::store(1));
    let make = |a, b| {
        font(&with(
            with(with(plain(), super::variations::axes()), def.clone()),
            lookup(false, 1, &[1, 10, 0x44, 12, 16, 1, 1, 1, a, b, 0x8000]),
        ))
    };
    let f = read(&make(0, 0)).unwrap();
    let c = f.coords(&[(Tag(*b"wght"), 1.)]).unwrap();
    let t = f.layout().positioning(&c).unwrap();
    assert_eq!(t.lookup(0).unwrap().subtables().next().unwrap().single(1).unwrap().advance, Point::units(35, 0));
    for (a, b) in [(0, 1), (1, 0)] {
        refused(&make(a, b));
    }
    read(&make(65535, 65535)).unwrap();
    let mut wrong = def.clone();
    wrong.1[31] = 2;
    refused(&font(&with(with(plain(), super::variations::axes()), wrong)));
    for (a, b) in [(0, 0), (0, 1), (1, 0), (65535, 65535)] {
        let mut caret = table(b"GDEF", &[1, 3, 0, 0, 18, 0, 0, 0, 46, 6, 1, 12, 1, 1, 1, 1, 4, 3, 9, 6, a, b, 0x8000]);
        caret.1.extend(super::variations::store(1));
        let anchor = lookup(false, 3, &[1, 10, 1, 16, 0, 1, 1, 1, 3, 5, 6, 10, 0, a, b, 0x8000]);
        let base = with(plain(), super::variations::axes());
        let x = font(&with(base.clone(), caret));
        let y = font(&with(with(base, def.clone()), anchor));
        if a != b {
            for bytes in [x, y] {
                assert!(refused(&bytes).to_string().contains("VariationIndex"));
            }
        } else {
            let delta = if a == 0 { 23 } else { 0 };
            let f = read(&x).unwrap();
            let c = f.coords(&[(Tag(*b"wght"), 1.)]).unwrap();
            assert!(
                matches!(f.layout().carets(1,&c).unwrap().next(),Some(rocketfactory_font::layout::Caret::Coordinate(v)) if v==rocketfactory_font::Fixed::units(9+delta))
            );
            let f = read(&y).unwrap();
            let c = f.coords(&[(Tag(*b"wght"), 1.)]).unwrap();
            let s = f.layout().positioning(&c).unwrap().lookup(0).unwrap().subtables().next().unwrap();
            assert_eq!(s.cursive(1).unwrap()[0], Some(Point::units(5 + delta, 6)));
        }
    }
}
#[test]
fn shared_coverage_cost_and_limits() {
    let n = 4096u16;
    let mut w = [HEADER, &[1, 0, n]].concat();
    w.extend((0..n).map(|i| 6 + 2 * n + 6 * i));
    for i in 0..n {
        w.extend([1, 6 * (n - i), 0]);
    }
    w.extend([1, 16384]);
    w.extend(0..16384);
    let bytes = font(&with(super::glyphs::truetype(&vec![vec![]; 16384], false), table(b"GSUB", &w)));
    let f = read(&bytes).unwrap();
    println!("shared bytes={} kept={} peak={} steps={}", bytes.len(), f.kept(), f.peak(), f.steps());
    assert!(f.steps() < 500_000);
    let slot = if usize::BITS == 64 { 24 } else { 16 };
    // Same directory size without a layout table, with one extra Unread.
    let control = read(&font(&with(super::glyphs::truetype(&vec![vec![]; 16384], false), table(b"xxxx", &w)))).unwrap();
    assert_eq!(f.kept() - size_of_val(f.unread()) as u64, control.kept() - size_of_val(control.unread()) as u64);
    assert_eq!(f.peak(), f.kept() - size_of_val(f.unread()) as u64 + 32768 * slot);
    let mut limits = FontLimits { steps: f.steps(), kept: f.peak(), ..FontLimits::DEFAULT };
    read_with(&bytes, &limits).unwrap();
    limits.steps -= 1;
    assert!(matches!(read_with(&bytes, &limits), Err(FontError::Work { .. })));
    limits.steps += 1;
    limits.kept -= 1;
    assert!(matches!(read_with(&bytes, &limits),Err(FontError::Kept{asked:Some(n),..}) if n==f.peak()));
}

#[test]
fn feature_variations_use_normalized_coords_and_checked_indices() {
    let make = |axis, feature, duplicate, bad_lookup| {
        let mut w = [HEADER, &[1, 0, 1, 8], SINGLE].concat();
        w[1] = 1;
        for off in &mut w[2..5] {
            *off += 4;
        }
        let start = 2 * w.len() as u16 + 4;
        w.splice(5..5, [0, start]);
        w.extend([1, 0, 0, 1, 0, 16, 0, 30, 1, 0, 6, 1, axis, 8192, 16384, 1, 0]);
        if duplicate {
            w.extend([2, feature, 0, 18, feature, 0, 18, 0, 0]);
        } else if bad_lookup {
            w.extend([1, feature, 0, 12, 0, 1, 1]);
        } else {
            w.extend([1, feature, 0, 12, 0, 0]);
        }
        font(&with(with(plain(), super::variations::axes()), table(b"GSUB", &w)))
    };
    let f = read(&make(0, 0, false, false)).unwrap();
    for (v, n) in [(0., 1), (0.5, 0), (1., 0)] {
        let c = f.coords(&[(Tag(*b"wght"), v)]).unwrap();
        let t = f.layout().substitutions(&c).unwrap();
        assert_eq!(t.features(Tag(*b"latn"), None).next().unwrap().lookups().len(), n);
    }
    refused(&make(1, 0, false, false));
    refused(&make(0, 1, false, false));
    refused(&make(0, 0, true, false));
    refused(&make(0, 0, false, true));
    let other = read(&seed()).unwrap().coords(&[]).unwrap();
    assert!(matches!(f.layout().substitutions(&other), Err(FontError::OtherFace)));
}

#[test]
fn gdef_points_carets_and_device_lengths() {
    let mut words =
        vec![1, 0, 0, 12, 30, 0, 6, 1, 12, 1, 1, 1, 2, 1, 3, 6, 1, 12, 1, 1, 1, 1, 4, 3, 9, 6, 10, 17, 1, 0];
    let f = read(&file(table(b"GDEF", &words))).unwrap();
    let c = f.coords(&[]).unwrap();
    assert_eq!(f.layout().attachment_points(1).collect::<Vec<_>>(), [1, 3]);
    assert!(
        matches!(f.layout().carets(1,&c).unwrap().next(),Some(rocketfactory_font::layout::Caret::Coordinate(x)) if x.to_f64()==9.)
    );
    words[27] += 1;
    refused(&file(table(b"GDEF", &words)));
    words[27] -= 1;
    words[14] = 1;
    refused(&file(table(b"GDEF", &words)));
}

#[test]
fn lookup_feature_and_language_edges() {
    for i in [12, 14, 21] {
        let mut w = [HEADER, &[1, 0, 1, 8], SINGLE].concat();
        w[i] = 1;
        refused(&file(table(b"GSUB", &w)));
    }
    let mut w = [HEADER, &[1, 0, 1, 8], SINGLE].concat();
    w[12] = 0;
    let f = read(&file(table(b"GSUB", &w))).unwrap();
    let c = f.coords(&[]).unwrap();
    assert!(f.layout().substitutions(&c).unwrap().features(Tag(*b"DFLT"), None).next().unwrap().required);
    w[16] = 0x7373;
    w[17] = 0x3031;
    w[19] = w.len() as u16 * 2 - 38;
    w.extend([0, 256]);
    let name = super::write::name(&[(3, 1, 1033, 256, super::write::utf16("Round forms"))]);
    let f = read(&font(&with(with(plain(), name), table(b"GSUB", &w)))).unwrap();
    let c = f.coords(&[]).unwrap();
    let feature = f.layout().substitutions(&c).unwrap().features(Tag(*b"DFLT"), None).next().unwrap();
    assert_eq!(feature.stylistic_name().as_deref(), Some("Round forms"));
}
