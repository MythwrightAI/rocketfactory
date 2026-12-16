//! What an export to an editor's page asks of the writers (card rocketfactory-91, the open-and-export design): a file
//! handed on in numbered parts, the same byte for byte as written whole; each row told as it is done; the pixels with a
//! sample clipped counted; and, before a byte is written, a raw TIFF's size and each header as the writer will write it.

use std::io::{self, Cursor, Seek, SeekFrom, Write};

use rocketfactory_core::{Rect, linear_to_srgb};
use rocketfactory_formats::{
    Depth, Encoding, Level, Parts, PngOptions, PsdOptions, TiffCompression, TiffOptions, WriteError, png, png_header,
    png_watched, psd, tiff, tiff_size, tiff_watched,
};
use rocketfactory_raster::{BlendMode, Stack};

use super::{noisy, rgba, stack, written};

/// A picture of two layers over 300 by 200, colours past 0 to 1 among them.
fn picture() -> (Stack, Rect) {
    let mut s = stack();
    noisy(&mut s, 0, Rect::new(0, 0, 300, 200), 1);
    noisy(&mut s, 1, Rect::new(40, 30, 260, 170), 2);
    (s, Rect::new(0, 0, 300, 200))
}

/// The parts `write` hands to a [`Parts`] of `size`, in the order handed, and the count `finish` gave.
fn parted(
    size: usize,
    write: impl FnOnce(&mut Parts<&mut dyn FnMut(u32, Vec<u8>) -> io::Result<()>>),
) -> (Vec<(u32, Vec<u8>)>, u32) {
    let mut handed = Vec::new();
    let mut hand = |number: u32, part: Vec<u8>| {
        handed.push((number, part));
        Ok(())
    };
    let mut parts = Parts::new(size, &mut hand as &mut dyn FnMut(u32, Vec<u8>) -> io::Result<()>);
    write(&mut parts);
    let count = parts.finish().expect("finished");
    (handed, count)
}

/// The parts joined by their numbers, each checked to be the size it should.
fn joined(handed: &[(u32, Vec<u8>)], size: usize) -> Vec<u8> {
    let mut sorted: Vec<&(u32, Vec<u8>)> = handed.iter().collect();
    sorted.sort_by_key(|(number, _)| *number);
    for (i, (number, part)) in sorted.iter().enumerate() {
        assert_eq!(*number as usize, i, "every number once");
        assert!(part.len() == size || i == sorted.len() - 1, "part {number} is whole, {} bytes", part.len());
        assert!(!part.is_empty(), "part {number} holds something");
    }
    sorted.iter().flat_map(|(_, part)| part.iter().copied()).collect()
}

#[test]
fn a_file_written_in_parts_and_joined_by_their_numbers_is_the_file_written_whole_byte_for_byte() {
    let (s, canvas) = picture();
    let raw = TiffOptions { compression: TiffCompression::None, ..TiffOptions::default() };
    let deflated = TiffOptions::default();
    let sixteen = PngOptions { depth: Depth::Sixteen, ..PngOptions::default() };
    let whole = [
        ("raw TIFF", written(|to| tiff(&s, canvas, raw, to))),
        ("deflated TIFF", written(|to| tiff(&s, canvas, deflated, to))),
        ("16-bit PNG", written(|to| png(&s, canvas, sixteen, to))),
    ];
    for (name, file) in whole {
        let size = file.len() / 5;
        let (handed, count) = parted(size, |to| {
            match name {
                "raw TIFF" => tiff(&s, canvas, raw, to),
                "deflated TIFF" => tiff(&s, canvas, deflated, to),
                _ => png(&s, canvas, sixteen, to),
            }
            .expect("written");
        });
        assert!(count >= 4 && count as usize == handed.len(), "{name}: {count} parts");
        // Each part after the first as it fills, in order; the first, which the TIFF patches, last.
        let order: Vec<u32> = handed.iter().map(|(number, _)| *number).collect();
        assert_eq!(order, [(1..count).collect::<Vec<u32>>(), vec![0]].concat(), "{name}");
        assert!(joined(&handed, size) == file, "{name}: the parts joined are the file written whole");
    }
}

#[test]
fn a_file_smaller_than_one_part_is_its_first_part_alone() {
    let (s, canvas) = picture();
    let file = written(|to| tiff(&s, canvas, TiffOptions::default(), to));
    let (handed, count) = parted(file.len() + 1, |to| {
        tiff(&s, canvas, TiffOptions::default(), to).expect("written");
    });
    assert_eq!((count, handed.len()), (1, 1));
    assert_eq!(handed[0].0, 0);
    assert!(handed[0].1 == file);
}

#[test]
fn a_file_ending_on_a_parts_edge_hands_no_empty_part() {
    // Three parts' bytes exactly, written in pieces that straddle the edges.
    let bytes: Vec<u8> = (0..96u8).collect();
    let (handed, count) = parted(32, |to| {
        for piece in bytes.chunks(13) {
            to.write_all(piece).expect("written");
        }
    });
    assert_eq!(count, 3);
    assert_eq!(handed.iter().map(|(n, p)| (*n, p.len())).collect::<Vec<_>>(), [(1, 32), (2, 32), (0, 32)]);
    assert_eq!(joined(&handed, 32), bytes);
    // A file of exactly one part.
    let (handed, count) = parted(96, |to| to.write_all(&bytes).expect("written"));
    assert_eq!((count, handed.len(), handed[0].0), (1, 1, 0));
}

#[test]
fn a_seek_anywhere_but_into_the_first_part_or_back_to_the_end_fails_as_the_destination_failing() {
    let (handed, _) = parted(8, |to| {
        to.write_all(&[1; 20]).expect("written");
        assert_eq!(to.stream_position().expect("where it stands"), 20);
        // A patch within the first part, and back to the end, as a TIFF's header is patched.
        assert_eq!(to.seek(SeekFrom::Start(4)).expect("into the first part"), 4);
        to.write_all(&[9; 4]).expect("patched");
        assert_eq!(to.seek(SeekFrom::Start(20)).expect("back to the end"), 20);
        assert_eq!(to.seek(SeekFrom::End(0)).expect("the end"), 20);
        // Into a part already handed on, past the end, or a write over the first part's edge: refused.
        assert!(to.seek(SeekFrom::Start(10)).is_err());
        assert!(to.seek(SeekFrom::Start(21)).is_err());
        assert!(to.seek(SeekFrom::Current(-1)).is_err());
        to.seek(SeekFrom::Start(6)).expect("into the first part");
        assert!(to.write_all(&[7; 4]).is_err(), "a write past the first part's edge");
        to.seek(SeekFrom::End(0)).expect("the end");
    });
    assert_eq!(joined(&handed, 8), [[1, 1, 1, 1, 9, 9, 9, 9].as_slice(), &[1; 12]].concat());
    // The layered writer fills its lengths in all over its file: in parts, it fails as its destination fails. Its
    // parts are no file, so they are dropped, never finished (as `finish` says).
    let (s, canvas) = picture();
    let mut parts = Parts::new(1 << 12, |_: u32, _: Vec<u8>| Ok(()));
    let refused = psd(&s, canvas, PsdOptions { depth: Depth::Eight }, &mut parts);
    assert!(matches!(refused, Err(WriteError::Io { .. })), "{refused:?}");
    drop(parts);
}

#[test]
fn a_part_that_could_not_be_handed_on_is_final_and_an_interruption_is_never_written_twice() {
    // A raw TIFF of one strip of 480,000 bytes, in parts of a fifth of the file: part 2 is handed on midway through the
    // strip, and is interrupted, once. `write_all` retries an `Interrupted`; had it reached it, the strip's bytes would
    // go in twice, and the file come out whole-looking and wrong.
    let (s, canvas) = picture();
    let raw = TiffOptions { compression: TiffCompression::None, depth: Depth::Sixteen, ..TiffOptions::default() };
    let whole = written(|to| tiff(&s, canvas, raw, to));
    let size = whole.len() / 5;
    let (mut handed, mut interrupted) = (Vec::new(), false);
    let mut hand = |number: u32, part: Vec<u8>| {
        if number == 2 && !interrupted {
            interrupted = true;
            return Err(io::Error::new(io::ErrorKind::Interrupted, "the page was busy"));
        }
        handed.push(number);
        drop(part);
        Ok(())
    };
    let mut parts = Parts::new(size, &mut hand);
    let failed = tiff(&s, canvas, raw, &mut parts).expect_err("the writer is told");
    let WriteError::Io { kind, said } = &failed else { panic!("failed as its destination, not {failed}") };
    assert_ne!(*kind, io::ErrorKind::Interrupted, "{said}");
    assert!(said.contains("part 2 of an export could not be handed on"), "{said}");
    // Final: a write, a seek and the finish all give it again, and nothing more is handed on.
    assert!(parts.write(&[0]).is_err());
    assert!(parts.seek(SeekFrom::Start(0)).is_err());
    assert!(parts.finish().is_err());
    assert!(interrupted);
    assert_eq!(handed, [1], "only the part before the interruption was handed on");
}

#[test]
fn a_raw_tiffs_size_is_given_only_within_the_writers_own_4_gib_and_past_it_both_refuse_alike() {
    // Rows past a mebibyte, so every row is a strip of its own: 131,073 pixels of 16-bit RGBA are 1,048,584 bytes. The
    // tallest region within 4 GiB, by the writer's own sum: the samples, nine bytes a strip, the profile and 512.
    let options = TiffOptions { compression: TiffCompression::None, ..TiffOptions::default() };
    let space = rocketfactory_colour::WorkingSpace::LinearSrgb;
    let profile =
        rocketfactory_formats::embedded_profile(space, options.encoding).expect("a profile").bytes().len() as u64;
    let line = 131_073u64 * 8;
    let tallest = (u64::from(u32::MAX) - profile - 512) / (line + 9);
    let region = |height: u64| Rect::new(0, 0, 131_073, height as i32);
    let size = tiff_size(space, region(tallest), options).expect("within").expect("raw");
    assert!(size <= u64::from(u32::MAX), "{size}");
    let past = tiff_size(space, region(tallest + 1), options).expect_err("past");
    assert!(matches!(past, WriteError::FileTooLarge { .. }), "{past}");
    // The writer refuses the same region alike, before it composites or writes anything.
    let s = stack();
    let mut to = Cursor::new(Vec::new());
    assert_eq!(tiff(&s, region(tallest + 1), options, &mut to).expect_err("past").to_string(), past.to_string());
    assert!(to.into_inner().is_empty());
    // The widest region the council tried: refused, where it was given a size.
    let widest = Rect::new(0, 0, i32::MAX, 1_024);
    assert!(matches!(tiff_size(space, widest, options), Err(WriteError::FileTooLarge { .. })));
}

#[test]
fn every_row_is_told_once_in_order_as_it_is_written() {
    let (s, canvas) = picture();
    let expected: Vec<(u32, u32)> = (1..=200).map(|row| (row, 200)).collect();
    let mut told = Vec::new();
    let file = tiff_watched(&s, canvas, TiffOptions::default(), &mut Cursor::new(Vec::new()), &mut |done, of| {
        told.push((done, of));
    })
    .expect("written");
    assert_eq!(told, expected, "TIFF");
    assert!(file.bytes > 0);
    told.clear();
    png_watched(&s, canvas, PngOptions::default(), &mut Cursor::new(Vec::new()), &mut |done, of| told.push((done, of)))
        .expect("written");
    assert_eq!(told, expected, "PNG");
}

#[test]
fn a_sample_is_clipped_only_where_its_nearest_value_is_past_what_the_depth_holds() {
    for depth in [Depth::Eight, Depth::Sixteen] {
        let step = 1.0 / f32::from(depth.most());
        for (value, clips) in [
            (0.0, false),
            (1.0, false),
            (0.5, false),
            (1.0 + 0.4 * step, false),
            (-0.4 * step, false),
            (1.0 + 0.6 * step, true),
            (-0.6 * step, true),
            (1.5, true),
            (f32::NAN, true),
            (f32::INFINITY, true),
            (f32::NEG_INFINITY, true),
        ] {
            assert_eq!(depth.clips(value), clips, "{depth:?} at {value}");
        }
    }
}

#[test]
fn the_pixels_with_a_sample_clipped_are_counted_in_every_encoding_and_by_an_add_blend_past_white() {
    // Four pixels: in range; red past white; red below black; half covered, in range.
    let mut s = stack();
    let id = s.insert(0, "four").expect("inserted");
    let pixels =
        [rgba(0.5, 0.5, 0.5, 1.0), rgba(1.5, 0.25, 0.25, 1.0), rgba(-0.25, 0.5, 0.5, 1.0), rgba(0.25, 0.25, 0.25, 0.5)];
    s.write(id, Rect::new(0, 0, 4, 1), &pixels).expect("written");
    let canvas = Rect::new(0, 0, 4, 1);
    // The oracle: a pixel whose colour, through sRGB's curve, is past what the depth holds.
    let oracle = |depth: Depth| {
        pixels.iter().filter(|p| [p.r, p.g, p.b].iter().any(|v| depth.clips(linear_to_srgb(*v)))).count() as u64
    };
    for depth in [Depth::Eight, Depth::Sixteen] {
        assert_eq!(oracle(depth), 2);
        for alpha in [true, false] {
            for encoding in [Encoding::Srgb, Encoding::WorkingLinear] {
                let options = TiffOptions { depth, alpha, encoding, compression: TiffCompression::None };
                let made = tiff_watched(&s, canvas, options, &mut Cursor::new(Vec::new()), &mut |_, _| {});
                assert_eq!(made.expect("written").clipped, 2, "TIFF {depth:?}, alpha {alpha}, {encoding:?}");
            }
            let options = PngOptions { depth, alpha, level: Level::DEFAULT };
            let made = png_watched(&s, canvas, options, &mut Cursor::new(Vec::new()), &mut |_, _| {});
            assert_eq!(made.expect("written").clipped, 2, "PNG {depth:?}, alpha {alpha}");
        }
    }
    // Two opaque layers added: 0.75 and 0.75 pass white, 0.25 and 0.25 do not.
    let mut s = stack();
    for place in 0..2 {
        let id = s.insert(place, "added").expect("inserted");
        s.write(id, Rect::new(0, 0, 2, 1), &[rgba(0.75, 0.75, 0.75, 1.0), rgba(0.25, 0.25, 0.25, 1.0)])
            .expect("written");
        s.set_blend(id, BlendMode::Add).expect("set");
    }
    let made =
        tiff_watched(&s, Rect::new(0, 0, 2, 1), TiffOptions::default(), &mut Cursor::new(Vec::new()), &mut |_, _| {});
    assert_eq!(made.expect("written").clipped, 1);
}

#[test]
fn a_raw_tiffs_size_is_known_exactly_before_it_is_written_and_a_deflated_ones_is_not() {
    // Among them, strips of an odd number of bytes, each padded to an even place: 999 RGB pixels of 8 bits are 2,997
    // bytes a row, 349 rows a strip, and three strips over 800 rows.
    let mut s = stack();
    noisy(&mut s, 0, Rect::new(0, 0, 1000, 800), 3);
    for rect in [
        Rect::new(0, 0, 1, 1),
        Rect::new(0, 0, 37, 23),
        Rect::new(5, 7, 305, 207),
        Rect::new(0, 0, 1000, 3),
        Rect::new(0, 0, 999, 800),
    ] {
        for depth in [Depth::Eight, Depth::Sixteen] {
            for alpha in [true, false] {
                for encoding in [Encoding::Srgb, Encoding::WorkingLinear] {
                    let options = TiffOptions { depth, alpha, encoding, compression: TiffCompression::None };
                    let file = written(|to| tiff(&s, rect, options, to));
                    let size = tiff_size(s.working_space(), rect, options).expect("a size");
                    assert_eq!(size, Some(file.len() as u64), "{rect:?} {depth:?} alpha {alpha} {encoding:?}");
                }
            }
        }
    }
    let size = tiff_size(s.working_space(), Rect::new(0, 0, 9, 9), TiffOptions::default()).expect("asked");
    assert_eq!(size, None, "deflated: known once written");
}

#[test]
fn the_header_a_png_is_asked_of_before_it_is_written_is_the_one_it_writes() {
    let (s, _) = picture();
    for (rect, depth, alpha) in
        [(Rect::new(0, 0, 300, 200), Depth::Sixteen, true), (Rect::new(10, 10, 47, 33), Depth::Eight, false)]
    {
        let options = PngOptions { depth, alpha, level: Level::DEFAULT };
        let file = written(|to| png(&s, rect, options, to));
        let h = png_header(rect, options);
        let mut ihdr = h.width.to_be_bytes().to_vec();
        ihdr.extend(h.height.to_be_bytes());
        ihdr.extend([h.bit_depth, h.colour_type, h.compression, h.filter, h.interlace]);
        assert_eq!(&file[16..29], ihdr.as_slice(), "{rect:?} {depth:?} alpha {alpha}");
    }
}
