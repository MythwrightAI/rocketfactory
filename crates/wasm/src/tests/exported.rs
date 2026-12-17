//! `raster.document.export`: its line, its compression and its word on opening again, all before a byte is written;
//! the file joined from its parts, byte for byte, and opened again; a writer that fails partway; the clipped count.

use std::collections::BTreeMap;
use std::io::{Cursor, Error};

use crate::exporting::{Asked, EXPORT, MOST_EXPORT, Plan, Reopen, export, plan};
use crate::opening::{FILE_CAP, MIB, read_options};
use rocketfactory_core::HandleRegistry;
use rocketfactory_core::Rect;
use rocketfactory_formats::{TiffCompression, Written, png_watched, tiff_watched};
use rocketfactory_raster::BlendMode;
use rocketfactory_readers::read_sized;
use rocketfactory_session::{HANDLES, Session};

use super::{adopted, empty, empty_stack, picture, rgba};
use rocketfactory_raster::Stack;

/// The plan of `line` for a document of `width` × `height` whose pixels are never read.
fn planned(width: u32, height: u32, line: &str) -> Result<Plan, String> {
    plan(&adopted(empty(), width, height), line)
}

/// `plan` exported in parts of `size`, each kept by its number; the export's result, and the parts handed on.
fn parted(session: &Session, plan: &Plan, size: usize, most: u64) -> (Result<Written, String>, BTreeMap<u32, Vec<u8>>) {
    let mut parts = BTreeMap::new();
    let hand = |number, bytes| {
        assert!(parts.insert(number, bytes).is_none(), "part {number} handed on twice");
        Ok(())
    };
    let made = export(session, plan, size, most, hand, &mut |_, _| {}).map(|made| made.written);
    (made, parts)
}

#[test]
fn the_export_is_a_handle_of_the_workers_alone_and_its_line_is_read_by_the_sessions_rules() {
    let mut registry = HandleRegistry::new();
    registry.register(EXPORT).expect("a handle the registry takes");
    assert!(HANDLES.iter().all(|handle| handle.id != EXPORT.id), "the session does not list it");
    assert_eq!(
        plan(&Session::default(), "raster.document.export").err().as_deref(),
        Some("No document is open: open one first.")
    );
    for (line, refused) in [
        ("raster.document.export depth=12", r#""12" is not a value raster.document.export's depth takes."#),
        ("raster.document.export format=gif", r#""gif" is not a value raster.document.export's format takes."#),
        (
            "raster.layer.opacity opacity=1",
            "raster.layer.opacity is not raster.document.export: a line is read against the handle it names.",
        ),
        (
            "raster.document.export format=png encoding=linear",
            "A PNG is written in sRGB: linear light is offered for a TIFF only.",
        ),
        (
            "raster.document.export format=png compression=raw",
            "A PNG is always deflated: compression is chosen for a TIFF only.",
        ),
    ] {
        assert_eq!(planned(64, 64, line).err().as_deref(), Some(refused), "{line}");
    }
}

#[test]
fn a_tiff_is_raw_where_its_raw_size_fits_under_the_cap_and_deflated_past_it_and_the_panel_says_why() {
    // At 8192 square, 16-bit RGBA: 512 MiB of samples, raw, and it opens again.
    let square = planned(8192, 8192, "raster.document.export").expect("planned");
    let Asked::Tiff(options) = square.asked else { panic!("a TIFF") };
    let raw = square.raw.expect("a raw size");
    assert!(options.compression == TiffCompression::None && raw > 512 * MIB && raw <= FILE_CAP, "{raw}");
    assert_eq!((square.compression.as_str(), square.reopen), ("Raw, 512 MiB.", Reopen::Opens));
    // At 11,000 square: raw would be 923 MiB, so deflated; and its 923 MiB of samples pass the reader's 768.
    let large = planned(11_000, 11_000, "raster.document.export").expect("planned");
    assert!(matches!(large.asked, Asked::Tiff(options) if options.compression != TiffCompression::None));
    assert_eq!(large.compression, "Deflated: raw would be 923 MiB, past the 520 MiB this editor opens.");
    let Reopen::WillNot(said) = &large.reopen else { panic!("{:?}", large.reopen) };
    assert!(said.starts_with("This editor will not be able to open this file again: "), "{said}");
    // An 8-bit RGB TIFF of the same is small enough to go raw.
    let small = planned(11_000, 11_000, "raster.document.export depth=8 alpha=false").expect("planned");
    assert_eq!((small.compression.as_str(), small.reopen), ("Raw, 346 MiB.", Reopen::Opens));
}

#[test]
fn whether_a_file_opens_again_is_the_readers_own_word_will_not_or_may_not_before_it_is_written() {
    // 8192 × 10,000, 16-bit RGBA: 625 MiB of samples, within the reader's 768. Raw, its known size passes the cap: will
    // not. Deflated or a PNG, only the finished size can say: may not.
    let raw = planned(8192, 10_000, "raster.document.export compression=raw").expect("planned");
    assert_eq!(
        raw.reopen,
        Reopen::WillNot(
            "This editor will not be able to open this file again: it will be 625 MiB, past the 520 MiB a file may \
             be here."
                .to_owned()
        )
    );
    for line in ["raster.document.export compression=deflate", "raster.document.export format=png"] {
        let Reopen::MayNot(said) = planned(8192, 10_000, line).expect("planned").reopen else { panic!("{line}") };
        assert!(said.contains("625 MiB of samples") && said.contains("520 MiB"), "{said}");
    }
    // The reader's PNG limit at its edge: 8192 × 12,288 16-bit RGBA is exactly 768 MiB of samples, and over the limit
    // by its 12,288 filter bytes; a row fewer is within it, and may not open only for its size.
    let Reopen::WillNot(said) = planned(8192, 12_288, "raster.document.export format=png").expect("p").reopen else {
        panic!("will not")
    };
    assert!(said.starts_with("This editor will not be able to open this file again: "), "{said}");
    assert!(8192 * 12_288 * 8 == 768 * MIB && 12_288 * (1 + 8192 * 8) > read_options().png.inflated);
    let fewer = planned(8192, 12_287, "raster.document.export format=png").expect("planned");
    assert!(matches!(fewer.reopen, Reopen::MayNot(_)), "{:?}", fewer.reopen);
}

#[test]
fn a_raw_tiff_known_to_pass_the_most_an_export_may_be_is_refused_before_a_byte_is_written() {
    // 12,000 square, 16-bit RGBA: 1,152,000,000 bytes of samples raw, past 1 GiB.
    let refused = planned(12_000, 12_000, "raster.document.export compression=raw").expect_err("refused");
    assert_eq!(
        refused,
        "A raw TIFF of this picture would be 1099 MiB, past the 1 GiB an export may be here: choose deflate."
    );
    assert_eq!(MOST_EXPORT, 1 << 30);
    // Left to choose, it is deflated, and said to be.
    assert!(planned(12_000, 12_000, "raster.document.export").expect("planned").compression.starts_with("Deflated"));
}

#[test]
fn an_export_joined_from_its_parts_is_the_file_the_writer_writes_byte_for_byte_and_opens_again() {
    let canvas = Rect::new(0, 0, 301, 203);
    // A layer hanging over the canvas: only the canvas is written.
    let session = adopted(picture(Rect::new(-20, -10, 330, 240)), 301, 203);
    let stack = session.document().expect("open").stack();
    for line in [
        "raster.document.export compression=raw",
        "raster.document.export compression=deflate alpha=false",
        "raster.document.export depth=8 encoding=linear",
        "raster.document.export format=png",
        "raster.document.export format=png depth=8 alpha=false",
    ] {
        let plan = plan(&session, line).expect("planned");
        let mut whole = Cursor::new(Vec::new());
        let mut rows = Vec::new();
        let written = match plan.asked {
            Asked::Tiff(options) => tiff_watched(stack, canvas, options, &mut whole, &mut |_, _| {}),
            Asked::Png(options) => png_watched(stack, canvas, options, &mut whole, &mut |_, _| {}),
        }
        .expect("written whole");
        // Parts of 4 KiB, so every file spans many of them, part 0 last.
        let mut parts = BTreeMap::new();
        let mut order = Vec::new();
        let made = export(
            &session,
            &plan,
            4096,
            MOST_EXPORT,
            |number, bytes| {
                order.push(number);
                parts.insert(number, bytes);
                Ok(())
            },
            &mut |done, all| rows.push((done, all)),
        )
        .expect("exported");
        assert!(order.len() >= 4 && order.last() == Some(&0), "{line}: {order:?}");
        let joined: Vec<u8> = parts.into_values().flatten().collect();
        assert!(joined == whole.into_inner(), "{line}: the parts joined are the file");
        assert_eq!((made.written, made.parts as usize), (written, order.len()), "{line}");
        assert_eq!(rows.last(), Some(&(203, 203)), "{line}: every row told");
        let opened = read_sized(&joined, &read_options()).expect("opened again");
        assert_eq!((opened.width, opened.height), (301, 203), "{line}");
        assert!(made.said.starts_with("Exported 301 × 203 as a"), "{}", made.said);
    }
}

#[test]
fn a_writer_that_fails_partway_never_hands_on_a_whole_file() {
    let session = adopted(picture(Rect::new(0, 0, 301, 203)), 301, 203);
    for line in ["raster.document.export compression=raw", "raster.document.export format=png depth=8"] {
        let plan = plan(&session, line).expect("planned");
        // Whole, in parts of 256 bytes: many of them, part 0 among them.
        let (made, parts) = parted(&session, &plan, 256, MOST_EXPORT);
        let bytes = made.expect("exported").bytes;
        assert!(bytes > 8 * 256 && parts.contains_key(&0), "{line}: {bytes}");
        // The page fails to take part 3: the export fails, and part 0, which every whole file has, is never handed on.
        let mut handed = Vec::new();
        let failed = export(
            &session,
            &plan,
            256,
            MOST_EXPORT,
            |number, _| {
                handed.push(number);
                if number == 3 { Err(Error::other("the page's memory is full")) } else { Ok(()) }
            },
            &mut |_, _| {},
        )
        .expect_err("failed");
        assert!(failed.starts_with("The export failed, and no file was made: "), "{failed}");
        assert!(failed.contains("the page's memory is full"), "{failed}");
        assert!(!handed.contains(&0) && handed.last() == Some(&3), "{line}: {handed:?}");
        // The file passing what an export may be (here half the file): the same, part 0 never handed on.
        let (made, parts) = parted(&session, &plan, 256, bytes / 2);
        let failed = made.expect_err("failed");
        assert!(
            failed.contains(&format!("the file would pass the {} bytes an export may be here", bytes / 2)),
            "{failed}"
        );
        assert!(!parts.contains_key(&0), "{line}: {:?}", parts.keys());
        // At exactly its size, whole.
        let (made, parts) = parted(&session, &plan, 256, bytes);
        assert!(made.is_ok() && parts.contains_key(&0), "{line}");
    }
}

#[test]
fn the_reply_says_the_layers_flattened_and_how_many_pixels_had_a_colour_clipped() {
    // A grey of 0.5, and over 10 × 10 of it 0.9 more, added: 1.4, past what a file holds, in those 100 pixels alone.
    let grey = |stack: &mut Stack| {
        let id = stack.insert(0, "Grey").expect("inserted");
        stack.fill_region(id, Rect::new(0, 0, 20, 20), rgba(0.5, 0.5, 0.5, 1.0)).expect("filled");
    };
    let mut stack = empty_stack();
    grey(&mut stack);
    let bright = stack.insert(1, "Bright").expect("inserted");
    stack.fill_region(bright, Rect::new(0, 0, 10, 10), rgba(0.9, 0.9, 0.9, 1.0)).expect("filled");
    stack.set_blend(bright, BlendMode::Add).expect("set");
    let session = adopted(stack, 20, 20);
    let bright = plan(&session, "raster.document.export format=png depth=8").expect("planned");
    let (made, _) = parted(&session, &bright, 4096, MOST_EXPORT);
    let clipped = made.expect("exported").clipped;
    assert_eq!(clipped, 100);
    let said = export(&session, &bright, 4096, MOST_EXPORT, |_, _| Ok(()), &mut |_, _| {}).expect("exported").said;
    assert_eq!(
        said,
        "Exported 20 × 20 as an 8-bit PNG: the picture, its 2 layers flattened. 100 pixels had a colour clipped to \
         what the file holds."
    );
    let mut stack = empty_stack();
    grey(&mut stack);
    let calm = adopted(stack, 20, 20);
    let plain = plan(&calm, "raster.document.export").expect("planned");
    let said = export(&calm, &plain, 4096, MOST_EXPORT, |_, _| Ok(()), &mut |_, _| {}).expect("exported").said;
    assert_eq!(said, "Exported 20 × 20 as a 16-bit TIFF: the picture, its 1 layer flattened. No colour was clipped.");
}
