//! A file read under the worker's own limits and adopted with its canvas.

use crate::opening::{DECODED, FILE_CAP, MIB, STACK, Trap, open, read_options};
use rocketfactory_formats::{PngOptions, png};
use rocketfactory_readers::ReadOptions;

use super::{adopted, picture};
use rocketfactory_core::Rect;

#[test]
fn the_worker_reads_with_its_own_limits_on_samples_and_tiles_and_the_readers_defaults_else() {
    let (own, default) = (read_options(), ReadOptions::default());
    assert_eq!((DECODED, STACK, FILE_CAP), (768 * MIB, 1 << 30, 520 * MIB));
    assert_eq!((own.png.inflated, own.tiff.decompressed, own.psd.decompressed), (DECODED, DECODED, DECODED));
    assert_eq!(own.stack_bytes, STACK);
    // An 8192-square 16-bit RGBA PNG inflates to its samples and a filter byte a row: within, by a margin.
    let row = 1 + 8192 * 8;
    assert!(8192 * row <= own.png.inflated);
    let mut rest = own;
    rest.stack_bytes = default.stack_bytes;
    rest.png.inflated = default.png.inflated;
    rest.tiff.decompressed = default.tiff.decompressed;
    rest.psd.decompressed = default.psd.decompressed;
    assert_eq!(rest, default, "nothing else differs from the readers' own");
}

#[test]
fn a_file_is_read_and_made_the_document_with_its_canvas_and_a_refused_one_leaves_the_one_before() {
    let rect = Rect::new(0, 0, 50, 30);
    let mut file = Vec::new();
    png(&picture(rect), rect, PngOptions::default(), &mut file).expect("written");
    let mut session = adopted(picture(Rect::new(0, 0, 9, 9)), 9, 9);
    let opened = open(&mut session, &file, "small.png", Trap::Never).expect("opened");
    assert_eq!(opened.said, "Opened small.png, 50 × 30, 1 layer.");
    assert_eq!(session.size(), (50, 30));
    // Not a picture the readers read, and a file cut short: each the reader's sentence, the document as it was.
    for bytes in [&b"GIF89a, a format on no list"[..], &file[..file.len() / 2]] {
        let refused = open(&mut session, bytes, "other.png", Trap::Never).expect_err("refused");
        assert!(refused.ends_with('.') && !refused.is_empty(), "{refused}");
        assert_eq!(session.size(), (50, 30));
    }
}

/// The trap the page's check asks for is a panic, which WebAssembly makes a trap; a panic there cannot be caught, so
/// this runs natively alone, and the page's check holds the trap in a browser.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[should_panic(expected = "the engine was asked to stop inside a read, and did")]
fn a_read_asked_to_trap_stops_inside_the_read() {
    let mut session = adopted(picture(Rect::new(0, 0, 9, 9)), 9, 9);
    let _ = open(&mut session, b"any bytes", "trap.png", Trap::InTheRead);
}
