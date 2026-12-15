//! The layer stack: pixel layers, bottom first, each with its opacity, fill, visibility and lock, as a plain value.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Count, Limits, Rect, Refusal, Rgba};

use crate::pixels::Change;
use crate::{BlendMode, Format, Pixels, StackError, TileSize};

/// A layer's name in its stack: given once, never reused by that stack value, kept as the layer moves. The next id is
/// part of the stack, so undoing an insert takes its id back too, and the next insert may give it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(pub u64);

/// A pixel layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    id: LayerId,
    name: String,
    opacity: f32,
    fill: f32,
    blend: BlendMode,
    visible: bool,
    locked: bool,
    pixels: Pixels,
}

impl Layer {
    /// Its id.
    #[must_use]
    pub const fn id(&self) -> LayerId {
        self.id
    }

    /// Its name, as a person gave it.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How much of the layer shows, 0 to 1: its pixels and, when layers have effects, those too.
    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    /// How much of its pixels show, 0 to 1, apart from its effects. With no effects (raster 1 has none) the two
    /// multiply.
    #[must_use]
    pub const fn fill(&self) -> f32 {
        self.fill
    }

    /// How it mixes with what is below it.
    #[must_use]
    pub const fn blend(&self) -> BlendMode {
        self.blend
    }

    /// Whether it is composited.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    /// Whether it refuses changes to its pixels, its opacity, fill and blend mode, and being removed. A locked layer
    /// may still be shown, hidden, renamed, moved and unlocked.
    #[must_use]
    pub const fn locked(&self) -> bool {
        self.locked
    }

    /// Its pixels.
    #[must_use]
    pub const fn pixels(&self) -> &Pixels {
        &self.pixels
    }
}

/// A stack of pixel layers, bottom first, over an unbounded canvas, as a plain value: cloning it is cheap (each
/// layer's pixels are one shared pointer), two stacks compare by what they hold, and a change to one never shows in
/// another. Every layer's pixels are in the stack's [`Format`] and [`TileSize`], in its working space.
///
/// Each change returns the region that looks different, for a view to draw again: the change's region for pixels,
/// and the layer's stored tiles for its opacity, fill, blend mode, visibility, place or removal. A change that is
/// refused says why and changes nothing. Undo is [`Document`](crate::Document)'s, which keeps the stack before each change.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    format: Format,
    size: TileSize,
    space: WorkingSpace,
    limits: Limits,
    layers: Vec<Layer>,
    next: u64,
}

impl Stack {
    /// An empty stack, held to [`Limits::DEFAULT`]: at most 1,000 layers, 2²⁸ pixels (a 16k square) in one change,
    /// 2²⁰ tiles in one layer, and 1 GiB in one buffer read or composited (an 8192 square at 16 bytes a pixel).
    #[must_use]
    pub const fn new(format: Format, size: TileSize, space: WorkingSpace) -> Self {
        Self { format, size, space, limits: Limits::DEFAULT, layers: Vec::new(), next: 1 }
    }

    /// The same, held to `limits` (their layers, pixels, tiles and decompressed bytes).
    #[must_use]
    pub fn with_limits(self, limits: Limits) -> Self {
        Self { limits, ..self }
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

    /// The layers, bottom first.
    #[must_use]
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// The layer `id`, if it is here.
    #[must_use]
    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.id == id)
    }

    /// The place of layer `id`, 0 the bottom, if it is here.
    #[must_use]
    pub fn place(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|layer| layer.id == id)
    }

    /// A new empty layer at `place` (0 the bottom; the number of layers puts it on top): visible, unlocked, opacity
    /// and fill 1, blended normally.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchPlace`] past the top, and [`StackError::PastLimit`] past the stack's limit of layers.
    pub fn insert(&mut self, place: usize, name: &str) -> Result<LayerId, StackError> {
        if place > self.layers.len() {
            return Err(StackError::NoSuchPlace { index: place, places: self.layers.len() + 1 });
        }
        self.limits.count(Count::Layers, self.layers.len() as u64 + 1).map_err(StackError::PastLimit)?;
        let id = LayerId(self.next);
        self.next += 1;
        let pixels = Pixels::new(self.format, self.size);
        let layer = Layer {
            id,
            name: name.to_owned(),
            opacity: 1.0,
            fill: 1.0,
            blend: BlendMode::Normal,
            visible: true,
            locked: false,
            pixels,
        };
        self.layers.insert(place, layer);
        Ok(id)
    }

    /// Takes layer `id` out of the stack.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], and [`StackError::Locked`] for a locked layer.
    pub fn remove(&mut self, id: LayerId) -> Result<Rect, StackError> {
        let place = self.unlocked(id)?;
        Ok(self.layers.remove(place).pixels.bounds())
    }

    /// Moves layer `id` to `place` (0 the bottom), the others keeping their order. A locked layer may be moved.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], and [`StackError::NoSuchPlace`] past the top.
    pub fn move_to(&mut self, id: LayerId, place: usize) -> Result<Rect, StackError> {
        let from = self.place(id).ok_or(StackError::NoSuchLayer(id))?;
        if place >= self.layers.len() {
            return Err(StackError::NoSuchPlace { index: place, places: self.layers.len() });
        }
        let layer = self.layers.remove(from);
        let bounds = layer.pixels.bounds();
        self.layers.insert(place, layer);
        Ok(if from == place { Rect::EMPTY } else { bounds })
    }

    /// Renames layer `id`; a locked layer may be renamed. Nothing looks different.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`].
    pub fn rename(&mut self, id: LayerId, name: &str) -> Result<Rect, StackError> {
        self.layer_mut(id)?.name = name.to_owned();
        Ok(Rect::EMPTY)
    }

    /// Sets layer `id`'s opacity, 0 to 1.
    ///
    /// # Errors
    ///
    /// [`StackError::NotAFraction`], [`StackError::NoSuchLayer`] and [`StackError::Locked`].
    pub fn set_opacity(&mut self, id: LayerId, opacity: f32) -> Result<Rect, StackError> {
        let value = fraction("opacity", opacity)?;
        let place = self.unlocked(id)?;
        let layer = &mut self.layers[place];
        layer.opacity = value;
        Ok(layer.pixels.bounds())
    }

    /// Sets layer `id`'s fill, 0 to 1.
    ///
    /// # Errors
    ///
    /// [`StackError::NotAFraction`], [`StackError::NoSuchLayer`] and [`StackError::Locked`].
    pub fn set_fill(&mut self, id: LayerId, fill: f32) -> Result<Rect, StackError> {
        let value = fraction("fill", fill)?;
        let place = self.unlocked(id)?;
        let layer = &mut self.layers[place];
        layer.fill = value;
        Ok(layer.pixels.bounds())
    }

    /// Sets how layer `id` mixes with what is below it.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`] and [`StackError::Locked`].
    pub fn set_blend(&mut self, id: LayerId, mode: BlendMode) -> Result<Rect, StackError> {
        let place = self.unlocked(id)?;
        let layer = &mut self.layers[place];
        layer.blend = mode;
        Ok(layer.pixels.bounds())
    }

    /// Shows or hides layer `id`; a locked layer may be.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`].
    pub fn set_visible(&mut self, id: LayerId, visible: bool) -> Result<Rect, StackError> {
        let layer = self.layer_mut(id)?;
        layer.visible = visible;
        Ok(layer.pixels.bounds())
    }

    /// Locks or unlocks layer `id`. Nothing looks different.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`].
    pub fn set_locked(&mut self, id: LayerId, locked: bool) -> Result<Rect, StackError> {
        self.layer_mut(id)?.locked = locked;
        Ok(Rect::EMPTY)
    }

    /// Writes `pixels` (straight alpha, row by row) over `rect` of layer `id`, each as [`Format::store`] keeps it.
    ///
    /// # Errors
    ///
    /// [`StackError::WrongLength`] unless there is one pixel for each of `rect`'s, [`StackError::NoSuchLayer`],
    /// [`StackError::Locked`], and [`StackError::PastLimit`] past the stack's pixels in one change or tiles in one
    /// layer.
    pub fn write(&mut self, id: LayerId, rect: Rect, pixels: &[Rgba]) -> Result<Rect, StackError> {
        if pixels.len() as u64 != rect.area() {
            return Err(StackError::WrongLength { expected: rect.area(), given: pixels.len() });
        }
        let place = self.within_limits(id, rect, Change::Write)?;
        self.layers[place].pixels.write(rect, pixels);
        Ok(rect)
    }

    /// Sets every pixel of `rect` of layer `id` to `pixel` (straight alpha). A tile `rect` covers whole is kept as
    /// one pixel's words, so filling costs memory only along `rect`'s edges.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], [`StackError::Locked`], and [`StackError::PastLimit`] past the stack's pixels in
    /// one change or tiles in one layer.
    pub fn fill_region(&mut self, id: LayerId, rect: Rect, pixel: Rgba) -> Result<Rect, StackError> {
        let clearing = self.format.store(pixel) == [0; 4];
        let change = if clearing { Change::Clear } else { Change::Fill };
        let place = self.within_limits(id, rect, change)?;
        self.layers[place].pixels.fill(rect, pixel);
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

    fn layer_mut(&mut self, id: LayerId) -> Result<&mut Layer, StackError> {
        self.layers.iter_mut().find(|layer| layer.id == id).ok_or(StackError::NoSuchLayer(id))
    }

    /// The place of layer `id`, which must be unlocked.
    fn unlocked(&self, id: LayerId) -> Result<usize, StackError> {
        let place = self.place(id).ok_or(StackError::NoSuchLayer(id))?;
        if self.layers[place].locked { Err(StackError::Locked(id)) } else { Ok(place) }
    }

    /// The pixels of `rect` of layer `id`, straight alpha, row by row; transparent where nothing is stored.
    ///
    /// # Errors
    ///
    /// [`StackError::NoSuchLayer`], and [`StackError::PastLimit`] where `rect` passes the stack's pixels in one change
    /// or its bytes (16 a pixel) the stack's decompressed bytes, before anything is allocated. At the default 1 GiB,
    /// an 8192 square is the most read at once; a larger document is read a region at a time.
    pub fn read(&self, id: LayerId, rect: Rect) -> Result<Vec<Rgba>, StackError> {
        let layer = self.layer(id).ok_or(StackError::NoSuchLayer(id))?;
        self.region(rect, std::mem::size_of::<Rgba>() as u64)?;
        Ok(layer.pixels.read(rect))
    }

    /// That a buffer of `rect`, `bytes` a pixel, stays within the limits: its pixels, and its bytes within the
    /// decompressed bytes. Its pixels, which then fit a `usize` anywhere the crate is built.
    pub(crate) fn region(&self, rect: Rect, bytes: u64) -> Result<usize, StackError> {
        let pixels =
            self.limits.pixels(u64::from(rect.width()), u64::from(rect.height())).map_err(StackError::PastLimit)?;
        let limit = self.limits.decompressed_bytes;
        match pixels.checked_mul(bytes) {
            Some(asked) if asked <= limit => Ok(pixels as usize),
            asked => Err(StackError::PastLimit(Refusal::PastLimit { what: "bytes of pixels", asked, limit })),
        }
    }

    /// The place of layer `id`, unlocked, where a change to `rect` stays within the limits, all checked before
    /// anything is allocated: its pixels; the tiles the layer holds with those the change may add (none for a clear,
    /// which only lets tiles go); and the bytes of tiles it may write pixel by pixel within the decompressed bytes, so
    /// that a thin fill across many tiles, or a clear cutting through many stored ones, is refused rather than made.
    fn within_limits(&self, id: LayerId, rect: Rect, change: Change) -> Result<usize, StackError> {
        let place = self.unlocked(id)?;
        self.limits.pixels(u64::from(rect.width()), u64::from(rect.height())).map_err(StackError::PastLimit)?;
        let pixels = &self.layers[place].pixels;
        let tiles = pixels.tile_count() as u64 + pixels.new_tiles(rect, change == Change::Clear);
        self.limits.count(Count::Tiles, tiles).map_err(StackError::PastLimit)?;
        let (asked, limit) = (pixels.bytes_written(rect, change), self.limits.decompressed_bytes);
        if asked > limit {
            return Err(StackError::PastLimit(Refusal::PastLimit {
                what: "bytes of tiles",
                asked: Some(asked),
                limit,
            }));
        }
        Ok(place)
    }
}

fn fraction(what: &'static str, value: f32) -> Result<f32, StackError> {
    if (0.0..=1.0).contains(&value) { Ok(value) } else { Err(StackError::NotAFraction { what, value }) }
}
