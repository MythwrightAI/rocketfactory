//! The layer stack: pixel layers and groups of them, bottom first, nested, as a plain value.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Count, Limits, Rect, Refusal, Rgba};

use std::sync::Arc;

use crate::layer::runs;
use crate::pixels::Change;
use crate::spill::{Spill, SpillTo};
use crate::{
    Adjustment, AdjustmentLayer, BlendMode, Entry, Format, Group, Layer, LayerId, Mask, MaskDepth, Pixels, StackError,
    TileSize,
};

/// A stack of entries, pixel layers and groups of them, bottom first, over an unbounded canvas, as a plain value:
/// cloning it is cheap (each layer's pixels and each mask are one shared pointer), two stacks compare by what they
/// hold, and a change to one never shows in another. Every layer's pixels are in the stack's [`Format`] and
/// [`TileSize`], in its working space.
///
/// An entry is named by its [`LayerId`] wherever it is; where one goes is a parent (`None` the stack itself, or a
/// group's id) and a place among the parent's entries (0 the bottom). Each change returns the region that looks
/// different, for a view to draw again: the change's region for pixels and masks, and the entry's stored tiles for
/// the rest. A change that is refused says why and changes nothing. Undo is [`Document`](crate::Document)'s, which
/// keeps the stack before each change.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    format: Format,
    size: TileSize,
    space: WorkingSpace,
    limits: Limits,
    entries: Vec<Entry>,
    next: u64,
    /// Where its layers' tiles spill past a budget, if anywhere.
    spill: SpillTo,
}

/// A region converted to half floats on the producer's thread. Only the destination stack owns the tile map
/// and registers the words for spilling, in write order.
#[derive(Debug)]
pub struct PreparedWrite {
    rect: Rect,
    words: Vec<[u16; 4]>,
}

impl Stack {
    /// An empty stack, held to [`Limits::DEFAULT`]: at most 1,000 entries, groups nested 32 deep, 2²⁸ pixels (a 16k
    /// square) in one change, 2²⁰ tiles in one layer or mask, and 1 GiB of buffers read or composited at once (an
    /// 8192 square at 16 bytes a pixel).
    #[must_use]
    pub const fn new(format: Format, size: TileSize, space: WorkingSpace) -> Self {
        Self { format, size, space, limits: Limits::DEFAULT, entries: Vec::new(), next: 1, spill: SpillTo(None) }
    }

    /// The same, the pixel tiles its layers write from now on counted against `spill`'s budget, and past it spilled
    /// to its disk, read back when they are next read. Tiles written before stay in memory. Where tiles are kept is
    /// not part of what a stack is: two stacks that differ only in it are equal.
    #[must_use]
    pub fn with_spill(mut self, spill: Arc<Spill>) -> Self {
        fn spill_to(entries: &mut [Entry], spill: &Arc<Spill>) {
            for entry in entries {
                match entry {
                    Entry::Layer(layer) => layer.pixels.spill_to(Some(Arc::clone(spill))),
                    Entry::Group(group) => spill_to(&mut group.children, spill),
                    Entry::Adjustment(_) => {}
                }
            }
        }
        spill_to(&mut self.entries, &spill);
        self.spill = SpillTo(Some(spill));
        self
    }

    /// Where its layers' tiles spill, if anywhere.
    #[must_use]
    pub fn spill(&self) -> Option<&Arc<Spill>> {
        self.spill.0.as_ref()
    }

    /// The same, held to `limits` (their layers, depth, pixels, tiles and decompressed bytes).
    #[must_use]
    pub fn with_limits(self, limits: Limits) -> Self {
        Self { limits, ..self }
    }

    /// The limits it is held to, for what works on it (a brush stroke's own buffers) to be held to them too.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// What its words mean.
    #[must_use]
    pub const fn format(&self) -> Format {
        self.format
    }

    /// The side of its tiles.
    #[must_use]
    pub const fn tile_size(&self) -> TileSize {
        self.size
    }

    /// The working space its colours are in.
    #[must_use]
    pub const fn working_space(&self) -> WorkingSpace {
        self.space
    }

    /// Its own entries, bottom first.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Every pixel layer, bottom first, groups opened.
    #[must_use]
    pub fn layers(&self) -> Vec<&Layer> {
        let mut out = Vec::new();
        self.entries.iter().for_each(|entry| entry.layers(&mut out));
        out
    }

    /// The entry `id`, if it is here.
    #[must_use]
    pub fn entry(&self, id: LayerId) -> Option<&Entry> {
        self.path(id).map(|path| self.at(&path))
    }

    /// The layer `id`, if it is here and a layer.
    #[must_use]
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.entry(id).and_then(Entry::as_layer)
    }

    /// The group `id`, if it is here and a group.
    #[must_use]
    pub fn group(&self, id: LayerId) -> Option<&Group> {
        self.entry(id).and_then(Entry::as_group)
    }

    /// The adjustment layer `id`, if it is here and one.
    #[must_use]
    pub fn adjustment(&self, id: LayerId) -> Option<&AdjustmentLayer> {
        self.entry(id).and_then(Entry::as_adjustment)
    }

    /// The place of entry `id` among its parent's entries, 0 the bottom.
    #[must_use]
    pub fn place(&self, id: LayerId) -> Option<usize> {
        self.path(id).and_then(|path| path.last().copied())
    }

    /// The parent of entry `id`: `Some(None)` for the stack's own, `Some(Some(group))` for a group's.
    #[must_use]
    pub fn parent(&self, id: LayerId) -> Option<Option<LayerId>> {
        let path = self.path(id)?;
        Some((path.len() > 1).then(|| self.at(&path[..path.len() - 1]).id()))
    }

    /// A new empty layer among the stack's own entries at `place` (their number puts it on top).
    ///
    /// # Errors
    ///
    /// As [`Stack::insert_layer`].
    pub fn insert(&mut self, place: usize, name: &str) -> Result<LayerId, StackError> {
        self.insert_layer(None, place, name)
    }

    /// A new empty layer in `parent` at `place`: visible, unlocked, unclipped, with no mask, opacity and fill 1,
    /// blended normally.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`] and [`StackError::NotAGroup`] for the parent, [`StackError::Locked`] where it is
    /// held by a lock, [`StackError::NoSuchPlace`] past the top, and [`StackError::PastLimit`] past the stack's
    /// limit of entries.
    pub fn insert_layer(&mut self, parent: Option<LayerId>, place: usize, name: &str) -> Result<LayerId, StackError> {
        let id = LayerId(self.next);
        let mut owned = String::new();
        owned.try_reserve_exact(name.len()).map_err(|_| StackError::Memory)?;
        owned.push_str(name);
        let layer = Layer {
            id,
            name: owned,
            opacity: 1.0,
            fill: 1.0,
            blend: BlendMode::Normal,
            visible: true,
            locked: false,
            clipped: false,
            mask: None,
            pixels: Pixels::new(self.format, self.size, self.spill.0.clone()),
        };
        self.put(parent, place, Entry::Layer(layer))?;
        Ok(id)
    }

    /// A new empty group in `parent` at `place`: pass-through, visible, unlocked, with no mask, opacity 1.
    ///
    /// # Errors
    ///
    /// As [`Stack::insert_layer`], and [`StackError::PastLimit`] past the stack's depth of nesting.
    pub fn insert_group(&mut self, parent: Option<LayerId>, place: usize, name: &str) -> Result<LayerId, StackError> {
        let id = LayerId(self.next);
        let group = Group {
            id,
            name: name.to_owned(),
            opacity: 1.0,
            blend: BlendMode::Normal,
            pass_through: true,
            visible: true,
            locked: false,
            mask: None,
            children: Vec::new(),
        };
        self.put(parent, place, Entry::Group(group))?;
        Ok(id)
    }

    /// Takes entry `id` out of the stack, a group with everything in it.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], and [`StackError::Locked`] where it, a group it is in or anything in it is locked.
    pub fn remove(&mut self, id: LayerId) -> Result<Rect, StackError> {
        let path = self.unheld(id)?;
        if let Some(locked) = locked_within(self.at(&path)) {
            return Err(StackError::Locked(locked));
        }
        let dirty = self.dirty(&path);
        let (place, parent) = path.split_last().expect("a path has a place");
        self.children_mut(parent).remove(*place);
        Ok(dirty)
    }

    /// Moves entry `id` to `place` among its parent's entries, the others keeping their order. A locked entry may be
    /// moved.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], and [`StackError::NoSuchPlace`] past the top.
    pub fn move_to(&mut self, id: LayerId, place: usize) -> Result<Rect, StackError> {
        let parent = self.parent(id).ok_or(StackError::NoSuchLayer(id))?;
        self.move_into(id, parent, place)
    }

    /// Moves entry `id` into `parent` (`None` the stack itself) at `place`, counted among the parent's entries once
    /// `id` is out of them. A locked entry may be moved, but not within, into or out of a locked group.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], [`StackError::NotAGroup`] for the parent, [`StackError::IntoItself`] for a group
    /// moved into itself or into a group in it, [`StackError::Locked`] where either parent is held by a lock,
    /// [`StackError::NoSuchPlace`] past the top, and [`StackError::PastLimit`] past the depth of nesting.
    pub fn move_into(&mut self, id: LayerId, parent: Option<LayerId>, place: usize) -> Result<Rect, StackError> {
        let from = self.path(id).ok_or(StackError::NoSuchLayer(id))?;
        if let Some(parent) = parent {
            let to = self.path(parent).ok_or(StackError::NoSuchLayer(parent))?;
            if to.starts_with(&from) {
                return Err(StackError::IntoItself(id));
            }
        }
        let same_parent = self.parent(id) == Some(parent);
        self.held(&from[..from.len() - 1])?;
        if !same_parent && let Some(parent) = parent {
            self.held(&self.path(parent).expect("found above"))?;
        }
        let places = self.children_of(parent)?.len() - usize::from(same_parent);
        if place > places {
            return Err(StackError::NoSuchPlace { index: place, places: places + 1 });
        }
        if same_parent && from.last() == Some(&place) {
            return Ok(Rect::EMPTY);
        }
        let entry = self.at(&from).clone();
        self.check_room(parent, &entry, false)?;
        let before = self.dirty(&from);
        let (at, above) = from.split_last().expect("a path has a place");
        let entry = self.children_mut(above).remove(*at);
        let mut to = match parent {
            None => Vec::new(),
            Some(parent) => self.path(parent).expect("the parent is still here"),
        };
        self.children_mut(&to).insert(place, entry);
        to.push(place);
        Ok(before.union(self.dirty(&to)))
    }

    /// Renames entry `id`; a locked one may be renamed. Nothing looks different.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`].
    pub fn rename(&mut self, id: LayerId, name: &str) -> Result<Rect, StackError> {
        let path = self.path(id).ok_or(StackError::NoSuchLayer(id))?;
        match self.at_mut(&path) {
            Entry::Layer(layer) => layer.name = name.to_owned(),
            Entry::Group(group) => group.name = name.to_owned(),
            Entry::Adjustment(adjustment) => adjustment.name = name.to_owned(),
        }
        Ok(Rect::EMPTY)
    }

    /// Shows or hides entry `id`; a locked one may be.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`].
    pub fn set_visible(&mut self, id: LayerId, visible: bool) -> Result<Rect, StackError> {
        let path = self.path(id).ok_or(StackError::NoSuchLayer(id))?;
        match self.at_mut(&path) {
            Entry::Layer(layer) => layer.visible = visible,
            Entry::Group(group) => group.visible = visible,
            Entry::Adjustment(adjustment) => adjustment.visible = visible,
        }
        Ok(self.dirty(&path))
    }

    /// Locks or unlocks entry `id`. Nothing looks different.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`].
    pub fn set_locked(&mut self, id: LayerId, locked: bool) -> Result<Rect, StackError> {
        let path = self.path(id).ok_or(StackError::NoSuchLayer(id))?;
        match self.at_mut(&path) {
            Entry::Layer(layer) => layer.locked = locked,
            Entry::Group(group) => group.locked = locked,
            Entry::Adjustment(adjustment) => adjustment.locked = locked,
        }
        Ok(Rect::EMPTY)
    }

    /// Sets entry `id`'s opacity, 0 to 1.
    ///
    /// # Errors
    ///
    /// [`StackError::NotAFraction`], [`StackError::NoSuchLayer`] and [`StackError::Locked`].
    pub fn set_opacity(&mut self, id: LayerId, opacity: f32) -> Result<Rect, StackError> {
        let value = fraction("opacity", opacity)?;
        let path = self.unheld(id)?;
        match self.at_mut(&path) {
            Entry::Layer(layer) => layer.opacity = value,
            Entry::Group(group) => group.opacity = value,
            Entry::Adjustment(adjustment) => adjustment.opacity = value,
        }
        Ok(self.dirty(&path))
    }

    /// Sets layer `id`'s fill, 0 to 1.
    ///
    /// # Errors
    ///
    /// [`StackError::NotAFraction`], [`StackError::NoSuchLayer`], [`StackError::NotALayer`] and
    /// [`StackError::Locked`].
    pub fn set_fill(&mut self, id: LayerId, fill: f32) -> Result<Rect, StackError> {
        let value = fraction("fill", fill)?;
        self.unheld_layer(id)?.fill = value;
        Ok(self.affected(id))
    }

    /// Sets how entry `id` mixes with what is below it: a layer's mode, or an isolated group's (a pass-through
    /// group keeps it for when it is isolated).
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`] and [`StackError::Locked`].
    pub fn set_blend(&mut self, id: LayerId, mode: BlendMode) -> Result<Rect, StackError> {
        let path = self.unheld(id)?;
        match self.at_mut(&path) {
            Entry::Layer(layer) => layer.blend = mode,
            Entry::Group(group) => group.blend = mode,
            Entry::Adjustment(adjustment) => adjustment.blend = mode,
        }
        Ok(self.dirty(&path))
    }

    /// Makes group `id` pass-through or isolated.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], [`StackError::NotAGroup`] and [`StackError::Locked`].
    pub fn set_pass_through(&mut self, id: LayerId, pass_through: bool) -> Result<Rect, StackError> {
        let path = self.unheld(id)?;
        let Entry::Group(group) = self.at_mut(&path) else { return Err(StackError::NotAGroup(id)) };
        group.pass_through = pass_through;
        Ok(self.dirty(&path))
    }

    /// Clips layer or adjustment layer `id` to the layer below it, or no longer.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], [`StackError::NotALayer`] for a group, and [`StackError::Locked`].
    pub fn set_clipped(&mut self, id: LayerId, clipped: bool) -> Result<Rect, StackError> {
        let path = self.unheld(id)?;
        let before = self.dirty(&path);
        match self.at_mut(&path) {
            Entry::Layer(layer) => layer.clipped = clipped,
            Entry::Adjustment(adjustment) => adjustment.clipped = clipped,
            Entry::Group(_) => return Err(StackError::NotALayer(id)),
        }
        Ok(before.union(self.dirty(&path)))
    }

    /// A new adjustment layer in `parent` at `place`, doing `adjustment`: visible, unlocked, unclipped, with no
    /// mask, opacity 1, blended normally.
    ///
    /// # Errors
    ///
    /// [`StackError::Adjustment`] for parameters out of their ranges, and as [`Stack::insert_layer`].
    pub fn insert_adjustment(
        &mut self,
        parent: Option<LayerId>,
        place: usize,
        name: &str,
        adjustment: Adjustment,
    ) -> Result<LayerId, StackError> {
        adjustment.check().map_err(StackError::Adjustment)?;
        let id = LayerId(self.next);
        let layer = AdjustmentLayer {
            id,
            name: name.to_owned(),
            opacity: 1.0,
            blend: BlendMode::Normal,
            visible: true,
            locked: false,
            clipped: false,
            mask: None,
            adjustment,
        };
        self.put(parent, place, Entry::Adjustment(layer))?;
        Ok(id)
    }

    /// Gives adjustment layer `id` new parameters, or a new kind of adjustment.
    ///
    /// # Errors
    ///
    /// [`StackError::Adjustment`], [`StackError::NoSuchLayer`], [`StackError::NotAnAdjustment`] and
    /// [`StackError::Locked`].
    pub fn set_adjustment(&mut self, id: LayerId, adjustment: Adjustment) -> Result<Rect, StackError> {
        adjustment.check().map_err(StackError::Adjustment)?;
        let path = self.unheld(id)?;
        let Entry::Adjustment(layer) = self.at_mut(&path) else { return Err(StackError::NotAnAdjustment(id)) };
        layer.adjustment = adjustment;
        Ok(self.dirty(&path))
    }

    /// Gives entry `id` a new mask of `depth` that shows everything (`reveal`) or nothing, in place of any it had.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`] and [`StackError::Locked`].
    pub fn add_mask(&mut self, id: LayerId, depth: MaskDepth, reveal: bool) -> Result<Rect, StackError> {
        let path = self.unheld(id)?;
        *self.at_mut(&path).mask_mut() = Some(Mask::new(depth, self.size, reveal));
        Ok(self.dirty(&path))
    }

    /// Takes entry `id`'s mask away.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], [`StackError::Locked`] and [`StackError::NoMask`].
    pub fn remove_mask(&mut self, id: LayerId) -> Result<Rect, StackError> {
        let path = self.unheld(id)?;
        self.at_mut(&path).mask_mut().take().ok_or(StackError::NoMask(id))?;
        Ok(self.dirty(&path))
    }

    /// Writes `values` (0 hidden to 1 shown, row by row) over `rect` of entry `id`'s mask.
    ///
    /// # Errors
    ///
    /// [`StackError::WrongLength`] unless there is one value for each pixel of `rect`, [`StackError::NoSuchLayer`],
    /// [`StackError::Locked`], [`StackError::NoMask`], and [`StackError::PastLimit`] past the stack's pixels in one
    /// change or tiles in one mask.
    pub fn write_mask(&mut self, id: LayerId, rect: Rect, values: &[f32]) -> Result<Rect, StackError> {
        if values.len() as u64 != rect.area() {
            return Err(StackError::WrongLength { expected: rect.area(), given: values.len() });
        }
        self.mask_within_limits(id, rect, None)?.write(rect, values)?;
        Ok(rect)
    }

    /// Sets every pixel of `rect` of entry `id`'s mask to `value`, 0 hidden to 1 shown.
    ///
    /// # Errors
    ///
    /// As [`Stack::write_mask`], but for the number of values.
    pub fn fill_mask(&mut self, id: LayerId, rect: Rect, value: f32) -> Result<Rect, StackError> {
        self.mask_within_limits(id, rect, Some(value))?.fill(rect, value);
        Ok(rect)
    }

    /// Writes `pixels` (straight alpha, row by row) over `rect` of layer `id`, each as [`Format::store`] keeps it.
    ///
    /// # Errors
    ///
    /// [`StackError::WrongLength`] unless there is one pixel for each of `rect`'s, [`StackError::NoSuchLayer`],
    /// [`StackError::NotALayer`], [`StackError::Locked`], and [`StackError::PastLimit`] past the stack's pixels in
    /// one change or tiles in one layer.
    pub fn write(&mut self, id: LayerId, rect: Rect, pixels: &[Rgba]) -> Result<Rect, StackError> {
        if pixels.len() as u64 != rect.area() {
            return Err(StackError::WrongLength { expected: rect.area(), given: pixels.len() });
        }
        self.pixels_within_limits(id, rect, Change::Write)?.write(rect, pixels)?;
        Ok(rect)
    }

    /// Converts a row-major slice to half floats, applying `straight` to each pixel without an intermediate
    /// RGBA buffer. Workers can prepare regions concurrently and pass them to [`Stack::write_prepared`].
    ///
    /// # Errors
    ///
    /// [`StackError::EncodedWords`] for an integer stack, [`StackError::WrongLength`] for a mismatched slice,
    /// or [`StackError::PastLimit`] if the region exceeds the pixel or buffer limits.
    pub fn prepare_write<T>(
        &self,
        rect: Rect,
        pixels: &[T],
        mut straight: impl FnMut(&T) -> Rgba,
    ) -> Result<PreparedWrite, StackError> {
        if self.format != Format::F16 {
            return Err(StackError::EncodedWords);
        }
        if pixels.len() as u64 != rect.area() {
            return Err(StackError::WrongLength { expected: rect.area(), given: pixels.len() });
        }
        self.limits.pixels(u64::from(rect.width()), u64::from(rect.height())).map_err(StackError::PastLimit)?;
        // Even a zero-sized input element must leave room for eight bytes in the output vector.
        let limit = self.limits.decompressed_bytes.min(isize::MAX as u64);
        within_bytes(rect.area().saturating_mul(8), Limits { decompressed_bytes: limit, ..self.limits })?;
        let words = pixels.iter().map(|p| Format::F16.store(straight(p))).collect();
        Ok(PreparedWrite { rect, words })
    }

    /// Writes a prepared region. For an atomic page, write successive bounded batches to a clone and
    /// replace the original only after the last successful write.
    ///
    /// # Errors
    ///
    /// As [`Stack::write`] for the destination layer and limits, and [`StackError::EncodedWords`] for an integer stack.
    pub fn write_prepared(&mut self, id: LayerId, prepared: PreparedWrite) -> Result<Rect, StackError> {
        if self.format != Format::F16 {
            return Err(StackError::EncodedWords);
        }
        let PreparedWrite { rect, words } = prepared;
        self.pixels_within_limits(id, rect, Change::Write)?.write_words(rect, words);
        Ok(rect)
    }

    /// Sets every pixel of `rect` of layer `id` to `pixel` (straight alpha). A tile `rect` covers whole is kept as
    /// one pixel's words, so filling costs memory only along `rect`'s edges.
    ///
    /// # Errors
    ///
    /// As [`Stack::write`], but for the number of pixels.
    pub fn fill_region(&mut self, id: LayerId, rect: Rect, pixel: Rgba) -> Result<Rect, StackError> {
        let clearing = self.format.store(pixel) == [0; 4];
        let change = if clearing { Change::Clear } else { Change::Fill };
        self.pixels_within_limits(id, rect, change)?.fill(rect, pixel);
        Ok(rect)
    }

    /// Makes every pixel of `rect` of layer `id` transparent, letting go of the tiles it empties.
    ///
    /// # Errors
    ///
    /// As [`Stack::fill_region`].
    pub fn clear_region(&mut self, id: LayerId, rect: Rect) -> Result<Rect, StackError> {
        self.fill_region(id, rect, Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 })
    }

    /// The pixels of `rect` of layer `id`, straight alpha, row by row; transparent where nothing is stored.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], [`StackError::NotALayer`], and [`StackError::PastLimit`] where `rect` passes the
    /// stack's pixels in one change or its bytes (16 a pixel) the stack's decompressed bytes, before anything is
    /// allocated. At the default 1 GiB, an 8192 square is the most read at once; a larger document is read a region
    /// at a time.
    pub fn read(&self, id: LayerId, rect: Rect) -> Result<Vec<Rgba>, StackError> {
        let entry = self.entry(id).ok_or(StackError::NoSuchLayer(id))?;
        let layer = entry.as_layer().ok_or(StackError::NotALayer(id))?;
        self.region(rect, std::mem::size_of::<Rgba>() as u64)?;
        Ok(layer.pixels.read(rect))
    }

    /// How much of each pixel of `rect` entry `id`'s mask shows, row by row.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], [`StackError::NoMask`], and [`StackError::PastLimit`] as for [`Stack::read`], at
    /// 4 bytes a pixel.
    pub fn read_mask(&self, id: LayerId, rect: Rect) -> Result<Vec<f32>, StackError> {
        let entry = self.entry(id).ok_or(StackError::NoSuchLayer(id))?;
        let mask = entry.mask().ok_or(StackError::NoMask(id))?;
        self.region(rect, 4)?;
        Ok(mask.read(rect))
    }

    /// That `bytes` held at once stay within the decompressed bytes the stack allows.
    pub(crate) fn holds(&self, bytes: u64) -> Result<(), StackError> {
        let limit = self.limits.decompressed_bytes;
        if bytes <= limit {
            return Ok(());
        }
        Err(StackError::PastLimit(Refusal::PastLimit { what: "bytes held at once", asked: Some(bytes), limit }))
    }

    /// That buffers of `rect`, `bytes` a pixel in all, stay within the limits: their pixels, and their bytes within
    /// the decompressed bytes. The pixels, which then fit a `usize` anywhere the crate is built.
    pub(crate) fn region(&self, rect: Rect, bytes: u64) -> Result<usize, StackError> {
        let pixels =
            self.limits.pixels(u64::from(rect.width()), u64::from(rect.height())).map_err(StackError::PastLimit)?;
        let limit = self.limits.decompressed_bytes;
        match pixels.checked_mul(bytes) {
            Some(asked) if asked <= limit => Ok(pixels as usize),
            asked => Err(StackError::PastLimit(Refusal::PastLimit { what: "bytes of pixels", asked, limit })),
        }
    }

    /// The region that may look different when entry `id` changes, or was just inserted, moved or clipped: its own
    /// stored tiles (a group's: every layer's in it), joined with those of the clipped entries directly above it,
    /// whose base it is or decides. An insert returns the new entry's id, and this is the region the insert changed:
    /// an empty layer put under clipped layers becomes their base, and they no longer show until it has pixels.
    #[must_use]
    pub fn affected(&self, id: LayerId) -> Rect {
        self.path(id).map_or(Rect::EMPTY, |path| self.dirty(&path))
    }

    /// What looks different when the entry at `path` changes: its tiles; those of the run the composite reads it in
    /// ([`runs`]: its base and every entry clipped to it) and of the run just below its place, whose set it may join,
    /// leave or end; and those of the clipped entries directly above it, which draw unclipped above a group. A
    /// structural change takes this before and after it.
    /// Where any of those is or holds an adjustment layer, which changes whatever is below it, every entry's.
    fn dirty(&self, path: &[usize]) -> Rect {
        let (place, parent) = path.split_last().expect("a path has a place");
        let siblings = if parent.is_empty() {
            &self.entries[..]
        } else {
            match self.at(parent) {
                Entry::Group(group) => &group.children[..],
                _ => unreachable!("a path goes through groups"),
            }
        };
        let runs = runs(siblings);
        let holding = |i: usize| runs.iter().find(|run| run.contains(&i)).cloned().unwrap_or(0..0);
        let below = place.checked_sub(1).map_or(0..0, holding);
        let above = siblings[place + 1..].iter().take_while(|entry| entry.clipped());
        let reached: Vec<&Entry> = std::iter::once(&siblings[*place])
            .chain(holding(*place).chain(below).map(|i| &siblings[i]))
            .chain(above)
            .collect();
        // An adjustment layer changes whatever is below it, and, once its base goes, may reach past any base.
        if reached.iter().any(|entry| entry.adjusts()) {
            return self.entries.iter().fold(Rect::EMPTY, |bounds, entry| bounds.union(entry.bounds()));
        }
        reached.into_iter().fold(Rect::EMPTY, |region, entry| region.union(entry.bounds()))
    }

    /// The places leading to entry `id`, from the stack's own entries down.
    fn path(&self, id: LayerId) -> Option<Vec<usize>> {
        fn find(entries: &[Entry], id: LayerId, path: &mut Vec<usize>) -> bool {
            for (i, entry) in entries.iter().enumerate() {
                path.push(i);
                if entry.id() == id {
                    return true;
                }
                if let Entry::Group(group) = entry
                    && find(&group.children, id, path)
                {
                    return true;
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        find(&self.entries, id, &mut path).then_some(path)
    }

    fn at(&self, path: &[usize]) -> &Entry {
        let (last, above) = path.split_last().expect("a path has a place");
        let mut entries = &self.entries;
        for i in above {
            entries = match &entries[*i] {
                Entry::Group(group) => &group.children,
                _ => unreachable!("a path goes through groups"),
            };
        }
        &entries[*last]
    }

    fn at_mut(&mut self, path: &[usize]) -> &mut Entry {
        let (last, above) = path.split_last().expect("a path has a place");
        &mut self.children_mut(above)[*last]
    }

    /// The entries of the group at `path`, or the stack's own for an empty path.
    fn children_mut(&mut self, path: &[usize]) -> &mut Vec<Entry> {
        let mut entries = &mut self.entries;
        for i in path {
            entries = match &mut entries[*i] {
                Entry::Group(group) => &mut group.children,
                _ => unreachable!("a path goes through groups"),
            };
        }
        entries
    }

    /// The entries of `parent`, which must be a group, or the stack's own.
    fn children_of(&self, parent: Option<LayerId>) -> Result<&[Entry], StackError> {
        match parent {
            None => Ok(&self.entries),
            Some(id) => match self.entry(id) {
                None => Err(StackError::NoSuchLayer(id)),
                Some(Entry::Group(group)) => Ok(&group.children),
                Some(_) => Err(StackError::NotAGroup(id)),
            },
        }
    }

    /// Puts `entry` into `parent` at `place`, giving out its id.
    fn put(&mut self, parent: Option<LayerId>, place: usize, entry: Entry) -> Result<(), StackError> {
        let places = self.children_of(parent)?.len();
        if place > places {
            return Err(StackError::NoSuchPlace { index: place, places: places + 1 });
        }
        let to = match parent {
            None => Vec::new(),
            Some(parent) => self.path(parent).expect("checked above"),
        };
        self.held(&to)?;
        self.check_room(parent, &entry, true)?;
        self.children_mut(&to).try_reserve(1).map_err(|_| StackError::Memory)?;
        self.next += 1;
        self.children_mut(&to).insert(place, entry);
        Ok(())
    }

    /// That `entry`, put into `parent` (a new entry, or one moved), stays within the limits of entries and nesting.
    fn check_room(&self, parent: Option<LayerId>, entry: &Entry, new: bool) -> Result<(), StackError> {
        if new {
            let count = self.entries.iter().map(Entry::count).sum::<usize>() + entry.count();
            self.limits.count(Count::Layers, count as u64).map_err(StackError::PastLimit)?;
        }
        let inside = parent.and_then(|id| self.path(id)).map_or(0, |path| path.len());
        self.limits.count(Count::Depth, (inside + entry.depth()) as u64).map_err(StackError::PastLimit)?;
        Ok(())
    }

    /// That nothing at `path`, or any group above it, is locked.
    fn held(&self, path: &[usize]) -> Result<(), StackError> {
        for end in 1..=path.len() {
            let entry = self.at(&path[..end]);
            if entry.locked() {
                return Err(StackError::Locked(entry.id()));
            }
        }
        Ok(())
    }

    /// The path of entry `id`, held by no lock.
    fn unheld(&self, id: LayerId) -> Result<Vec<usize>, StackError> {
        let path = self.path(id).ok_or(StackError::NoSuchLayer(id))?;
        self.held(&path)?;
        Ok(path)
    }

    /// Layer `id`, held by no lock.
    fn unheld_layer(&mut self, id: LayerId) -> Result<&mut Layer, StackError> {
        let path = self.path(id).ok_or(StackError::NoSuchLayer(id))?;
        if !matches!(self.at(&path), Entry::Layer(_)) {
            return Err(StackError::NotALayer(id));
        }
        self.held(&path)?;
        match self.at_mut(&path) {
            Entry::Layer(layer) => Ok(layer),
            _ => unreachable!("checked above"),
        }
    }

    /// Layer `id`'s pixels, held by no lock, where a change to `rect` stays within the limits, all checked before
    /// anything is allocated: its pixels; the tiles the layer holds with those the change may add (none for a clear);
    /// and the bytes of tiles it may write pixel by pixel within the decompressed bytes, so that a thin fill across
    /// many tiles, or a clear cutting through many stored ones, is refused rather than made.
    fn pixels_within_limits(&mut self, id: LayerId, rect: Rect, change: Change) -> Result<&mut Pixels, StackError> {
        let limits = self.limits;
        limits.pixels(u64::from(rect.width()), u64::from(rect.height())).map_err(StackError::PastLimit)?;
        let pixels = &mut self.unheld_layer(id)?.pixels;
        let tiles = pixels.tile_count() as u64 + pixels.new_tiles(rect, change == Change::Clear);
        limits.count(Count::Tiles, tiles).map_err(StackError::PastLimit)?;
        within_bytes(pixels.bytes_written(rect, change), limits)?;
        Ok(pixels)
    }

    /// Entry `id`'s mask, held by no lock, where a change to `rect` (to `value` everywhere, for a fill) stays within
    /// the limits, as for pixels.
    fn mask_within_limits(&mut self, id: LayerId, rect: Rect, value: Option<f32>) -> Result<&mut Mask, StackError> {
        let limits = self.limits;
        limits.pixels(u64::from(rect.width()), u64::from(rect.height())).map_err(StackError::PastLimit)?;
        let path = self.unheld(id)?;
        let mask = self.at_mut(&path).mask_mut().as_mut().ok_or(StackError::NoMask(id))?;
        let tiles = mask.tile_count() as u64 + mask.new_tiles(rect, value);
        limits.count(Count::Tiles, tiles).map_err(StackError::PastLimit)?;
        within_bytes(mask.bytes_written(rect, value), limits)?;
        Ok(mask)
    }
}

/// That a change writing `asked` bytes of tiles stays within the decompressed bytes.
fn within_bytes(asked: u64, limits: Limits) -> Result<(), StackError> {
    let limit = limits.decompressed_bytes;
    if asked > limit {
        return Err(StackError::PastLimit(Refusal::PastLimit { what: "bytes of tiles", asked: Some(asked), limit }));
    }
    Ok(())
}

/// The first locked entry within `entry` (itself left out), if any.
fn locked_within(entry: &Entry) -> Option<LayerId> {
    let Entry::Group(group) = entry else { return None };
    group.children.iter().find_map(|child| if child.locked() { Some(child.id()) } else { locked_within(child) })
}

fn fraction(what: &'static str, value: f32) -> Result<f32, StackError> {
    if (0.0..=1.0).contains(&value) { Ok(value) } else { Err(StackError::NotAFraction { what, value }) }
}
