//! What the composite keeps on the device between runs: the chunks of the stack's stored tiles it has sent, each in a
//! slot of one buffer, found again by the tile's place while the tile is unchanged (raster 6, decision 0013).
//!
//! A chunk is a square of a stored tile, as wide as the tile or 256 pixels, whichever is less, so a slot is the same
//! size whatever the stack's tiles. A chunk is kept with a [`Held`] of its tile, which keeps its place from being
//! another tile's while the chunk is kept, so a place found again is the same pixels; a tile written since has a new
//! place and is sent again. Slots are given out empty ones first, then the least lately used, and never one a
//! dispatch not yet submitted reads.

use std::collections::{BTreeMap, HashMap};

use rocketfactory_raster::Held;

use crate::device::{Gpu, GpuError};

/// A chunk of a stored tile: the tile's place and which chunk of it, row by row.
pub(crate) type ChunkKey = (usize, u32);

/// One buffer of slots of chunks.
#[derive(Debug)]
pub(crate) struct Kept {
    pub(crate) buffer: wgpu::Buffer,
    /// Bytes a pixel takes here.
    per_pixel: u64,
    /// The side of a chunk, in pixels, which the slots are cut to: none until a run says.
    side: u32,
    slots: u32,
    found: HashMap<ChunkKey, u32>,
    holder: Vec<Option<(ChunkKey, Held)>>,
    used: Vec<u64>,
    tick: u64,
    /// Slots holding nothing.
    empty: Vec<u32>,
    /// Slots holding a chunk, by when each was last used.
    lately: BTreeMap<u64, u32>,
    /// Slots a dispatch recorded and not yet submitted reads.
    pinned: Vec<bool>,
    pinned_count: u32,
}

// Only the pass uses this cache. Release it when the pass goes away, even if the browser
// has yet to collect the JS buffer. The work buffer returned to callers is separate.
#[cfg(target_arch = "wasm32")]
impl Drop for Kept {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

impl Kept {
    pub(crate) async fn new(gpu: &Gpu, label: &str, bytes: u64, per_pixel: u64) -> Result<Self, GpuError> {
        let buffer = gpu
            .validated("pass_refused", label, |device| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: bytes,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .await?;
        Ok(Self {
            buffer,
            per_pixel,
            side: 0,
            slots: 0,
            found: HashMap::new(),
            holder: Vec::new(),
            used: Vec::new(),
            tick: 0,
            empty: Vec::new(),
            lately: BTreeMap::new(),
            pinned: Vec::new(),
            pinned_count: 0,
        })
    }

    /// Lets go of every chunk kept: the next run sends what it reads again.
    pub(crate) fn forget(&mut self) {
        let side = self.side;
        self.side = 0;
        if side > 0 {
            self.cut(side);
        }
    }

    /// The slots cut for chunks `side` pixels a side: what was kept for another side is let go of.
    pub(crate) fn cut(&mut self, side: u32) {
        if side == self.side {
            return;
        }
        let slot_bytes = u64::from(side) * u64::from(side) * self.per_pixel;
        self.side = side;
        self.slots = (self.buffer.size() / slot_bytes) as u32;
        self.found.clear();
        self.holder = vec![None; self.slots as usize];
        self.used = vec![0; self.slots as usize];
        self.empty = (0..self.slots).rev().collect();
        self.lately.clear();
        self.pinned = vec![false; self.slots as usize];
        self.pinned_count = 0;
    }

    pub(crate) const fn slots(&self) -> u32 {
        self.slots
    }

    /// Bytes from the buffer's start to slot `slot`.
    pub(crate) fn offset(&self, slot: u32) -> u64 {
        u64::from(slot) * u64::from(self.side) * u64::from(self.side) * self.per_pixel
    }

    /// Slots that may be given out now: those no dispatch waiting to be submitted reads.
    pub(crate) const fn free(&self) -> u32 {
        self.slots - self.pinned_count
    }

    /// The slot holding chunk `key`, pinned, if it is kept.
    pub(crate) fn find(&mut self, key: ChunkKey) -> Option<u32> {
        let slot = *self.found.get(&key)?;
        self.pin(slot);
        Some(slot)
    }

    /// A slot for chunk `key`, pinned, the chunk it held let go of: `None` when every slot is pinned.
    pub(crate) fn place(&mut self, key: ChunkKey, held: Held) -> Option<u32> {
        let slot = match self.empty.pop() {
            Some(slot) => slot,
            None => *self.lately.values().find(|s| !self.pinned[**s as usize])?,
        };
        if let Some((old, _)) = self.holder[slot as usize].take() {
            self.found.remove(&old);
        }
        self.holder[slot as usize] = Some((key, held));
        self.found.insert(key, slot);
        self.pin(slot);
        Some(slot)
    }

    fn pin(&mut self, slot: u32) {
        self.tick += 1;
        self.lately.remove(&self.used[slot as usize]);
        self.used[slot as usize] = self.tick;
        self.lately.insert(self.tick, slot);
        if !self.pinned[slot as usize] {
            self.pinned[slot as usize] = true;
            self.pinned_count += 1;
        }
    }

    /// Every slot free to be given out again: what was waiting has been submitted.
    pub(crate) fn unpin(&mut self) {
        self.pinned.fill(false);
        self.pinned_count = 0;
    }
}

impl Kept {
    /// Whether chunk `key` is kept in a slot already pinned for what is waiting.
    pub(crate) fn pins(&self, key: ChunkKey) -> bool {
        self.found.get(&key).is_some_and(|slot| self.pinned[*slot as usize])
    }
}
