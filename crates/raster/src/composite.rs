//! The composite: a stack's entries made a plan of a few operations on buffers of pixels, and the plan run on the
//! CPU, the oracle. `rocketfactory-gpu` runs the same plan on a device, each operation the same arithmetic in WGSL,
//! so the two can differ only in that arithmetic, never in how the stack was read (decision 0008).

use rocketfactory_colour::Premultiplied;
use rocketfactory_core::{Rect, Rgba};

use crate::layer::runs;
use crate::{Adjustment, AdjustmentLayer, BlendMode, Entry, Format, Group, Layer, Mask, Stack, StackError, TileSize};

/// One operation of a [`Plan`], on its buffers (premultiplied pixels of the plan's rect, buffer 0 the result) from
/// its sources (layers, read straight from their tiles) and its masks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    /// Buffer `dst` becomes transparent: a buffer used again.
    Clear {
        /// The buffer written.
        dst: usize,
    },
    /// Buffer `dst` becomes a copy of buffer `src`.
    Copy {
        /// The buffer written.
        dst: usize,
        /// The buffer read.
        src: usize,
    },
    /// Source `source` blended over buffer `dst` in `mode` ([`BlendMode::over`]), each pixel's alpha (held to 0 to
    /// 1) times mask `mask`'s value, if it has one, and times `strength`.
    Over {
        /// The buffer written.
        dst: usize,
        /// The source read.
        source: usize,
        /// The mask read, if any.
        mask: Option<usize>,
        /// The mode.
        mode: BlendMode,
        /// The layer's opacity times fill, or what part of it this step takes.
        strength: f32,
    },
    /// Source `source` blended onto buffer `dst` only where `dst` is ([`BlendMode::atop`]): a clipped layer.
    Atop {
        /// The buffer written.
        dst: usize,
        /// The source read.
        source: usize,
        /// The mask read, if any.
        mask: Option<usize>,
        /// The mode.
        mode: BlendMode,
        /// The layer's opacity times fill.
        strength: f32,
    },
    /// Buffer `src`, unpremultiplied, blended over buffer `dst` as `Over` blends a source: an isolated group or a
    /// clipping set, finished.
    OverBuffer {
        /// The buffer written.
        dst: usize,
        /// The buffer read.
        src: usize,
        /// The mask read, if any.
        mask: Option<usize>,
        /// The mode.
        mode: BlendMode,
        /// The group's or the base layer's opacity.
        strength: f32,
    },
    /// Adjustment `adjustment` applied to buffer `dst`: each pixel's colour, unpremultiplied, adjusted
    /// ([`Prepared::apply`](crate::Prepared::apply)) and blended back onto it in `mode` by [`BlendMode::atop`], its
    /// alpha mask `mask`'s value (1 with none), at `strength`. The alpha stays the buffer's.
    Adjust {
        /// The buffer adjusted.
        dst: usize,
        /// The adjustment.
        adjustment: usize,
        /// The mask read, if any.
        mask: Option<usize>,
        /// The mode.
        mode: BlendMode,
        /// The adjustment layer's opacity.
        strength: f32,
    },
    /// Buffer `dst` moved toward buffer `src` by `amount` times mask `mask`'s value: `dst + (src − dst) × t`, every
    /// channel. A pass-through group's opacity and mask.
    Mix {
        /// The buffer written.
        dst: usize,
        /// The buffer read.
        src: usize,
        /// The mask read, if any.
        mask: Option<usize>,
        /// The group's opacity.
        amount: f32,
    },
}

/// A stack's composite over a rect, as operations: what the CPU and the GPU both run. It borrows the stack's layers
/// and masks and copies none of them; a run reads each straight from its tiles.
#[derive(Clone, Debug)]
pub struct Plan<'a> {
    rect: Rect,
    format: Format,
    size: TileSize,
    buffers: usize,
    sources: Vec<&'a Layer>,
    masks: Vec<&'a Mask>,
    adjustments: Vec<&'a Adjustment>,
    ops: Vec<Op>,
}

/// The visible entries of `stack` composited over transparency in `rect`, row by row, premultiplied in the stack's
/// working space: [`plan`] run on the CPU. Decision 0008 says how groups, masks and clipping composite; a stack of
/// layers alone composites as raster 2's did, to the bit.
///
/// # Errors
///
/// As [`plan`].
pub fn composite(stack: &Stack, rect: Rect) -> Result<Vec<Premultiplied>, StackError> {
    Ok(plan(stack, rect)?.run())
}

/// The operations that composite `stack` in `rect`.
///
/// # Errors
///
/// [`StackError::EncodedWords`] for a stack in [`Format::U16`], whose words are in its file's encoding, which the
/// stack cannot yet name (decision 0006). [`StackError::PastLimit`] where `rect` passes the stack's pixels in one
/// change, or what a run holds at once passes its decompressed bytes: the buffers the plan needs at once (16 bytes a
/// pixel each: one, and one more for each group or clipping set it is inside) and the mask an operation reads (4 bytes
/// a pixel). Refused before anything is allocated, so a larger document is composited a region at a time.
pub fn plan(stack: &Stack, rect: Rect) -> Result<Plan<'_>, StackError> {
    if stack.format() == Format::U16 {
        return Err(StackError::EncodedWords);
    }
    let mut planning = Planning {
        plan: Plan {
            rect,
            format: stack.format(),
            size: stack.tile_size(),
            buffers: 1,
            sources: Vec::new(),
            masks: Vec::new(),
            adjustments: Vec::new(),
            ops: Vec::new(),
        },
        free: Vec::new(),
    };
    planning.entries(stack.entries(), 0);
    let plan = planning.plan;
    // The buffers at once, and the one mask an operation reads while they are live.
    stack.region(rect, 16 * plan.buffers as u64 + 4)?;
    Ok(plan)
}

struct Planning<'a> {
    plan: Plan<'a>,
    /// Buffers finished with, to be used again (cleared or copied over first).
    free: Vec<usize>,
}

impl<'a> Planning<'a> {
    /// A buffer to composite into, transparent unless `copy_of` says what to start from.
    fn buffer(&mut self, copy_of: Option<usize>) -> usize {
        let (buffer, used) = match self.free.pop() {
            Some(buffer) => (buffer, true),
            None => {
                self.plan.buffers += 1;
                (self.plan.buffers - 1, false)
            }
        };
        match copy_of {
            Some(src) => self.plan.ops.push(Op::Copy { dst: buffer, src }),
            None if used => self.plan.ops.push(Op::Clear { dst: buffer }),
            None => {}
        }
        buffer
    }

    fn source(&mut self, layer: &'a Layer) -> (usize, Option<usize>) {
        self.plan.sources.push(layer);
        (self.plan.sources.len() - 1, layer.mask().map(|mask| self.mask(mask)))
    }

    fn mask(&mut self, mask: &'a Mask) -> usize {
        self.plan.masks.push(mask);
        self.plan.masks.len() - 1
    }

    /// `entries` composited onto buffer `dst`, bottom first, run by run ([`runs`]): each group, each adjustment layer
    /// not clipped to a layer, and each layer with the layers and adjustment layers clipped to it. A base with clipped layers composites through its set's buffer whether or not any
    /// of them shows, so that showing, hiding or painting one changes nothing but its own pixels.
    fn entries(&mut self, entries: &'a [Entry], dst: usize) {
        for run in runs(entries) {
            let base = match &entries[run.start] {
                Entry::Group(group) => {
                    self.group(group, dst);
                    continue;
                }
                Entry::Adjustment(adjustment) => {
                    self.adjust(adjustment, dst);
                    continue;
                }
                Entry::Layer(layer) => layer,
            };
            if !base.visible() {
                continue;
            }
            if run.len() == 1 {
                self.layer(base, dst, base.blend(), base.opacity() * base.fill());
            } else if base.opacity() > 0.0 {
                let set = self.buffer(None);
                self.layer(base, set, BlendMode::Normal, base.fill());
                for entry in entries[run.start + 1..run.end].iter().filter(|entry| shows(entry)) {
                    match entry {
                        Entry::Layer(layer) => {
                            let (source, mask) = self.source(layer);
                            let strength = layer.opacity() * layer.fill();
                            self.plan.ops.push(Op::Atop { dst: set, source, mask, mode: layer.blend(), strength });
                        }
                        Entry::Adjustment(adjustment) => self.adjust(adjustment, set),
                        Entry::Group(_) => {}
                    }
                }
                let strength = base.opacity();
                self.plan.ops.push(Op::OverBuffer { dst, src: set, mask: None, mode: base.blend(), strength });
                self.free.push(set);
            }
        }
    }

    fn adjust(&mut self, layer: &'a AdjustmentLayer, dst: usize) {
        if !layer.visible() || layer.opacity() == 0.0 {
            return;
        }
        self.plan.adjustments.push(layer.adjustment());
        let adjustment = self.plan.adjustments.len() - 1;
        let mask = layer.mask().map(|mask| self.mask(mask));
        self.plan.ops.push(Op::Adjust { dst, adjustment, mask, mode: layer.blend(), strength: layer.opacity() });
    }

    fn layer(&mut self, layer: &'a Layer, dst: usize, mode: BlendMode, strength: f32) {
        if strength == 0.0 || layer.pixels().tile_count() == 0 {
            return;
        }
        let (source, mask) = self.source(layer);
        self.plan.ops.push(Op::Over { dst, source, mask, mode, strength });
    }

    fn group(&mut self, group: &'a Group, dst: usize) {
        if !group.visible() || group.opacity() == 0.0 {
            return;
        }
        if group.pass_through() && group.opacity() == 1.0 && group.mask().is_none() {
            self.entries(group.children(), dst);
            return;
        }
        let inner = self.buffer(group.pass_through().then_some(dst));
        self.entries(group.children(), inner);
        let mask = group.mask().map(|mask| self.mask(mask));
        self.plan.ops.push(if group.pass_through() {
            Op::Mix { dst, src: inner, mask, amount: group.opacity() }
        } else {
            Op::OverBuffer { dst, src: inner, mask, mode: group.blend(), strength: group.opacity() }
        });
        self.free.push(inner);
    }
}

/// Whether a clipped entry adds anything: shown, with some strength, and for a layer with pixels.
fn shows(entry: &Entry) -> bool {
    match entry {
        Entry::Layer(layer) => {
            layer.visible() && layer.opacity() * layer.fill() > 0.0 && layer.pixels().tile_count() > 0
        }
        Entry::Adjustment(adjustment) => adjustment.visible() && adjustment.opacity() > 0.0,
        Entry::Group(_) => false,
    }
}

impl<'a> Plan<'a> {
    /// The rect it composites.
    #[must_use]
    pub const fn rect(&self) -> Rect {
        self.rect
    }

    /// Pixels in each buffer, source and mask: the rect's, row by row.
    #[must_use]
    pub fn pixels(&self) -> usize {
        // The plan was held to the stack's limits as it was made, so this fits.
        self.rect.area() as usize
    }

    /// How many buffers the operations use at most at once; each starts transparent.
    #[must_use]
    pub const fn buffers(&self) -> usize {
        self.buffers
    }

    /// The operations, in order.
    #[must_use]
    pub fn ops(&self) -> &[Op] {
        &self.ops
    }

    /// How many sources the operations read.
    #[must_use]
    pub fn sources(&self) -> usize {
        self.sources.len()
    }

    /// How many masks the operations read.
    #[must_use]
    pub fn masks(&self) -> usize {
        self.masks.len()
    }

    /// Source `source`: a layer, whose stored tiles a device may keep ([`Pixels::stored`](crate::Pixels::stored)).
    #[must_use]
    pub fn source(&self, source: usize) -> &'a Layer {
        self.sources[source]
    }

    /// Mask `mask`, whose stored tiles a device may keep ([`Mask::stored`]).
    #[must_use]
    pub fn mask(&self, mask: usize) -> &'a Mask {
        self.masks[mask]
    }

    /// The side of the stack's tiles, every source's and mask's.
    #[must_use]
    pub const fn tile_size(&self) -> TileSize {
        self.size
    }

    /// Source `source`'s pixels in the rect, straight alpha, row by row: for a device to be given.
    #[must_use]
    pub fn source_pixels(&self, source: usize) -> Vec<Rgba> {
        self.sources[source].pixels().read(self.rect)
    }

    /// Adjustment `adjustment`'s parameters: for a device to be given.
    #[must_use]
    pub fn adjustment(&self, adjustment: usize) -> &Adjustment {
        self.adjustments[adjustment]
    }

    /// Mask `mask`'s values in the rect, row by row: for a device to be given.
    #[must_use]
    pub fn mask_values(&self, mask: usize) -> Vec<f32> {
        self.masks[mask].read(self.rect)
    }

    /// The plan run on the CPU: buffer 0 at the end, premultiplied. Each layer is read straight from its tiles; a
    /// mask is read for the one operation that uses it.
    #[must_use]
    pub fn run(&self) -> Vec<Premultiplied> {
        let n = self.pixels();
        let mut buffers = vec![vec![Premultiplied::TRANSPARENT; n]; self.buffers];
        let format = self.format;
        let masked = |mask: Option<usize>| mask.map(|m| self.mask_values(m));
        for op in &self.ops {
            match *op {
                Op::Clear { dst } => buffers[dst].fill(Premultiplied::TRANSPARENT),
                Op::Copy { dst, src } => {
                    let from = std::mem::take(&mut buffers[src]);
                    buffers[dst].copy_from_slice(&from);
                    buffers[src] = from;
                }
                Op::Over { dst, source, mask, mode, strength } | Op::Atop { dst, source, mask, mode, strength } => {
                    let atop = matches!(op, Op::Atop { .. });
                    let values = masked(mask);
                    let out = &mut buffers[dst];
                    self.sources[source].pixels().visit(self.rect, |i, words| {
                        let pixel = with_mask(format.load(words), values.as_ref().map(|v| v[i]));
                        out[i] =
                            if atop { mode.atop(out[i], pixel, strength) } else { mode.over(out[i], pixel, strength) };
                    });
                }
                Op::Adjust { dst, adjustment, mask, mode, strength } => {
                    let prepared = self.adjustments[adjustment].prepared();
                    let values = masked(mask);
                    for (i, below) in buffers[dst].iter_mut().enumerate() {
                        if below.a <= 0.0 {
                            continue;
                        }
                        let [r, g, b] = prepared.apply([below.r / below.a, below.g / below.a, below.b / below.a]);
                        let a = values.as_ref().map_or(1.0, |v| v[i]);
                        *below = mode.atop(*below, Rgba { r, g, b, a }, strength);
                    }
                }
                Op::OverBuffer { dst, src, mask, mode, strength } => {
                    let values = masked(mask);
                    let finished = std::mem::take(&mut buffers[src]);
                    for (i, (below, done)) in buffers[dst].iter_mut().zip(&finished).enumerate() {
                        let pixel = with_mask(unpremultiply(*done), values.as_ref().map(|v| v[i]));
                        *below = mode.over(*below, pixel, strength);
                    }
                    buffers[src] = finished;
                }
                Op::Mix { dst, src, mask, amount } => {
                    let values = masked(mask);
                    let after = std::mem::take(&mut buffers[src]);
                    for (i, (before, after)) in buffers[dst].iter_mut().zip(&after).enumerate() {
                        let t = amount * values.as_ref().map_or(1.0, |v| v[i]);
                        *before = Premultiplied {
                            r: before.r + (after.r - before.r) * t,
                            g: before.g + (after.g - before.g) * t,
                            b: before.b + (after.b - before.b) * t,
                            a: before.a + (after.a - before.a) * t,
                        };
                    }
                    buffers[src] = after;
                }
            }
        }
        buffers.swap_remove(0)
    }
}

/// `pixel` with its alpha, held to 0 to 1, times `mask` where there is one; as it is where there is none.
fn with_mask(pixel: Rgba, mask: Option<f32>) -> Rgba {
    match mask {
        None => pixel,
        Some(m) => Rgba { a: pixel.a.clamp(0.0, 1.0) * m, ..pixel },
    }
}

/// A premultiplied colour as straight, transparent as all zeros.
fn unpremultiply(c: Premultiplied) -> Rgba {
    if c.a > 0.0 {
        Rgba { r: c.r / c.a, g: c.g / c.a, b: c.b / c.a, a: c.a }
    } else {
        Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }
    }
}
