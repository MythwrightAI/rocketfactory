//! What a document's steps hold that the document as it stands does not, kept count of as steps come and go (card
//! rocketfactory-52).
//!
//! Every step shares most of its layers' maps of tiles, and those maps most of their tiles, with the steps beside it.
//! So the ledger counts how many states hold each map: the document as it stands, and its steps. A map's tiles are
//! walked only as the map comes into the document or leaves it, or as the last step that held it is let go. A change
//! walks the maps it changed, and letting a step go walks those nothing else holds, however many steps there are;
//! counting the whole history again ([`Memory`](super::Memory)) walks every map of every step.
//!
//! A map or tile is known by where it is in memory. That is its own for as long as a state holds it, and the ledger
//! is told of a state's leaving while the state is still there.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

use crate::mask::MaskTile;
use crate::tile::Tile;
use crate::{Entry, Mask, Selection, Stack};

/// Bytes an entry of a layer's or a mask's map is counted as: a tile's place and what it holds.
pub(super) const ENTRY_BYTES: u64 = size_of::<((i32, i32), Tile)>() as u64;

/// Which states hold a map.
#[derive(Clone, Copy, Default)]
struct States {
    now: u32,
    steps: u32,
}

/// Where a map stands: in the document as it is, in its steps alone, or in neither.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    Now,
    Steps,
    Nowhere,
}

impl States {
    const fn stands(self) -> Stands {
        match self {
            Self { now: 1.., .. } => Stands::Now,
            Self { steps: 1.., .. } => Stands::Steps,
            _ => Stands::Nowhere,
        }
    }
}

/// How many maps hold a tile, of those in the document as it is and of those in its steps alone.
#[derive(Clone, Copy, Default)]
struct Held {
    now: u32,
    steps: u32,
}

impl Held {
    const fn alone(self) -> bool {
        self.now == 0 && self.steps > 0
    }
}

/// The count.
#[derive(Clone, Default)]
pub(super) struct Ledger {
    maps: HashMap<usize, States, BuildHasherDefault<Place>>,
    tiles: HashMap<usize, Held, BuildHasherDefault<Place>>,
    alone: u64,
}

impl Ledger {
    /// Bytes the steps hold that the document as it stands does not.
    pub(super) const fn bytes(&self) -> u64 {
        self.alone
    }

    /// The document as it stands is now `stack` and `selection`: told before what it was leaves, so what both hold
    /// is never walked.
    pub(super) fn enter_now(&mut self, stack: &Stack, selection: &Selection) {
        each_map(stack, selection, &mut |map| self.count(map, |states| states.now += 1));
    }

    /// The document no longer stands as `stack` and `selection`.
    pub(super) fn leave_now(&mut self, stack: &Stack, selection: &Selection) {
        each_map(stack, selection, &mut |map| self.count(map, |states| states.now -= 1));
    }

    /// A step now holds `stack` and `selection`.
    pub(super) fn enter_step(&mut self, stack: &Stack, selection: &Selection) {
        each_map(stack, selection, &mut |map| self.count(map, |states| states.steps += 1));
    }

    /// The step that held `stack` and `selection` is let go, or is the document as it stands again.
    pub(super) fn leave_step(&mut self, stack: &Stack, selection: &Selection) {
        each_map(stack, selection, &mut |map| self.count(map, |states| states.steps -= 1));
    }

    /// `map`'s states changed by `by`, its tiles walked only where that changes where it stands.
    fn count(&mut self, map: &Map<'_>, by: impl FnOnce(&mut States)) {
        let states = self.maps.entry(map.place()).or_default();
        let was = states.stands();
        by(states);
        let is = states.stands();
        if is == Stands::Nowhere {
            self.maps.remove(&map.place());
        }
        if was == is {
            return;
        }
        let entries = map.entries() * ENTRY_BYTES;
        if was == Stands::Steps {
            self.alone -= entries;
        }
        if is == Stands::Steps {
            self.alone += entries;
        }
        let (tiles, alone) = (&mut self.tiles, &mut self.alone);
        map.each_tile(|place, bytes| {
            let held = tiles.entry(place).or_default();
            let before = held.alone();
            match is {
                Stands::Now => held.now += 1,
                Stands::Steps => held.steps += 1,
                Stands::Nowhere => {}
            }
            match was {
                Stands::Now => held.now -= 1,
                Stands::Steps => held.steps -= 1,
                Stands::Nowhere => {}
            }
            let after = held.alone();
            if held.now == 0 && held.steps == 0 {
                tiles.remove(&place);
            }
            if before {
                *alone -= bytes;
            }
            if after {
                *alone += bytes;
            }
        });
    }
}

impl fmt::Debug for Ledger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Ledger({} bytes, {} maps, {} tiles)", self.alone, self.maps.len(), self.tiles.len())
    }
}

/// A layer's map of tiles, or a mask's.
enum Map<'a> {
    Pixels(&'a Arc<BTreeMap<(i32, i32), Tile>>),
    Mask(&'a Arc<BTreeMap<(i32, i32), MaskTile>>),
}

impl Map<'_> {
    fn place(&self) -> usize {
        match self {
            Self::Pixels(map) => Arc::as_ptr(map).addr(),
            Self::Mask(map) => Arc::as_ptr(map).addr(),
        }
    }

    fn entries(&self) -> u64 {
        match self {
            Self::Pixels(map) => map.len() as u64,
            Self::Mask(map) => map.len() as u64,
        }
    }

    /// Where each tile kept pixel by pixel is, and its bytes: one kept as a single value is in the map's entry.
    fn each_tile(&self, mut each: impl FnMut(usize, u64)) {
        match self {
            Self::Pixels(map) => map.values().for_each(|tile| {
                if let Tile::Pixels(cell) = tile {
                    each(Arc::as_ptr(cell).addr(), cell.bytes());
                }
            }),
            Self::Mask(map) => {
                map.values().filter_map(MaskTile::bytes).for_each(|(place, bytes)| each(place.addr(), bytes));
            }
        }
    }
}

/// Every map `stack` and `selection` hold, as often as they hold it.
fn each_map(stack: &Stack, selection: &Selection, each: &mut dyn FnMut(&Map<'_>)) {
    fn entry(of: &Entry, each: &mut dyn FnMut(&Map<'_>)) {
        let mask = match of {
            Entry::Layer(layer) => {
                each(&Map::Pixels(layer.pixels().map()));
                layer.mask()
            }
            Entry::Group(group) => {
                group.children().iter().for_each(|child| entry(child, each));
                group.mask()
            }
            Entry::Adjustment(adjustment) => adjustment.mask(),
        };
        if let Some(mask) = mask {
            each(&mask_map(mask));
        }
    }
    stack.entries().iter().for_each(|of| entry(of, each));
    each(&mask_map(selection.mask()));
}

fn mask_map(mask: &Mask) -> Map<'_> {
    Map::Mask(mask.map())
}

/// Hashes a place in memory by one multiplication: the places are this process's own, never a file's to choose, so
/// nothing is gained by a hash that cannot be steered, and a tile is looked up for each a change walks.
#[derive(Default)]
struct Place(u64);

impl Hasher for Place {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_usize(usize::from(*b)));
    }

    fn write_usize(&mut self, place: usize) {
        let mixed = (self.0 ^ place as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ (mixed >> 32);
    }
}
