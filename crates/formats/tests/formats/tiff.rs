//! The TIFF writer's files read back: their fields, their profile, and their samples against the PNG writer's and
//! the oracle of linear light.

use std::io::Cursor;

use rocketfactory_colour::{Profile, RgbProfileSpec};
use rocketfactory_core::{Format, Rect, identify};
use rocketfactory_formats::{Depth, Encoding, Level, PngOptions, TiffCompression, TiffOptions, WriteError, png, tiff};

use super::read::{png::read as read_png, tiff::read};
use super::{noisy, stack, written};

#[test]
fn a_tiff_has_its_fields_in_order_and_its_profile() {
    let mut stack = stack();
    let region = Rect::new(0, 0, 90, 70);
    noisy(&mut stack, 0, region, 3);
    let options = TiffOptions::default();
    let bytes = written(|to| tiff(&stack, region, options, to));
    assert_eq!(identify(&bytes), Ok(Format::Tiff));
    let file = read(&bytes);
    let mut sorted = file.order.clone();
    sorted.sort_unstable();
    assert_eq!(file.order, sorted, "tags in ascending order");
    let fields = |tags: &[u16]| tags.iter().map(|t| file.numbers(*t)).collect::<Vec<_>>();
    assert_eq!(
        fields(&[256, 257, 258, 259, 262, 277, 284, 317, 338, 339]),
        [vec![90], vec![70], vec![16; 4], vec![8], vec![2], vec![4], vec![1], vec![2], vec![2], vec![1; 4]]
    );
    assert_eq!(file.numbers(282), [72, 1]);
    let srgb = Profile::matrix_shaper(&RgbProfileSpec::ASSUMED_SRGB).expect("a profile");
    assert_eq!(file.fields[&34_675].2, srgb.bytes(), "the sRGB profile embedded");
    assert_eq!(file.fields[&305].2, b"rocketfactory\0");
    // Uncompressed, eight bits, no alpha: no predictor, three samples, and no extra samples field.
    let plain = TiffOptions { depth: Depth::Eight, alpha: false, compression: TiffCompression::None, ..options };
    let file = read(&written(|to| tiff(&stack, region, plain, to)));
    assert_eq!([258, 259, 277].map(|t| file.numbers(t)), [vec![8; 3], vec![1], vec![3]]);
    assert!(!file.fields.contains_key(&317) && !file.fields.contains_key(&338));
}

#[test]
fn a_tiffs_samples_are_the_pngs_compressed_or_not_and_from_wherever_the_destination_stands() {
    let mut stack = stack();
    let region = Rect::new(-10, -4, 300, 200);
    noisy(&mut stack, 0, region, 6);
    noisy(&mut stack, 1, Rect::new(20, 20, 120, 160), 7);
    let png16 =
        read_png(&written(|to| png(&stack, region, PngOptions { depth: Depth::Sixteen, ..PngOptions::default() }, to)));
    for compression in
        [TiffCompression::None, TiffCompression::Deflate(Level::new(1)), TiffCompression::Deflate(Level::BEST)]
    {
        let options = TiffOptions { compression, ..TiffOptions::default() };
        let file = read(&written(|to| tiff(&stack, region, options, to)));
        assert!(file.samples == png16.samples, "{compression:?}");
    }
    // Written after 101 bytes of something else, its offsets still count from its own start.
    let mut cursor = Cursor::new(vec![7u8; 101]);
    cursor.set_position(101);
    let count = tiff(&stack, region, TiffOptions::default(), &mut cursor).expect("written");
    let all = cursor.into_inner();
    assert_eq!(all.len() as u64, 101 + count);
    assert_eq!(&all[101..], written(|to| tiff(&stack, region, TiffOptions::default(), to)));
}

#[test]
fn a_linear_tiff_keeps_the_working_spaces_light_and_says_so() {
    let mut stack = stack();
    let region = Rect::new(0, 0, 64, 48);
    let id = noisy(&mut stack, 0, region, 12);
    let stored = stack.read(id, region).expect("read");
    let options = TiffOptions { encoding: Encoding::WorkingLinear, ..TiffOptions::default() };
    let file = read(&written(|to| tiff(&stack, region, options, to)));
    let mut most = 0;
    for (pixel, samples) in stored.iter().zip(file.samples.as_chunks::<4>().0) {
        let want = [pixel.r, pixel.g, pixel.b, pixel.a].map(|v| Depth::Sixteen.quantise(v));
        for (got, want) in samples.iter().zip(want) {
            most = most.max((i32::from(*got) - i32::from(want)).abs());
        }
    }
    assert!(most <= 1, "a sample {most} from linear light");
    let profile = &file.fields[&34_675].2;
    let srgb = Profile::matrix_shaper(&RgbProfileSpec::ASSUMED_SRGB).expect("a profile");
    // Its description, in UTF-16 as ICC version 4 keeps text, names it linear.
    let linear: Vec<u8> = "linear".encode_utf16().flat_map(u16::to_be_bytes).collect();
    assert!(profile.as_slice() != srgb.bytes() && profile.windows(12).any(|w| w == linear), "a linear profile");
}

#[test]
fn a_tiff_past_four_gibibytes_is_refused_before_anything_is_written() {
    let stack = stack();
    let options = TiffOptions { compression: TiffCompression::None, ..TiffOptions::default() };
    let mut cursor = Cursor::new(Vec::new());
    let refused = tiff(&stack, Rect::new(0, 0, 30_000, 20_000), options, &mut cursor);
    assert!(matches!(refused, Err(WriteError::FileTooLarge { .. })), "{refused:?}");
    assert!(refused.expect_err("refused").to_string().ends_with("8 bits a sample."));
    assert!(cursor.into_inner().is_empty());
}
