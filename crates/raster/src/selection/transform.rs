//! Moving, scaling and rotating a selection: an affine transform of the plane, the selection resampled through it.
//!
//! Each pixel of the result is the selection read where the transform's inverse takes the pixel's centre, between
//! the four nearest pixels' words by their distances (bilinear), so a move by whole pixels is the words moved, exactly.
//! Where the result's pixel stands for more than one of the selection's (shrinking), it is the mean of as many points
//! spread evenly over it each way as it stands for, so a shrunk edge is averaged rather than skipped. What lies outside
//! the selection's stored tiles is its background, so a selection of everything but a hole is everything but the hole
//! moved.

use std::collections::BTreeSet;

use rocketfactory_core::Rect;

use super::{MOST_COORDINATE, Selection, SelectionError};
use crate::mask::MaskTile;
use crate::{Mask, TileSize};

/// The most pixels of the selection one pixel of a transformed one may stand for along a side: shrinking a selection
/// further is done in steps.
pub const MOST_SHRINK: f64 = 64.0;

/// An affine transform of the canvas: it takes `(x, y)` to `(xx x + xy y + x0, yx x + yy y + y0)`, in pixels, a pixel's
/// edges on whole numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    /// How far x moves along x for each step of x.
    pub xx: f64,
    /// How far x moves for each step of y.
    pub xy: f64,
    /// How far y moves for each step of x.
    pub yx: f64,
    /// How far y moves along y for each step of y.
    pub yy: f64,
    /// Where the origin's x goes.
    pub x0: f64,
    /// Where the origin's y goes.
    pub y0: f64,
}

impl Affine {
    /// Everything where it is.
    pub const IDENTITY: Self = Self { xx: 1.0, xy: 0.0, yx: 0.0, yy: 1.0, x0: 0.0, y0: 0.0 };

    /// A move by `(dx, dy)`.
    #[must_use]
    pub const fn translate(dx: f64, dy: f64) -> Self {
        Self { x0: dx, y0: dy, ..Self::IDENTITY }
    }

    /// A scale by `sx` across and `sy` down, `about` staying where it is.
    #[must_use]
    pub fn scale(sx: f64, sy: f64, about: (f64, f64)) -> Self {
        Self { xx: sx, yy: sy, x0: about.0 - sx * about.0, y0: about.1 - sy * about.1, ..Self::IDENTITY }
    }

    /// A turn by `radians`, `about` staying where it is. With y down, as on a screen, a positive turn is clockwise.
    #[must_use]
    pub fn rotate(radians: f64, about: (f64, f64)) -> Self {
        let (sin, cos) = radians.sin_cos();
        let (x, y) = about;
        Self { xx: cos, xy: -sin, yx: sin, yy: cos, x0: x - cos * x + sin * y, y0: y - sin * x - cos * y }
    }

    /// This, then `after`.
    #[must_use]
    pub fn then(self, after: Self) -> Self {
        Self {
            xx: after.xx * self.xx + after.xy * self.yx,
            xy: after.xx * self.xy + after.xy * self.yy,
            yx: after.yx * self.xx + after.yy * self.yx,
            yy: after.yx * self.xy + after.yy * self.yy,
            x0: after.xx * self.x0 + after.xy * self.y0 + after.x0,
            y0: after.yx * self.x0 + after.yy * self.y0 + after.y0,
        }
    }

    /// Where it takes `(x, y)`.
    #[must_use]
    pub fn apply(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (self.xx * x + self.xy * y + self.x0, self.yx * x + self.yy * y + self.y0)
    }

    /// The transform that undoes it, where one does: `None` where it flattens the plane (its determinant is 0).
    #[must_use]
    pub fn inverse(&self) -> Option<Self> {
        let det = self.xx * self.yy - self.xy * self.yx;
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let (xx, xy, yx, yy) = (self.yy / det, -self.xy / det, -self.yx / det, self.xx / det);
        Some(Self { xx, xy, yx, yy, x0: -(xx * self.x0 + xy * self.y0), y0: -(yx * self.x0 + yy * self.y0) })
    }

    /// How far it stretches the plane at most, along any direction: its larger singular value.
    fn stretch(&self) -> f64 {
        let half = (self.xx * self.xx + self.xy * self.xy + self.yx * self.yx + self.yy * self.yy) / 2.0;
        let det = self.xx * self.yy - self.xy * self.yx;
        (half + (half * half - det * det).max(0.0).sqrt()).sqrt()
    }

    /// The smallest rect of whole pixels holding `rect` transformed, grown by `pad` pixels each side; `None` past the
    /// canvas a selection may reach.
    fn reach(&self, rect: Rect, pad: f64) -> Option<Rect> {
        let corners = [(rect.x0, rect.y0), (rect.x1, rect.y0), (rect.x0, rect.y1), (rect.x1, rect.y1)]
            .map(|(x, y)| self.apply((f64::from(x), f64::from(y))));
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (x, y) in corners {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let (x0, y0, x1, y1) = ((x0 - pad).floor(), (y0 - pad).floor(), (x1 + pad).ceil(), (y1 + pad).ceil());
        let most = f64::from(MOST_COORDINATE);
        [x0, y0, x1, y1].iter().all(|v| v.abs() <= most).then(|| Rect::new(x0 as i32, y0 as i32, x1 as i32, y1 as i32))
    }
}

impl Selection {
    /// Moves, scales or rotates the selection by `affine`, resampling it (the module says how). Returns the region
    /// that changed.
    ///
    /// # Errors
    ///
    /// [`SelectionError::NotFinite`] for a number of the transform that is not finite, [`SelectionError::Flattens`]
    /// where it flattens the plane, [`SelectionError::ShrinksTooFar`] past [`MOST_SHRINK`],
    /// [`SelectionError::OutOfRange`] where the result would reach past [`MOST_COORDINATE`], and
    /// [`SelectionError::PastLimit`] where the tiles it visits pass the tiles, or those it makes pixel by pixel the
    /// bytes.
    pub fn transform(&mut self, affine: Affine) -> Result<Rect, SelectionError> {
        let numbers = [affine.xx, affine.xy, affine.yx, affine.yy, affine.x0, affine.y0];
        if numbers.iter().any(|v| !v.is_finite()) {
            return Err(SelectionError::NotFinite { what: "a number of the transform" });
        }
        let inverse = affine.inverse().filter(|i| i.stretch().is_finite()).ok_or(SelectionError::Flattens)?;
        let across = inverse.stretch();
        if across > MOST_SHRINK {
            return Err(SelectionError::ShrinksTooFar { across, most: MOST_SHRINK });
        }
        if affine == Affine::IDENTITY {
            return Ok(Rect::EMPTY);
        }
        // A turn stretches nothing, though its arithmetic may say so in the eighth decimal.
        let samples = (across - 1e-6).ceil().max(1.0) as usize;
        let mask = &self.mask;
        let size = self.tile_size();
        let off_canvas = |rect: Rect| SelectionError::OutOfRange {
            what: "a transformed pixel's coordinate",
            value: f64::from(rect.x0.max(rect.y0)),
            least: -f64::from(MOST_COORDINATE),
            most: f64::from(MOST_COORDINATE),
        };
        // The tiles of the result that read a stored tile: a point of one reads the selection within a pixel of
        // where it lands, so each stored tile, grown by a pixel, is carried through and grown by a pixel more.
        let mut keys = BTreeSet::new();
        for (ty, tx) in mask.keys() {
            let tile = size.rect(tx, ty);
            let reached = affine.reach(tile, 2.0 * affine.stretch().max(1.0)).ok_or_else(|| off_canvas(tile))?;
            for ky in size.index(reached.y0)..=size.index(reached.y1 - 1) {
                for kx in size.index(reached.x0)..=size.index(reached.x1 - 1) {
                    keys.insert((ky, kx));
                }
                self.tiles(keys.len() as u64)?;
            }
        }
        let one_word = |(ty, tx): (i32, i32)| -> Option<u16> {
            let read = inverse.reach(size.rect(tx, ty), 2.0)?;
            let (rows, columns) =
                (size.index(read.y0)..=size.index(read.y1 - 1), size.index(read.x0)..=size.index(read.x1 - 1));
            if rows.clone().count() * columns.clone().count() > 64 {
                return None;
            }
            let word = mask.uniform((*rows.start(), *columns.start()))?;
            rows.into_iter().all(|ky| columns.clone().all(|kx| mask.uniform((ky, kx)) == Some(word))).then_some(word)
        };
        let words: Vec<((i32, i32), Option<u16>)> = keys.into_iter().map(|key| (key, one_word(key))).collect();
        let made = words.iter().filter(|(_, word)| word.is_none()).count() as u64;
        self.within_bytes(made.checked_mul(self.tile_bytes()))?;

        let mut out = Mask::blank(self.depth(), size, mask.empty_word());
        let mut sampler = Sampler { mask, size, key: None, tile: None };
        let most = f64::from(self.depth().most());
        for ((ty, tx), word) in words {
            if let Some(word) = word {
                out.set_solid((ty, tx), word);
                continue;
            }
            let tile = size.rect(tx, ty);
            let mut tile_words = vec![0u16; size.pixels()];
            let step = 1.0 / samples as f64;
            for y in tile.y0..tile.y1 {
                for x in tile.x0..tile.x1 {
                    let mut sum = 0.0;
                    for j in 0..samples {
                        for i in 0..samples {
                            let point =
                                (f64::from(x) + (i as f64 + 0.5) * step, f64::from(y) + (j as f64 + 0.5) * step);
                            sum += sampler.bilinear(inverse.apply(point));
                        }
                    }
                    let mean = sum / (samples * samples) as f64;
                    tile_words[size.offset(tx, ty, x, y)] = (mean + 0.5).floor().clamp(0.0, most) as u16;
                }
            }
            out.set_tile((ty, tx), tile_words);
        }
        Ok(self.put(out))
    }
}

/// Reads a mask's words a point at a time, keeping the last tile it read at hand.
struct Sampler<'a> {
    mask: &'a Mask,
    size: TileSize,
    key: Option<(i32, i32)>,
    tile: Option<&'a MaskTile>,
}

impl Sampler<'_> {
    /// The word of pixel `(x, y)`, the background off the canvas.
    fn word(&mut self, x: i64, y: i64) -> f64 {
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            return f64::from(self.mask.empty_word());
        };
        let key = (self.size.index(y), self.size.index(x));
        if self.key != Some(key) {
            self.key = Some(key);
            self.tile = self.mask.tile(key);
        }
        f64::from(self.tile.map_or(self.mask.empty_word(), |tile| tile.word(self.size.offset(key.1, key.0, x, y))))
    }

    /// The selection's word at point `(x, y)`, between the four pixels whose centres are nearest, by distance.
    fn bilinear(&mut self, (x, y): (f64, f64)) -> f64 {
        let (u, v) = (x - 0.5, y - 0.5);
        let (left, top) = (u.floor(), v.floor());
        let (fx, fy) = (u - left, v - top);
        let (left, top) = (left as i64, top as i64);
        let upper = self.word(left, top) * (1.0 - fx) + self.word(left + 1, top) * fx;
        let lower = self.word(left, top + 1) * (1.0 - fx) + self.word(left + 1, top + 1) * fx;
        upper * (1.0 - fy) + lower * fy
    }
}
