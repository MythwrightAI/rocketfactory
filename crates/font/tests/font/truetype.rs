//! TrueType outlines: simple glyphs drawn as written, components placed by offset, scale, matrix and matching points,
//! the roundings pinned at their ties, and every rule of the graph of components broken on purpose, one at a time.

use rocketfactory_font::{COMPONENT_DEPTH, Font, FontError, FontLimits, MOST_UNITS, Tag, Unread, Where};

use super::glyphs::{Component, Drawing, Place, Scale, composite, simple, truetype};
use super::write::{Table, font, u16s};
use super::{read, read_with, refused};

const SQUARE: &[(i16, i16, bool)] = &[(0, 0, true), (100, 0, true), (100, 100, true), (0, 100, true)];

fn glyf(glyph: u16) -> Where {
    Where::Glyph(Tag(*b"glyf"), glyph)
}

fn drawn(font: &Font, glyph: u16) -> String {
    let mut pen = Drawing::default();
    font.outline(glyph, &mut pen).expect("drawn");
    pen.text()
}

fn by(glyph: u16, x: i16, y: i16) -> Component {
    Component(glyph, Place::By(x, y), Scale::None, 0)
}

#[test]
fn a_simple_glyph_draws_its_lines_and_quadratics_with_the_points_between_two_off_the_curve() {
    let glyph = simple(&[
        &[(0, 0, true), (100, 0, false), (100, 100, true)],
        &[(200, 0, false), (300, 0, true), (300, 100, false)],
        &[(400, 0, false), (500, 0, false), (500, 100, true)],
        &[(-2000, -2000, true), (2000, -2000, true), (2000, 2000, true)],
        &[(0, 10, true), (0, 20, true), (0, 30, true), (0, 40, true)],
    ]);
    let font = read(&font(&truetype(&[vec![], glyph], true))).expect("read");
    assert_eq!(
        drawn(&font, 1),
        "M 0 0 Q 100 0 100 100 Z \
         M 250 50 Q 200 0 300 0 Q 300 100 250 50 Z \
         M 500 100 Q 400 0 450 0 Q 500 0 500 100 Z \
         M -2000 -2000 L 2000 -2000 L 2000 2000 Z \
         M 0 10 L 0 20 L 0 30 L 0 40 Z"
    );
    assert_eq!(drawn(&font, 0), "", "an empty glyph draws nothing");
    assert_eq!(font.outline(2, &mut Drawing::default()), Err(FontError::NoSuchGlyph { glyph: 2, glyphs: 2 }));
}

#[test]
fn a_glyph_of_no_contours_that_ends_with_its_box_is_read_as_empty() {
    let header = simple(&[])[..10].to_vec();
    let glyphs = vec![vec![], header, composite(&[by(1, 10, 0), by(3, 0, 0)], &[]), simple(&[SQUARE])];
    for long in [true, false] {
        let face = read(&font(&truetype(&glyphs, long))).expect("read");
        assert_eq!(drawn(&face, 1), "", "a box alone draws nothing");
        assert_eq!(drawn(&face, 2), "M 0 0 L 100 0 L 100 100 L 0 100 Z", "nor as a component");
        let with_count = read(&font(&truetype(&[vec![], simple(&[]), glyphs[2].clone(), glyphs[3].clone()], long)));
        assert_eq!(with_count.expect("read").steps(), face.steps(), "a step, as with its count of instructions");
    }
    // A glyph of a contour cut at its box has no end to its contour, and is refused.
    let cut = simple(&[SQUARE])[..10].to_vec();
    let error = refused(&font(&truetype(&[vec![], cut, glyphs[2].clone(), glyphs[3].clone()], true)));
    assert_eq!(error, FontError::Truncated { place: Where::Table(Tag(*b"glyf")), what: "a glyph's ends of contours" });
}

#[test]
fn components_are_placed_by_offset_scale_matrix_and_matching_points_and_nest() {
    let glyphs = vec![
        vec![],
        simple(&[SQUARE]),
        composite(&[by(1, 10, 20)], &[]),
        composite(&[Component(1, Place::By(300, -40), Scale::One(0x2000), 0)], &[]),
        composite(&[Component(1, Place::By(10, 10), Scale::Two(0x4000, -0x4000), 0x0800)], &[]),
        composite(&[Component(1, Place::By(0, 0), Scale::Matrix(0, 0x4000, 0x4000, 0), 0)], &[]),
        composite(&[by(1, 0, 0), Component(1, Place::Matching(2, 0), Scale::None, 0)], &[]),
        composite(&[by(6, 1000, 0)], &[]),
    ];
    let short = read(&font(&truetype(&glyphs, false))).expect("read");
    let expected = [
        "M 10 20 L 110 20 L 110 120 L 10 120 Z",
        "M 300 -40 L 350 -40 L 350 10 L 300 10 Z",
        "M 10 -10 L 110 -10 L 110 -110 L 10 -110 Z",
        "M 0 0 L 0 100 L 100 100 L 100 0 Z",
        "M 0 0 L 100 0 L 100 100 L 0 100 Z M 100 100 L 200 100 L 200 200 L 100 200 Z",
        "M 1000 0 L 1100 0 L 1100 100 L 1000 100 Z M 1100 100 L 1200 100 L 1200 200 L 1100 200 Z",
    ];
    for (glyph, expected) in (2..).zip(expected) {
        assert_eq!(drawn(&short, glyph), expected, "glyph {glyph}");
    }
    let long = read(&font(&truetype(&glyphs, true))).expect("read");
    assert!((0..8).all(|glyph| drawn(&long, glyph) == drawn(&short, glyph)), "long places draw as short ones do");
    assert!(!short.unread().contains(&Unread::Hints) && !short.unread().contains(&Unread::GridRounding));
}

#[test]
fn a_product_and_a_point_halfway_are_each_rounded_once_to_the_nearest_ties_away_from_zero() {
    // A point at (1, -1) unit, scaled by 1/16,384 (4 in 16.16) and then by 1/8: half of 1/65,536, a tie, away from
    // zero. Points 1, 2 and 4 units scaled by 1/16,384 and 1/4 are 1, 2 and 4 in 16.16; halfway from 1 to 2 is a tie.
    let tie = |scale: i16, points: &[(i16, i16, bool)]| {
        let glyphs = vec![
            vec![],
            simple(&[points]),
            composite(&[Component(1, Place::By(0, 0), Scale::One(1), 0)], &[]),
            composite(&[Component(2, Place::By(0, 0), Scale::One(scale), 0)], &[]),
        ];
        drawn(&read(&font(&truetype(&glyphs, true))).expect("read"), 3)
    };
    assert_eq!(tie(0x0800, &[(1, -1, true)]), "M 1/65536 -1/65536 Z");
    assert_eq!(tie(0x0800, &[(-1, 1, true)]), "M -1/65536 1/65536 Z");
    assert_eq!(
        tie(0x1000, &[(1, -1, false), (2, -2, false), (4, 0, true)]),
        "M 4/65536 0 Q 1/65536 -1/65536 2/65536 -2/65536 Q 2/65536 -2/65536 4/65536 0 Z"
    );
}

#[test]
fn rounding_to_the_grid_and_instructions_are_passed_over_and_said() {
    let plain = vec![vec![], simple(&[SQUARE]), composite(&[by(1, 7, 9)], &[])];
    let rounded =
        vec![vec![], simple(&[SQUARE]), composite(&[Component(1, Place::By(7, 9), Scale::None, 0x4)], &[0xB0])];
    let (plain, rounded) =
        (read(&font(&truetype(&plain, true))).expect("read"), read(&font(&truetype(&rounded, true))).expect("read"));
    assert_eq!(drawn(&rounded, 2), drawn(&plain, 2));
    assert!(rounded.unread().contains(&Unread::GridRounding) && rounded.unread().contains(&Unread::Hints));
    assert!(Unread::GridRounding.to_string().ends_with("outlines are drawn unhinted."));
}

#[test]
fn a_glyph_among_its_own_components_is_refused_by_name() {
    let looped = vec![vec![], composite(&[by(2, 0, 0)], &[]), composite(&[by(1, 0, 0)], &[])];
    assert_eq!(refused(&font(&truetype(&looped, true))), FontError::Cycle { place: glyf(1) });
    let itself = vec![vec![], simple(&[SQUARE]), composite(&[by(1, 0, 0), by(2, 5, 5)], &[])];
    assert_eq!(refused(&font(&truetype(&itself, true))), FontError::Cycle { place: glyf(2) });
}

#[test]
fn components_nest_at_most_eight_deep_whichever_way_the_read_comes_to_them() {
    // Glyph k uses glyph k - 1, from the simple glyph 1: glyph 9 nests 8 deep and is read, glyph 10 nests 9.
    let upward = |top: u16| -> Vec<Vec<u8>> {
        (0..=top)
            .map(|k| {
                if k == 0 {
                    vec![]
                } else if k == 1 {
                    simple(&[SQUARE])
                } else {
                    composite(&[by(k - 1, 1, 0)], &[])
                }
            })
            .collect()
    };
    let font9 = read(&font(&truetype(&upward(9), true))).expect("read");
    assert_eq!(drawn(&font9, 9), "M 8 0 L 108 0 L 108 100 L 8 100 Z");
    let depth = |glyph| FontError::Depth { place: glyf(glyph), what: "components", limit: COMPONENT_DEPTH };
    assert_eq!(refused(&font(&truetype(&upward(10), true))), depth(10));
    // Glyph k uses glyph k + 1, to the simple glyph 10: the read comes to the deepest from the top.
    let downward: Vec<Vec<u8>> = (0..=10u16)
        .map(|k| {
            if k == 0 {
                vec![]
            } else if k == 10 {
                simple(&[SQUARE])
            } else {
                composite(&[by(k + 1, 1, 0)], &[])
            }
        })
        .collect();
    assert_eq!(refused(&font(&truetype(&downward, true))), depth(1));
    let nine: Vec<Vec<u8>> = (0..=9u16)
        .map(|k| {
            if k == 0 {
                vec![]
            } else if k == 9 {
                simple(&[SQUARE])
            } else {
                composite(&[by(k + 1, 1, 0)], &[])
            }
        })
        .collect();
    assert!(read(&font(&truetype(&nine, true))).is_ok(), "eight deep from the top is read");
}

#[test]
fn a_chain_of_twenty_thousand_components_is_refused_for_its_depth_where_the_walk_down_passes_eight() {
    // Glyph k uses glyph k + 1: the read comes to it from the top, and stops nine levels down rather than walking it.
    let chain: Vec<Vec<u8>> = (0..20_000u16)
        .map(|k| match k {
            0 => vec![],
            19_999 => simple(&[SQUARE]),
            _ => composite(&[by(k + 1, 0, 0)], &[]),
        })
        .collect();
    let bytes = font(&truetype(&chain, true));
    let error = refused(&bytes);
    assert_eq!(error, FontError::Depth { place: glyf(1), what: "components", limit: COMPONENT_DEPTH });
    let at = |steps: u64| FontLimits { steps_a_byte: 0, steps_floor: steps, steps, ..FontLimits::DEFAULT };
    // The read's steps to the refusal: 37 for the tables before the outlines, 20,001 places in loca, the empty glyph,
    // and two a level, the glyph and its component, for the eight levels above the ninth.
    assert_eq!(read_with(&bytes, &at(37 + 20_001 + 1 + 2 * 8)).unwrap_err(), error);
}

/// Eight levels each using the one below three times, over a simple glyph of `points`: a glyph of a few hundred bytes
/// whose drawing takes 59,047 steps with 5 points and 65,608 with 6.
fn tripled(points: usize) -> Vec<Vec<u8>> {
    let base: Vec<(i16, i16, bool)> = (0..points as i16).map(|i| (i, 0, true)).collect();
    let mut glyphs = vec![vec![], simple(&[&base])];
    for level in 1..=8u16 {
        glyphs.push(composite(&[by(level, 0, 0), by(level, 1, 0), by(level, 2, 0)], &[]));
    }
    glyphs
}

#[test]
fn a_glyph_whose_components_take_past_its_steps_is_refused_for_its_steps_not_its_depth() {
    let inside = read(&font(&truetype(&tripled(5), true))).expect("read");
    let mut pen = Drawing::default();
    inside.outline(9, &mut pen).expect("drawn");
    assert_eq!(pen.0.iter().filter(|it| it.starts_with('M')).count(), 3usize.pow(8));
    assert_eq!(refused(&font(&truetype(&tripled(6), true))), FontError::Work { place: glyf(9), limit: 1 << 16 });
}

#[test]
fn a_glyphs_steps_and_the_reads_are_refused_apart_at_one_limit() {
    // A simple glyph of 1,000 points used four times: its read is a thousand steps, its drawing four thousand.
    let line: Vec<(i16, i16, bool)> = (0..1000).map(|i| (i, i % 7, true)).collect();
    let used = vec![vec![], simple(&[&line]), composite(&[by(1, 0, 0), by(1, 0, 9), by(1, 0, 18), by(1, 0, 27)], &[])];
    let bytes = font(&truetype(&used, true));
    let whole = 4 * (1 + 1 + 1 + 1000) + 1;
    let at = |steps: u64| FontLimits {
        steps_a_byte: 0,
        steps_floor: steps,
        steps,
        glyph_steps: steps,
        ..FontLimits::DEFAULT
    };
    assert!(read_with(&bytes, &at(whole)).is_ok());
    assert_eq!(read_with(&bytes, &at(whole - 1)).unwrap_err(), FontError::Work { place: glyf(2), limit: whole - 1 });
    // Glyphs of a hundred points each: none takes many steps, together they take more than the read is allowed.
    let short: Vec<(i16, i16, bool)> = (0..100).map(|i| (i, 0, true)).collect();
    let many: Vec<Vec<u8>> = std::iter::once(vec![]).chain((0..40).map(|_| simple(&[&short]))).collect();
    let bytes = font(&truetype(&many, true));
    let steps = read(&bytes).expect("read").steps();
    assert_eq!(
        read_with(&bytes, &at(steps - 1)).unwrap_err(),
        FontError::Work { place: Where::Table(Tag(*b"glyf")), limit: steps - 1 }
    );
}

#[test]
fn a_point_to_match_is_held_to_the_points_before_it_and_the_components_own() {
    let matched = |parent: u16, own: u16| {
        let glyphs = vec![
            vec![],
            simple(&[SQUARE]),
            composite(&[by(1, 0, 0), Component(1, Place::Matching(parent, own), Scale::None, 0)], &[]),
        ];
        read(&font(&truetype(&glyphs, true)))
    };
    assert!(matched(3, 3).is_ok());
    let error = matched(4, 0).unwrap_err();
    assert!(
        matches!(error, FontError::Invalid { place, what, value: 4 } if place == glyf(2) && what.contains("glyph so far")),
        "{error:?}"
    );
    let error = matched(0, 4).unwrap_err();
    assert!(
        matches!(error, FontError::Invalid { place, what, value: 4 } if place == glyf(2) && what.contains("component matched")),
        "{error:?}"
    );
    let words = vec![
        vec![],
        simple(&[SQUARE]),
        composite(&[by(1, 0, 0), Component(1, Place::Matching(300, 0), Scale::None, 0)], &[]),
    ];
    assert!(
        matches!(refused(&font(&truetype(&words, true))), FontError::Invalid { value: 300, .. }),
        "a point given in a word"
    );
}

/// A simple glyph of one contour whose last point is `last` units across: words of 32,767 to it.
fn far(last: i64) -> Vec<u8> {
    let mut steps = vec![32_767i64; (last / 32_767) as usize];
    steps.push(last % 32_767);
    let mut out = Vec::new();
    u16s(&mut out, &[1, 0, 0, 0, 0, steps.len() as u16 - 1, 0]);
    out.extend(std::iter::repeat_n(0x21u8, steps.len()));
    for step in steps {
        out.extend_from_slice(&(step as i16).to_be_bytes());
    }
    out
}

#[test]
fn every_point_and_every_component_is_held_to_two_to_the_24_units_the_matched_with_the_glyphs_and_its_own() {
    let most = MOST_UNITS;
    assert!(read(&font(&truetype(&[vec![], far(most)], true))).is_ok());
    let error = refused(&font(&truetype(&[vec![], far(most + 1)], true)));
    assert!(
        matches!(error, FontError::Invalid { place, value, .. } if place == glyf(1) && value == most as u64 + 1),
        "{error:?}"
    );
    // A point at 2^23 scaled by just under 2 reads; turned by a matrix whose row sums to just under 4, it does not.
    let half = far(most / 2);
    let scaled = |scale: Scale| {
        read(&font(&truetype(
            &[vec![], half.clone(), composite(&[Component(1, Place::By(0, 0), scale, 0)], &[])],
            true,
        )))
    };
    assert!(scaled(Scale::One(0x7FFF)).is_ok());
    let error = scaled(Scale::Matrix(0x7FFF, 0, 0x7FFF, 0)).unwrap_err();
    assert!(
        matches!(error, FontError::Invalid { place, what, .. } if place == glyf(2) && what.contains("reach")),
        "{error:?}"
    );
    // Matched to a glyph that reaches 2^23 already, a component that reaches 2^23 may reach three times as far.
    let placed = |place: Place| {
        read(&font(&truetype(
            &[vec![], half.clone(), composite(&[by(1, 0, 0), Component(1, place, Scale::None, 0)], &[])],
            true,
        )))
    };
    assert!(placed(Place::By(0, 0)).is_ok());
    assert!(matches!(placed(Place::Matching(0, 0)).unwrap_err(), FontError::Invalid { place, .. } if place == glyf(2)));
}

/// `glyphs` with the bytes of glyph 1 changed by `change`.
fn changed(change: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    let mut glyph = simple(&[SQUARE, &[(0, 0, true), (5, 5, true), (9, 0, true)]]);
    change(&mut glyph);
    font(&truetype(&[vec![], glyph], true))
}

#[test]
fn a_simple_glyphs_contours_and_flags_are_held_to_its_points() {
    // The ends of the contours are 3 and 6: equal ends are refused, as is a flag repeated past the last point.
    let error = refused(&changed(|glyph| glyph[12..14].copy_from_slice(&3u16.to_be_bytes())));
    assert!(matches!(error, FontError::Invalid { place, value: 3, .. } if place == glyf(1)), "{error:?}");
    let repeated = |count: u8| {
        changed(move |glyph| {
            let flags = 16;
            glyph[flags] |= 0x08;
            glyph.insert(flags + 1, count);
        })
    };
    // Seven points: the first flag repeated five more times leaves one, so its coordinates are read otherwise but the
    // flags stay within the points; seven more is past them.
    assert!(!matches!(
        read(&repeated(6)),
        Err(FontError::Invalid { what: "a count of repeated flags, past the glyph's last point", .. })
    ));
    let error = refused(&repeated(7));
    assert!(
        matches!(
            error,
            FontError::Invalid { what: "a count of repeated flags, past the glyph's last point", value: 7, .. }
        ),
        "{error:?}"
    );
}

#[test]
fn loca_is_held_to_the_glyph_count_rising_places_and_glyf() {
    let tables = truetype(&[vec![], simple(&[SQUARE]), simple(&[SQUARE])], true);
    let set = |change: &dyn Fn(&mut Vec<u8>)| -> Vec<Table> {
        let mut tables = tables.clone();
        change(&mut tables.iter_mut().find(|it| &it.0 == b"loca").expect("there").1);
        tables
    };
    let loca = Where::Table(Tag(*b"loca"));
    for change in
        [&(|loca: &mut Vec<u8>| loca.extend_from_slice(&[0; 4])) as &dyn Fn(&mut Vec<u8>), &|loca: &mut Vec<u8>| {
            loca.truncate(12)
        }]
    {
        let error = refused(&font(&set(change)));
        assert!(
            matches!(error, FontError::Invalid { place, what: "the count of glyphs its places give", .. } if place == loca),
            "{error:?}"
        );
    }
    // Glyph 1's place moved past glyph 2's, still within glyf.
    let error = refused(&font(&set(&|loca: &mut Vec<u8>| {
        let third = u32::from_be_bytes(loca[8..12].try_into().expect("four")) + 2;
        loca[4..8].copy_from_slice(&third.to_be_bytes());
    })));
    assert!(matches!(error, FontError::Invalid { place, .. } if place == loca), "{error:?}");
    let error = refused(&font(&set(&|loca: &mut Vec<u8>| {
        let end = u32::from_be_bytes(loca[12..16].try_into().expect("four")) + 1;
        loca[12..16].copy_from_slice(&end.to_be_bytes())
    })));
    assert!(matches!(error, FontError::Truncated { place, .. } if place == Where::Table(Tag(*b"glyf"))), "{error:?}");
}

#[test]
fn a_components_glyph_flags_and_forms_are_held_to_the_format() {
    let with = |component: Component| font(&truetype(&[vec![], simple(&[SQUARE]), composite(&[component], &[])], true));
    let error = refused(&with(by(3, 0, 0)));
    assert!(matches!(error, FontError::Invalid { place, value: 3, .. } if place == glyf(2)), "{error:?}");
    assert!(read(&with(by(1, 0, 0))).is_ok());
    for flags in [0x0800 | 0x1000, 0x0040] {
        let error = refused(&with(Component(1, Place::By(0, 0), Scale::One(0x4000), flags)));
        assert!(
            matches!(error, FontError::Invalid { place, what, .. } if place == glyf(2) && what.starts_with("a component's flags")),
            "{error:?}"
        );
    }
}
