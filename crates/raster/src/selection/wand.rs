//! The wand: the pixels whose colour is near a chosen pixel's, joined to it or anywhere in a region.
//!
//! Argo's wand and its colour select are the contract (`argo-editor`'s `painting/selection.rs`): the seed's colour
//! sampled from the composite, a pixel taken when its colour is near enough, four-connected when contiguous, met with
//! the standing selection. Three things differ. Near is measured per channel, not as a squared distance, so a
//! tolerance reads as a fraction of a channel's range. Colours are compared as they are seen, the linear working
//! space's red, green and blue put through the sRGB curve, since equal steps of linear light are not equal steps to
//! the eye. And the wand samples one layer as well as the composite.

use rocketfactory_core::{Rect, Refusal, Rgba, linear_to_srgb, parallel};

use super::{Combine, Selection, SelectionError};
use crate::{Format, LayerId, Mask, Stack, composite, plan};

/// Where the wand reads colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sample {
    /// What the stack composites to: what a person sees.
    Merged,
    /// One pixel layer's own pixels, apart from its opacity, mask and what is around it.
    Layer(LayerId),
}

/// What the wand selects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wand {
    /// The pixel whose colour is matched.
    pub at: (i32, i32),
    /// The region it searches: the canvas is unbounded, and transparent canvas goes on for ever.
    pub within: Rect,
    /// How far a channel may be from the seed's and still match, 0 to 1 of the channel's range: 0 matches only the
    /// seed's colour exactly.
    pub tolerance: f32,
    /// Whether only pixels joined to the seed through matching pixels, side by side, are taken, or every match in
    /// the region.
    pub contiguous: bool,
    /// Where it reads colours.
    pub sample: Sample,
}

/// What a pixel of the region is to the wand.
const FAR: u8 = 0;
const NEAR: u8 = 1;
const TAKEN: u8 = 2;

impl Selection {
    /// Selects with the wand in `stack`, met with the selection as `combine` says. Returns the region that changed.
    ///
    /// # Errors
    ///
    /// [`SelectionError::OutOfRange`] for a tolerance outside 0 to 1, [`SelectionError::Outside`] for a point outside
    /// the region, [`SelectionError::Sample`] where the stack refuses what is sampled, and
    /// [`SelectionError::PastLimit`] where the region passes the pixels in one change, or what the wand holds (a byte
    /// a pixel, four more for its queue when contiguous, a tile's colours, the tiles it makes) passes the bytes.
    pub fn wand(&mut self, stack: &Stack, wand: &Wand, combine: Combine) -> Result<Rect, SelectionError> {
        if !wand.tolerance.is_finite() {
            return Err(SelectionError::NotFinite { what: "the wand's tolerance" });
        }
        if !(0.0..=1.0).contains(&wand.tolerance) {
            let value = f64::from(wand.tolerance);
            return Err(SelectionError::OutOfRange { what: "the wand's tolerance", value, least: 0.0, most: 1.0 });
        }
        let within = wand.within;
        if !within.contains(wand.at.0, wand.at.1) {
            return Err(SelectionError::Outside { at: wand.at, within });
        }
        self.on_canvas(within)?;
        let pixels = self.region(within)?;
        // The queue names a pixel in 32 bits, which a region can pass only if the pixel limit is raised that far.
        if pixels > u64::from(u32::MAX) {
            let refusal = Refusal::PastLimit {
                what: "pixels the wand searches",
                asked: Some(pixels),
                limit: u64::from(u32::MAX),
            };
            return Err(SelectionError::PastLimit(refusal));
        }
        let size = self.tile_size();
        let reached = size.reached(within);
        self.tiles(reached)?;
        let queue = if wand.contiguous { 4 } else { 0 };
        // A tile's colours, for each thread: a layer's as read and unpremultiplied, 16 bytes a pixel each; or the
        // stack's composite, its plan's buffers (16 bytes a pixel each, one more for each group or clipping set that
        // is not folded away) and the mask an operation reads, then its colours unpremultiplied.
        let colours = match wand.sample {
            Sample::Layer(_) => 32,
            Sample::Merged => 16 * plan(stack, Rect::at(wand.at, 1, 1))?.buffers() as u64 + 4 + 16,
        };
        // Held at once: a byte a pixel and, contiguous, four more for the queue; the tiles the region reaches; and a
        // tile's colours for each thread. Threads that would pass the bytes are fewer, down to one, so threads never
        // refuse what one thread would do.
        let held = |workers: u64| {
            pixels
                .checked_mul(1 + queue)?
                .checked_add(reached.checked_mul(self.tile_bytes())?)?
                .checked_add((size.pixels() as u64).checked_mul(colours)?.checked_mul(workers)?)
        };
        let workers = self.fitting(self.workers.min(reached as usize), |w| held(w as u64))?;

        let seen = |rgba: Rgba| seen(rgba, stack.format());
        let seed = seen(sampled(stack, wand.sample, Rect::at(wand.at, 1, 1))?[0]);
        let near = |colour: [f32; 4]| colour.iter().zip(&seed).all(|(c, s)| (c - s).abs() <= wand.tolerance);
        let width = within.width() as usize;
        let mut map = vec![FAR; pixels as usize];
        // The map a band of tile rows at a time, each band's rows its own slice, the bands spread over threads.
        let mut bands: Vec<(Rect, &mut [u8], Result<(), SelectionError>)> = Vec::new();
        let mut rest = map.as_mut_slice();
        for ty in size.index(within.y0)..=size.index(within.y1 - 1) {
            let row = size.rect(0, ty);
            let band = Rect::new(within.x0, row.y0.max(within.y0), within.x1, row.y1.min(within.y1));
            let (this, later) = rest.split_at_mut(band.height() as usize * width);
            bands.push((band, this, Ok(())));
            rest = later;
        }
        parallel::each_mut(&mut bands, workers, |_, (band, rows, done)| {
            *done = (size.index(band.x0)..=size.index(band.x1 - 1)).try_for_each(|tx| {
                let column = size.rect(tx, 0);
                let part = Rect::new(column.x0.max(band.x0), band.y0, column.x1.min(band.x1), band.y1);
                let colours = sampled(stack, wand.sample, part)?;
                for (i, line) in colours.chunks_exact(part.width() as usize).enumerate() {
                    let at = i * width + (part.x0 - band.x0) as usize;
                    for (cell, colour) in rows[at..at + line.len()].iter_mut().zip(line) {
                        *cell = if near(seen(*colour)) { NEAR } else { FAR };
                    }
                }
                Ok(())
            });
        });
        if let Some(error) = bands.into_iter().find_map(|(_, _, done)| done.err()) {
            return Err(error);
        }
        let taken = if wand.contiguous {
            flood(&mut map, width, (wand.at.0 - within.x0) as usize, (wand.at.1 - within.y0) as usize);
            TAKEN
        } else {
            NEAR
        };

        let most = self.depth().most();
        let keys: Vec<(i32, i32)> = (size.index(within.y0)..=size.index(within.y1 - 1))
            .flat_map(|ty| (size.index(within.x0)..=size.index(within.x1 - 1)).map(move |tx| (ty, tx)))
            .collect();
        let tiles = parallel::map(&keys, workers, |&(ty, tx)| {
            let part = size.rect(tx, ty).intersect(within);
            let mut words = vec![0u16; size.pixels()];
            for y in part.y0..part.y1 {
                let row = (y - within.y0) as usize * width;
                for x in part.x0..part.x1 {
                    if map[row + (x - within.x0) as usize] == taken {
                        words[size.offset(tx, ty, x, y)] = most;
                    }
                }
            }
            // A tile all one word is kept as that word alone while the others are made.
            if words.iter().all(|w| *w == words[0]) { Err(words[0]) } else { Ok(words) }
        });
        let mut fresh = Mask::blank(self.depth(), size, 0);
        for (key, tile) in keys.into_iter().zip(tiles) {
            match tile {
                Err(word) => fresh.set_solid(key, word),
                Ok(words) => fresh.set_tile(key, words),
            }
        }
        drop(map);
        self.meet(&fresh, combine)
    }
}

/// The colours of `rect` the wand reads, straight alpha, row by row.
fn sampled(stack: &Stack, sample: Sample, rect: Rect) -> Result<Vec<Rgba>, SelectionError> {
    Ok(match sample {
        Sample::Merged => composite(stack, rect)?.into_iter().map(|p| p.unpremultiply()).collect(),
        Sample::Layer(id) => stack.read(id, rect)?,
    })
}

/// A colour as the wand compares it: red, green and blue through the sRGB curve where the words are linear light
/// (a 16-bit float stack's); a 16-bit integer stack's words are in their file's encoding already. Alpha as it is.
fn seen(colour: Rgba, format: Format) -> [f32; 4] {
    match format {
        Format::F16 => [linear_to_srgb(colour.r), linear_to_srgb(colour.g), linear_to_srgb(colour.b), colour.a],
        Format::U16 => [colour.r, colour.g, colour.b, colour.a],
    }
}

/// Marks [`TAKEN`] every [`NEAR`] pixel of `map` (`width` wide) joined to `(x, y)` through near pixels side by side,
/// the seed among them. Each pixel is put on the queue at most once, as it is taken, so the queue holds at most a
/// word for each pixel.
fn flood(map: &mut [u8], width: usize, x: usize, y: usize) {
    let height = map.len() / width;
    let start = y * width + x;
    if map[start] != NEAR {
        return;
    }
    map[start] = TAKEN;
    let mut queue = vec![start as u32];
    while let Some(at) = queue.pop() {
        let at = at as usize;
        let (x, y) = (at % width, at / width);
        let mut visit = |next: usize| {
            if map[next] == NEAR {
                map[next] = TAKEN;
                queue.push(next as u32);
            }
        };
        if x > 0 {
            visit(at - 1);
        }
        if x + 1 < width {
            visit(at + 1);
        }
        if y > 0 {
            visit(at - width);
        }
        if y + 1 < height {
            visit(at + width);
        }
    }
}
