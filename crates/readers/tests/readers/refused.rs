//! What the readers refuse: every prefix of a file, each rule broken on purpose, and the limits.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Limits, Rect};
use rocketfactory_formats::limits::{PngLimits, Refused};
use rocketfactory_formats::{Crc32, Depth, PngOptions, PsdOptions, TiffOptions, png, psd, tiff};
use rocketfactory_raster::Stack;
use rocketfactory_readers::{ReadError, ReadOptions, read};

use super::{noisy, options, stack, written};

fn small() -> (Stack, Rect) {
    let mut s = stack(WorkingSpace::LinearSrgb);
    let id = noisy(&mut s, 0, Rect::new(0, 0, 12, 9), 3);
    s.add_mask(id, rocketfactory_raster::MaskDepth::U8, true).expect("masked");
    s.fill_mask(id, Rect::new(2, 2, 6, 6), 0.3).expect("filled");
    (s, Rect::new(0, 0, 12, 9))
}

/// One file of each kind the writers make, small.
fn files() -> Vec<(&'static str, Vec<u8>)> {
    let (s, canvas) = small();
    vec![
        ("png 8", written(|to| png(&s, canvas, PngOptions { depth: Depth::Eight, ..PngOptions::default() }, to))),
        ("png 16", written(|to| png(&s, canvas, PngOptions { depth: Depth::Sixteen, ..PngOptions::default() }, to))),
        ("tiff", written(|to| tiff(&s, canvas, TiffOptions::default(), to))),
        ("psd 8", written(|to| psd(&s, canvas, PsdOptions { depth: Depth::Eight }, to))),
        ("psd 16", written(|to| psd(&s, canvas, PsdOptions { depth: Depth::Sixteen }, to))),
    ]
}

/// A refusal is one sentence: it begins as a refusal does and ends with a full stop.
fn sentence(error: &ReadError) {
    let said = error.to_string();
    assert!(said.ends_with('.') && said.chars().next().is_some_and(char::is_uppercase), "{said}");
    assert!(!said.contains('\n'), "{said}");
}

#[test]
fn every_prefix_of_every_file_is_refused_in_a_sentence_and_the_whole_is_read() {
    for (name, file) in files() {
        assert!(read(&file, &options(WorkingSpace::LinearSrgb)).is_ok(), "{name} whole");
        for end in 0..file.len() {
            match read(&file[..end], &options(WorkingSpace::LinearSrgb)) {
                Ok(_) => panic!("{name} cut at {end} of {} was read", file.len()),
                Err(error) => sentence(&error),
            }
        }
    }
}

#[test]
fn a_file_of_no_allowed_format_is_refused_by_the_allowlist() {
    let error = read(b"GIF89a....", &ReadOptions::default()).expect_err("no such format");
    assert!(matches!(error, ReadError::NotAllowed(_)), "{error}");
    sentence(&error);
}

/// The PNG with its IHDR's byte `at` (from the chunk's data) made `value`, its checksum made again.
fn png_header(at: usize, value: u8) -> Vec<u8> {
    let (_, mut file) = files().remove(0);
    file[16 + at] = value;
    let crc = Crc32::new().update(&file[12..29]).value();
    file[29..33].copy_from_slice(&crc.to_be_bytes());
    file
}

/// The PNG with a chunk put after IHDR.
fn png_with(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let (_, file) = files().remove(0);
    let mut out = file[..33].to_vec();
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    out.extend(Crc32::new().update(kind).update(data).value().to_be_bytes());
    out.extend(&file[33..]);
    out
}

fn refused(file: &[u8]) -> ReadError {
    let error = read(file, &options(WorkingSpace::LinearSrgb)).expect_err("refused");
    sentence(&error);
    error
}

#[test]
fn a_png_that_breaks_a_rule_is_refused_for_its_own_reason() {
    let (_, mut crc) = files().remove(0);
    crc[30] ^= 1;
    assert!(matches!(refused(&crc), ReadError::Corrupt { what, .. } if what.contains("checksum")));
    let interlaced = refused(&png_header(12, 1));
    assert!(matches!(interlaced, ReadError::Refused(Refused::NotYet { what: "interlace method", .. })), "{interlaced}");
    let depth = refused(&png_header(8, 7));
    assert!(matches!(depth, ReadError::Refused(Refused::Invalid { .. })), "{depth}");
    let icc = refused(&png_with(b"iCCP", b"name\0\0xyz"));
    assert!(matches!(icc, ReadError::Refused(Refused::NotYet { .. })), "{icc}");
    let critical = refused(&png_with(b"ABCD", b""));
    assert!(
        matches!(critical, ReadError::Unread { what: "critical chunk", name: [b'A', b'B', b'C', b'D'], .. }),
        "{critical}"
    );
    let gamma = refused(&png_with(b"gAMA", &100_000u32.to_be_bytes()));
    assert!(matches!(gamma, ReadError::Refused(Refused::NotYet { .. })), "{gamma}");
    // An ancillary chunk nothing reads is passed over.
    assert!(read(&png_with(b"tEXt", b"Comment\0hello"), &ReadOptions::default()).is_ok());
}

#[test]
fn a_png_past_its_limits_is_refused_before_its_image_data_is_inflated() {
    let (_, file) = files().remove(0);
    let tight = ReadOptions { png: PngLimits { pixels: 100, ..PngLimits::DEFAULT }, ..ReadOptions::default() };
    let error = read(&file, &tight).expect_err("past the pixels");
    assert!(matches!(error, ReadError::Refused(Refused::Limit(_))), "{error}");
    let inflated = ReadOptions { png: PngLimits { inflated: 64, ..PngLimits::DEFAULT }, ..ReadOptions::default() };
    assert!(matches!(read(&file, &inflated), Err(ReadError::Refused(Refused::Limit(_)))));
    // And the stack's own limits hold what the read makes.
    let stack = ReadOptions { limits: Limits { pixels: 50, ..Limits::DEFAULT }, ..ReadOptions::default() };
    assert!(read(&file, &stack).is_err());
}

#[test]
fn a_tiff_or_layered_document_that_breaks_a_rule_is_refused_for_its_own_reason() {
    let all = files();
    let tiff = &all[2].1;
    let psd8 = &all[3].1;
    // The layered document's version made 2, the large-document variant: allowed, not read yet.
    let mut large = psd8.clone();
    large[5] = 2;
    assert!(matches!(refused(&large), ReadError::Refused(Refused::NotYet { .. })));
    // Its colour mode made CMYK.
    let mut cmyk = psd8.clone();
    cmyk[25] = 4;
    assert!(matches!(refused(&cmyk), ReadError::Refused(Refused::NotYet { .. })));
    // A TIFF whose first directory is said to be past its end.
    let mut far = tiff.clone();
    far[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(refused(&far), ReadError::Truncated { .. }));
}

#[test]
fn png_counts_split_image_data_and_keeps_the_previous_row_across_bands() {
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        file.extend((data.len() as u32).to_be_bytes());
        file.extend(kind);
        file.extend(data);
        file.extend(Crc32::new().update(kind).update(data).value().to_be_bytes());
    };
    chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 1, 1, 8, 0, 0, 0, 0]);
    let mut rows = vec![0, 255];
    for _ in 0..256 {
        rows.extend([2, 0]);
    }
    let len = rows.len() as u16;
    let mut z = vec![0x78, 1, 1];
    z.extend(len.to_le_bytes());
    z.extend((!len).to_le_bytes());
    z.extend(&rows);
    z.extend(rocketfactory_formats::Adler32::new().update(&rows).value().to_be_bytes());
    for byte in &z {
        chunk(b"IDAT", &[*byte]);
    }
    chunk(b"IEND", &[]);
    let mut opts = ReadOptions::default();
    opts.png.compressed = z.len() as u64;
    let stack = read(&file, &opts).expect("including header and checksum split across chunks");
    let last = stack.read(stack.layers()[0].id(), Rect::new(0, 256, 1, 257)).unwrap();
    assert_eq!(last[0].r, 1.0);
    opts.png.compressed -= 1;
    let err = read(&file, &opts).unwrap_err();
    assert!(matches!(err, ReadError::Refused(Refused::Limit(_))), "{err}");
    sentence(&err);
}
