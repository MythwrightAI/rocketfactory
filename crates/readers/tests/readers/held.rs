//! What a read keeps, and what it gives: the canvas its header says, the samples' buffer reserved once and no more than
//! the file's bytes can fill, and a file's deflated strips inflated one after another into that one buffer, each
//! checked from where it begins (card rocketfactory-91, the open-and-export design's conditions 5 and 6).

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::Rect;
use rocketfactory_formats::{Adler32, Depth, PngOptions, PsdOptions, TiffOptions, png, psd, tiff};
use rocketfactory_readers::psd::unpacked_at_most;
use rocketfactory_readers::{ReadError, inflate, read, read_sized, tiff::reserved};

use super::built::{Layer, document, flat, information, longs, short, tiff as built_tiff};
use super::work::Bits;
use super::{noisy, options, stack, written};

/// What a stream of fixed codes is made of: a byte as it is, or `length` bytes copied from `distance` back.
enum Code {
    Byte(u8),
    Copy { length: u16, distance: u16 },
}

/// The fixed code of `symbol`, `n` bits put the highest first, as deflate puts a code (and unlike its other numbers).
fn code(bits: &mut Bits, symbol: u32, n: usize) {
    bits.put(symbol.reverse_bits() >> (32 - n), n);
}

/// A zlib stream of one block of the fixed codes, then its Adler-32 over `makes`, what the codes make. Lengths are 3 to
/// 10 and distances 1 to 4, which take no extra bits.
fn fixed(codes: &[Code], makes: &[u8]) -> Vec<u8> {
    let mut bits = Bits::default();
    bits.put(0b011, 3);
    for c in codes {
        match *c {
            Code::Byte(b) => code(&mut bits, 0x30 + u32::from(b), 8),
            Code::Copy { length, distance } => {
                assert!((3..=10).contains(&length) && (1..=4).contains(&distance), "a code with no extra bits");
                code(&mut bits, u32::from(length) - 3 + 1, 7);
                code(&mut bits, u32::from(distance) - 1, 5);
            }
        }
    }
    code(&mut bits, 0, 7);
    let mut out = vec![0x78, 0x01];
    out.extend(bits.bytes);
    out.extend(Adler32::new().update(makes).value().to_be_bytes());
    out
}

/// A grey TIFF a pixel wide and eight rows tall, deflated in two strips of four rows, `first` and `second`.
fn two_strips(first: &[u8], second: &[u8]) -> Vec<u8> {
    let data = [first, second].concat();
    built_tiff(
        &data,
        vec![
            longs(256, &[1]),
            longs(257, &[8]),
            short(258, 8),
            short(259, 8),
            short(262, 1),
            longs(273, &[8, 8 + first.len() as u32]),
            longs(278, &[4]),
            longs(279, &[first.len() as u32, second.len() as u32]),
        ],
    )
}

#[test]
fn a_second_strip_that_reaches_back_past_its_own_start_into_the_first_is_refused_as_corrupt() {
    let bytes = [10u8, 20, 30, 40];
    let first = fixed(&bytes.map(Code::Byte), &bytes);
    // The control: the second strip makes the same four bytes as its own, and the file is read.
    let own = two_strips(&first, &first);
    let stack = read(&own, &options(WorkingSpace::LinearSrgb)).expect("two strips of their own bytes are read");
    assert_eq!(stack.layers().len(), 1);
    // The council's file: the second strip makes its four bytes by copying the four before it, which are the first
    // strip's. Its checksum is right for what that would make. Inflated into one buffer with the checks counted from
    // the buffer's start, it would be read as the same picture, without a word.
    let back = fixed(&[Code::Copy { length: 4, distance: 4 }], &bytes);
    let reaching = two_strips(&first, &back);
    let error = read(&reaching, &options(WorkingSpace::LinearSrgb)).expect_err("refused");
    assert!(
        matches!(error, ReadError::Corrupt { what: "compressed data reaches back past its start", .. }),
        "refused for reaching back, not for {error}"
    );
    // Alone, the same stream is refused for the same reason.
    let alone = inflate::zlib(&back, 4, "TIFF").expect_err("refused");
    assert_eq!(alone.to_string(), error.to_string());
}

#[test]
fn a_stream_inflated_onto_a_buffer_is_checked_from_where_it_begins_and_a_refused_one_leaves_the_buffer_as_it_was() {
    let before = vec![1u8, 2, 3];
    // Two bytes, then three copied from two back: 7 8 7 8 7. Its room, its final length and its checksum are its
    // own, the five bytes against five expected, though the buffer holds eight; counted from the buffer's start, each
    // of the three would refuse it.
    let makes = [7u8, 8, 7, 8, 7];
    let stream = fixed(&[Code::Byte(7), Code::Byte(8), Code::Copy { length: 3, distance: 2 }], &makes);
    let mut out = before.clone();
    let (taken, laid) = inflate::zlib_into(&stream, &mut out, 5, "the test").expect("inflated onto the buffer");
    assert_eq!(out, [&before[..], &makes].concat());
    assert_eq!((taken, laid), (stream.len(), 0));
    assert_eq!(inflate::zlib(&stream, 5, "the test").expect("alone").bytes, makes);
    // Each check refuses as it would alone, and the buffer is cut back to where it stood.
    let reaching = fixed(&[Code::Byte(9), Code::Copy { length: 3, distance: 2 }], &[9, 0, 9, 0]);
    let longer = fixed(&[Code::Byte(7), Code::Byte(8), Code::Copy { length: 3, distance: 2 }], &makes);
    let wrong_sum = fixed(&[Code::Byte(7), Code::Byte(8), Code::Copy { length: 3, distance: 2 }], &[0; 5]);
    for (stream, expected, what) in [
        (&reaching, 4, "compressed data reaches back past its start"),
        (&longer, 4, "compressed data inflates to more bytes than its header says it holds"),
        (&longer, 6, "compressed data inflates to fewer bytes than its header says it holds"),
        (&wrong_sum, 5, "compressed data's checksum does not match what it inflates to"),
    ] {
        let mut out = before.clone();
        let error = inflate::zlib_into(stream, &mut out, expected, "the test").expect_err("refused");
        assert!(matches!(error, ReadError::Corrupt { what: said, .. } if said == what), "{what}: refused for {error}");
        assert_eq!(out, before, "{what}: the buffer as it was");
    }
}

#[test]
fn samples_are_reserved_no_more_than_their_stored_bytes_can_make_and_never_past_the_image() {
    let image = 8192u64 * 8192 * 8;
    // (declared, the strips' stored bytes, deflated, reserved)
    let cases: [(u64, &[u32], bool, u64); 8] = [
        // A small file that declares an 8192² 16-bit image: what its strips can make, not 512 MiB.
        (image, &[100], true, 103_200),
        (image, &[100; 4], true, 412_800),
        (image, &[100], false, 100),
        // Strips that can fill the image: the image, whole, once.
        (image, &[1 << 20; 512], true, image),
        (image, &[1 << 20; 600], false, image),
        (1_000, &[300, 300], false, 600),
        (1_000, &[], true, 0),
        // Counts no sum can hold: the image, never a wrapped number.
        (image, &[u32::MAX; 8], true, image),
    ];
    for (declared, counts, deflated, want) in cases {
        assert_eq!(reserved(declared, counts, deflated), want, "{declared} declared, {counts:?}, deflated {deflated}");
    }
    // A layered document's PackBits-coded rows likewise: no more than 64 bytes a byte the file holds after their count
    // table, and never past the plane. (declared row lengths, the bytes left, the plane, reserved)
    let rows: [(&[u16], usize, usize, usize); 7] = [
        (&[2; 8192], 1 << 20, 8192 * 8192, 1_048_576),
        (&[16_384; 8192], usize::MAX, 8192 * 8192, 8192 * 8192),
        (&[], 100, 100, 0),
        (&[u16::MAX; 4], usize::MAX, usize::MAX, 4 * 64 * usize::from(u16::MAX)),
        // Counts declared past what is left: reserved from what is left. Codex's table of 8,192 rows of 128 with no
        // coded bytes after it reserves nothing, where from the counts it would be the whole 64 MiB plane.
        (&[128; 8192], 0, 8192 * 8192, 0),
        (&[128; 8192], 100, 8192 * 8192, 6_400),
        (&[128; 8192], 1 << 20, 8192 * 8192, 8192 * 8192),
    ];
    for (counts, left, size, want) in rows {
        assert_eq!(unpacked_at_most(size, counts, left), want, "{} rows, {left} left, a plane of {size}", counts.len());
    }
    // Such a file is refused when read, having taken only that.
    let small = built_tiff(
        &[0x78, 0x01, 0, 0],
        vec![
            longs(256, &[8192]),
            longs(257, &[8192]),
            (258, 3, 4, [16u16; 4].iter().flat_map(|b| b.to_le_bytes()).collect()),
            short(259, 8),
            short(262, 2),
            longs(273, &[8]),
            short(277, 4),
            longs(278, &[8192]),
            longs(279, &[4]),
            short(338, 2),
        ],
    );
    assert!(read(&small, &options(WorkingSpace::LinearSrgb)).is_err());
}

#[test]
fn a_picture_is_read_with_the_canvas_its_header_gives_even_where_a_layer_hangs_over_it() {
    let mut s = stack(WorkingSpace::LinearSrgb);
    noisy(&mut s, 0, Rect::new(0, 0, 70, 45), 1);
    let canvas = Rect::new(0, 0, 70, 45);
    let at = options(WorkingSpace::LinearSrgb);
    let files = [
        ("PNG", written(|to| png(&s, canvas, PngOptions::default(), to))),
        ("TIFF", written(|to| tiff(&s, canvas, TiffOptions::default(), to))),
        ("layered", written(|to| psd(&s, canvas, PsdOptions { depth: Depth::Sixteen }, to))),
    ];
    for (format, file) in files {
        let opened = read_sized(&file, &at).expect("read");
        assert_eq!((opened.width, opened.height), (70, 45), "{format}");
        assert_eq!(opened.stack.layers().len(), read(&file, &at).expect("read").layers().len(), "{format}: one path");
    }
    // A layered document whose header says one pixel wide, its layer two: the canvas is the header's, and the layer is
    // read whole, hanging over it.
    let mut narrow = document(&information(&Layer::plain(), 1), &[], 3);
    narrow[18..22].copy_from_slice(&1u32.to_be_bytes());
    let opened = read_sized(&narrow, &at).expect("read");
    assert_eq!((opened.width, opened.height), (1, 1));
    let layer = opened.stack.read(opened.stack.layers()[0].id(), Rect::new(0, 0, 2, 1)).expect("read");
    assert!(layer[1].a > 0.0, "the pixel past the canvas is kept: {layer:?}");
}

#[test]
fn coded_rows_declared_past_what_the_file_holds_are_refused_as_a_coded_row_cut_short_on_both_paths() {
    let truncated = |bytes: &[u8]| match read(bytes, &options(WorkingSpace::LinearSrgb)) {
        Err(ReadError::Truncated { what, .. }) => what,
        other => panic!("refused as cut short, not {other:?}"),
    };
    // A layer's red channel, two pixels in one coded row: its count says 3 bytes, a header and two, and 3 are there;
    // then the same count with one byte, and with none.
    for (coded, read_whole) in [(vec![1u8, 200, 100], true), (vec![1, 200], false), (vec![], false)] {
        let red = [vec![0, 1], 3u16.to_be_bytes().to_vec(), coded].concat();
        let file = document(&information(&Layer { red: Some(red), ..Layer::plain() }, 1), &[], 3);
        if read_whole {
            read(&file, &options(WorkingSpace::LinearSrgb)).expect("a coded channel whole is read");
        } else {
            assert_eq!(truncated(&file), "coded row");
        }
    }
    // A document of no layers, its composite coded: cut within its last coded row, and cut after its count table.
    let file = flat(3, true);
    read(&file, &options(WorkingSpace::LinearSrgb)).expect("whole");
    assert_eq!(truncated(&file[..file.len() - 1]), "coded row");
    let table = file.len() - flat_coded_bytes();
    assert_eq!(truncated(&file[..table]), "coded row");
}

/// The coded bytes of `flat(3, true)`'s composite: nine rows, the first two of each channel a header and five bytes, the
/// last a header and one.
const fn flat_coded_bytes() -> usize {
    3 * (6 + 6 + 2)
}

#[test]
fn spare_bytes_between_raw_rgb_rows_are_refused_even_without_final_padding() {
    let image = |data: &[u8]| {
        built_tiff(
            data,
            vec![
                longs(256, &[3]),
                longs(257, &[4]),
                longs(258, &[8, 8, 8]),
                short(262, 2),
                longs(273, &[8]),
                short(277, 3),
                longs(278, &[4]),
                longs(279, &[data.len() as u32]),
            ],
        )
    };
    let mut data = Vec::new();
    for row in 0..4 {
        data.extend([row; 9]);
        data.extend([255; 3]);
    }
    for len in [48, 45, 39] {
        let err = read(&image(&data[..len]), &Default::default()).unwrap_err();
        assert!(matches!(err, ReadError::Corrupt { format: "TIFF", .. }), "{err}");
        assert!(err.to_string().contains("padding between rows"));
    }
    for len in [36, 38] {
        read(&image(&[1; 38][..len]), &Default::default()).expect("no room to pad each gap");
    }
}
