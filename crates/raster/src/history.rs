//! A document: a stack and its undo history, every change a step that keeps only what it changed.
//!
//! The contract is Argo's editor history (`argo-editor`'s `painting/history.rs`), taken as a contract: each step has
//! a label and the region it changed, undo and redo each give them back, a new change drops what could have been
//! redone, and at most 100 steps are kept, the oldest let go first. Argo keeps each step as an edit and its inverse;
//! here a step keeps the whole stack as it was before, which costs only what the change copied, since a stack shares
//! every tile and every layer's map of tiles it did not write (decision 0006).

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::Arc;

use rocketfactory_core::Rect;

use crate::mask::MaskTile;
use crate::tile::Tile;
use crate::{Entry, Stack, StackError};

/// One step of the history: what it was called, the region it changed, and the stack on its other side.
#[derive(Clone, Debug)]
struct Step {
    label: String,
    dirty: Rect,
    stack: Stack,
}

/// What undo or redo did: the step's label and the region that looks different.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undone {
    /// The label the change was made with.
    pub label: String,
    /// The region that looks different again.
    pub dirty: Rect,
}

/// A stack with its history.
#[derive(Clone, Debug)]
pub struct Document {
    stack: Stack,
    past: VecDeque<Step>,
    future: Vec<Step>,
    limit: usize,
}

impl Document {
    /// How many steps a document keeps unless it is told another number: Argo's 100.
    pub const HISTORY: usize = 100;

    /// A document of `stack`, with no history.
    #[must_use]
    pub const fn new(stack: Stack) -> Self {
        Self { stack, past: VecDeque::new(), future: Vec::new(), limit: Self::HISTORY }
    }

    /// The same, keeping at most `limit` steps (0 keeps none: nothing can be undone).
    #[must_use]
    pub fn with_history(mut self, limit: usize) -> Self {
        self.limit = limit;
        self.trim();
        self
    }

    /// The stack as it stands.
    #[must_use]
    pub const fn stack(&self) -> &Stack {
        &self.stack
    }

    /// Makes a change to the stack as one step, `label` naming it for undo. `change` returns the region that looks
    /// different, which this returns. A change that fails leaves the stack as it was, however far it got, and adds no
    /// step; one that succeeds drops every step that could have been redone.
    ///
    /// # Errors
    ///
    /// Whatever `change` returns.
    pub fn change(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut Stack) -> Result<Rect, StackError>,
    ) -> Result<Rect, StackError> {
        let before = self.stack.clone();
        match change(&mut self.stack) {
            Ok(dirty) => {
                self.future.clear();
                self.past.push_back(Step { label: label.to_owned(), dirty, stack: before });
                self.trim();
                Ok(dirty)
            }
            Err(error) => {
                self.stack = before;
                Err(error)
            }
        }
    }

    /// Takes the stack back to before the last step, which can then be redone; `None` when there is none.
    pub fn undo(&mut self) -> Option<Undone> {
        let step = self.past.pop_back()?;
        let (undone, step) = self.swap(step);
        self.future.push(step);
        Some(undone)
    }

    /// Makes again the last step undone; `None` when there is none.
    pub fn redo(&mut self) -> Option<Undone> {
        let step = self.future.pop()?;
        let (redone, step) = self.swap(step);
        self.past.push_back(step);
        Some(redone)
    }

    /// The labels of the steps that can be undone, the oldest first.
    pub fn undo_labels(&self) -> impl Iterator<Item = &str> {
        self.past.iter().map(|step| step.label.as_str())
    }

    /// The labels of the steps that can be redone, the next first.
    pub fn redo_labels(&self) -> impl Iterator<Item = &str> {
        self.future.iter().rev().map(|step| step.label.as_str())
    }

    /// What the document holds in memory, the stack and every step together, each thing shared counted once.
    #[must_use]
    pub fn memory(&self) -> Memory {
        let stacks = std::iter::once(&self.stack)
            .chain(self.past.iter().map(|s| &s.stack))
            .chain(self.future.iter().map(|s| &s.stack));
        Memory::of(stacks)
    }

    /// Puts the step's stack in place, and gives back the step with the stack that was there.
    fn swap(&mut self, step: Step) -> (Undone, Step) {
        let Step { label, dirty, stack } = step;
        let other = std::mem::replace(&mut self.stack, stack);
        (Undone { label: label.clone(), dirty }, Step { label, dirty, stack: other })
    }

    fn trim(&mut self) {
        while self.past.len() > self.limit {
            self.past.pop_front();
        }
    }
}

/// What a set of stacks holds in memory, each tile and each map of tiles shared between them counted once. It counts
/// what the stacks own (pixels, tiles, the maps' entries), not what the allocator adds; the crate's `memory` example
/// measures the process beside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// Stacks counted: the document's and one for each step.
    pub stacks: usize,
    /// Tiles held pixel by pixel, each counted once however many stacks share it.
    pub pixel_tiles: usize,
    /// Tiles held as one pixel's words.
    pub solid_tiles: usize,
    /// Mask tiles held pixel by pixel, each counted once.
    pub mask_tiles: usize,
    /// Bytes of those: one or two a pixel, as the mask's depth is.
    pub mask_bytes: u64,
    /// Bytes of the tiles held pixel by pixel: eight a pixel.
    pub pixel_bytes: u64,
    /// Entries of the layers' and masks' maps of tiles, each map counted once however many stacks share it.
    pub map_entries: usize,
    /// Bytes of those entries: each a tile's place and what it holds, or a pointer to its pixels (the map's own
    /// nodes add about a fifth more).
    pub map_bytes: u64,
}

impl Memory {
    /// What `stacks` hold together.
    pub fn of<'a>(stacks: impl IntoIterator<Item = &'a Stack>) -> Self {
        let mut counting = Counting::default();
        for stack in stacks {
            counting.memory.stacks += 1;
            stack.entries().iter().for_each(|entry| counting.entry(entry));
        }
        let mut memory = counting.memory;
        memory.map_bytes = memory.map_entries as u64 * std::mem::size_of::<((i32, i32), Tile)>() as u64;
        memory
    }

    /// Everything counted, in bytes.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.pixel_bytes + self.mask_bytes + self.map_bytes
    }
}

/// What has been counted, and what is shared and so not to be counted again.
#[derive(Default)]
struct Counting {
    memory: Memory,
    maps: HashSet<*const ()>,
    tiles: HashSet<*const ()>,
}

impl Counting {
    fn entry(&mut self, entry: &Entry) {
        let mask = match entry {
            Entry::Layer(layer) => {
                self.pixels(layer.pixels().map());
                layer.mask()
            }
            Entry::Group(group) => {
                group.children().iter().for_each(|child| self.entry(child));
                group.mask()
            }
            Entry::Adjustment(adjustment) => adjustment.mask(),
        };
        if let Some(mask) = mask {
            let map = mask.map();
            if self.maps.insert(Arc::as_ptr(map).cast()) {
                self.memory.map_entries += map.len();
                for (pointer, bytes) in map.values().filter_map(MaskTile::bytes) {
                    if self.tiles.insert(pointer) {
                        self.memory.mask_tiles += 1;
                        self.memory.mask_bytes += bytes;
                    }
                }
            }
        }
    }

    fn pixels(&mut self, map: &Arc<BTreeMap<(i32, i32), Tile>>) {
        if !self.maps.insert(Arc::as_ptr(map).cast()) {
            return;
        }
        self.memory.map_entries += map.len();
        for tile in map.values() {
            match tile {
                Tile::Solid(_) => self.memory.solid_tiles += 1,
                Tile::Pixels(words) => {
                    if self.tiles.insert(Arc::as_ptr(words).cast()) {
                        self.memory.pixel_tiles += 1;
                        self.memory.pixel_bytes += words.len() as u64 * 2;
                    }
                }
            }
        }
    }
}
