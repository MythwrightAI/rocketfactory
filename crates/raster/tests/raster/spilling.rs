//! Tiles spilled to a disk past a budget and read back on demand, and undo held to a byte limit (card
//! rocketfactory-39): what a spilled stack reads, composites and undoes is what one kept in memory does, its tiles in
//! memory stay within the budget, and the disk's places are given back.

use std::io;
use std::sync::Arc;

use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{Disk, Document, LayerId, Memory, MemoryDisk, Spill, Stack, composite};

use super::{noise, rgba, stack};

/// A tile of 32 pixels holds 8 KiB.
const TILE: u64 = 32 * 32 * 8;

/// Noise over `rect`, from `seed`.
fn painted(rect: Rect, seed: u64) -> Vec<Rgba> {
    let mut random = noise(seed);
    (0..rect.area()).map(|_| rgba(random(), random(), random(), 0.25 + random() * 0.75)).collect()
}

/// Three layers of noise over 256 square in tiles of 32 (192 tiles of 8 KiB), the same in `kept` and `spilled`.
fn layered(spill: Option<Arc<Spill>>) -> (Stack, Vec<LayerId>) {
    let mut s = stack(rocketfactory_raster::Format::F16, 32);
    if let Some(spill) = spill {
        s = s.with_spill(spill);
    }
    let mut ids = Vec::new();
    for (i, rect) in
        [Rect::new(0, 0, 256, 256), Rect::new(-40, 20, 200, 230), Rect::new(64, 0, 256, 128)].iter().enumerate()
    {
        let id = s.insert(i, &format!("layer {i}")).expect("inserted");
        s.write(id, *rect, &painted(*rect, i as u64 + 1)).expect("written");
        ids.push(id);
    }
    (s, ids)
}

#[test]
fn a_spilled_stack_reads_composites_and_compares_as_one_kept_in_memory() {
    let spill = Spill::new(MemoryDisk::default(), 20 * TILE);
    let (kept, _) = layered(None);
    let (spilled, _) = layered(Some(Arc::clone(&spill)));
    let counts = spill.counts();
    assert!(counts.resident_bytes <= 20 * TILE, "{counts:?}");
    let tiles = Memory::of([&spilled]).pixel_tiles as u64;
    assert_eq!(
        counts.written + counts.resident_tiles,
        tiles,
        "every tile but those in the budget went to the disk: {counts:?}"
    );
    let whole = Rect::new(-64, -16, 288, 260);
    assert_eq!(composite(&spilled, whole).expect("composited"), composite(&kept, whole).expect("composited"));
    for (a, b) in spilled.layers().iter().zip(kept.layers()) {
        assert_eq!(spilled.read(a.id(), whole).expect("read"), kept.read(b.id(), whole).expect("read"));
        assert_eq!(a.pixels().get(100, 100), b.pixels().get(100, 100));
    }
    assert_eq!(spilled, kept, "a stack compares by what it holds, wherever it is kept");
    assert!(spill.counts().resident_bytes <= 20 * TILE, "reading back keeps within the budget");
    assert!(spill.counts().read > 0);
}

#[test]
fn a_tile_read_back_and_let_go_again_is_not_written_again() {
    let spill = Spill::new(MemoryDisk::default(), 10 * TILE);
    let (s, ids) = layered(Some(Arc::clone(&spill)));
    let tiles = Memory::of([&s]).pixel_tiles as u64;
    let read_all = || {
        for id in &ids {
            s.read(*id, Rect::new(-64, 0, 256, 256)).expect("read");
        }
    };
    read_all();
    let written = spill.counts().written;
    assert_eq!(written, tiles, "after one read of everything, every tile has been written once");
    read_all();
    read_all();
    let counts = spill.counts();
    assert_eq!(counts.written, written, "{counts:?}");
    assert!(counts.read >= 2 * tiles, "{counts:?}");
    assert!(counts.spilled >= 3 * tiles - 10, "let go again without a write: {counts:?}");
}

#[test]
fn reading_from_many_threads_at_once_gives_the_same_pixels() {
    let spill = Spill::new(MemoryDisk::default(), 12 * TILE);
    let (kept, _) = layered(None);
    let (spilled, _) = layered(Some(Arc::clone(&spill)));
    let rects: Vec<Rect> = (0..48).map(|i| Rect::at((i * 37 % 224, i * 53 % 224), 32 + (i % 7) as u32, 32)).collect();
    let read = |s: &Stack, r: &Rect| s.layers().iter().map(|l| s.read(l.id(), *r).expect("read")).collect::<Vec<_>>();
    // Eight threads, each reading every eighth region; where a thread cannot be started (WebAssembly) it reads here.
    let mut many: Vec<_> = std::thread::scope(|scope| {
        let reading: Vec<_> = (0..8)
            .map(|t| {
                let (spilled, rects, read) = (&spilled, &rects, &read);
                std::thread::Builder::new().spawn_scoped(scope, move || {
                    rects.iter().enumerate().skip(t).step_by(8).map(|(i, r)| (i, read(spilled, r))).collect::<Vec<_>>()
                })
            })
            .collect();
        reading
            .into_iter()
            .enumerate()
            .flat_map(|(t, started)| match started {
                Ok(thread) => thread.join().expect("a reader"),
                Err(_) => rects.iter().enumerate().skip(t).step_by(8).map(|(i, r)| (i, read(&spilled, r))).collect(),
            })
            .collect()
    });
    many.sort_by_key(|(i, _)| *i);
    let many: Vec<_> = many.into_iter().map(|(_, read)| read).collect();
    let once: Vec<_> = rects.iter().map(|r| read(&kept, r)).collect();
    assert!(many == once, "every region the same on 8 threads, spilled, as kept in memory on one");
    assert!(spill.counts().resident_bytes <= 12 * TILE + 8 * TILE, "within the budget, but a tile each thread holds");
}

#[test]
fn undo_and_redo_give_back_what_was_spilled() {
    let spill = Spill::new(MemoryDisk::default(), 16 * TILE);
    let (kept, ids) = layered(None);
    let (spilled, _) = layered(Some(Arc::clone(&spill)));
    let (mut a, mut b) = (Document::new(kept), Document::new(spilled));
    for step in 0..12u64 {
        let rect = Rect::at(((step * 41 % 200) as i32, (step * 23 % 200) as i32), 40, 40);
        let pixels = painted(rect, 100 + step);
        let id = ids[step as usize % ids.len()];
        a.change("dab", |s| s.write(id, rect, &pixels)).expect("changed");
        b.change("dab", |s| s.write(id, rect, &pixels)).expect("changed");
    }
    let whole = Rect::new(-64, 0, 256, 256);
    for _ in 0..12 {
        assert_eq!(a.undo(), b.undo());
        assert_eq!(composite(a.stack(), whole).expect("a"), composite(b.stack(), whole).expect("b"));
    }
    for _ in 0..12 {
        assert_eq!(a.redo(), b.redo());
    }
    assert_eq!(a.stack(), b.stack());
    let memory = b.memory();
    assert!(memory.spilled_bytes > 0 && memory.in_memory() < memory.bytes(), "{memory:?}");
}

#[test]
fn a_tile_nothing_holds_gives_its_place_on_the_disk_back() {
    let spill = Spill::new(MemoryDisk::default(), 4 * TILE);
    let (s, _) = layered(Some(Arc::clone(&spill)));
    let held = spill.counts().disk_bytes;
    assert!(held > 0);
    drop(s);
    let counts = spill.counts();
    assert_eq!((counts.disk_bytes, counts.resident_bytes, counts.resident_tiles), (0, 0, 0), "{counts:?}");
    // Made again, the stack's tiles take the places given back: the disk holds no more than it did.
    let (again, _) = layered(Some(Arc::clone(&spill)));
    assert_eq!(spill.counts().disk_bytes, held);
    drop(again);
}

/// A disk that refuses every write.
#[derive(Debug)]
struct Full;

impl Disk for Full {
    fn write(&self, _: u64, _: &[u8]) -> io::Result<()> {
        Err(io::Error::other("the disk is full"))
    }

    fn read(&self, _: u64, _: &mut [u8]) -> io::Result<()> {
        Err(io::Error::other("nothing was written"))
    }
}

#[test]
fn a_disk_that_refuses_a_write_leaves_the_tile_in_memory() {
    let spill = Spill::new(Full, 8 * TILE);
    let (kept, _) = layered(None);
    let (s, _) = layered(Some(Arc::clone(&spill)));
    let counts = spill.counts();
    assert!(counts.failed_writes > 0 && counts.written == 0, "{counts:?}");
    assert!(counts.resident_bytes > 8 * TILE, "past the budget, nothing lost: {counts:?}");
    assert_eq!(s, kept);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_file_disk_holds_spilled_tiles_for_its_owner_alone_and_leaves_no_file_behind() {
    // A folder of this test's own, so what is in it is the disk's alone.
    let folder = std::env::temp_dir().join(format!("rocketfactory-spill-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let named = || std::fs::read_dir(&folder).expect("the folder").count();
    let disk = rocketfactory_raster::FileDisk::create_in(&folder).expect("a file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(disk.permissions().expect("its permissions").mode() & 0o777, 0o600, "its owner's alone");
        assert_eq!(named(), 0, "unlinked as soon as it is open, so nothing is left however the process ends");
    }
    let spill = Spill::new(disk, 8 * TILE);
    let (kept, _) = layered(None);
    let (s, _) = layered(Some(Arc::clone(&spill)));
    assert!(spill.counts().written > 0);
    assert_eq!(s, kept, "what was spilled to the file is read back");
    drop((s, spill));
    assert_eq!(named(), 0, "nothing is left once its spill is gone");
    std::fs::remove_dir(&folder).expect("the folder, empty");
}

#[test]
fn the_history_is_held_to_its_bytes_the_oldest_step_let_go_first() {
    let (s, ids) = layered(None);
    // Each step rewrites a 64-pixel square, aligned: four tiles of its own, 32 KiB, and its copy of the layer's map
    // of 64 tiles, under 2 KiB. Five steps fit; six do not.
    let limit = 5 * (4 * TILE + 2048);
    let mut document = Document::new(s).with_history_bytes(limit);
    for step in 0..10 {
        let rect = Rect::at((64 * (step % 4), 64 * (step / 4)), 64, 64);
        let pixels = painted(rect, 200 + step as u64);
        document.change(&format!("step {step}"), |s| s.write(ids[0], rect, &pixels)).expect("changed");
        assert!(document.history_bytes() <= limit, "after step {step}: {}", document.history_bytes());
    }
    let labels: Vec<&str> = document.undo_labels().collect();
    assert_eq!(labels, ["step 5", "step 6", "step 7", "step 8", "step 9"], "the five newest kept");
    // And none kept at all past each change when the limit is nothing.
    let none = document.with_history_bytes(0);
    assert_eq!(none.undo_labels().count(), 0);
}
