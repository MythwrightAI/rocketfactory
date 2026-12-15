//! A stroke on a layer: the CPU oracle of every pixel a stroke's dabs reach, and the stroke written into the layer as
//! one undoable step.
//!
//! A painting keeps the stack as it was when the stroke began (a plain value, so a clone that shares every tile) and
//! the stroke's own state in square patches over the pixels its dabs reach: for each pixel, the layer there before the
//! stroke, the stroke's coverage, the mask's value, and, for a smudge, the layer as the smudge has left it,
//! premultiplied. A patch is made when a dab first reaches it, and the patches are held to the stack's decompressed
//! bytes before any is made. The layer under the stroke is read from them at any time ([`Painting::pixels`]), written
//! into a stack shown while the stroke goes on ([`Painting::show`]), and written into the document once the stroke
//! ends, every patch it touched through the stack's bounded writes, in one step ([`Painting::commit`]).

use std::collections::BTreeMap;

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::{Count, Rect, Rgba};
use rocketfactory_raster::{Document, Format, LayerId, Mask, Stack};

use crate::dab::{build, erased, painted, smudged};
use crate::{Brush, Dab, PaintError, Tool};

/// The side of a patch, in pixels.
const SIDE: i32 = 64;
/// Pixels in a patch.
const AREA: usize = (SIDE * SIDE) as usize;

/// One patch of the stroke's state, row by row.
#[derive(Clone, Debug)]
struct Patch {
    /// The layer before the stroke, straight.
    before: Vec<Rgba>,
    /// The stroke's coverage; for a smudge, 1 where a dab has moved the pixel and 0 where none has.
    cover: Vec<f32>,
    /// The mask's value, all 1 when there is no mask.
    mask: Vec<f32>,
    /// For a smudge, the layer as the smudge has left it, premultiplied; empty otherwise.
    work: Vec<[f32; 4]>,
}

/// A stroke being drawn on one layer of a stack.
#[derive(Clone, Debug)]
pub struct Painting {
    layer: LayerId,
    before: Stack,
    tool: Tool,
    colour: [f32; 3],
    region: Rect,
    mask: Option<Mask>,
    patches: BTreeMap<(i32, i32), Patch>,
    touched: Rect,
}

impl Painting {
    /// Bytes a patch holds: the layer before (16 a pixel), the cover and the mask (4 each), and a smudge's work (16).
    pub const PATCH_BYTES: u64 = AREA as u64 * 40;

    /// A stroke of `brush` beginning on layer `layer` of `stack`, its dabs reaching only `region` (the document's
    /// bounds), each pixel's coverage scaled by `mask` where one is given (a selection, 0 hidden to 1 shown).
    ///
    /// # Errors
    ///
    /// The brush's [`PaintError::Setting`]; [`PaintError::Layer`] where the layer is not in the stack, is not a pixel
    /// layer or is held by a lock; [`PaintError::EncodedWords`] for a 16-bit integer stack; [`PaintError::NoRegion`]
    /// for an empty region; and [`PaintError::PastLimit`] for a region past the stack's pixels in one change.
    pub fn begin(
        stack: &Stack,
        layer: LayerId,
        brush: &Brush,
        mask: Option<&Mask>,
        region: Rect,
    ) -> Result<Self, PaintError> {
        brush.check()?;
        if stack.format() != Format::F16 {
            return Err(PaintError::EncodedWords);
        }
        if region.is_empty() {
            return Err(PaintError::NoRegion);
        }
        stack.entry(layer).ok_or_else(|| PaintError::no_layer(layer))?;
        // What the stack would say of a write: not a pixel layer, or held by a lock. Nothing is written.
        stack.clone().write(layer, Rect::EMPTY, &[]).map_err(PaintError::layer)?;
        stack.limits().pixels(u64::from(region.width()), u64::from(region.height())).map_err(PaintError::PastLimit)?;
        Ok(Self {
            layer,
            before: stack.clone(),
            tool: brush.tool,
            colour: brush.colour,
            region,
            mask: mask.cloned(),
            patches: BTreeMap::new(),
            touched: Rect::EMPTY,
        })
    }

    /// The layer painted.
    #[must_use]
    pub const fn layer(&self) -> LayerId {
        self.layer
    }

    /// The region its dabs reach.
    #[must_use]
    pub const fn region(&self) -> Rect {
        self.region
    }

    /// The pixels its dabs have reached so far, as one rect.
    #[must_use]
    pub const fn touched(&self) -> Rect {
        self.touched
    }

    /// How many patches it holds.
    #[must_use]
    pub fn patch_count(&self) -> usize {
        self.patches.len()
    }

    /// `dabs` laid, in order: each pixel each reaches in the region goes through the module's arithmetic. Returns
    /// the pixels that may look different.
    ///
    /// # Errors
    ///
    /// [`PaintError::PastLimit`] when the patches the dabs need would pass the stack's decompressed bytes or tiles,
    /// refused before any dab is laid; [`PaintError::Layer`] if the stack refuses to read the layer.
    pub fn apply(&mut self, dabs: &[Dab]) -> Result<Rect, PaintError> {
        let (smudging, region) = (matches!(self.tool, Tool::Smudge { .. }), self.region);
        // What a dab reads and writes: its pixels in the region, and a smudge's source besides.
        let reach = |dab: &Dab| {
            let area = dab.bounds().intersect(region);
            let read = if smudging { dab.smudge_source(region) } else { Rect::EMPTY };
            [area, read]
        };
        self.room(dabs.iter().flat_map(reach))?;
        let mut dirty = Rect::EMPTY;
        for dab in dabs {
            let [area, read] = reach(dab);
            if area.is_empty() {
                continue;
            }
            self.load(area)?;
            self.load(read)?;
            if smudging {
                self.smudge(dab, area);
            } else {
                self.build(dab, area);
            }
            dirty = dirty.union(area);
        }
        self.touched = self.touched.union(dirty);
        Ok(dirty)
    }

    /// The layer under the stroke at `(x, y)`, straight: as it was before the stroke wherever no dab has reached.
    #[must_use]
    pub fn pixel(&self, x: i32, y: i32) -> Rgba {
        let (key, i) = place(x, y);
        match self.patches.get(&key) {
            Some(patch) => self.output(patch, i),
            None => self.before.layer(self.layer).map_or(Rgba::TRANSPARENT, |l| l.pixels().get(x, y)),
        }
    }

    /// The layer under the stroke over `rect`, straight, row by row.
    ///
    /// # Errors
    ///
    /// [`PaintError::PastLimit`] where `rect` passes the stack's limits for a read.
    pub fn pixels(&self, rect: Rect) -> Result<Vec<Rgba>, PaintError> {
        let mut out = self.before.read(self.layer, rect).map_err(PaintError::layer)?;
        let width = rect.width() as usize;
        for (key, patch) in self.patches_in(rect) {
            let part = cell(key).intersect(rect);
            for y in part.y0..part.y1 {
                for x in part.x0..part.x1 {
                    let i = (y - rect.y0) as usize * width + (x - rect.x0) as usize;
                    out[i] = self.output(patch, place(x, y).1);
                }
            }
        }
        Ok(out)
    }

    /// Writes the layer under the stroke over `rect` into layer `id` of `live`, a stack shown while the stroke goes
    /// on, through its bounded writes: only the patches `rect` reaches, each with its own write. Returns what was
    /// written.
    ///
    /// # Errors
    ///
    /// Whatever the stack's write says ([`PaintError::Layer`], [`PaintError::PastLimit`]).
    pub fn show(&self, live: &mut Stack, rect: Rect) -> Result<Rect, PaintError> {
        let mut written = Rect::EMPTY;
        for (key, patch) in self.patches_in(rect) {
            let part = cell(key).intersect(rect);
            live.write(self.layer, part, &self.patch_pixels(patch, part)).map_err(PaintError::layer)?;
            written = written.union(part);
        }
        Ok(written)
    }

    /// Writes the stroke into `document`, the one it began on, as one step labelled `label`: every patch a dab
    /// reached, through the stack's bounded writes. Returns the region that looks different. A refused write leaves
    /// the document as it was and adds no step.
    ///
    /// # Errors
    ///
    /// Whatever the stack's write says ([`PaintError::Layer`], [`PaintError::PastLimit`]).
    pub fn commit(&self, document: &mut Document, label: &str) -> Result<Rect, PaintError> {
        document
            .change(label, |stack| {
                let mut written = Rect::EMPTY;
                for (key, patch) in &self.patches {
                    let part = cell(*key).intersect(self.touched);
                    if !part.is_empty() {
                        stack.write(self.layer, part, &self.patch_pixels(patch, part))?;
                        written = written.union(part);
                    }
                }
                Ok(written)
            })
            .map_err(PaintError::layer)
    }

    /// That patches for every rect of `areas` stay within the stack's limits, counted before any is made.
    fn room(&self, areas: impl Iterator<Item = Rect>) -> Result<(), PaintError> {
        let mut new = std::collections::BTreeSet::new();
        for area in areas.filter(|a| !a.is_empty()) {
            for key in keys(area) {
                if !self.patches.contains_key(&key) {
                    new.insert(key);
                    // A dab is at most 2,000 pixels across, so this stops long before the set is large.
                    self.within(new.len())?;
                }
            }
        }
        Ok(())
    }

    fn within(&self, new: usize) -> Result<(), PaintError> {
        let limits = self.before.limits();
        let patches = (self.patches.len() + new) as u64;
        limits.count(Count::Tiles, patches).map_err(PaintError::PastLimit)?;
        limits.count(Count::DecompressedBytes, patches * Self::PATCH_BYTES).map_err(PaintError::PastLimit)?;
        Ok(())
    }

    /// Makes the patches `area` reaches that are not made yet.
    fn load(&mut self, area: Rect) -> Result<(), PaintError> {
        let smudging = matches!(self.tool, Tool::Smudge { .. });
        for key in keys(area) {
            if self.patches.contains_key(&key) {
                continue;
            }
            let whole = cell(key);
            let before = self.before.read(self.layer, whole).map_err(PaintError::layer)?;
            let mask = match &self.mask {
                Some(mask) => (0..AREA as i32).map(|i| mask.get(whole.x0 + i % SIDE, whole.y0 + i / SIDE)).collect(),
                None => vec![1.0; AREA],
            };
            let work =
                if smudging { before.iter().map(|p| Premultiplied::from(*p).to_array()).collect() } else { Vec::new() };
            self.patches.insert(key, Patch { before, cover: vec![0.0; AREA], mask, work });
        }
        Ok(())
    }

    /// A paint or erase dab: each pixel of `area` builds up toward its opacity.
    fn build(&mut self, dab: &Dab, area: Rect) {
        for key in keys(area) {
            let patch = self.patches.get_mut(&key).expect("loaded");
            let part = cell(key).intersect(area);
            for y in part.y0..part.y1 {
                for x in part.x0..part.x1 {
                    let c = dab.coverage(x, y);
                    if c > 0.0 {
                        let i = place(x, y).1;
                        patch.cover[i] = build(patch.cover[i], c, dab.opacity(), dab.flow());
                    }
                }
            }
        }
    }

    /// A smudge dab: every pixel of `area` first reads what lay its shift back (all of them read before any is
    /// written, as the GPU's gather does), then moves toward it.
    fn smudge(&mut self, dab: &Dab, area: Rect) {
        let (dx, dy) = dab.shift();
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let mut moves = Vec::new();
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let c = dab.coverage(x, y);
                if c <= 0.0 {
                    continue;
                }
                let (key, i) = place(x, y);
                let k = dab.flow() * c * self.patches[&key].mask[i];
                if k > 0.0 {
                    moves.push((key, i, self.bilinear(x as f32 - dx, y as f32 - dy), k));
                }
            }
        }
        for (key, i, carried, k) in moves {
            let patch = self.patches.get_mut(&key).expect("loaded");
            patch.work[i] = smudged(patch.work[i], carried, k);
            patch.cover[i] = 1.0;
        }
    }

    /// The smudge's layer at `(sx, sy)` in pixel steps (pixel `(x, y)` at `(x, y)`), read between its four nearest
    /// pixels, each held into the region.
    fn bilinear(&self, sx: f32, sy: f32) -> [f32; 4] {
        let (x0, y0) = (sx.floor(), sy.floor());
        let (fx, fy) = (sx - x0, sy - y0);
        let r = self.region;
        let at = |x: f32, y: f32| {
            let (x, y) = ((x as i32).clamp(r.x0, r.x1 - 1), (y as i32).clamp(r.y0, r.y1 - 1));
            let (key, i) = place(x, y);
            self.patches[&key].work[i]
        };
        let (a, b) = (at(x0, y0), at(x0 + 1.0, y0));
        let (c, d) = (at(x0, y0 + 1.0), at(x0 + 1.0, y0 + 1.0));
        [0, 1, 2, 3].map(|k| {
            let top = a[k] + (b[k] - a[k]) * fx;
            let bottom = c[k] + (d[k] - c[k]) * fx;
            top + (bottom - top) * fy
        })
    }

    /// The layer under the stroke at place `i` of `patch`.
    fn output(&self, patch: &Patch, i: usize) -> Rgba {
        let before = patch.before[i];
        match self.tool {
            Tool::Paint => painted(before, self.colour, patch.cover[i] * patch.mask[i]),
            Tool::Erase => erased(before, patch.cover[i] * patch.mask[i]),
            Tool::Smudge { .. } => {
                if patch.cover[i] > 0.0 {
                    let [r, g, b, a] = patch.work[i];
                    Premultiplied { r, g, b, a }.unpremultiply()
                } else {
                    before
                }
            }
        }
    }

    /// The layer under the stroke over `part` of `patch`, row by row.
    fn patch_pixels(&self, patch: &Patch, part: Rect) -> Vec<Rgba> {
        let mut out = Vec::with_capacity(part.area() as usize);
        for y in part.y0..part.y1 {
            for x in part.x0..part.x1 {
                out.push(self.output(patch, place(x, y).1));
            }
        }
        out
    }

    /// The patches `rect` reaches, row by row, found in the map (never by walking `rect`, which may be large).
    fn patches_in(&self, rect: Rect) -> impl Iterator<Item = ((i32, i32), &Patch)> {
        let (first, last) = if rect.is_empty() {
            ((1, 1), (0, 0))
        } else {
            (place(rect.x0, rect.y0).0, place(rect.x1 - 1, rect.y1 - 1).0)
        };
        let rows = (first.0, i32::MIN)..=(last.0.max(first.0), i32::MAX);
        let columns = first.1..=last.1;
        self.patches
            .range(rows)
            .filter(move |((row, column), _)| *row <= last.0 && columns.contains(column))
            .map(|(key, patch)| (*key, patch))
    }
}

/// The pixels a smudge dab over `area` (in the region) reads: `area` its shift back, two more each way, each edge then
/// held into the region. A read beyond the region takes the region's nearest pixel, so where the shifted rect lies
/// partly or wholly outside, what is read is the edge row or column (or corner) nearest it: the rect is clamped into
/// the region, never cut by it, which would leave it empty, or short of the pixels the reads are clamped to.
pub(crate) fn source(dab: &Dab, area: Rect, region: Rect) -> Rect {
    let (dx, dy) = dab.shift();
    let shift = |v: f32| v.round().clamp(-2.0e9, 2.0e9) as i32;
    let wide = area.translate(-shift(dx), -shift(dy)).expand(2);
    let into = |lo: i32, hi: i32, first: i32, end: i32| (lo.clamp(first, end - 1), hi.clamp(first + 1, end));
    let (x0, x1) = into(wide.x0, wide.x1, region.x0, region.x1);
    let (y0, y1) = into(wide.y0, wide.y1, region.y0, region.y1);
    Rect::new(x0, y0, x1, y1)
}

/// The patch holding pixel `(x, y)`, `(row, column)`, and the pixel's place in it.
const fn place(x: i32, y: i32) -> ((i32, i32), usize) {
    let key = (y.div_euclid(SIDE), x.div_euclid(SIDE));
    (key, (y.rem_euclid(SIDE) * SIDE + x.rem_euclid(SIDE)) as usize)
}

/// The pixels of patch `key`.
fn cell(key: (i32, i32)) -> Rect {
    let (row, column) = key;
    Rect::at((column * SIDE, row * SIDE), SIDE as u32, SIDE as u32)
}

/// The patches `rect` reaches, row by row.
fn keys(rect: Rect) -> Vec<(i32, i32)> {
    if rect.is_empty() {
        return Vec::new();
    }
    let (first, last) = (place(rect.x0, rect.y0).0, place(rect.x1 - 1, rect.y1 - 1).0);
    (first.0..=last.0).flat_map(|row| (first.1..=last.1).map(move |column| (row, column))).collect()
}
