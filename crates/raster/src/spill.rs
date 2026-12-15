//! Tiles out of memory: a stack's pixel tiles spilled to a disk past a budget of bytes, and read back when they are
//! next read (card rocketfactory-39).
//!
//! An 8k layer whose every tile holds its own pixels is 512 MiB, and twenty of them pass the 4 GiB a wasm32 module can
//! address. So a stack may be given a [`Spill`]: a [`Disk`] and a budget. Every pixel tile it writes from then on is
//! counted against the budget, and past it the tile read longest ago goes to the disk, its words let go. Reading it
//! again reads it back. A tile's words never change once it holds them (a write makes a new tile, decision 0006), so a
//! tile read back keeps its place on the disk: let go again, it costs no write. Its place is given back when no stack,
//! and no undo step, holds the tile.
//!
//! What is read longest ago is kept roughly: a tile read again soon after it was last read is not moved, so a run of
//! reads of the same tile costs one lock, not one each.
//!
//! A disk is the host's: a file natively ([`FileDisk`]), the origin's private file system in a browser through what
//! the host binds, or memory ([`MemoryDisk`], for tests). A write that fails keeps the tile in memory, past the
//! budget, and is counted. A read that fails stops the program in a sentence: a spilled tile is the only copy of its
//! words, as memory swapped out is.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

/// Where a [`Spill`] keeps tiles out of memory: bytes written at an offset and read back from it. Every write is a
/// whole tile at an offset the spill chose, and every read reads back what one write wrote.
pub trait Disk: Send + Sync + fmt::Debug {
    /// Writes `bytes` at `at`, growing the disk as needed.
    ///
    /// # Errors
    ///
    /// Whatever the disk says: the tile is then kept in memory.
    fn write(&self, at: u64, bytes: &[u8]) -> io::Result<()>;

    /// Reads exactly `into.len()` bytes from `at`, which a write wrote.
    ///
    /// # Errors
    ///
    /// Whatever the disk says.
    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()>;
}

/// A disk in memory: what tests spill to, where there is no disk. It saves no memory.
#[derive(Debug, Default)]
pub struct MemoryDisk(Mutex<Vec<u8>>);

impl Disk for MemoryDisk {
    fn write(&self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let mut held = lock(&self.0);
        let (start, end) = span(at, bytes.len())?;
        if held.len() < end {
            held.resize(end, 0);
        }
        held[start..end].copy_from_slice(bytes);
        Ok(())
    }

    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()> {
        let held = lock(&self.0);
        let (start, end) = span(at, into.len())?;
        let part = held.get(start..end).ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "past the end"))?;
        into.copy_from_slice(part);
        Ok(())
    }
}

fn span(at: u64, len: usize) -> io::Result<(usize, usize)> {
    let start = usize::try_from(at).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "past memory"))?;
    let end = start.checked_add(len).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "past memory"))?;
    Ok((start, end))
}

/// A disk that is a file natively, made new in a folder, readable and writable by its owner alone, and gone however
/// the process ends: on Unix it is unlinked as soon as it is open, so no name of it is left and the system frees its
/// space when the file is closed; on Windows it is opened to be deleted when it is closed. Elsewhere it is removed when
/// it is dropped.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub struct FileDisk {
    file: Mutex<std::fs::File>,
    /// Where it was made, where it is still named there (neither Unix nor Windows).
    #[cfg(not(any(unix, windows)))]
    path: std::path::PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl FileDisk {
    /// A new file in `folder`, named for this process and never one that is there.
    ///
    /// # Errors
    ///
    /// Whatever the system says when the file cannot be made, or, on Unix, unlinked.
    pub fn create_in(folder: &std::path::Path) -> io::Result<Self> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        loop {
            let n = MADE.fetch_add(1, Ordering::Relaxed);
            let path = folder.join(format!("rocketfactory-tiles-{}-{n}.spill", std::process::id()));
            let mut options = std::fs::OpenOptions::new();
            options.read(true).write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            // FILE_FLAG_DELETE_ON_CLOSE: the system deletes the file when its last handle closes, the process killed
            // or not.
            #[cfg(windows)]
            std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x0400_0000);
            match options.open(&path) {
                Ok(file) => {
                    #[cfg(unix)]
                    std::fs::remove_file(&path)?;
                    return Ok(Self {
                        file: Mutex::new(file),
                        #[cfg(not(any(unix, windows)))]
                        path,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// The open file's permissions, as the system has them.
    ///
    /// # Errors
    ///
    /// Whatever the system says.
    pub fn permissions(&self) -> io::Result<std::fs::Permissions> {
        lock(&self.file).metadata().map(|m| m.permissions())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Disk for FileDisk {
    fn write(&self, at: u64, bytes: &[u8]) -> io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        let mut file = lock(&self.file);
        file.seek(SeekFrom::Start(at))?;
        file.write_all(bytes)
    }

    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = lock(&self.file);
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(into)
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(any(unix, windows))))]
impl Drop for FileDisk {
    fn drop(&mut self) {
        // Nothing in it outlives the spill: a file left behind is only space, so a failure to remove it is let be.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// What a spill has done and holds, counted as it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpillCounts {
    /// Bytes of tiles held in memory, counted against the budget.
    pub resident_bytes: u64,
    /// Tiles held in memory.
    pub resident_tiles: u64,
    /// Bytes of the disk holding a tile now.
    pub disk_bytes: u64,
    /// Tiles let go to the disk, each written there the first time and only let go after.
    pub spilled: u64,
    /// Of those, the ones written to the disk.
    pub written: u64,
    /// Bytes written.
    pub written_bytes: u64,
    /// Tiles read back.
    pub read: u64,
    /// Bytes read back.
    pub read_bytes: u64,
    /// Writes the disk refused, each tile kept in memory past the budget.
    pub failed_writes: u64,
}

/// A disk and a budget of bytes for a stack's pixel tiles in memory, shared by every stack and step that holds them
/// (`Stack::with_spill`). Past the budget, the tile read longest ago goes to the disk.
pub struct Spill {
    disk: Box<dyn Disk>,
    budget: u64,
    clock: AtomicU64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Tiles in memory, by when each was last read.
    lru: BTreeMap<u64, Weak<Cell>>,
    /// Places on the disk given back, by the bytes each holds.
    free: HashMap<u64, Vec<u64>>,
    /// Where the disk ends.
    end: u64,
    counts: SpillCounts,
}

impl fmt::Debug for Spill {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Spill").field("disk", &self.disk).field("budget", &self.budget).finish_non_exhaustive()
    }
}

/// A tile read again within this many reads of others is not moved among those read longest ago.
const NEAR: u64 = 64;

impl Spill {
    /// Tiles past `budget` bytes in memory go to `disk`.
    #[must_use]
    pub fn new(disk: impl Disk + 'static, budget: u64) -> Arc<Self> {
        Arc::new(Self { disk: Box::new(disk), budget, clock: AtomicU64::new(0), state: Mutex::new(State::default()) })
    }

    /// The bytes of tiles it keeps in memory before it spills.
    #[must_use]
    pub const fn budget(&self) -> u64 {
        self.budget
    }

    /// What it has done and holds.
    #[must_use]
    pub fn counts(&self) -> SpillCounts {
        lock(&self.state).counts
    }

    /// Spills tiles read longest ago until those in memory are within the budget, or a write fails.
    fn settle(&self) {
        loop {
            let oldest = {
                let mut state = lock(&self.state);
                if state.counts.resident_bytes <= self.budget {
                    return;
                }
                match state.lru.pop_first() {
                    Some(oldest) => oldest,
                    None => return,
                }
            };
            let (stamp, cell) = oldest;
            if let Some(cell) = cell.upgrade()
                && !cell.spill_out(self, stamp)
            {
                return;
            }
        }
    }

    fn tick(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// A place on the disk for `bytes`: one given back, or a new one at the end.
    fn place(&self, bytes: u64) -> u64 {
        let mut state = lock(&self.state);
        if let Some(at) = state.free.get_mut(&bytes).and_then(Vec::pop) {
            return at;
        }
        let at = state.end;
        state.end += bytes;
        at
    }
}

/// A tile's pixels: its words in memory, or on its spill's disk, or both.
pub(crate) struct Cell {
    bytes: u64,
    spill: Option<Arc<Spill>>,
    /// Itself, for its spill to find it again among those read longest ago.
    this: Weak<Self>,
    place: Mutex<Place>,
}

struct Place {
    words: Option<Arc<Vec<u16>>>,
    /// When it was last read, among those of its spill.
    stamp: u64,
    /// Where on the disk it is, once written there.
    at: Option<u64>,
}

impl Cell {
    /// `words`, counted against `spill`'s budget where there is one, which may spill others.
    pub(crate) fn new(words: Vec<u16>, spill: Option<&Arc<Spill>>) -> Arc<Self> {
        let bytes = words.len() as u64 * 2;
        let words = Some(Arc::new(words));
        let Some(spill) = spill else {
            let place = Mutex::new(Place { words, stamp: 0, at: None });
            return Arc::new(Self { bytes, spill: None, this: Weak::new(), place });
        };
        let stamp = spill.tick();
        let cell = Arc::new_cyclic(|this| {
            let mut state = lock(&spill.state);
            state.lru.insert(stamp, this.clone());
            state.counts.resident_bytes += bytes;
            state.counts.resident_tiles += 1;
            let place = Mutex::new(Place { words, stamp, at: None });
            Self { bytes, spill: Some(Arc::clone(spill)), this: this.clone(), place }
        });
        spill.settle();
        cell
    }

    /// Bytes of its words.
    pub(crate) const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Whether its words are on the disk alone now.
    pub(crate) fn spilled(&self) -> bool {
        lock(&self.place).words.is_none()
    }

    /// Its words, read back from the disk where they were spilled.
    ///
    /// # Panics
    ///
    /// Where the disk cannot give back what it was given: the tile's only copy is lost.
    pub(crate) fn words(&self) -> Arc<Vec<u16>> {
        let mut place = lock(&self.place);
        let Some(spill) = &self.spill else {
            return Arc::clone(place.words.as_ref().expect("a tile with no spill keeps its words"));
        };
        let now = spill.clock.load(Ordering::Relaxed);
        let (words, read) = match &place.words {
            Some(words) if now.saturating_sub(place.stamp) < NEAR => return Arc::clone(words),
            Some(words) => (Arc::clone(words), false),
            None => {
                let at = place.at.expect("a spilled tile has its place on the disk");
                let mut bytes = vec![0; self.bytes as usize];
                if let Err(e) = spill.disk.read(at, &mut bytes) {
                    panic!("a tile spilled to {:?} could not be read back ({e}), and it was the only copy", spill.disk);
                }
                let words = Arc::new(bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect());
                place.words = Some(Arc::clone(&words));
                (words, true)
            }
        };
        let stamp = spill.tick();
        let old = std::mem::replace(&mut place.stamp, stamp);
        drop(place);
        {
            let mut state = lock(&spill.state);
            state.lru.remove(&old);
            state.lru.insert(stamp, self.this.clone());
            if read {
                state.counts.read += 1;
                state.counts.read_bytes += self.bytes;
                state.counts.resident_bytes += self.bytes;
                state.counts.resident_tiles += 1;
            }
        }
        if read {
            spill.settle();
        }
        words
    }

    /// Its words to write: taken where nothing else holds them, copied where something does.
    pub(crate) fn into_words(this: Arc<Self>) -> Vec<u16> {
        let words = this.words();
        drop(this);
        Arc::try_unwrap(words).unwrap_or_else(|shared| shared.as_ref().clone())
    }

    /// Lets its words go to `spill`'s disk, written there unless they are already, where it was last read at `stamp`
    /// (read since, it stays). False where the disk refused the write, which keeps it in memory.
    fn spill_out(&self, spill: &Spill, stamp: u64) -> bool {
        let mut place = lock(&self.place);
        let Some(words) = place.words.as_ref().filter(|_| place.stamp == stamp) else {
            return true;
        };
        let mut written = false;
        if place.at.is_none() {
            let at = spill.place(self.bytes);
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            if spill.disk.write(at, &bytes).is_err() {
                let again = spill.tick();
                place.stamp = again;
                drop(place);
                let mut state = lock(&spill.state);
                state.free.entry(self.bytes).or_default().push(at);
                state.lru.insert(again, self.this.clone());
                state.counts.failed_writes += 1;
                return false;
            }
            place.at = Some(at);
            written = true;
        }
        place.words = None;
        drop(place);
        let mut state = lock(&spill.state);
        let counts = &mut state.counts;
        counts.resident_bytes -= self.bytes;
        counts.resident_tiles -= 1;
        counts.spilled += 1;
        if written {
            counts.written += 1;
            counts.written_bytes += self.bytes;
            counts.disk_bytes += self.bytes;
        }
        true
    }
}

impl Drop for Cell {
    fn drop(&mut self) {
        let Some(spill) = &self.spill else {
            return;
        };
        let place = self.place.get_mut().unwrap_or_else(PoisonError::into_inner);
        let mut state = lock(&spill.state);
        if place.words.is_some() {
            state.lru.remove(&place.stamp);
            state.counts.resident_bytes -= self.bytes;
            state.counts.resident_tiles -= 1;
        }
        if let Some(at) = place.at {
            state.free.entry(self.bytes).or_default().push(at);
            state.counts.disk_bytes -= self.bytes;
        }
    }
}

impl PartialEq for Cell {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other) || self.words() == other.words()
    }
}

impl Eq for Cell {}

impl fmt::Debug for Cell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Cell({} bytes{})", self.bytes, if self.spilled() { ", spilled" } else { "" })
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a stack's or a layer's tiles spill, if anywhere: not part of what either holds, so it never makes two unequal.
#[derive(Clone, Default)]
pub(crate) struct SpillTo(pub(crate) Option<Arc<Spill>>);

impl PartialEq for SpillTo {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for SpillTo {}

impl fmt::Debug for SpillTo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(spill) => write!(f, "spilled past {} bytes", spill.budget),
            None => f.write_str("kept in memory"),
        }
    }
}
