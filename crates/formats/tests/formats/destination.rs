//! What reaches a destination: nothing from a writer that refuses, and no more work for one that fails.

use std::io::{self, Cursor, Seek, SeekFrom, Write};

use rocketfactory_core::{Limits, Rect};
use rocketfactory_formats::{Depth, PngOptions, PsdOptions, TiffCompression, TiffOptions, WriteError, png, psd, tiff};
use rocketfactory_raster::{Format, MemoryDisk, Spill, Stack, StackError, TileSize};

use super::{noisy, rgba, stack};

/// A destination with room for `room` bytes, which refuses what would pass it, wherever it is written from.
struct Full {
    file: Cursor<Vec<u8>>,
    room: u64,
}

impl Full {
    fn new(room: u64) -> Self {
        Self { file: Cursor::new(Vec::new()), room }
    }
}

impl Write for Full {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.file.position() + bytes.len() as u64 > self.room {
            return Err(io::Error::new(io::ErrorKind::StorageFull, "no room"));
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Full {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

/// Bands of 32 rows in the region the failing destinations are written from.
const BANDS: u64 = 20;

/// A stack whose every tile is on a disk and read back each time it is read, so that the tiles read say how much of
/// the composite was made; and its region, [`BANDS`] bands tall.
fn spilled() -> (Stack, Rect) {
    let region = Rect::new(0, 0, 512, 32 * BANDS as i32);
    let mut stack = stack().with_spill(Spill::new(MemoryDisk::default(), 0));
    noisy(&mut stack, 0, region, 31);
    (stack, region)
}

/// The tiles read while `write` wrote to a destination with `room`, and what came of it.
fn reads(
    stack: &Stack,
    room: u64,
    write: impl FnOnce(&mut Full) -> Result<u64, WriteError>,
) -> (u64, Result<u64, WriteError>) {
    let count = || stack.spill().expect("spilled").counts().read;
    let before = count();
    let came = write(&mut Full::new(room));
    (count() - before, came)
}

/// That `came` is the destination's own refusal.
fn no_room(came: Result<u64, WriteError>) {
    assert!(matches!(&came, Err(WriteError::Io { kind: io::ErrorKind::StorageFull, .. })), "{came:?}");
}

#[test]
fn a_png_whose_destination_fails_stops_at_the_band_it_failed_in() {
    let (stack, region) = spilled();
    let (whole, came) = reads(&stack, u64::MAX, |to| png(&stack, region, PngOptions::default(), to));
    came.expect("written");
    assert!(whole >= 16 * BANDS, "every tile is read from the disk: {whole}");
    let (some, came) = reads(&stack, 10, |to| png(&stack, region, PngOptions::default(), to));
    no_room(came);
    assert_eq!(some * BANDS, whole, "one band of {BANDS} was composited");
}

#[test]
fn a_tiff_whose_destination_fails_stops_at_the_strip_it_failed_in() {
    let (stack, region) = spilled();
    for compression in [TiffCompression::None, TiffOptions::default().compression] {
        let options = TiffOptions { compression, ..TiffOptions::default() };
        let (whole, came) = reads(&stack, u64::MAX, |to| tiff(&stack, region, options, to));
        came.expect("written");
        // Room for the header and nothing of the first strip: 256 rows of 4 KiB, 8 bands.
        let (some, came) = reads(&stack, 10, |to| tiff(&stack, region, options, to));
        no_room(came);
        assert_eq!(some * BANDS, whole * 8, "{compression:?}: 8 bands of {BANDS} were composited");
    }
}

#[test]
fn a_layered_document_whose_destination_fails_stops_at_the_band_it_failed_in() {
    let (stack, region) = spilled();
    let (composite, came) = reads(&stack, u64::MAX, |to| png(&stack, region, PngOptions::default(), to));
    came.expect("written");
    for depth in [Depth::Eight, Depth::Sixteen] {
        let options = PsdOptions { depth };
        let (whole, came) = reads(&stack, u64::MAX, |to| psd(&stack, region, options, to));
        let size = came.expect("written");
        // Failing in the composite's first row, the layers written: one band of it is composited.
        let planes = region.area() * 4 * depth.bytes() as u64;
        let (some, came) = reads(&stack, size - planes + 10, |to| psd(&stack, region, options, to));
        no_room(came);
        assert_eq!((whole - some) * BANDS, composite * (BANDS - 1), "{depth:?}: one band of {BANDS} was composited");
        // Failing in the layer's first channel: none of the composite, and one of its four channels at most.
        let (some, came) = reads(&stack, size / 100, |to| psd(&stack, region, options, to));
        no_room(came);
        assert!(some * 4 <= whole - composite, "{depth:?}: {some} tiles read of {whole}");
    }
}

/// A writer asked of a destination in memory.
type Ask<'a> = dyn Fn(&mut Cursor<Vec<u8>>) -> Result<u64, WriteError> + 'a;

/// Each writer asked for `region` of `stack`, with what it left in its destination.
fn refused(stack: &Stack, region: Rect) -> [(WriteError, Vec<u8>); 5] {
    let ask = |write: &Ask<'_>| {
        let mut to = Cursor::new(Vec::new());
        let why = write(&mut to).expect_err("refused");
        (why, to.into_inner())
    };
    let raw = TiffOptions { compression: TiffCompression::None, ..TiffOptions::default() };
    [
        ask(&|to| png(stack, region, PngOptions::default(), to)),
        ask(&|to| tiff(stack, region, TiffOptions::default(), to)),
        ask(&|to| tiff(stack, region, raw, to)),
        ask(&|to| psd(stack, region, PsdOptions { depth: Depth::Eight }, to)),
        ask(&|to| psd(stack, region, PsdOptions { depth: Depth::Sixteen }, to)),
    ]
}

#[test]
fn a_refusal_leaves_every_destination_empty() {
    // Words in their file's own encoding, which no composite is made of.
    let mut words = Stack::new(Format::U16, TileSize::DEFAULT, stack().working_space());
    words.insert(0, "words").expect("inserted");
    for (why, left) in refused(&words, Rect::new(0, 0, 10, 10)) {
        assert_eq!(why, WriteError::Stack(StackError::EncodedWords));
        assert!(left.is_empty(), "{why}");
    }
    // A band of a region 300,000 wide is more than the stack's gibibyte to composite, though its file is not.
    let mut wide = Stack::new(Format::F16, TileSize::DEFAULT, stack().working_space());
    wide.insert(0, "wide").expect("inserted");
    for (why, left) in refused(&wide, Rect::new(0, 0, 300_000, 256)) {
        assert!(left.is_empty() && why.to_string().starts_with("Nothing was written"), "{why}");
    }
    // A clipping set is composited in a buffer more: 36 bytes a pixel, where a writer holds 21 to 25 beside it.
    let region = Rect::new(0, 0, 32, 32);
    let mut set = stack();
    for place in 0..2 {
        let id = set.insert(place, "part").expect("inserted");
        set.fill_region(id, region, rgba(0.5, 0.2, 0.1, 0.5)).expect("filled");
    }
    let low = Limits { decompressed_bytes: 30 * region.area(), ..Limits::DEFAULT };
    let options = PsdOptions { depth: Depth::Eight };
    let plain = set.clone().with_limits(low);
    psd(&plain, region, options, &mut Cursor::new(Vec::new())).expect("written while nothing is clipped");
    set.set_clipped(set.layers()[1].id(), true).expect("clipped");
    let clipped = set.with_limits(low);
    let mut to = Cursor::new(Vec::new());
    let why = psd(&clipped, region, options, &mut to).expect_err("refused");
    assert!(matches!(why, WriteError::Stack(StackError::PastLimit(_))), "{why}");
    assert!(to.into_inner().is_empty(), "{why}");
}

#[test]
fn the_widest_region_is_refused_in_a_sentence_by_every_writer() {
    let mut stack = stack();
    stack.insert(0, "a layer").expect("inserted");
    let widest = Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
    let refusals = refused(&stack, widest);
    assert!(matches!(refusals[1].0, WriteError::FileTooLarge { .. }), "{}", refusals[1].0);
    assert!(matches!(refusals[2].0, WriteError::FileTooLarge { .. }), "{}", refusals[2].0);
    for (why, left) in refusals {
        assert!(left.is_empty() && why.to_string().starts_with("Nothing was written"), "{why}");
    }
}
