//! The photo editor's tools in the session (card rocketfactory-49): paint's brush, eraser and smudge as strokes of
//! pointer samples, and selection's marquee, lasso, wand, feather and invert, each one undo step of the document.
//!
//! A stroke is three calls, since its samples come as the pointer moves: [`Session::stroke_begin`] with a brush's
//! handle and its parameters, [`Session::stroke_to`] with the samples since the last call, and
//! [`Session::stroke_end`], which writes it into the document as one step. While it is drawn, the picture a frame
//! shows is the document's with the stroke on (paint's `Painting::show`), and the tiles it reaches are drawn stale
//! until they are made again. A stroke paints the active layer, inside the selection.

use std::sync::Arc;

use rocketfactory_core::Rect;
use rocketfactory_paint::{Brush, Painting, Response, Sample, Stroke, Tool};
use rocketfactory_raster::view::{VIEW_TILE, remake_region_in};
use rocketfactory_raster::{Affine, Combine, Entry, LayerId, Sample as WandSample, Shape, Stack, Wand};

use crate::handles::{
    ALL, BRUSH, ERASER, FEATHER, GROW, HANDLES, INVERT, LASSO, LAYER_CHOOSE, MARQUEE, NONE, SHRINK, SMUDGE, TRANSFORM,
    WAND,
};
use crate::{Params, Reply, Session, display_word};

/// The numbers of one pointer sample, in order: x and y in the document's pixels, pressure (0 to 1), tilt across and
/// down in degrees (-90 to 90), and time in milliseconds.
pub const SAMPLE_FIELDS: usize = 6;

/// A stroke being drawn: its dabs, the painting they make, and the stack shown with it on.
#[derive(Debug)]
pub struct Stroking {
    stroke: Stroke,
    painting: Painting,
    live: Stack,
    label: &'static str,
    samples: u64,
}

impl Stroking {
    /// The stack as it shows now, the stroke on.
    #[must_use]
    pub const fn live(&self) -> &Stack {
        &self.live
    }
}

impl Session {
    /// The chosen layer, which strokes paint on and the layer commands change: the one last chosen or added, of any
    /// kind, else the top pixel layer.
    #[must_use]
    pub fn active_layer(&self) -> Option<LayerId> {
        let stack = self.document.as_ref()?.stack();
        if let Some(id) = self.active
            && stack.entry(id).is_some()
        {
            return Some(id);
        }
        stack.entries().iter().rev().find_map(|entry| matches!(entry, Entry::Layer(_)).then(|| entry.id()))
    }

    /// The tight bounds of what is selected within the document, or `None` where nothing is.
    #[must_use]
    pub const fn selection_bounds(&self) -> Option<Rect> {
        self.marked
    }

    /// Finds [`Self::selection_bounds`]: the selection's stored tiles' bounds, cut in from each side to the first row
    /// and column with anything selected, reading a band of rows (or columns) a tile wide at a time.
    pub(crate) fn find_selection_bounds(&self) -> Option<Rect> {
        let document = self.document.as_ref()?;
        let selection = document.selection();
        if selection.is_none() {
            return None;
        }
        let whole = Rect::new(0, 0, self.size.0 as i32, self.size.1 as i32);
        // Where everything outside the selection's tiles is selected, the document is scanned whole: an inverted
        // selection's bounds are what of the document is selected, not the document.
        let mut found = if selection.background() > 0.0 { whole } else { selection.bounds().intersect(whole) };
        if found.is_empty() {
            return None;
        }
        let band = selection.tile_size().side() as i32;
        // The first row (or column) of `rows` with anything selected, scanning bands from one end.
        let first = |across: Rect, horizontal: bool, from_start: bool| -> Option<i32> {
            let (lo, hi) = if horizontal { (across.y0, across.y1) } else { (across.x0, across.x1) };
            let starts: Vec<i32> = (lo..hi).step_by(band as usize).collect();
            let ordered: Box<dyn Iterator<Item = &i32>> =
                if from_start { Box::new(starts.iter()) } else { Box::new(starts.iter().rev()) };
            for &start in ordered {
                let end = (start + band).min(hi);
                let rect = if horizontal {
                    Rect::new(across.x0, start, across.x1, end)
                } else {
                    Rect::new(start, across.y0, end, across.y1)
                };
                let values = selection.read(rect).ok()?;
                let (w, h) = (rect.width() as usize, rect.height() as usize);
                let lines: Box<dyn Iterator<Item = usize>> = match (horizontal, from_start) {
                    (true, true) => Box::new(0..h),
                    (true, false) => Box::new((0..h).rev()),
                    (false, true) => Box::new(0..w),
                    (false, false) => Box::new((0..w).rev()),
                };
                for line in lines {
                    let any = if horizontal {
                        values[line * w..(line + 1) * w].iter().any(|v| *v > 0.0)
                    } else {
                        (0..h).any(|row| values[row * w + line] > 0.0)
                    };
                    if any {
                        return Some(start + line as i32);
                    }
                }
            }
            None
        };
        let top = first(found, true, true)?;
        let bottom = first(found, true, false)? + 1;
        found = Rect::new(found.x0, top, found.x1, bottom);
        let left = first(found, false, true)?;
        let right = first(found, false, false)? + 1;
        Some(Rect::new(left, top, right, bottom))
    }

    /// The selection's tools and commands.
    pub(crate) fn tool(&mut self, id: &str, params: &Params<'_>) -> Result<Reply, String> {
        let combine = || match params.text("combine") {
            "add" => Combine::Add,
            "subtract" => Combine::Subtract,
            "intersect" => Combine::Intersect,
            _ => Combine::Replace,
        };
        let (width, height) = (self.size.0 as i32, self.size.1 as i32);
        if id == LAYER_CHOOSE {
            let stack =
                self.document.as_ref().ok_or_else(|| "No document is open: open one first.".to_owned())?.stack();
            let chosen = LayerId(params.scalar("layer") as u64);
            let entry = stack.entry(chosen).ok_or_else(|| format!("There is no layer {}.", chosen.0))?;
            let said = if entry.as_layer().is_some() {
                format!("Strokes paint {}.", entry.name())
            } else {
                format!("Chose {}.", entry.name())
            };
            self.active = Some(chosen);
            return Ok(Reply { said, changed: Rect::EMPTY, selection: false });
        }
        let document = self.document.as_mut().ok_or_else(|| "No document is open: open one first.".to_owned())?;
        let (label, changed) = match id {
            MARQUEE => {
                let [x0, y0, x1, y1] = ["x0", "y0", "x1", "y1"].map(|name| params.scalar(name).round() as i32);
                let rect = Rect::new(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
                if rect.is_empty() {
                    return Err("A marquee needs a box with some width and height.".to_owned());
                }
                let shape = if params.text("shape") == "ellipse" {
                    Shape::Ellipse { bounds: rect, anti_alias: true }
                } else {
                    Shape::Rectangle(rect)
                };
                ("Marquee", document.select("Marquee", |selection, _| selection.select(&shape, combine())))
            }
            LASSO => {
                let points = lasso_points(params.text("points"))?;
                let shape = Shape::Polygon { points, anti_alias: true };
                ("Lasso", document.select("Lasso", |selection, _| selection.select(&shape, combine())))
            }
            WAND => {
                let wand = Wand {
                    at: (params.scalar("x").floor() as i32, params.scalar("y").floor() as i32),
                    within: Rect::new(0, 0, width, height),
                    tolerance: params.scalar("tolerance") as f32,
                    contiguous: params.flag("contiguous"),
                    sample: WandSample::Merged,
                };
                (
                    "Magic wand",
                    document.select("Magic wand", |selection, stack| selection.wand(stack, &wand, combine())),
                )
            }
            FEATHER => {
                let radius = params.scalar("radius") as f32;
                ("Feather", document.select("Feather", |selection, _| selection.feather(radius)))
            }
            GROW => {
                let radius = params.scalar("radius") as f32;
                ("Grow", document.select("Grow", |selection, _| selection.grow(radius)))
            }
            SHRINK => {
                let radius = params.scalar("radius") as f32;
                ("Shrink", document.select("Shrink", |selection, _| selection.shrink(radius)))
            }
            TRANSFORM => {
                let about = (params.scalar("cx"), params.scalar("cy"));
                let (sx, sy) = (params.scalar("sx"), params.scalar("sy"));
                if sx == 0.0 || sy == 0.0 {
                    return Err(
                        "A transform that scales by 0 flattens the selection to nothing: scale by more.".to_owned()
                    );
                }
                let affine = Affine::scale(sx, sy, about)
                    .then(Affine::rotate(params.scalar("angle").to_radians(), about))
                    .then(Affine::translate(params.scalar("dx"), params.scalar("dy")));
                ("Transform", document.select("Transform", |selection, _| selection.transform(affine)))
            }
            INVERT => ("Invert selection", document.select("Invert selection", |selection, _| selection.invert())),
            ALL => ("Select all", document.select("Select all", |selection, _| Ok(selection.select_all()))),
            NONE => ("Select none", document.select("Select none", |selection, _| Ok(selection.select_none()))),
            BRUSH | ERASER | SMUDGE => {
                return Err(format!("{id} is a brush: a stroke begins with it (stroke_begin), not as a command."));
            }
            _ => unreachable!("every handle of the session is answered"),
        };
        let changed = changed.map_err(|e| e.to_string())?;
        Ok(self.selected(changed, &format!("{label}.")))
    }

    /// Begins a stroke of one of the brushes, a handle's id and its parameters as `name=value` words, on the active
    /// layer, inside the selection.
    ///
    /// # Errors
    ///
    /// A sentence: no document, a stroke already being drawn, no layer to paint, or a handle or parameter that is
    /// not a brush's.
    pub fn stroke_begin(&mut self, line: &str) -> Result<Reply, String> {
        if self.stroke.is_some() {
            return Err("A stroke is being drawn already: end it first.".to_owned());
        }
        let mut words = line.split_whitespace();
        let id = words.next().unwrap_or("");
        let handle = HANDLES
            .iter()
            .find(|handle| handle.id == id && [BRUSH, ERASER, SMUDGE].contains(&id))
            .ok_or_else(|| format!("{id:?} is not a brush: a stroke is of {BRUSH}, {ERASER} or {SMUDGE}."))?;
        let params = Params::parse(handle, words)?;
        let layer = self.active_layer().ok_or_else(|| "There is no pixel layer to paint on.".to_owned())?;
        if let Some(entry) = self.document.as_ref().and_then(|d| d.stack().entry(layer))
            && entry.as_layer().is_none()
        {
            return Err(format!(
                "{} is no pixel layer, so a stroke has nothing to paint: choose a pixel layer first.",
                entry.name()
            ));
        }
        if self.selection_bounds().is_none() && self.document.as_ref().is_some_and(|d| !d.selection().is_none()) {
            return Err("Nothing in the picture is selected, so a stroke would change nothing: let the selection go (Ctrl+D) or select inside the picture.".to_owned());
        }
        let document = self.document.as_ref().ok_or_else(|| "No document is open: open one first.".to_owned())?;
        let colour = if id == BRUSH {
            let c = params.colour("colour");
            [c.r, c.g, c.b]
        } else {
            [0.0; 3]
        };
        let tool = match id {
            ERASER => Tool::Erase,
            SMUDGE => Tool::Smudge { strength: params.scalar("strength") as f32 },
            _ => Tool::Paint,
        };
        let mut brush = Brush::paint(colour, params.scalar("radius") as f32).doing(tool);
        brush.hardness = params.scalar("hardness") as f32;
        if id != SMUDGE {
            brush.opacity = params.scalar("opacity") as f32;
        }
        if id == BRUSH {
            brush.flow = params.scalar("flow") as f32;
        }
        if params.flag("pressure") {
            brush.size_by_pressure = Response::linear();
        }
        brush.tilt = params.scalar("tilt") as f32;
        let selection = document.selection();
        let mask = (!selection.is_none() && !selection.is_all()).then(|| selection.mask());
        let region = Rect::new(0, 0, self.size.0 as i32, self.size.1 as i32);
        let painting = Painting::begin(document.stack(), layer, &brush, mask, region).map_err(|e| e.to_string())?;
        let stroke = Stroke::new(brush).map_err(|e| e.to_string())?;
        let label = match id {
            ERASER => "Eraser",
            SMUDGE => "Smudge",
            _ => "Brush",
        };
        self.stroke = Some(Stroking { stroke, painting, live: document.stack().clone(), label, samples: 0 });
        Ok(Reply { said: format!("{label} stroke begun."), changed: Rect::EMPTY, selection: false })
    }

    /// Takes the samples since the last call, [`SAMPLE_FIELDS`] numbers each, lays their dabs, and shows them: the
    /// region that looks different, whose tiles are drawn stale until made again.
    ///
    /// # Errors
    ///
    /// A sentence: no stroke being drawn, a count that is not whole samples, or a sample paint refuses (a value out
    /// of its range, a time before the last). A refused call lays none of its samples.
    pub fn stroke_to(&mut self, numbers: &[f32]) -> Result<Reply, String> {
        let stroking = self.stroke.as_mut().ok_or_else(|| "No stroke is being drawn: begin one first.".to_owned())?;
        if !numbers.len().is_multiple_of(SAMPLE_FIELDS) {
            return Err(format!(
                "A stroke's samples are {SAMPLE_FIELDS} numbers each, and {} is not whole samples.",
                numbers.len()
            ));
        }
        let mut stroke = stroking.stroke.clone();
        let mut dabs = Vec::new();
        for n in numbers.as_chunks::<SAMPLE_FIELDS>().0 {
            let sample = Sample::at(n[0], n[1], f64::from(n[5])).pressing(n[2]).leaning(n[3], n[4]);
            dabs.extend(stroke.push(sample).map_err(|e| e.to_string())?);
        }
        let reached = stroking.painting.apply(&dabs).map_err(|e| e.to_string())?;
        stroking.stroke = stroke;
        stroking.samples += (numbers.len() / SAMPLE_FIELDS) as u64;
        let shown = if reached.is_empty() {
            Rect::EMPTY
        } else {
            stroking.painting.show(&mut stroking.live, reached).map_err(|e| e.to_string())?
        };
        let said = format!("{} dabs.", dabs.len());
        self.remade(shown);
        Ok(Reply { said, changed: shown, selection: false })
    }

    /// Makes again, in place, the part of every kept tile a stroke's samples reached, from the stack as it shows now:
    /// no tile is let go or made whole again, and none waits for the finer tiles under it (raster's
    /// `remake_region_in`, cut to the canvas, to the word what a full make gives). A tile already stale stays so.
    fn remade(&mut self, region: Rect) {
        if region.is_empty() {
            return;
        }
        let canvas = self.canvas();
        let Some(stroking) = self.stroke.as_ref() else { return };
        let live = &stroking.live;
        for (key, kept) in &mut self.tiles {
            if kept.stale || key.rect().intersect(region).is_empty() {
                continue;
            }
            let words = Arc::make_mut(&mut kept.words);
            let Ok(block) = remake_region_in(live, *key, words, region, canvas) else {
                // Past the stack's limits for one composite: the tile is made again whole, a piece at a time.
                kept.stale = true;
                continue;
            };
            if block.is_empty() {
                continue;
            }
            // The pixels as a canvas shows them, for the tile's own pixels the block covers.
            let unit = 1i64 << key.level;
            let (ox, oy) = key.origin();
            let side = VIEW_TILE as usize;
            let (x0, y0) = (((i64::from(block.x0) - ox) / unit) as usize, ((i64::from(block.y0) - oy) / unit) as usize);
            let (x1, y1) = (((i64::from(block.x1) - ox) / unit) as usize, ((i64::from(block.y1) - oy) / unit) as usize);
            let shown = Arc::make_mut(&mut kept.shown);
            for y in y0..y1.min(side) {
                for x in x0..x1.min(side) {
                    shown[y * side + x] = u32::from_le_bytes(display_word(words[y * side + x]));
                }
            }
        }
    }

    /// Ends the stroke: writes it into the document as one step. The tiles made while it was drawn are already of
    /// the picture it leaves, so none is let go.
    ///
    /// # Errors
    ///
    /// A sentence: no stroke being drawn, or the document refusing the write (its limits), which leaves the document
    /// as it was.
    pub fn stroke_end(&mut self) -> Result<Reply, String> {
        let stroking = self.stroke.take().ok_or_else(|| "No stroke is being drawn.".to_owned())?;
        let document = self.document.as_mut().ok_or_else(|| "No document is open: open one first.".to_owned())?;
        match stroking.painting.commit(document, stroking.label) {
            Ok(changed) => Ok(Reply {
                said: format!(
                    "{} stroke of {} sample{}.",
                    stroking.label,
                    stroking.samples,
                    if stroking.samples == 1 { "" } else { "s" }
                ),
                changed,
                selection: false,
            }),
            Err(error) => {
                // What the stroke showed is taken back: the tiles it reached are made again from the document.
                let touched = stroking.painting.touched();
                let _ = self.changed(touched, "");
                Err(error.to_string())
            }
        }
    }
}

/// A lasso's points, `x,y` pairs with `;` between (a command's words are split at spaces).
fn lasso_points(text: &str) -> Result<Vec<(f64, f64)>, String> {
    let points: Option<Vec<(f64, f64)>> = text
        .split(';')
        .map(|pair| {
            let (x, y) = pair.split_once(',')?;
            let (x, y) = (x.parse::<f64>().ok()?, y.parse::<f64>().ok()?);
            (x.is_finite() && y.is_finite()).then_some((x, y))
        })
        .collect();
    match points {
        Some(points) if points.len() >= 3 => Ok(points),
        _ => Err("A lasso is at least three points, each x,y, with ; between.".to_owned()),
    }
}
