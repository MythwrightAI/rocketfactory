//! The PNG writer held to a file worked by hand, and its files read back against the oracle of the colours.

use std::io::{self, Write};

use rocketfactory_core::{Format, Limits, Rect, identify};
use rocketfactory_formats::{Depth, Level, PngOptions, WriteError, png};
use rocketfactory_raster::{Format as Words, Stack, StackError, TileSize};

use super::read::png::read;
use super::{noisy, rgba, srgb, stack, written};

/// A 1 × 1 opaque red PNG, stored: worked by hand, its CRCs and Adler-32 checked apart from this crate.
const RED: [u8; 146] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x01, 0x73,
    0x52, 0x47, 0x42, 0x00, 0xae, 0xce, 0x1c, 0xe9, 0x00, 0x00, 0x00, 0x04, 0x67, 0x41, 0x4d, 0x41, 0x00, 0x00, 0xb1,
    0x8f, 0x0b, 0xfc, 0x61, 0x05, 0x00, 0x00, 0x00, 0x20, 0x63, 0x48, 0x52, 0x4d, 0x00, 0x00, 0x7a, 0x26, 0x00, 0x00,
    0x80, 0x84, 0x00, 0x00, 0xfa, 0x00, 0x00, 0x00, 0x80, 0xe8, 0x00, 0x00, 0x75, 0x30, 0x00, 0x00, 0xea, 0x60, 0x00,
    0x00, 0x3a, 0x98, 0x00, 0x00, 0x17, 0x70, 0x9c, 0xba, 0x51, 0x3c, 0x00, 0x00, 0x00, 0x10, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x01, 0x01, 0x05, 0x00, 0xfa, 0xff, 0x00, 0xff, 0x00, 0x00, 0xff, 0x05, 0x00, 0x01, 0xff, 0xfa, 0x5c, 0x88,
    0xd1, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[test]
fn a_one_pixel_png_is_the_file_worked_by_hand() {
    let mut stack = stack();
    let id = stack.insert(0, "red").expect("inserted");
    stack.fill_region(id, Rect::new(0, 0, 1, 1), rgba(1.0, 0.0, 0.0, 1.0)).expect("filled");
    let options = PngOptions { depth: Depth::Eight, alpha: true, level: Level::STORED };
    let file = written(|to| png(&stack, Rect::new(0, 0, 1, 1), options, to));
    assert_eq!(file, RED);
    assert_eq!(identify(&file), Ok(Format::Png));
}

#[test]
fn a_png_reads_back_as_the_composite_through_the_srgb_curve() {
    let mut stack = stack();
    let region = Rect::new(-3, 5, 70, 61);
    let id = noisy(&mut stack, 0, region, 4);
    let stored = stack.read(id, region).expect("read");
    for depth in [Depth::Eight, Depth::Sixteen] {
        for alpha in [true, false] {
            for level in [Level::STORED, Level::new(1), Level::DEFAULT, Level::BEST] {
                let options = PngOptions { depth, alpha, level };
                let file = read(&written(|to| png(&stack, region, options, to)));
                assert_eq!((file.width, file.height, u32::from(file.depth)), (73, 56, depth.bits()));
                if level == Level::STORED {
                    assert_eq!((file.kinds.0[1], file.kinds.0[2]), (0, 0), "level 0 stores");
                }
                assert_eq!(file.colour_type, if alpha { 6 } else { 2 });
                let channels = if alpha { 4 } else { 3 };
                let mut most = 0;
                for (pixel, samples) in stored.iter().zip(file.samples.chunks_exact(channels)) {
                    // Straight alpha keeps a colour where alpha rounds to nothing; one stored with none is black.
                    let want: Vec<u16> = if alpha {
                        vec![srgb(pixel.r, depth), srgb(pixel.g, depth), srgb(pixel.b, depth), depth.quantise(pixel.a)]
                    } else {
                        let over = |c: f32| c * pixel.a + (1.0 - pixel.a);
                        vec![srgb(over(pixel.r), depth), srgb(over(pixel.g), depth), srgb(over(pixel.b), depth)]
                    };
                    for (got, want) in samples.iter().zip(&want) {
                        most = most.max((i32::from(*got) - i32::from(*want)).abs());
                    }
                }
                // Within a sample's rounding: the composite premultiplies and divides back, a bit off at most.
                assert!(most <= 1, "{options:?}: a sample {most} from the oracle");
            }
        }
    }
}

#[test]
fn a_png_has_its_chunks_in_order_its_data_in_idat_chunks_of_a_mebibyte_and_every_filter() {
    let mut stack = stack();
    let region = Rect::new(0, 0, 600, 300);
    noisy(&mut stack, 0, region, 8);
    let gradient = stack.insert(1, "gradient").expect("inserted");
    let pixels: Vec<_> =
        (0..region.area()).map(|i| rgba((i % 600) as f32 / 600.0, 0.3, (i / 600) as f32 / 300.0, 0.9)).collect();
    stack.write(gradient, Rect::new(0, 0, 600, 300), &pixels).expect("written");
    let options = PngOptions { depth: Depth::Sixteen, alpha: true, level: Level::STORED };
    let file = read(&written(|to| png(&stack, region, options, to)));
    let names: Vec<&str> = file.chunks.iter().map(|k| std::str::from_utf8(k).expect("letters")).collect();
    assert_eq!(names[..4], ["IHDR", "sRGB", "gAMA", "cHRM"]);
    assert_eq!(names[names.len() - 1], "IEND");
    assert!(names[4..names.len() - 1].iter().all(|n| *n == "IDAT") && names.len() - 5 == 2, "{names:?}");
    let ancillary: Vec<Vec<u8>> = file.ancillary.iter().map(|(_, body)| body.clone()).collect();
    assert_eq!(ancillary[0], [0], "rendered perceptually");
    assert_eq!(ancillary[1], 45_455u32.to_be_bytes(), "a gamma of 1/2.2");
    let white_and_primaries = [31_270u32, 32_900, 64_000, 33_000, 30_000, 60_000, 15_000, 6_000];
    assert_eq!(ancillary[2], white_and_primaries.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>());
    let mut kinds = file.filters.clone();
    kinds.sort_unstable();
    kinds.dedup();
    assert!(kinds.len() >= 3 && kinds.iter().all(|k| *k <= 4), "filters used: {kinds:?}");
}

/// A destination that refuses after `left` bytes.
struct Full {
    left: usize,
}

impl Write for Full {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.left {
            return Err(io::Error::new(io::ErrorKind::StorageFull, "no room"));
        }
        self.left -= bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_png_is_refused_in_a_sentence_before_anything_is_written() {
    let mut stack = stack();
    noisy(&mut stack, 0, Rect::new(0, 0, 40, 40), 2);
    let options = PngOptions::default();
    let mut sink = Vec::new();
    let refusals = [
        png(&stack, Rect::new(5, 5, 5, 9), options, &mut sink),
        png(
            &Stack::new(Words::U16, TileSize::DEFAULT, stack.working_space()),
            Rect::new(0, 0, 4, 4),
            options,
            &mut sink,
        ),
        png(
            &stack.clone().with_limits(Limits { decompressed_bytes: 100_000, ..Limits::DEFAULT }),
            Rect::new(0, 0, 4000, 10),
            options,
            &mut sink,
        ),
        png(&stack, Rect::new(0, 0, 40, 40), options, &mut Full { left: 100 }),
    ];
    assert_eq!(refusals[1], Err(WriteError::Stack(StackError::EncodedWords)));
    assert!(matches!(refusals[2], Err(WriteError::PastLimit(_))), "{:?}", refusals[2]);
    assert!(matches!(&refusals[3], Err(WriteError::Io { kind: io::ErrorKind::StorageFull, .. })));
    assert!(sink.is_empty(), "nothing was written for a refusal");
    for refusal in refusals {
        let sentence = refusal.expect_err("refused").to_string();
        assert!(
            sentence.ends_with('.')
                && (sentence.starts_with("Nothing was written") || sentence.starts_with("The file")),
            "{sentence}"
        );
    }
}
