//! The wand: the pixels whose colour is near a chosen pixel's, joined to it or anywhere in a region.
//!
//! Argo's wand and its colour select are the contract (`argo-editor`'s `painting/selection.rs`): the seed's colour
//! sampled from the composite, a pixel taken when its colour is near enough, four-connected when contiguous, met with
//! the standing selection. Three things differ. Near is measured per channel, not as a squared distance, so a
//! tolerance reads as a fraction of a channel's range. Colours are compared as they are seen, the linear working
//! space's red, green and blue put through the sRGB curve, since equal steps of linear light are not equal steps to
//! the eye. And the wand samples one layer as well as the composite.

use rocketfactory_core::{Rect, Refusal, Rgba, linear_to_srgb};

use super::{Combine, Selection, SelectionError};
use crate::{Format, LayerId, Mask, Stack, composite};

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
        let colours = size.pixels() as u64 * 32;
        let held = pixels
            .checked_mul(1 + queue)
            .and_then(|map| map.checked_add(colours))
            .and_then(|held| held.checked_add(reached.checked_mul(self.tile_bytes())?));
        self.within_bytes(held)?;

        let seen = |rgba: Rgba| seen(rgba, stack.format());
        let seed = seen(sampled(stack, wand.sample, Rect::at(wand.at, 1, 1))?[0]);
        let near = |colour: [f32; 4]| colour.iter().zip(&seed).all(|(c, s)| (c - s).abs() <= wand.tolerance);
        let width = within.width() as usize;
        let mut map = vec![FAR; pixels as usize];
        for ty in size.index(within.y0)..=size.index(within.y1 - 1) {
            for tx in size.index(within.x0)..=size.index(within.x1 - 1) {
                let part = size.rect(tx, ty).intersect(within);
                let colours = sampled(stack, wand.sample, part)?;
                let part_width = part.width() as usize;
                for (i, colour) in colours.into_iter().enumerate() {
                    let (x, y) = (part.x0 + (i % part_width) as i32, part.y0 + (i / part_width) as i32);
                    let at = (y - within.y0) as usize * width + (x - within.x0) as usize;
                    map[at] = if near(seen(colour)) { NEAR } else { FAR };
                }
            }
        }
        let taken = if wand.contiguous {
            flood(&mut map, width, (wand.at.0 - within.x0) as usize, (wand.at.1 - within.y0) as usize);
            TAKEN
        } else {
            NEAR
        };

        let mut fresh = Mask::blank(self.depth(), size, 0);
        let most = self.depth().most();
        for ty in size.index(within.y0)..=size.index(within.y1 - 1) {
            for tx in size.index(within.x0)..=size.index(within.x1 - 1) {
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
                fresh.set_tile((ty, tx), words);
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
