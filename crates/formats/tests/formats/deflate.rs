//! Deflate and zlib's stream held to hand-worked bytes, and to an inflater written apart from them.

use rocketfactory_formats::{Deflater, Level, Zlib, zlib};

use super::noise;
use super::read::inflate::{inflate, unzlib};

#[test]
fn small_streams_are_the_bytes_worked_by_hand() {
    // Nothing, stored: the header for level 0, an empty last stored block, the Adler-32 of nothing (1).
    assert_eq!(zlib(b"", Level::STORED), [0x78, 0x01, 0x01, 0x00, 0x00, 0xFF, 0xFF, 0, 0, 0, 1]);
    // "a" stored: one byte, its length and complement, then Adler-32 0x00620062.
    assert_eq!(zlib(b"a", Level::STORED), [0x78, 0x01, 0x01, 0x01, 0x00, 0xFE, 0xFF, 0x61, 0x00, 0x62, 0x00, 0x62]);
    // "a" at level 6 takes the fixed codes, 18 bits: last, type 1, the code of 97 (10010001), the end (0000000).
    assert_eq!(zlib(b"a", Level::DEFAULT), [0x78, 0x9C, 0x4B, 0x04, 0x00, 0x00, 0x62, 0x00, 0x62]);
    // The header's level bits: 0 and 1 say fastest, 2 to 5 fast, 6 default, 7 to 9 smallest.
    let headers: Vec<[u8; 2]> = (0..=9).map(|l| zlib(b"", Level::new(l))[..2].try_into().expect("two")).collect();
    assert_eq!(headers[0], [0x78, 0x01]);
    assert_eq!(headers[3], [0x78, 0x5E]);
    assert_eq!(headers[6], [0x78, 0x9C]);
    assert_eq!(headers[9], [0x78, 0xDA]);
    assert_eq!(Level::new(200), Level::BEST);
}

/// Inputs that reach every part of the compressor.
fn inputs() -> Vec<(&'static str, Vec<u8>)> {
    let mut random = noise(5);
    let bytes: Vec<u8> = (0..70_000).map(|_| (random() * 256.0) as u8).collect();
    let text = b"the factory runs the editors the agents put together from the handles. ".repeat(900);
    let mut mixed = Vec::new();
    for i in 0..40_000u32 {
        mixed.extend(if i % 7 == 0 {
            bytes[i as usize % 1000..i as usize % 1000 + 9].to_vec()
        } else {
            vec![(i % 13) as u8]
        });
    }
    // Symbols at Fibonacci frequencies: an unlimited Huffman code would need more than 15 bits.
    let mut skewed = Vec::new();
    let (mut a, mut b) = (1usize, 1usize);
    for symbol in 0..26u8 {
        skewed.extend(std::iter::repeat_n(symbol * 9, a));
        (a, b) = (b, a + b);
    }
    let mut shuffle = noise(9);
    for i in (1..skewed.len()).rev() {
        skewed.swap(i, (shuffle() * (i + 1) as f32) as usize % (i + 1));
    }
    vec![
        ("nothing", Vec::new()),
        ("one byte", vec![42]),
        ("every byte", (0..=255).collect()),
        ("one byte repeated", vec![7; 100_000]),
        ("random", bytes),
        ("text", text),
        ("mixed", mixed),
        ("skewed", skewed),
    ]
}

#[test]
fn every_level_inflates_to_its_input() {
    for (name, data) in inputs() {
        for level in 0..=9 {
            let stream = zlib(&data, Level::new(level));
            let (out, kinds) = unzlib(&stream);
            assert!(out == data, "{name} at level {level}");
            if level == 0 {
                assert_eq!((kinds.0[1], kinds.0[2]), (0, 0), "{name}: level 0 stores");
            }
            // Never more than stored: five bytes a block at most, a block every 16,384 tokens and every mebibyte
            // piece and one more at the end, and the header and checksum.
            let n = data.len();
            assert!(
                stream.len() <= n + 5 * (n.div_ceil(16_384) + n.div_ceil(1 << 20) + 2) + 6,
                "{name} at level {level}"
            );
        }
    }
}

#[test]
fn each_kind_of_block_is_chosen_where_it_is_smallest() {
    let inputs = inputs();
    let find = |name: &str| &inputs.iter().find(|(n, _)| *n == name).expect("an input").1;
    let (_, random) = unzlib(&zlib(find("random"), Level::DEFAULT));
    assert!(random.0[0] > 0, "random bytes are stored: {random:?}");
    let (_, text) = unzlib(&zlib(find("text"), Level::DEFAULT));
    assert!(text.0[2] > 0, "text takes codes made for it: {text:?}");
    let text_size = zlib(find("text"), Level::DEFAULT).len();
    assert!(text_size * 50 < find("text").len(), "repeated text is small: {text_size}");
}

#[test]
fn a_stream_is_the_same_however_its_input_is_given() {
    // Past a mebibyte, so matching carries its window from one piece to the next.
    let mut random = noise(3);
    let data: Vec<u8> =
        (0..1_300_000u32).map(|i| if i % 3000 < 2000 { (i % 251) as u8 } else { (random() * 4.0) as u8 }).collect();
    let whole = zlib(&data, Level::DEFAULT);
    let mut stream = Zlib::new(Level::DEFAULT);
    let mut bytes = Vec::new();
    for piece in data.chunks(77_777) {
        stream.write(piece);
        bytes.extend(stream.take());
    }
    bytes.extend(stream.finish());
    assert_eq!(bytes, whole);
    assert!(unzlib(&whole).0 == data);
    // A raw deflate stream alone.
    let mut deflater = Deflater::new(Level::new(4));
    deflater.write(&data[..5000]);
    let mut raw = deflater.take();
    raw.extend(deflater.finish());
    assert!(inflate(&raw).0 == data[..5000]);
}
