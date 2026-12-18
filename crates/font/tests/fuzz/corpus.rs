//! The kept seeds and crashes, each listed by name: `./check` holds every file under `fuzz/corpus/` and `fuzz/crashes/`
//! to its line here, so none is kept and left out of the run. The written seeds are made by the tests' font writer
//! (`tests/font/write.rs`), and a test holds each to what it writes now; two real fonts from `tests/fonts/` are seeds
//! too, with a budget of their own. A crash, once found, is kept here and read or refused on every run after.

/// The written seeds.
pub(crate) const FONT: &[&[u8]] = &[
    include_bytes!("../../fuzz/corpus/font/cff.otf"),
    include_bytes!("../../fuzz/corpus/font/cid.otf"),
    include_bytes!("../../fuzz/corpus/font/collection.ttc"),
    include_bytes!("../../fuzz/corpus/font/composite.ttf"),
    include_bytes!("../../fuzz/corpus/font/latin.ttf"),
    include_bytes!("../../fuzz/corpus/font/plain.ttf"),
    include_bytes!("../../fuzz/corpus/font/roman.ttf"),
    include_bytes!("../../fuzz/corpus/font/vertical.ttf"),
    include_bytes!("../../fuzz/corpus/font/wide.ttf"),
    include_bytes!("../../fuzz/corpus/font/variable.ttf"),
    include_bytes!("../../fuzz/corpus/font/blend.otf"),
    include_bytes!("../../fuzz/corpus/font/layout.ttf"),
];

/// The real seeds: the two smallest of the five real fonts.
pub(crate) const REAL: &[&[u8]] =
    &[include_bytes!("../fonts/Tuffy.ttf"), include_bytes!("../fonts/NotoSansArabic-Regular.ttf")];

/// The kept crashes.
pub(crate) const FONT_CRASHES: &[&[u8]] = &[];
