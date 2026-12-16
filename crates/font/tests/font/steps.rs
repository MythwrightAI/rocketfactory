//! The work a read takes, counted in steps and never timed: a record, a name's record and each byte of a name decoded, a
//! subtable's record, a segment, a character walked, a group, a selector and the tables it names, and for the file a
//! step for each 64 bytes hashed.

use std::sync::Arc;

use rocketfactory_font::{Font, FontError, FontLimits, HASHED_A_STEP, Source, Tag, Where};

use super::write::{self, END, Segment, Table, by_delta, cmap, cmap4, cmap14, font, plain, with};
use super::{read, read_with};

/// The plain face's steps for its outlines, read last: the nine places of `loca`, the empty glyph, and seven boxes of a
/// contour and four points, each a step for itself, its contour and each point.
const OUTLINES: u64 = 9 + 1 + 7 * (1 + 1 + 4);

/// The plain face's steps: eight records, two names' records and their 24 bytes, one subtable and its two segments, and
/// its outlines.
const PLAIN: u64 = 8 + 2 + 24 + 1 + 2 + OUTLINES;

#[test]
fn a_plain_faces_read_takes_a_step_for_each_thing_it_walks() {
    let bytes = font(&plain());
    assert_eq!(read(&bytes).expect("read").steps(), PLAIN);
    let source = Source::new(Arc::from(bytes.as_slice()), &FontLimits::DEFAULT).expect("read");
    assert_eq!(source.steps(), (bytes.len() as u64).div_ceil(HASHED_A_STEP) + 8);
}

#[test]
fn the_file_is_hashed_once_a_step_a_block_however_many_of_its_faces_are_read() {
    let pair = write::pair();
    let limits = FontLimits::DEFAULT;
    let source = Source::new(Arc::from(pair.as_slice()), &limits).expect("read");
    assert_eq!(source.steps(), (pair.len() as u64).div_ceil(HASHED_A_STEP) + 2 + 8 + 8);
    for face in 0..2 {
        // The bold face's subfamily is "Bold", six bytes of UTF-16 shorter than "Regular".
        assert_eq!(Font::read(&source, face, &limits).expect("read").steps(), [PLAIN, PLAIN - 6][face as usize]);
    }
    let long = font(&with(plain(), Table(*b"zzzz", vec![0; 6_400])));
    let longer = font(&with(plain(), Table(*b"zzzz", vec![0; 6_464])));
    let steps = |bytes: &[u8]| Source::new(Arc::from(bytes), &limits).expect("read").steps();
    assert_eq!(steps(&longer) - steps(&long), 1, "64 bytes more is a step more");
}

#[test]
fn format_4_walks_each_character_of_the_glyph_array_once_and_at_most_65536() {
    let all = Segment { start: 0, end: 0xFFFE, delta: 0, glyphs: Some(vec![1; 0xFFFF]) };
    let bytes = font(&with(plain(), cmap(&[(3, 1, cmap4(&[all, END]))])));
    assert_eq!(read(&bytes).expect("read").steps(), PLAIN + 0xFFFF);
    let most = PLAIN - OUTLINES + 0xFFFE;
    let limits = FontLimits { steps_floor: most, steps: most, ..FontLimits::DEFAULT };
    let error = read_with(&bytes, &FontLimits { steps_a_byte: 0, ..limits }).unwrap_err();
    assert_eq!(error, FontError::Work { place: Where::Table(Tag(*b"cmap")), limit: most });
}

#[test]
fn a_table_of_variation_sequences_many_selectors_share_is_checked_once() {
    let baseline =
        font(&with(plain(), cmap(&[(0, 5, cmap14(&[])), (3, 1, cmap4(&[by_delta(0x41, 0x47, 0xFFC0), END]))])));
    let base = read(&baseline).expect("read").steps();
    assert_eq!(base, PLAIN + 1);
    let ranges: Vec<(u32, u8)> = (0..2_000).map(|i| (0x1000 + 2 * i, 0)).collect();
    let mappings: Vec<(u32, u16)> = (0..2_000).map(|i| (0x1000 + i, 1)).collect();
    let mut sub = cmap14(&[(0xFE00, Some(ranges), Some(mappings))]);
    // 49 more selectors, each naming the first's two tables: places are from the subtable's start.
    let records: Vec<u8> = (1..50u32)
        .flat_map(|i| {
            let mut record = (0xFE00 + i).to_be_bytes()[1..].to_vec();
            record.extend_from_slice(&sub[13..21]);
            record
        })
        .collect();
    let shift = 11 * 49u32;
    for at in [13, 17] {
        let place = u32::from_be_bytes(sub[at..at + 4].try_into().expect("four")) + shift;
        sub[at..at + 4].copy_from_slice(&place.to_be_bytes());
    }
    let records: Vec<u8> = records
        .chunks(11)
        .flat_map(|record| {
            let mut record = record.to_vec();
            for at in [3, 7] {
                let place = u32::from_be_bytes(record[at..at + 4].try_into().expect("four")) + shift;
                record[at..at + 4].copy_from_slice(&place.to_be_bytes());
            }
            record
        })
        .collect();
    sub.splice(21..21, records);
    sub[6..10].copy_from_slice(&50u32.to_be_bytes());
    let shared = font(&with(plain(), cmap(&[(0, 5, sub), (3, 1, cmap4(&[by_delta(0x41, 0x47, 0xFFC0), END]))])));
    let font = read(&shared).expect("read");
    assert_eq!(font.glyph_variant('\u{1001}', '\u{FE31}'), Ok(Some(1)));
    // 50 selectors, sorting 100 places of 7 bits, and 2,000 ranges and 2,000 sequences once: not 50 times.
    assert_eq!(font.steps(), base + 50 + 100 * 7 + 2_000 + 2_000);
}

#[test]
fn a_reads_budget_is_so_many_steps_a_byte_between_its_floor_and_its_cap() {
    let limits = FontLimits::DEFAULT;
    assert_eq!(limits.budget(0), 1 << 20, "a small font is never held to fewer than the floor");
    assert_eq!(limits.budget(1 << 14), 1 << 20);
    assert_eq!(limits.budget((1 << 14) + 1), 64 * ((1 << 14) + 1));
    assert_eq!(limits.budget(1 << 20), 1 << 26);
    assert_eq!(limits.budget((1 << 20) + 1), 1 << 26);
    assert_eq!(limits.budget((1 << 20) - 1), (1 << 26) - 64);
    assert_eq!(limits.budget(limits.bytes), 1 << 26, "a font at the file limit is held to the cap");
    assert_eq!(limits.budget(u64::MAX), 1 << 26);
}

#[test]
fn a_read_past_its_steps_is_refused_where_they_ran_out() {
    let bytes = font(&plain());
    let held = |steps: u64| FontLimits { steps_a_byte: 0, steps_floor: steps, steps, ..FontLimits::DEFAULT };
    assert!(read_with(&bytes, &held(PLAIN)).is_ok());
    let error = read_with(&bytes, &held(PLAIN - 1)).unwrap_err();
    assert_eq!(error, FontError::Work { place: Where::Table(Tag(*b"glyf")), limit: PLAIN - 1 });
    let error = read_with(&bytes, &held(PLAIN - OUTLINES - 1)).unwrap_err();
    assert_eq!(error, FontError::Work { place: Where::Table(Tag(*b"cmap")), limit: PLAIN - OUTLINES - 1 });
    // The face's read is held to its own steps, the file's hashing to the source's.
    let source = Source::new(Arc::from(bytes.as_slice()), &FontLimits::DEFAULT).expect("read");
    let error = Font::read(&source, 0, &held(9)).unwrap_err();
    assert_eq!(error, FontError::Work { place: Where::Table(Tag(*b"name")), limit: 9 });
    let error = Source::new(Arc::from(bytes.as_slice()), &held(3)).unwrap_err();
    assert_eq!(error, FontError::Work { place: Where::File, limit: 3 });
}
