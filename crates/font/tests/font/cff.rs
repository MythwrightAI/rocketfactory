//! CFF outlines: every operator a charstring may draw with, subroutines and their depth, `seac`, the `charset`, CID fonts
//! and their Font DICTs, `FontMatrix` held to 1 over the units per em to one part in 1,000 on each axis, and a real
//! number's bytes counted each time a DICT is walked; each rule broken on purpose, one at a time.

use rocketfactory_font::{Font, FontError, FontLimits, MOST_UNITS, SUBROUTINE_DEPTH, Tag, Unread, Where};

use super::glyphs::{Cff, Cid, Drawing, Names, Select, charstring, counted, opentype, whole};
use super::{read, read_with, refused};

fn cff(glyph: u16) -> Where {
    Where::Glyph(Tag(*b"CFF "), glyph)
}

const TABLE: Where = Where::Table(Tag(*b"CFF "));

fn drawn(font: &Font, glyph: u16) -> String {
    let mut pen = Drawing::default();
    font.outline(glyph, &mut pen).expect("drawn");
    pen.text()
}

/// A name-keyed font of `glyphs`, each written as words, after a `.notdef` that draws nothing.
fn named(glyphs: &[&str]) -> Cff {
    Cff::named(std::iter::once("endchar").chain(glyphs.iter().copied()).map(charstring).collect())
}

fn invalid_at(bytes: &[u8], place: Where, what: &str) {
    let error = refused(bytes);
    assert!(
        matches!(error, FontError::Invalid { place: at, what: said, .. } if at == place && said.contains(what)),
        "{error:?}"
    );
}

pub(crate) const EVERY: &str = "20 0 10 20 10 hstemhm 30 10 hintmask 0xC0 100 100 rmoveto 50 hlineto 50 vlineto -50 50 rlineto \
    0 10 10 10 10 0 rrcurveto 5 10 10 5 10 hhcurveto 5 10 10 5 10 vvcurveto 10 10 10 10 hvcurveto \
    10 10 10 10 3 vhcurveto 10 0 10 0 10 0 5 5 rcurveline 5 5 10 0 10 0 10 0 rlinecurve \
    10 0 10 0 10 0 10 0 10 0 10 0 50 flex 10 10 5 10 10 10 10 hflex 10 2 10 3 10 10 10 -1 10 hflex1 \
    10 1 10 1 10 1 10 1 10 1 7 flex1 cntrmask 0x00 dotsection endchar";

#[test]
fn a_charstring_draws_with_every_operator_its_width_and_hints_passed_over() {
    let font = read(&opentype(&named(&[EVERY, "0 0 rmoveto 0.5 1 rlineto 0 0 rmoveto endchar"]), 1000)).expect("read");
    assert_eq!(
        drawn(&font, 1),
        "M 100 100 L 150 100 L 150 150 L 100 200 C 100 210 110 220 120 220 C 130 225 140 230 150 230 \
         C 155 240 165 245 165 255 C 175 255 185 265 185 275 C 185 285 195 295 205 298 \
         C 215 298 225 298 235 298 L 240 303 L 245 308 C 255 308 265 308 275 308 \
         C 285 308 295 308 305 308 C 315 308 325 308 335 308 C 345 308 355 313 365 313 C 375 313 385 308 395 308 \
         C 405 310 415 313 425 313 C 435 313 445 312 455 308 C 465 309 475 310 485 311 C 495 312 505 313 512 308 Z"
    );
    assert_eq!(drawn(&font, 2), "M 0 0 L 32768/65536 1 Z", "a move with nothing drawn after it draws nothing");
    assert!(font.unread().contains(&Unread::Hints));
}

#[test]
fn a_glyphs_steps_are_its_numbers_and_operators_and_held_to_its_limit() {
    let bytes = opentype(&named(&["0 0 rmoveto 50 0 rlineto endchar"]), 1000);
    let at = |glyph_steps| FontLimits { glyph_steps, ..FontLimits::DEFAULT };
    assert!(read_with(&bytes, &at(7)).is_ok());
    assert_eq!(read_with(&bytes, &at(6)).unwrap_err(), FontError::Work { place: cff(1), limit: 6 });
    let shorter = read(&opentype(&named(&["0 0 rmoveto 50 hlineto endchar"]), 1000)).expect("read").steps();
    assert_eq!(read(&bytes).expect("read").steps() - shorter, 1, "a number more is a step more of the read");
}

#[test]
fn subroutines_are_called_by_their_biased_numbers_at_most_ten_deep() {
    let mut font = named(&["0 0 rmoveto -107 callsubr -107 callgsubr endchar"]);
    font.local = vec![charstring("50 0 rlineto return")];
    font.global = vec![charstring("0 50 rlineto return")];
    assert_eq!(drawn(&read(&opentype(&font, 1000)).expect("read"), 1), "M 0 0 L 50 0 L 50 50 Z");
    let mut font = named(&["0 0 rmoveto -107 callsubr"]);
    font.local = vec![charstring("50 0 rlineto endchar")];
    assert_eq!(drawn(&read(&opentype(&font, 1000)).expect("read"), 1), "M 0 0 L 50 0 Z", "endchar ends the glyph");
    let chained = |levels: i32| {
        let mut font = named(&["0 0 rmoveto -107 callgsubr endchar"]);
        font.global = (0..levels)
            .map(|i| {
                charstring(&if i + 1 < levels {
                    format!("{} callgsubr return", i + 1 - 107)
                } else {
                    "10 0 rlineto return".to_owned()
                })
            })
            .collect();
        opentype(&font, 1000)
    };
    assert!(read(&chained(10)).is_ok());
    assert_eq!(refused(&chained(11)), FontError::Depth { place: cff(1), what: "subroutines", limit: SUBROUTINE_DEPTH });
    for number in ["-108", "-106", "0.5"] {
        let mut font = named(&[&format!("0 0 rmoveto {number} callsubr endchar")]);
        font.local = vec![charstring("return")];
        invalid_at(&opentype(&font, 1000), cff(1), "a subroutine's number");
    }
}

#[test]
fn a_charstring_is_held_to_its_operands_its_moves_its_end_and_the_operators_cff_has() {
    let one = |words: &str| opentype(&named(&[words]), 1000);
    let pairs = "1 0 ".repeat(24);
    assert!(read(&one(&format!("0 0 rmoveto {pairs} rlineto endchar"))).is_ok(), "48 operands");
    invalid_at(&one(&format!("0 0 rmoveto {pairs} 1 rlineto endchar")), cff(1), "count of operands");
    invalid_at(&one("0 0 rmoveto 1 2 3 hstem endchar"), cff(1), "not in pairs");
    invalid_at(&one("0 0 rmoveto 1 2 3 rlineto endchar"), cff(1), "its operator does not take");
    invalid_at(&one("10 0 rlineto endchar"), cff(1), "before any move");
    invalid_at(&one("return"), cff(1), "outside any subroutine");
    invalid_at(&one("0 0 rmoveto 1 2 blend endchar"), cff(1), "CFF does not have");
    let error = refused(&one("0 0 rmoveto 1 2 add endchar"));
    assert!(matches!(error, FontError::NotYet { place, value: 1210, .. } if place == cff(1)), "{error:?}");
    let error = refused(&one("0 0 rmoveto"));
    assert!(
        matches!(error, FontError::Truncated { place, what: "a charstring, with no endchar" } if place == cff(1)),
        "{error:?}"
    );
}

#[test]
fn every_point_is_held_to_two_to_the_24_units() {
    let far = |last: i64| {
        let mut words = vec!["0 0 rmoveto".to_owned()];
        let mut steps = vec![32_767i64; (last / 32_767) as usize];
        steps.push(last % 32_767);
        for chunk in steps.chunks(24) {
            words.push(chunk.iter().map(|it| format!("{it} 0")).collect::<Vec<_>>().join(" ") + " rlineto");
        }
        words.push("endchar".to_owned());
        opentype(&named(&[&words.join(" ")]), 1000)
    };
    assert!(read(&far(MOST_UNITS)).is_ok());
    let error = refused(&far(MOST_UNITS + 1));
    assert!(
        matches!(error, FontError::Invalid { place, value, .. } if place == cff(1) && value == MOST_UNITS as u64 + 1),
        "{error:?}"
    );
}

/// `A`, `acute`, a glyph made of them by `seac`, and `C`, made of `A` and `acute` too, by string id.
fn accented(third: &str, fourth: &str) -> Cff {
    let mut font =
        named(&["0 0 rmoveto 100 0 rlineto 0 100 rlineto endchar", "0 0 rmoveto 10 10 rlineto endchar", third, fourth]);
    font.names = Names::Each(vec![34, 125, 1, 36]);
    font
}

#[test]
fn a_seac_takes_the_lowest_glyph_where_the_charset_gives_its_name_to_several() {
    let mut font = named(&[
        "0 0 rmoveto 100 0 rlineto 0 100 rlineto endchar",
        "0 0 rmoveto 10 10 rlineto endchar",
        "0 0 rmoveto 7 0 rlineto endchar",
        "0 0 rmoveto 8 0 rlineto endchar",
        "300 400 65 194 endchar",
        "0 0 rmoveto 0 9 rlineto endchar",
    ]);
    // Glyphs 1, 3 and 4 are each named `A` (34), and glyphs 2 and 6 `acute` (125).
    font.names = Names::Each(vec![34, 125, 34, 34, 1, 125]);
    let font = read(&opentype(&font, 1000)).expect("read");
    assert_eq!(drawn(&font, 5), "M 0 0 L 100 0 L 100 100 Z M 300 400 L 310 410 Z", "glyphs 1 and 2");
}

#[test]
fn a_seac_draws_its_two_glyphs_found_by_the_standard_encoding_and_the_charset() {
    let font = read(&opentype(&accented("300 400 65 194 endchar", "500 300 400 65 194 endchar"), 1000)).expect("read");
    let both = "M 0 0 L 100 0 L 100 100 Z M 300 400 L 310 410 Z";
    assert_eq!((drawn(&font, 3).as_str(), drawn(&font, 4).as_str()), (both, both), "a width before it too");
    invalid_at(&opentype(&accented("0 0 0 194 endchar", "endchar"), 1000), cff(3), "names no glyph");
    invalid_at(&opentype(&accented("0 0 66 194 endchar", "endchar"), 1000), cff(3), "does not name");
    invalid_at(&opentype(&accented("0 0 67 194 endchar", "0 0 65 194 endchar"), 1000), cff(4), "a seac within");
    invalid_at(&opentype(&accented("0 0 65 256 endchar", "endchar"), 1000), cff(3), "a whole number from 0 to 255");
}

#[test]
fn the_charset_names_exactly_the_glyphs_and_only_strings_the_font_has() {
    let glyphs = ["endchar"; 4];
    let with = |names: Names, strings: u16| {
        let mut font = named(&glyphs);
        font.names = names;
        font.strings = strings;
        opentype(&font, 1000)
    };
    assert!(read(&with(Names::Ranges(vec![(1, 3)]), 0)).is_ok());
    assert!(read(&with(Names::Wide(vec![(1, 2), (40, 0)]), 0)).is_ok());
    assert!(read(&with(Names::Predefined(0), 0)).is_ok());
    invalid_at(&with(Names::Ranges(vec![(1, 4)]), 0), TABLE, "the count of glyphs its charset gives");
    assert!(read(&with(Names::Each(vec![1, 2, 390, 3]), 0)).is_ok());
    invalid_at(&with(Names::Each(vec![1, 2, 391, 3]), 0), TABLE, "past those the font has");
    assert!(read(&with(Names::Each(vec![1, 2, 391, 3]), 1)).is_ok());
    let error = refused(&with(Names::Predefined(1), 0));
    assert!(matches!(error, FontError::NotYet { place, value: 1, .. } if place == TABLE), "{error:?}");
    let font = named(&glyphs);
    for count in [4, 6] {
        invalid_at(&counted(&font, 1000, count), TABLE, "the count of glyphs its charstrings give");
    }
}

#[test]
fn font_matrix_is_one_over_the_units_per_em_to_one_part_in_1000_on_each_axis_the_default_only_at_1000() {
    let with = |matrix: Option<[&'static str; 6]>, units: u16| {
        let mut font = named(&["0 0 rmoveto 1 0 rlineto endchar"]);
        font.matrix = matrix;
        opentype(&font, units)
    };
    let scale = |a: &'static str| Some([a, "0", "0", a, "0", "0"]);
    // 1 over 1,000 to one part in 1,000 either side is 0.000999 to 0.001001, exactly.
    for (matrix, units) in [
        (None, 1000),
        (scale("0.000488"), 2048),
        (scale("0.000488281"), 2048),
        (scale("0.00048828125"), 2048),
        (scale("4.88281E-4"), 2048),
        (scale(".001"), 1000),
        (scale("0.001001"), 1000),
        (scale("0.000999"), 1000),
        (scale("0.0000610352"), 16384),
    ] {
        assert!(read(&with(matrix, units)).is_ok(), "{matrix:?} {units}");
    }
    for (matrix, units) in [
        (None, 2048),
        (None, 1024),
        (scale("0.001"), 1024),
        (scale("0.001"), 2000),
        (scale("0.001"), 2048),
        (scale("0.0005"), 2048),
        (scale("0.0010011"), 1000),
        (scale("0.0009989"), 1000),
        (Some(["0.001", "0", "0", "0.002", "0", "0"]), 1000),
        (Some(["0.002", "0", "0", "0.001", "0", "0"]), 1000),
        (scale("-0.001"), 1000),
        (Some(["0.001", "0.0001", "0", "0.001", "0", "0"]), 1000),
        (Some(["0.001", "0", "0", "0.001", "1", "0"]), 1000),
        // Twenty digits, one more than are kept: it would compare as 1/2,048 were it not refused as inexact first.
        (scale("48828125000000000001E-22"), 2048),
        // Exact, and below the exponent's floor, so ten to it is never worked out.
        (scale("1E-40"), 1000),
    ] {
        let error = refused(&with(matrix, units));
        assert!(matches!(error, FontError::NotYet { place, .. } if place == TABLE), "{matrix:?} {units}: {error:?}");
    }
}

/// A CID font: glyphs 1 and 2 call local subroutine 0, which each Font DICT has its own of.
fn cid(select: Select, top: Option<[&'static str; 6]>, fonts: [Option<[&'static str; 6]>; 2]) -> Vec<u8> {
    cid_at(select, top, fonts, 1000)
}

/// The same, at `units` per em.
fn cid_at(
    select: Select,
    top: Option<[&'static str; 6]>,
    fonts: [Option<[&'static str; 6]>; 2],
    units: u16,
) -> Vec<u8> {
    let mut font = named(&["0 0 rmoveto -107 callsubr endchar", "0 0 rmoveto -107 callsubr endchar"]);
    font.names = Names::Each(vec![1, 2]);
    font.matrix = top;
    font.cid = Some(Cid {
        select,
        fonts: vec![
            (fonts[0], vec![charstring("10 0 rlineto return")]),
            (fonts[1], vec![charstring("0 10 rlineto return")]),
        ],
    });
    opentype(&font, units)
}

#[test]
fn a_cid_fonts_glyphs_use_their_own_font_dicts_subroutines_by_either_fdselect() {
    let thousandth = Some(["0.001", "0", "0", "0.001", "0", "0"]);
    for select in [Select::Each(vec![0, 0, 1]), Select::Ranges(vec![(0, 0), (2, 1)], 3)] {
        let font = read(&cid(select, None, [thousandth, None])).expect("read");
        assert_eq!((drawn(&font, 1).as_str(), drawn(&font, 2).as_str()), ("M 0 0 L 10 0 Z", "M 0 0 L 0 10 Z"));
    }
    let unit = Some(["1", "0", "0", "1", "0", "0"]);
    assert!(read(&cid(Select::Each(vec![0, 0, 1]), unit, [thousandth, thousandth])).is_ok());
    let error = refused(&cid(Select::Each(vec![0, 0, 1]), thousandth, [thousandth, None]));
    assert!(matches!(error, FontError::NotYet { place, .. } if place == TABLE), "both matrices, multiplied: {error:?}");
    // The product held to one part in 1,000, not each matrix to its own digits: 0.000488281 times 1.0 is 1/2,048.
    let (top, unit) =
        (Some(["0.000488281", "0", "0", "0.000488281", "0", "0"]), Some(["1.0", "0", "0", "1.0", "0", "0"]));
    assert!(read(&cid_at(Select::Each(vec![0, 0, 1]), top, [unit, unit], 2048)).is_ok());
    invalid_at(&cid(Select::Each(vec![0, 0, 2]), None, [None, None]), TABLE, "Font DICT, past");
    invalid_at(&cid(Select::Ranges(vec![(0, 0), (2, 1)], 4), None, [None, None]), TABLE, "its FDSelect gives");
    invalid_at(&cid(Select::Ranges(vec![(1, 0), (2, 1)], 3), None, [None, None]), TABLE, "not 0 first");
    let mut font = accented("300 400 65 194 endchar", "endchar");
    font.cid = Some(Cid { select: Select::Each(vec![0; 5]), fonts: vec![(None, vec![])] });
    invalid_at(&opentype(&font, 1000), cff(3), "a CID font may not have");
}

/// A CID font of `fonts` Font DICTs, every one naming one Private DICT, which gives its `nominalWidthX` as a real of
/// `zeros` bytes of zeros and its end, or as a whole number where `zeros` is `None`.
fn sharing(fonts: usize, zeros: Option<usize>) -> Vec<u8> {
    let mut font = named(&["0 0 rmoveto 10 0 rlineto endchar"]);
    font.names = Names::Each(vec![1]);
    font.cid = Some(Cid { select: Select::Each(vec![0, 0]), fonts: vec![(None, vec![]); fonts] });
    font.shared = true;
    font.private = match zeros {
        Some(zeros) => [vec![30], vec![0; zeros], vec![0x0F, 21]].concat(),
        None => [whole(0), vec![21]].concat(),
    };
    opentype(&font, 1000)
}

#[test]
fn a_reals_bytes_are_each_a_step_each_time_a_font_dict_names_its_private_dict() {
    for fonts in [1, 2, 256] {
        let steps = |zeros| read(&sharing(fonts, zeros)).expect("read").steps();
        let fonts = fonts as u64;
        // A whole number is one step; the real is its first byte's step and a step for each of the 17 bytes after it.
        assert_eq!(steps(Some(16)) - steps(None), fonts * 17, "{fonts} Font DICTs");
        assert_eq!(steps(Some(16 + 1000)) - steps(Some(16)), fonts * 1000, "{fonts} Font DICTs");
    }
}

#[test]
fn a_private_dict_many_font_dicts_name_is_refused_at_the_cff_tables_work_limit() {
    // One Font DICT reads a real of 64 KiB; 256 naming it would walk it 256 times, more than three times the budget of
    // its file, which is 64 steps a byte.
    assert!(read(&sharing(1, Some(1 << 16))).is_ok());
    let bytes = sharing(256, Some(1 << 16));
    let limit = FontLimits::DEFAULT.budget(bytes.len() as u64);
    assert!(256 << 16 > 3 * limit && limit > 1 << 20, "the budget, {limit}, is the file's and not its floor");
    assert_eq!(refused(&bytes), FontError::Work { place: TABLE, limit });
    // And at the step: the read of 256 sharing a real of 1,000 bytes, held to its own steps and to one fewer.
    let bytes = sharing(256, Some(1000));
    let most = read(&bytes).expect("read").steps();
    let held = |steps: u64| FontLimits { steps_a_byte: 0, steps_floor: steps, steps, ..FontLimits::DEFAULT };
    assert!(read_with(&bytes, &held(most)).is_ok());
    assert_eq!(read_with(&bytes, &held(most - 1)).unwrap_err(), FontError::Work { place: TABLE, limit: most - 1 });
}

#[test]
fn cff_private_dict_keeps_its_48_operand_limit() {
    let mut font = named(&["endchar"]);
    font.private = vec![139; 48];
    font.private.push(6);
    read(&opentype(&font, 1000)).expect("48 operands");
    font.private.insert(0, 139);
    assert_eq!(
        refused(&opentype(&font, 1000)),
        FontError::Invalid { place: TABLE, what: "a DICT's count of operands to one operator", value: 49 }
    );
}
