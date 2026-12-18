//! What a read keeps, pinned to the byte: every block with core's `BLOCK` beside its bytes, the font's own place, its
//! records, its names (an empty one too) and what it did not read, and what it keeps only while it reads.

use std::sync::Arc;

use rocketfactory_core::BLOCK;
use rocketfactory_font::{Font, FontError, FontLimits, Source, TableRecord, Unread};

use super::write::{self, Table, font, plain, with};
use super::{read, read_with};

fn block(bytes: usize) -> u64 {
    (bytes + BLOCK) as u64
}

fn names(lengths: &[usize]) -> u64 {
    lengths.iter().map(|len| block(*len)).sum()
}

#[test]
fn a_face_is_charged_its_own_place_its_records_its_names_and_what_it_did_not_read() {
    let font = read(&font(&plain())).expect("read");
    let before =
        block(size_of::<Font>()) + block(8 * size_of::<TableRecord>()) + names(&[5, 7]) + block(size_of::<[u32; 8]>());
    let kept = before + block(size_of::<Unread>());
    assert_eq!((font.kept(), font.peak()), (kept, before + block(8 * FOUND)));
}

/// What the read remembers of each TrueType glyph while it reads, and lets go before it returns: its state, depth,
/// points, steps and reach.
const FOUND: usize = 32;

#[test]
fn an_empty_name_is_charged_a_block_as_any_name_is() {
    let roman = write::name(&[(1, 0, 0, 1, b"Caf\x8e \xb4 \xdb \xf0".to_vec()), (1, 0, 0, 2, Vec::new())]);
    let font = read(&font(&with(plain(), roman))).expect("read");
    let family = font.names().family().expect("named").len();
    assert_eq!(family, 16, "Caf, two bytes, a space, two, a space, three, a space and three");
    let kept = block(size_of::<Font>())
        + block(8 * size_of::<TableRecord>())
        + names(&[family, 0])
        + block(size_of::<[u32; 8]>())
        + block(size_of::<Unread>());
    assert_eq!(font.kept(), kept);
}

#[test]
fn the_tables_of_variation_sequences_are_charged_while_they_are_checked_and_let_go() {
    let font = read(&write::latin()).expect("read");
    let before = block(size_of::<Font>()) + block(14 * size_of::<TableRecord>()) + names(&[8, 4, 10, 5]);
    let checking = block(4 * size_of::<(bool, u32)>());
    let kept = before + block(7 * size_of::<Unread>()) + block(size_of::<[u32; 8]>());
    assert_eq!(font.kept(), kept);
    assert_eq!(font.peak(), kept.max(before + checking).max(before + block(size_of::<[u32; 8]>()) + block(8 * FOUND)));
}

#[test]
fn a_cff_face_is_charged_its_subroutines_places_for_each_font_dict_and_its_glyphs_names_where_it_has_a_seac() {
    use super::glyphs::{Cff, Cid, Names, Select, charstring, opentype};
    let glyphs =
        || ["endchar", "0 0 rmoveto 9 0 rlineto endchar", "0 0 rmoveto 0 9 rlineto endchar", "0 0 65 66 endchar"];
    let with = |fonts: usize, seac: bool| {
        let count = if seac { 4 } else { 3 };
        let mut font = Cff::named(glyphs()[..count].iter().map(|it| charstring(it)).collect());
        font.names = Names::Each([34, 35, 36][..count - 1].to_vec());
        if fonts > 0 {
            font.cid = Some(Cid { select: Select::Each(vec![0; count]), fonts: vec![(None, vec![]); fonts] });
        }
        read(&opentype(&font, 1000)).expect("read")
    };
    let (one, two) = (with(1, false), with(2, false));
    let place = two.kept() - one.kept();
    assert!(place > 0);
    let before = block(size_of::<Font>()) + block(8 * size_of::<TableRecord>()) + names(&[5, 7]);
    let unread = block(size_of::<Unread>());
    assert_eq!(
        one.kept(),
        before + block(3 * size_of::<u32>()) + place + BLOCK as u64 + unread,
        "and what is not read: the checksums"
    );
    assert_eq!(with(0, false).kept(), one.kept(), "a name-keyed font keeps one place of subroutines, as one Font DICT");
    let seac = with(0, true);
    assert_eq!(seac.kept(), before + block(4 * size_of::<u32>()) + place + BLOCK as u64 + block(4 * 4) + unread);
    assert_eq!((one.peak(), seac.peak()), (one.kept(), seac.kept()));
}

#[test]
fn what_is_kept_is_held_to_its_limit_to_the_byte() {
    for bytes in [font(&plain()), write::latin()] {
        let peak = read(&bytes).expect("read").peak();
        assert!(read_with(&bytes, &FontLimits { kept: peak, ..FontLimits::DEFAULT }).is_ok());
        let error = read_with(&bytes, &FontLimits { kept: peak - 1, ..FontLimits::DEFAULT }).unwrap_err();
        assert_eq!(error, FontError::Kept { asked: Some(peak), limit: peak - 1 });
    }
}

#[test]
fn a_source_is_charged_itself_and_the_places_of_its_faces() {
    let limits = FontLimits::DEFAULT;
    let single = Source::new(Arc::from(font(&plain())), &limits).expect("read");
    assert_eq!(single.kept(), block(size_of::<Source>()) + block(4));
    let pair = write::pair();
    let source = Source::new(Arc::from(pair.as_slice()), &limits).expect("read");
    let kept = block(size_of::<Source>()) + block(8);
    assert_eq!(source.kept(), kept);
    let error = Source::new(Arc::from(pair.as_slice()), &FontLimits { kept: kept - 1, ..limits }).unwrap_err();
    assert_eq!(error, FontError::Kept { asked: Some(kept), limit: kept - 1 });
}

#[test]
fn the_files_bytes_and_what_is_kept_are_refused_apart_at_one_limit() {
    // Names in Macintosh Roman kept as UTF-8 keep three bytes for each the file holds; one long table holds more than
    // is kept.
    let records: Vec<write::Name> = [1, 2, 4, 6, 16, 17].map(|id| (1, 0, 0, id, vec![0xDB; 2_000])).to_vec();
    let keeps_more = font(&with(plain(), write::name(&records)));
    let holds_more = font(&with(plain(), Table(*b"zzzz", vec![0; 40_000])));
    let (kept, len) = (read(&keeps_more).expect("read").peak(), keeps_more.len() as u64);
    let limit = (kept + len) / 2;
    assert!(len < limit && limit < kept, "{len} {limit} {kept}");
    let limits = FontLimits { bytes: limit, kept: limit, ..FontLimits::DEFAULT };
    assert!(matches!(read_with(&keeps_more, &limits), Err(FontError::Kept { limit: at, .. }) if at == limit));
    assert!(read(&holds_more).expect("read").peak() < limit);
    let error = read_with(&holds_more, &limits).unwrap_err();
    assert_eq!(error, FontError::PastLimit { what: "bytes", asked: Some(holds_more.len() as u64), limit });
}
