//! The fuzzer's kept seeds are what the writer makes now. A change to the writer that changes a seed fails here until
//! the seed is written again, natively, with `WRITE_SEEDS=1 cargo test -p rocketfactory-font --test font seeds`.

use super::glyphs;
use super::write::{self, font, plain};

const KEPT: [(&str, &[u8]); 12] = [
    ("layout.ttf", include_bytes!("../../fuzz/corpus/font/layout.ttf")),
    ("variable.ttf", include_bytes!("../../fuzz/corpus/font/variable.ttf")),
    ("blend.otf", include_bytes!("../../fuzz/corpus/font/blend.otf")),
    ("plain.ttf", include_bytes!("../../fuzz/corpus/font/plain.ttf")),
    ("latin.ttf", include_bytes!("../../fuzz/corpus/font/latin.ttf")),
    ("wide.ttf", include_bytes!("../../fuzz/corpus/font/wide.ttf")),
    ("roman.ttf", include_bytes!("../../fuzz/corpus/font/roman.ttf")),
    ("vertical.ttf", include_bytes!("../../fuzz/corpus/font/vertical.ttf")),
    ("collection.ttc", include_bytes!("../../fuzz/corpus/font/collection.ttc")),
    ("composite.ttf", include_bytes!("../../fuzz/corpus/font/composite.ttf")),
    ("cff.otf", include_bytes!("../../fuzz/corpus/font/cff.otf")),
    ("cid.otf", include_bytes!("../../fuzz/corpus/font/cid.otf")),
];

fn written(name: &str) -> Vec<u8> {
    match name {
        "layout.ttf" => super::layout::seed(),
        "variable.ttf" => super::variations::seed(),
        "blend.otf" => super::variations::cubic(),
        "plain.ttf" => font(&plain()),
        "latin.ttf" => write::latin(),
        "wide.ttf" => write::wide(),
        "roman.ttf" => write::roman(),
        "vertical.ttf" => write::vertical(),
        "composite.ttf" => glyphs::composite_seed(),
        "cff.otf" => glyphs::cff_seed(),
        "cid.otf" => glyphs::cid_seed(),
        _ => write::pair(),
    }
}

#[test]
fn every_kept_seed_is_what_the_writer_writes_now() {
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("WRITE_SEEDS").is_some() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus/font");
        for (name, _) in KEPT {
            std::fs::write(folder.join(name), written(name)).expect("written");
        }
        return;
    }
    for (name, kept) in KEPT {
        assert!(kept == written(name).as_slice(), "{name} is not what the writer writes now: write it again");
    }
}
