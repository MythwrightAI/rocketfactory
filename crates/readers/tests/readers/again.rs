//! Whether a file a writer is about to write will be read here, asked before it is written (`reads_back`), as the
//! readers' own limits answer it: the same answer, and the same sentence, as reading the file once written, at each
//! limit's edge (card rocketfactory-91, the open-and-export design's condition 2).

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Refusal};
use rocketfactory_formats::limits::Refused;
use rocketfactory_formats::{Depth, PngOptions, TiffCompression, TiffOptions, png, png_header, tiff, tiff_image};
use rocketfactory_readers::{Header, ReadError, ReadOptions, read, reads_back};

use super::{noisy, options, stack, written};

/// What a limit asked of `header` came to, from the refusal at a limit of 0.
fn asked(header: &Header, at_zero: impl Fn(&mut ReadOptions)) -> u64 {
    let mut zero = options(WorkingSpace::LinearSrgb);
    at_zero(&mut zero);
    match reads_back(header, &zero) {
        Err(ReadError::Refused(Refused::Limit(Refusal::PastLimit { asked: Some(asked), .. }))) => asked,
        other => panic!("refused past a limit of 0, not {other:?}"),
    }
}

#[test]
fn a_file_is_read_back_exactly_where_the_readers_own_limits_say_before_it_is_written() {
    let mut s = stack(WorkingSpace::LinearSrgb);
    noisy(&mut s, 0, Rect::new(0, 0, 70, 45), 5);
    let canvas = Rect::new(0, 0, 70, 45);
    let sixteen = PngOptions { depth: Depth::Sixteen, ..PngOptions::default() };
    let raw = TiffOptions { compression: TiffCompression::None, ..TiffOptions::default() };
    let files = [
        ("PNG", Header::Png(png_header(canvas, sixteen)), written(|to| png(&s, canvas, sixteen, to))),
        ("raw TIFF", Header::Tiff(tiff_image(canvas, raw)), written(|to| tiff(&s, canvas, raw, to))),
        (
            "deflated TIFF",
            Header::Tiff(tiff_image(canvas, TiffOptions::default())),
            written(|to| tiff(&s, canvas, TiffOptions::default(), to)),
        ),
    ];
    for (name, header, file) in files {
        // Each limit the header is asked of: the samples' bytes, then the stack's bytes of tiles.
        let samples: fn(&mut ReadOptions, u64) =
            if matches!(header, Header::Png(_)) { |o, n| o.png.inflated = n } else { |o, n| o.tiff.decompressed = n };
        let tiles: fn(&mut ReadOptions, u64) = |o, n| o.stack_bytes = n;
        for (limit, set) in [("samples", samples), ("tiles", tiles)] {
            let exact = asked(&header, |o| set(o, 0));
            for (at, reads) in [(exact, true), (exact - 1, false)] {
                let mut o = options(WorkingSpace::LinearSrgb);
                set(&mut o, at);
                let (before, after) = (reads_back(&header, &o), read(&file, &o));
                assert_eq!(before.is_ok(), reads, "{name}, {limit} at {at}: asked before");
                assert_eq!(after.is_ok(), reads, "{name}, {limit} at {at}: read");
                if let (Err(before), Err(after)) = (before, after) {
                    assert_eq!(before.to_string(), after.to_string(), "{name}, {limit}: the same sentence");
                }
            }
        }
    }
    // The samples' figures are the file's: 70 × 45 × 4 × 2, and a PNG's filter byte a row besides.
    assert_eq!(asked(&Header::Tiff(tiff_image(canvas, raw)), |o| o.tiff.decompressed = 0), 25_200);
    assert_eq!(asked(&Header::Png(png_header(canvas, sixteen)), |o| o.png.inflated = 0), 25_245);
}

#[test]
fn an_8192_by_12288_rgba16_png_is_past_768_mib_by_its_filter_bytes_alone() {
    // Codex's case: exactly 768 MiB of samples, and a filter byte for each of its 12,288 rows.
    let header = Header::Png(png_header(
        Rect::new(0, 0, 8192, 12_288),
        PngOptions { depth: Depth::Sixteen, alpha: true, ..PngOptions::default() },
    ));
    let at = |inflated: u64| {
        let mut o = ReadOptions::default();
        o.png.inflated = inflated;
        o.stack_bytes = 1 << 30;
        reads_back(&header, &o)
    };
    let refused = at(768 << 20).expect_err("past the limit");
    let ReadError::Refused(Refused::Limit(Refusal::PastLimit { asked, limit, .. })) = &refused else {
        panic!("refused past a limit, not {refused}")
    };
    assert_eq!((*asked, *limit), (Some((768 << 20) + 12_288), 768 << 20));
    at((768 << 20) + 12_288).expect("read at its exact figure");
}
