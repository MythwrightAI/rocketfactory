//! The importer's manifest, read: a line a file, tab-separated, its name, where its SVG and its reference lie in the
//! archive, and the reference's size. Files are told apart by this alone, never by a name's ending.

use crate::{MANIFEST, SUITE};

/// A file of the suite.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub(crate) name: &'static str,
    pub(crate) svg: &'static [u8],
    /// The reference PNG and its width and height, where resvg's own harness draws the file.
    pub(crate) reference: Option<(&'static [u8], u32, u32)>,
}

impl Entry {
    /// Whether resvg draws it at its own size (`extra/`), rather than 300 pixels wide.
    pub(crate) fn own_size(&self) -> bool {
        self.name.starts_with("extra/")
    }
}

fn number(field: &str, line: usize) -> usize {
    field.parse().unwrap_or_else(|_| panic!("line {line} of the manifest has {field:?} where a number belongs"))
}

/// Every file, in the manifest's order. Each line's bytes must follow the last's, and the last end the archive, so
/// the archive is held whole and nothing in it is unnamed.
pub(crate) fn entries() -> Vec<Entry> {
    let mut at = 0;
    let mut out = Vec::new();
    for (i, text) in MANIFEST.lines().enumerate() {
        let line = i + 1;
        let fields: Vec<&str> = text.split('\t').collect();
        assert_eq!(fields.len(), 7, "line {line} of the manifest has {} fields, not 7: {text:?}", fields.len());
        let mut take = |offset: &str, length: &str| {
            let (offset, length) = (number(offset, line), number(length, line));
            assert_eq!(offset, at, "line {line} of the manifest does not begin where the line before ended");
            at = offset + length;
            SUITE.get(offset..at).unwrap_or_else(|| panic!("line {line} of the manifest reaches past the archive"))
        };
        let svg = take(fields[1], fields[2]);
        let reference = if fields[3] == "-" {
            assert!(fields[4..] == ["-", "-", "-"], "line {line} of the manifest has half a reference");
            None
        } else {
            let png = take(fields[3], fields[4]);
            let size = |f: &str| u32::try_from(number(f, line)).expect("a size within u32");
            Some((png, size(fields[5]), size(fields[6])))
        };
        out.push(Entry { name: fields[0], svg, reference });
    }
    assert_eq!(at, SUITE.len(), "the manifest names {at} bytes of an archive of {}", SUITE.len());
    out
}

/// Whether the file at `index` of the manifest is drawn on this target: every one natively; in WebAssembly every
/// fourth, and every one listed as differing, so each excuse is checked on both.
pub(crate) fn drawn_here(index: usize, listed: bool) -> bool {
    !cfg!(target_arch = "wasm32") || index.is_multiple_of(4) || listed
}
