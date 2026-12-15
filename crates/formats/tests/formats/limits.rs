//! The limits a reader of each format is to be held to, each refusal a sentence, and the writers' files within them.

use rocketfactory_core::{Rect, Refusal};
use rocketfactory_formats::limits::{PngHeader, PngLimits, PsdHeader, PsdLimits, Refused, TiffImage, TiffLimits};
use rocketfactory_formats::{Depth, PngOptions, TiffOptions, png, tiff};

use super::read::{png::read as read_png, tiff::read as read_tiff};
use super::{noisy, stack, written};

fn sentence(refused: &Refused) -> String {
    let said = refused.to_string();
    assert!(said.starts_with("The file was not read") && said.ends_with('.'), "{said}");
    said
}

#[test]
fn png_headers_are_taken_or_refused_by_the_specifications_table() {
    let limits = PngLimits::DEFAULT;
    let header = |width, height, bit_depth, colour_type, interlace| PngHeader {
        width,
        height,
        bit_depth,
        colour_type,
        compression: 0,
        filter: 0,
        interlace,
    };
    // Rows of three RGBA 16-bit pixels: 24 bytes and a filter byte each.
    assert_eq!(limits.header(header(3, 2, 16, 6, 0)), Ok(50));
    assert_eq!(limits.header(header(5, 1, 8, 2, 0)), Ok(16));
    assert_eq!(limits.header(header(7, 3, 8, 0, 0)), Ok(24));
    assert_eq!(limits.header(header(2, 2, 16, 4, 0)), Ok(18));
    let refused = [
        (header(0, 2, 8, 6, 0), "width or height"),
        (header(1 << 31, 2, 8, 6, 0), "width or height"),
        (header(4, 4, 4, 2, 0), "bit depth for its colour type"),
        (header(4, 4, 16, 3, 0), "bit depth for its colour type"),
        (header(4, 4, 8, 7, 0), "colour type"),
        (header(4, 4, 8, 6, 2), "interlace method"),
        (PngHeader { compression: 1, ..header(4, 4, 8, 6, 0) }, "compression method"),
        (PngHeader { filter: 1, ..header(4, 4, 8, 6, 0) }, "filter method"),
    ];
    for (h, what) in refused {
        let error = limits.header(h).expect_err("refused");
        assert!(matches!(error, Refused::Invalid { what: w, .. } if w == what), "{h:?}: {error:?}");
        sentence(&error);
    }
    for (h, what) in [
        (header(4, 4, 8, 6, 1), "interlace method"),
        (header(4, 4, 8, 3, 0), "colour type"),
        (header(4, 4, 4, 0, 0), "bit depth"),
    ] {
        let error = limits.header(h).expect_err("not yet");
        assert!(matches!(error, Refused::NotYet { what: w, .. } if w == what), "{h:?}: {error:?}");
        assert!(sentence(&error).contains("nothing here reads yet"));
    }
    let past = limits.header(header(20_000, 20_000, 8, 6, 0)).expect_err("too many pixels");
    assert_eq!(past, Refused::Limit(Refusal::PastLimit { what: "pixels", asked: Some(400_000_000), limit: 1 << 28 }));
    let small = PngLimits { inflated: 49, ..limits };
    assert!(matches!(small.header(header(3, 2, 16, 6, 0)), Err(Refused::Limit(_))));
    assert_eq!(limits.chunk(0, 13, false, 0), Ok(()));
    assert!(matches!(limits.chunk(0, 1 << 31, false, 0), Err(Refused::Invalid { .. })));
    assert!(matches!(limits.chunk(1 << 16, 1, false, 0), Err(Refused::Limit(_))));
    assert!(matches!(limits.chunk(3, 2_000, true, (16 << 20) - 1_000), Err(Refused::Limit(_))));
}

#[test]
fn tiff_fields_are_taken_or_refused() {
    let limits = TiffLimits::DEFAULT;
    let image = TiffImage {
        width: 100,
        height: 30,
        bits: vec![16; 4],
        photometric: 2,
        compression: 8,
        predictor: 2,
        planar: 1,
        rows_per_strip: 8,
    };
    assert_eq!(limits.image(&image), Ok((100 * 30 * 8, 4)));
    let cases: [(TiffImage, bool); 9] = [
        (TiffImage { width: 0, ..image.clone() }, true),
        (TiffImage { rows_per_strip: 0, ..image.clone() }, true),
        (TiffImage { bits: vec![], ..image.clone() }, true),
        (TiffImage { bits: vec![16, 16, 8], ..image.clone() }, false),
        (TiffImage { bits: vec![32; 4], ..image.clone() }, false),
        (TiffImage { compression: 5, ..image.clone() }, false),
        (TiffImage { predictor: 3, ..image.clone() }, false),
        (TiffImage { planar: 2, ..image.clone() }, false),
        (TiffImage { photometric: 5, ..image.clone() }, false),
    ];
    for (case, invalid) in cases {
        let error = limits.image(&case).expect_err("refused");
        assert_eq!(matches!(error, Refused::Invalid { .. }), invalid, "{case:?}: {error:?}");
        sentence(&error);
    }
    assert_eq!(limits.entry(3, 2, 0, 10), Ok(4), "two shorts sit in the entry");
    assert_eq!(limits.entry(5, 1, 100, 108), Ok(8));
    assert!(matches!(limits.entry(5, 1, 101, 108), Err(Refused::Invalid { .. })), "past the file's end");
    assert!(matches!(limits.entry(13, 1, 0, 100), Err(Refused::Invalid { .. })), "no type 13");
    assert_eq!(limits.directory(0, 40), Ok(()));
    assert!(matches!(limits.directory(1, 40), Err(Refused::Limit(_))), "one directory is read");
    assert!(matches!(limits.directory(0, 1_001), Err(Refused::Limit(_))));
}

#[test]
fn layered_headers_and_layers_are_taken_or_refused() {
    let limits = PsdLimits::DEFAULT;
    let header = PsdHeader { version: 1, channels: 4, height: 10, width: 20, depth: 16, mode: 3 };
    assert_eq!(limits.header(header), Ok(20 * 10 * 4 * 2));
    let cases = [
        (PsdHeader { version: 2, ..header }, false),
        (PsdHeader { version: 3, ..header }, true),
        (PsdHeader { channels: 57, ..header }, true),
        (PsdHeader { channels: 2, ..header }, true),
        (PsdHeader { width: 30_001, ..header }, true),
        (PsdHeader { height: 0, ..header }, true),
        (PsdHeader { depth: 32, ..header }, false),
        (PsdHeader { depth: 12, ..header }, true),
        (PsdHeader { mode: 4, ..header }, false),
        (PsdHeader { mode: 15, ..header }, true),
    ];
    for (case, invalid) in cases {
        let error = limits.header(case).expect_err("refused");
        assert_eq!(matches!(error, Refused::Invalid { .. }), invalid, "{case:?}: {error:?}");
        sentence(&error);
    }
    assert_eq!(limits.layers(-1_000), Ok(1_000));
    assert!(matches!(limits.layers(-1_001), Err(Refused::Limit(_))));
    assert_eq!(limits.layer([0, 0, 10, 20], 4, 8), Ok(800));
    assert!(matches!(limits.layer([10, 0, 9, 20], 4, 8), Err(Refused::Invalid { .. })));
    assert!(matches!(limits.layer([0, 0, 10, 20], 57, 8), Err(Refused::Invalid { .. })));
    assert!(matches!(limits.layer([i32::MIN, i32::MIN, i32::MAX, i32::MAX], 4, 8), Err(Refused::Limit(_))));
    assert_eq!(limits.packed_row(129, 128), Ok(()));
    assert!(matches!(limits.packed_row(130, 128), Err(Refused::Invalid { .. })));
    assert!(matches!(limits.nesting(33), Err(Refused::Limit(_))));
    assert!(matches!(limits.resources((16 << 20) + 1), Err(Refused::Limit(_))));
}

#[test]
fn the_writers_files_are_within_the_limits_their_readers_will_hold() {
    let mut stack = stack();
    let region = Rect::new(0, 0, 120, 90);
    noisy(&mut stack, 0, region, 21);
    for depth in [Depth::Eight, Depth::Sixteen] {
        let file = read_png(&written(|to| png(&stack, region, PngOptions { depth, ..PngOptions::default() }, to)));
        let header = PngHeader {
            width: file.width,
            height: file.height,
            bit_depth: file.depth,
            colour_type: file.colour_type,
            compression: 0,
            filter: 0,
            interlace: 0,
        };
        assert_eq!(PngLimits::DEFAULT.header(header), Ok(file.inflated as u64), "the inflated size the header implies");
        let file = read_tiff(&written(|to| tiff(&stack, region, TiffOptions { depth, ..TiffOptions::default() }, to)));
        let image = TiffImage {
            width: file.number(256),
            height: file.number(257),
            bits: file.numbers(258).into_iter().map(|b| b as u16).collect(),
            photometric: file.number(262) as u16,
            compression: file.number(259) as u16,
            predictor: file.number(317) as u16,
            planar: file.number(284) as u16,
            rows_per_strip: file.number(278),
        };
        let (bytes, strips) = TiffLimits::DEFAULT.image(&image).expect("within");
        assert_eq!((bytes, strips), (file.samples.len() as u64 * depth.bytes() as u64, file.numbers(273).len() as u64));
    }
}
