//! A document: a stack, its selection and their undo history, every change a step that keeps only what it changed.
//!
//! The contract is Argo's editor history (`argo-editor`'s `painting/history.rs`), taken as a contract: each step has
//! a label and the region it changed, undo and redo each give them back, a new change drops what could have been
//! redone, and at most 100 steps are kept, the oldest let go first. Argo keeps each step as an edit and its inverse;
//! here a step keeps the whole stack as it was before, which costs only what the change copied, since a stack shares
//! every tile and every layer's map of tiles it did not write (decision 0006). The selection is kept beside the stack
//! in every step the same way, one shared pointer until it is changed (decision 0012).
//!
//! What the steps hold is kept count of as they come and go, so holding them to a limit of bytes costs a change what
//! it changed and not the length of the history (`ledger`).

mod ledger;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::Arc;

use rocketfactory_core::Rect;

use crate::mask::MaskTile;
use crate::tile::Tile;
use crate::{Entry, Mask, MaskDepth, Selection, SelectionError, Stack, StackError};

use ledger::{ENTRY_BYTES, Ledger};

/// One step of the history: what it was called, the region it changed, and the stack and selection on its other side.
#[derive(Clone, Debug)]
struct Step {
    label: String,
    dirty: Rect,
    stack: Stack,
    selection: Selection,
    selected: bool,
}

/// What undo or redo did: the step's label and the region that looks different.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undone {
    /// The label the change was made with.
    pub label: String,
    /// The region that looks different again: the picture's, or the selection's where `selection` says so.
    pub dirty: Rect,
    /// Whether the step changed the selection rather than the stack, so a view redraws its outline, not its pixels.
    pub selection: bool,
}

/// A stack and its selection, with their history.
#[derive(Clone, Debug)]
pub struct Document {
    stack: Stack,
    selection: Selection,
    past: VecDeque<Step>,
    future: Vec<Step>,
    limit: usize,
    bytes: u64,
    /// What the steps hold beside the document as it stands, kept count of from the first change on. `None` before
    /// that, and while a change is being made: one that panics leaves the stack as far as it got, which the count
    /// was never told of, and the count is then made again at the next change.
    ledger: Option<Ledger>,
}

impl Document {
    /// How many steps a document keeps unless it is told another number: Argo's 100.
    pub const HISTORY: usize = 100;

    /// How many bytes its steps may hold beside what the document holds now, unless it is told another number: 4 GiB,
    /// in memory or spilled, each tile shared with the document or another step counted once.
    pub const HISTORY_BYTES: u64 = 4 << 30;

    /// A document of `stack`, with nothing selected and no history. Its selection keeps 16 bits a pixel, as the
    /// stack does, in the stack's tiles and held to its limits.
    #[must_use]
    pub fn new(stack: Stack) -> Self {
        let selection = Selection::new(MaskDepth::U16, stack.tile_size(), stack.limits());
        Self {
            stack,
            selection,
            past: VecDeque::new(),
            future: Vec::new(),
            limit: Self::HISTORY,
            bytes: Self::HISTORY_BYTES,
            ledger: None,
        }
    }

    /// The same, its selection keeping `depth` a pixel, with nothing selected.
    #[must_use]
    pub fn with_selection_depth(mut self, depth: MaskDepth) -> Self {
        self.selection = Selection::new(depth, self.stack.tile_size(), self.stack.limits());
        self.ledger = None;
        self
    }

    /// The same, keeping at most `limit` steps (0 keeps none: nothing can be undone).
    #[must_use]
    pub fn with_history(mut self, limit: usize) -> Self {
        self.limit = limit;
        self.trim();
        self
    }

    /// The same, its steps holding at most `bytes` beside what the document holds now ([`Document::history_bytes`]),
    /// the oldest let go first, as the count of steps is held. A change whose step alone holds more cannot be undone,
    /// and 0 keeps no step that holds anything.
    #[must_use]
    pub fn with_history_bytes(mut self, bytes: u64) -> Self {
        self.bytes = bytes;
        self.trim();
        self
    }

    /// What the steps that can be undone and redone hold beside what the document holds now, in bytes, each thing
    /// shared counted once: the tiles, masks and maps only they keep, in memory or spilled.
    #[must_use]
    pub fn history_bytes(&self) -> u64 {
        if let Some(ledger) = &self.ledger {
            return ledger.bytes();
        }
        let now = Memory::counted([&self.stack], [self.selection.mask()]);
        self.memory().bytes() - now.bytes()
    }

    /// The stack as it stands.
    #[must_use]
    pub const fn stack(&self) -> &Stack {
        &self.stack
    }

    /// The selection as it stands.
    #[must_use]
    pub const fn selection(&self) -> &Selection {
        &self.selection
    }

    /// Makes a change to the selection as one step, `label` naming it for undo; `change` may read the stack, as the
    /// wand does. It returns the region whose selection changed, which this returns. A change that fails leaves the
    /// selection as it was and adds no step; one that succeeds drops every step that could have been redone.
    ///
    /// # Errors
    ///
    /// Whatever `change` returns.
    pub fn select(
        &mut self,
        label: &str,
        change: impl FnOnce(&mut Selection, &Stack) -> Result<Rect, SelectionError>,
    ) -> Result<Rect, SelectionError> {
        let before = self.selection.clone();
        let ledger = self.ledger.take();
        match change(&mut self.selection, &self.stack) {
            Ok(dirty) => {
                self.ledger = ledger;
                self.record(label, dirty, self.stack.clone(), before, true);
                Ok(dirty)
            }
            Err(error) => {
                self.selection = before;
                self.ledger = ledger;
                Err(error)
            }
        }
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
        let ledger = self.ledger.take();
        match change(&mut self.stack) {
            Ok(dirty) => {
                self.ledger = ledger;
                self.record(label, dirty, before, self.selection.clone(), false);
                Ok(dirty)
            }
            Err(error) => {
                self.stack = before;
                self.ledger = ledger;
                Err(error)
            }
        }
    }

    fn record(&mut self, label: &str, dirty: Rect, stack: Stack, selection: Selection, selected: bool) {
        // The step holds what the document was, so it enters before that leaves, and what did not change is not walked.
        if let Some(ledger) = &mut self.ledger {
            self.future.iter().for_each(|step| ledger.leave_step(&step.stack, &step.selection));
            ledger.enter_step(&stack, &selection);
            ledger.enter_now(&self.stack, &self.selection);
            ledger.leave_now(&stack, &selection);
        }
        self.future.clear();
        self.past.push_back(Step { label: label.to_owned(), dirty, stack, selection, selected });
        self.trim();
    }

    /// Takes the stack and selection back to before the last step, which can then be redone; `None` when there is none.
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

    /// What the document holds in memory, the stack, the selection and every step together, each thing shared
    /// counted once.
    #[must_use]
    pub fn memory(&self) -> Memory {
        let steps = || self.past.iter().chain(&self.future);
        let stacks = std::iter::once(&self.stack).chain(steps().map(|s| &s.stack));
        let selections = std::iter::once(&self.selection).chain(steps().map(|s| &s.selection));
        Memory::counted(stacks, selections.map(Selection::mask))
    }

    /// Puts the step's stack and selection in place, and gives back the step with those that were there.
    fn swap(&mut self, step: Step) -> (Undone, Step) {
        let Step { label, dirty, stack, selection, selected } = step;
        if let Some(ledger) = &mut self.ledger {
            ledger.enter_now(&stack, &selection);
            ledger.enter_step(&self.stack, &self.selection);
            ledger.leave_now(&self.stack, &self.selection);
            ledger.leave_step(&stack, &selection);
        }
        let stack = std::mem::replace(&mut self.stack, stack);
        let selection = std::mem::replace(&mut self.selection, selection);
        (Undone { label: label.clone(), dirty, selection: selected }, Step { label, dirty, stack, selection, selected })
    }

    /// Lets the oldest steps go past the limits of steps and of bytes.
    fn trim(&mut self) {
        if self.past.is_empty() {
            return;
        }
        let ledger = self.ledger.get_or_insert_with(|| {
            let mut ledger = Ledger::default();
            ledger.enter_now(&self.stack, &self.selection);
            for step in self.past.iter().chain(&self.future) {
                ledger.enter_step(&step.stack, &step.selection);
            }
            ledger
        });
        while self.past.len() > self.limit || (!self.past.is_empty() && ledger.bytes() > self.bytes) {
            if let Some(step) = self.past.pop_front() {
                ledger.leave_step(&step.stack, &step.selection);
            }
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
    /// Mask tiles held pixel by pixel, a selection's among them, each counted once.
    pub mask_tiles: usize,
    /// Bytes of those: one or two a pixel, as the mask's depth is.
    pub mask_bytes: u64,
    /// Bytes of the tiles held pixel by pixel: eight a pixel, in memory or spilled.
    pub pixel_bytes: u64,
    /// Of those tiles, the ones whose words are on a spill's disk alone now.
    pub spilled_tiles: usize,
    /// Bytes of those.
    pub spilled_bytes: u64,
    /// Entries of the layers' and masks' maps of tiles, each map counted once however many stacks share it.
    pub map_entries: usize,
    /// Bytes of those entries: each a tile's place and what it holds, or a pointer to its pixels (the map's own
    /// nodes add about a fifth more).
    pub map_bytes: u64,
}

impl Memory {
    /// What `stacks` hold together.
    pub fn of<'a>(stacks: impl IntoIterator<Item = &'a Stack>) -> Self {
        Self::counted(stacks, [])
    }

    /// What `stacks` and the masks of `selections` hold together.
    fn counted<'a>(
        stacks: impl IntoIterator<Item = &'a Stack>,
        selections: impl IntoIterator<Item = &'a Mask>,
    ) -> Self {
        let mut counting = Counting::default();
        for stack in stacks {
            counting.memory.stacks += 1;
            stack.entries().iter().for_each(|entry| counting.entry(entry));
        }
        selections.into_iter().for_each(|mask| counting.mask(mask));
        let mut memory = counting.memory;
        memory.map_bytes = memory.map_entries as u64 * ENTRY_BYTES;
        memory
    }

    /// Everything counted, in bytes, in memory or spilled.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.pixel_bytes + self.mask_bytes + self.map_bytes
    }

    /// What is in memory, in bytes: everything counted but the tiles spilled.
    #[must_use]
    pub const fn in_memory(&self) -> u64 {
        self.bytes() - self.spilled_bytes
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
            self.mask(mask);
        }
    }

    fn mask(&mut self, mask: &Mask) {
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

    fn pixels(&mut self, map: &Arc<BTreeMap<(i32, i32), Tile>>) {
        if !self.maps.insert(Arc::as_ptr(map).cast()) {
            return;
        }
        self.memory.map_entries += map.len();
        for tile in map.values() {
            match tile {
                Tile::Solid(_) => self.memory.solid_tiles += 1,
                Tile::Pixels(cell) => {
                    if self.tiles.insert(Arc::as_ptr(cell).cast()) {
                        self.memory.pixel_tiles += 1;
                        self.memory.pixel_bytes += cell.bytes();
                        if cell.spilled() {
                            self.memory.spilled_tiles += 1;
                            self.memory.spilled_bytes += cell.bytes();
                        }
                    }
                }
            }
        }
    }
}
