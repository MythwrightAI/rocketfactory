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
    let kept = block(size_of::<Font>())
        + block(8 * size_of::<TableRecord>())
        + names(&[5, 7])
        + block(3 * size_of::<Unread>());
    assert_eq!((font.kept(), font.peak()), (kept, kept));
}

#[test]
fn an_empty_name_is_charged_a_block_as_any_name_is() {
    let roman = write::name(&[(1, 0, 0, 1, b"Caf\x8e \xb4 \xdb \xf0".to_vec()), (1, 0, 0, 2, Vec::new())]);
    let font = read(&font(&with(plain(), roman))).expect("read");
    let family = font.names().family().expect("named").len();
    assert_eq!(family, 16, "Caf, two bytes, a space, two, a space, three, a space and three");
    let kept = block(size_of::<Font>())
        + block(8 * size_of::<TableRecord>())
        + names(&[family, 0])
        + block(3 * size_of::<Unread>());
    assert_eq!(font.kept(), kept);
}

#[test]
fn the_tables_of_variation_sequences_are_charged_while_they_are_checked_and_let_go() {
    let font = read(&write::latin()).expect("read");
    let before = block(size_of::<Font>()) + block(14 * size_of::<TableRecord>()) + names(&[8, 4, 10, 5]);
    let checking = block(4 * size_of::<(bool, u32)>());
    let kept = before + block(9 * size_of::<Unread>());
    assert_eq!(font.kept(), kept);
    assert_eq!(font.peak(), kept.max(before + checking));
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
