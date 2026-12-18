//! Every prefix of a file is refused or read the same as the whole: one property, with no list of exceptions. A prefix
//! that cuts any table is refused, since every table must lie whole in the file; one that drops only the padding after
//! the last table reads the same.

use std::sync::Arc;

use rocketfactory_font::{Font, FontLimits, Source};

use super::observed;
use super::real::FONTS;
use super::write::{self, font, plain};

/// Each face of `bytes`, observed.
fn faces(bytes: &[u8]) -> Option<Vec<String>> {
    let limits = FontLimits::DEFAULT;
    let source = Source::new(Arc::from(bytes), &limits).ok()?;
    (0..source.faces()).map(|face| Font::read(&source, face, &limits).ok().map(|font| observed(&font))).collect()
}

/// That each cut of `bytes` is refused or read as the whole is, and how many were read.
fn held(name: &str, bytes: &[u8], cuts: impl Iterator<Item = usize>) -> usize {
    let whole = faces(bytes).expect("the whole is read");
    let mut read = 0;
    for cut in cuts.filter(|cut| *cut < bytes.len()) {
        if let Some(prefix) = faces(&bytes[..cut]) {
            assert_eq!(prefix, whole, "{name}: the first {cut} bytes read otherwise than the whole");
            read += 1;
        }
    }
    read
}

#[test]
fn every_prefix_of_every_written_seed_is_refused_or_read_the_same() {
    let seeds = [
        ("layout", super::layout::seed()),
        ("plain", font(&plain())),
        ("latin", write::latin()),
        ("wide", write::wide()),
        ("roman", write::roman()),
        ("vertical", write::vertical()),
        ("collection", write::pair()),
    ];
    for (name, bytes) in seeds {
        let read = held(name, &bytes, 0..bytes.len());
        let end = last_end(&bytes);
        assert_eq!(read, bytes.len() - end, "{name}: only the cuts in the last table's padding are read");
    }
}

/// Where the last table of `bytes` ends, of every face.
fn last_end(bytes: &[u8]) -> usize {
    let source = Source::new(Arc::from(bytes), &FontLimits::DEFAULT).expect("read");
    (0..source.faces())
        .flat_map(|face| Font::read(&source, face, &FontLimits::DEFAULT).expect("read").tables().to_vec())
        .map(|record| (record.offset + record.length) as usize)
        .max()
        .expect("tables")
}

#[test]
fn every_prefix_of_a_real_font_two_either_side_of_its_tables_edges_and_at_256_cuts_by_seed_is_refused_or_read_the_same()
{
    for (name, bytes) in FONTS {
        let source = Source::new(Arc::from(bytes), &FontLimits::DEFAULT).expect("read");
        let font = Font::read(&source, 0, &FontLimits::DEFAULT).expect("read");
        let mut cuts: Vec<usize> = font
            .tables()
            .iter()
            .flat_map(|record| {
                let (start, end) = (record.offset as usize, (record.offset + record.length) as usize);
                (0..=4).flat_map(move |k| [(start + k).saturating_sub(2), (end + k).saturating_sub(2)])
            })
            .collect();
        let mut state = bytes.len() as u64;
        for _ in 0..256 {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            cuts.push((state >> 33) as usize % bytes.len());
        }
        held(name, bytes, cuts.into_iter());
    }
}
