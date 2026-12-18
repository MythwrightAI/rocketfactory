//! The font crate's tests, one binary, which ./check runs natively and as WebAssembly.
//!
//! `write` makes fonts from values; `reading` holds what a read gives to what a font was made to say; `refused` breaks
//! each rule on purpose, one at a time, and holds each refusal to where it comes from; `charged` pins what a read keeps
//! to the byte; `steps` counts the work, never times it; `prefixes` holds every prefix of a file to being refused or
//! read the same as the whole; `real` reads the five real fonts and says their figures; `seeds` holds the fuzzer's kept
//! seeds to what `write` makes now.

mod cff;
mod charged;
mod glyphs;
mod layout;
mod prefixes;
mod reading;
mod real;
mod refused;
mod seeds;
mod steps;
mod truetype;
mod write;

use std::sync::Arc;

use rocketfactory_font::{Axis, Font, FontError, FontLimits, Source};

/// Face 0 of `bytes`, read under `limits`.
fn read_with(bytes: &[u8], limits: &FontLimits) -> Result<Font, FontError> {
    let source = Source::new(Arc::from(bytes), limits)?;
    Font::read(&source, 0, limits)
}

/// Face 0 of `bytes`, read under the default limits.
fn read(bytes: &[u8]) -> Result<Font, FontError> {
    read_with(bytes, &FontLimits::DEFAULT)
}

/// Why `bytes` is refused, where it is.
fn refused(bytes: &[u8]) -> FontError {
    match read(bytes) {
        Ok(_) => panic!("the font was read"),
        Err(error) => error,
    }
}

/// Everything a query of `font` answers, but its identity, as text: two reads that give the same are the same font.
fn observed(font: &Font) -> String {
    let mut out = format!(
        "{:?} {:?} {:?} {:?} {:?} {} {:?}\n",
        font.metrics(),
        font.names(),
        font.cmap_used(),
        font.unread(),
        font.tables(),
        font.glyph_count(),
        font.outlines()
    );
    let coords = font.coords(&[]).unwrap();
    let layout = font.layout();
    for table in [layout.substitutions(&coords).unwrap(), layout.positioning(&coords).unwrap()] {
        out += &format!("{:?}", table.scripts().collect::<Vec<_>>());
        if let Some(lookup) = table.lookup(0) {
            for s in lookup.subtables() {
                out += &format!("{:?}", (s.kind(), s.coverage(1), s.replacement(1), s.mark(1, 1, 0)));
            }
        }
    }
    for glyph in 0..font.glyph_count() {
        let answers =
            (font.advance(glyph, Axis::Horizontal), font.advance(glyph, Axis::Vertical), font.vertical_origin(glyph));
        out += &format!("{answers:?}");
    }
    for c in (0..0x3100).chain(0x1_F600..0x1_F603).filter_map(char::from_u32) {
        out += &format!("{:?}", font.glyph(c));
    }
    for (c, selector) in
        [('A', '\u{FE00}'), ('B', '\u{FE00}'), ('D', '\u{FE00}'), ('A', '\u{E0100}'), ('B', '\u{E0100}')]
    {
        out += &format!("{:?}", font.glyph_variant(c, selector));
    }
    out
}
mod variations;
