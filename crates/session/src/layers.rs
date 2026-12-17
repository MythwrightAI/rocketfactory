//! The layers' and the adjustments' commands in the session (card rocketfactory-91, the first demo): a layer's blend
//! mode, opacity and visibility, removing and moving it, its mask, and levels, curves and hue and saturation as
//! adjustment layers. Each is one undo step of the document, made by the raster engine's own changes
//! (`Document::change`), so it is undone and redone with the strokes and the selections.
//!
//! A command names its entry by `layer=`: 0, the default, is the chosen one (`raster.layer.choose`), so a palette
//! runs it on what is chosen. An adjustment's `layer=0` adds a new adjustment layer above the chosen one, masked by
//! the selection where one stands; any other id changes that adjustment layer, the one channel named.
//!
//! A change that would leave the document as it is (a blend mode it has, a layer already on top) is said and is no
//! step, so the history holds only what changed.

use rocketfactory_core::{Rect, Value};
use rocketfactory_raster::{
    Adjustment, BlendMode, Curves, Document, Entry, HueSaturation, LayerId, Levels, LevelsChannel, Selection,
    SelectionError, Stack, StackError,
};

use crate::handles::{
    CURVES, HUE_SATURATION, LAYER_BLEND, LAYER_MOVE, LAYER_OPACITY, LAYER_REMOVE, LAYER_VISIBLE, LEVELS, MASK,
    MASK_REMOVE,
};
use crate::{Params, Reply, Session};

/// The most points a curve's text may hold before it is read: what raster's curves take, and the work of reading
/// one bounded by it.
const MOST_CURVE_POINTS: usize = Curves::MOST_POINTS;

impl Session {
    /// The entry a layer's command names: `layer=0` the chosen one, else the id given, which must be in the stack.
    fn named(&self, params: &Params<'_>) -> Result<LayerId, String> {
        let document = self.document.as_ref().ok_or_else(|| "No document is open: open one first.".to_owned())?;
        let given = params.scalar("layer") as u64;
        if given == 0 {
            return self.active_layer().ok_or_else(|| "There is no layer to change: add one first.".to_owned());
        }
        let id = LayerId(given);
        document.stack().entry(id).map(|_| id).ok_or_else(|| format!("There is no layer {given}."))
    }

    /// The layers' and adjustments' commands.
    pub(crate) fn layered(&mut self, id: &str, params: &Params<'_>) -> Result<Reply, String> {
        match id {
            LEVELS | CURVES | HUE_SATURATION => self.adjust(id, params),
            _ => self.layer_command(id, params),
        }
    }

    fn layer_command(&mut self, id: &str, params: &Params<'_>) -> Result<Reply, String> {
        let layer = self.named(params)?;
        let document = self.document.as_mut().expect("named found a document");
        let entry = document.stack().entry(layer).expect("named found the entry");
        let name = entry.name().to_owned();
        let (said, changed) = match id {
            LAYER_BLEND => {
                let mode = BlendMode::from_name(params.text("mode")).expect("the handle's choices are raster's names");
                if blend_of(entry) == Some(mode) {
                    return Ok(unchanged(format!("{name} is blended {} already.", mode.name())));
                }
                let changed = change(document, "Blend mode", |stack| stack.set_blend(layer, mode))?;
                (format!("{name} is blended {}.", mode.name()), changed)
            }
            LAYER_OPACITY => {
                let opacity = params.scalar("opacity") as f32;
                if opacity_of(entry) == Some(opacity) {
                    return Ok(unchanged(format!("{name}'s opacity is {opacity} already.")));
                }
                let changed = change(document, "Opacity", |stack| stack.set_opacity(layer, opacity))?;
                (format!("{name}'s opacity is {opacity}."), changed)
            }
            LAYER_VISIBLE => {
                let visible = params.flag("visible");
                if entry.visible() == visible {
                    let state = if visible { "shown" } else { "hidden" };
                    return Ok(unchanged(format!("{name} is {state} already.")));
                }
                let label = if visible { "Show layer" } else { "Hide layer" };
                let changed = change(document, label, |stack| stack.set_visible(layer, visible))?;
                (format!("{name} is {}.", if visible { "shown" } else { "hidden" }), changed)
            }
            LAYER_REMOVE => {
                let changed = change(document, "Delete layer", |stack| stack.remove(layer))?;
                (format!("Deleted {name}."), changed)
            }
            LAYER_MOVE => {
                let stack = document.stack();
                let place = stack.place(layer).expect("an entry has a place");
                let count = match stack.parent(layer).flatten() {
                    Some(group) => stack.group(group).map_or(0, |g| g.children().len()),
                    None => stack.entries().len(),
                };
                let to = match params.text("to") {
                    "up" => (place + 1).min(count - 1),
                    "down" => place.saturating_sub(1),
                    "top" => count - 1,
                    _ => 0,
                };
                if to == place {
                    let end = if to == 0 { "the bottom" } else { "the top" };
                    return Ok(unchanged(format!("{name} is at {end} already.")));
                }
                let changed = change(document, "Move layer", |stack| stack.move_to(layer, to))?;
                (format!("Moved {name} {}.", params.text("to")), changed)
            }
            MASK => {
                let from = params.text("from").to_owned();
                let selection = document.selection().clone();
                if from == "selection" && selection.is_none() {
                    return Err(
                        "Nothing is selected to make a mask from: select something first, or mask with reveal or hide."
                            .to_owned(),
                    );
                }
                // Made first on a copy of the stack (copying shares its tiles) and held to the mask the layer has, by the
                // mask's own equality: a mask already so is no step, and leaves what could be redone. Its tiles are not
                // compared, since writing a mask drops a tile holding only its background, so equal masks may keep unlike
                // tiles.
                let mut tried = document.stack().clone();
                masked(&mut tried, layer, &from, &selection).map_err(|e| e.to_string())?;
                let made = tried.entry(layer).and_then(Entry::mask);
                if made.is_some() && made == entry.mask() {
                    return Ok(unchanged(format!("{name} is masked so already ({from}).")));
                }
                let changed = change(document, "Layer mask", |stack| masked(stack, layer, &from, &selection))?;
                (format!("{name} is masked ({from})."), changed)
            }
            MASK_REMOVE => {
                if entry.mask().is_none() {
                    return Ok(unchanged(format!("{name} has no mask.")));
                }
                let changed = change(document, "Delete layer mask", |stack| stack.remove_mask(layer))?;
                (format!("{name}'s mask is deleted."), changed)
            }
            _ => unreachable!("every layer handle is answered"),
        };
        Ok(self.changed(changed, &said))
    }

    /// Levels, curves or hue and saturation: a new adjustment layer above the chosen one (`layer=0`), masked by the
    /// selection where one stands, or the adjustment layer named, given the one channel the command names.
    fn adjust(&mut self, id: &str, params: &Params<'_>) -> Result<Reply, String> {
        let document = self.document.as_ref().ok_or_else(|| "No document is open: open one first.".to_owned())?;
        let given = params.scalar("layer") as u64;
        // Levels and curves change one channel; hue and saturation has none.
        let channel = if id == HUE_SATURATION { String::new() } else { params.text("channel").to_owned() };
        let (label, kind) = match id {
            LEVELS => ("Levels", "levels"),
            CURVES => ("Curves", "curves"),
            _ => ("Hue/Saturation", "hue and saturation"),
        };
        let was = if given == 0 {
            None
        } else {
            let layer = LayerId(given);
            let entry = document.stack().entry(layer).ok_or_else(|| format!("There is no layer {given}."))?;
            let Some(adjusting) = entry.as_adjustment() else {
                return Err(format!(
                    "{} is not an adjustment layer: name one, or 0 for a new {kind} layer.",
                    entry.name()
                ));
            };
            Some((layer, adjusting.adjustment().clone()))
        };
        let adjustment = match id {
            LEVELS => {
                let mut levels = match &was {
                    Some((_, Adjustment::Levels(levels))) => *levels,
                    Some(_) => return Err(not_of_kind(given, kind)),
                    None => Levels::IDENTITY,
                };
                let set = LevelsChannel {
                    input_black: params.scalar("input_black") as f32,
                    input_white: params.scalar("input_white") as f32,
                    gamma: params.scalar("gamma") as f32,
                    output_black: params.scalar("output_black") as f32,
                    output_white: params.scalar("output_white") as f32,
                };
                *levels_channel(&mut levels, &channel) = set;
                Adjustment::Levels(levels)
            }
            CURVES => {
                let mut curves = match &was {
                    Some((_, Adjustment::Curves(curves))) => curves.clone(),
                    Some(_) => return Err(not_of_kind(given, kind)),
                    None => Curves::identity(),
                };
                let points = params.curve("points");
                *curves_channel(&mut curves, &channel) = points;
                Adjustment::Curves(curves)
            }
            _ => {
                if matches!(&was, Some((_, other)) if !matches!(other, Adjustment::HueSaturation(_))) {
                    return Err(not_of_kind(given, kind));
                }
                Adjustment::HueSaturation(HueSaturation {
                    hue: params.scalar("hue") as f32,
                    saturation: params.scalar("saturation") as f32,
                    lightness: params.scalar("lightness") as f32,
                })
            }
        };
        // Raster's own check first, so a value it refuses is said before anything is changed.
        adjustment.check().map_err(|e| format!("{e}"))?;
        let chosen = self.active_layer();
        let document = self.document.as_mut().expect("found above");
        if let Some((layer, before)) = was {
            if before == adjustment {
                return Ok(unchanged(format!("{label} is set so already.")));
            }
            let changed = change(document, label, |stack| stack.set_adjustment(layer, adjustment))?;
            return Ok(self.changed(changed, &format!("{label} changed.")));
        }
        let selection = document.selection().clone();
        let mut added = None;
        let changed = change(document, label, |stack| {
            let (parent, place) = match chosen {
                Some(chosen) => (stack.parent(chosen).flatten(), stack.place(chosen).map_or(0, |p| p + 1)),
                None => (None, stack.entries().len()),
            };
            let layer = stack.insert_adjustment(parent, place, label, adjustment)?;
            added = Some(layer);
            let mut changed = stack.affected(layer);
            if !selection.is_none() && !selection.is_all() {
                changed = changed.union(masked(stack, layer, "selection", &selection)?);
            }
            Ok(changed)
        })?;
        self.active = added;
        Ok(self.changed(changed, &format!("Added a {kind} layer.")))
    }
}

/// A change made as one step of `document`, refused in the stack's own sentence.
fn change(
    document: &mut Document,
    label: &str,
    change: impl FnOnce(&mut Stack) -> Result<Rect, StackError>,
) -> Result<Rect, String> {
    document.change(label, change).map_err(|e| e.to_string())
}

/// A reply for a command that changed nothing: said, no step, nothing to draw again.
fn unchanged(said: String) -> Reply {
    Reply { said, changed: Rect::EMPTY, selection: false }
}

fn not_of_kind(given: u64, kind: &str) -> String {
    format!("Layer {given} adjusts something else, not {kind}: name a {kind} layer, or 0 for a new one.")
}

fn blend_of(entry: &Entry) -> Option<BlendMode> {
    entry
        .as_layer()
        .map(rocketfactory_raster::Layer::blend)
        .or_else(|| entry.as_adjustment().map(rocketfactory_raster::AdjustmentLayer::blend))
        .or_else(|| entry.as_group().map(rocketfactory_raster::Group::blend))
}

fn opacity_of(entry: &Entry) -> Option<f32> {
    entry
        .as_layer()
        .map(rocketfactory_raster::Layer::opacity)
        .or_else(|| entry.as_adjustment().map(rocketfactory_raster::AdjustmentLayer::opacity))
        .or_else(|| entry.as_group().map(rocketfactory_raster::Group::opacity))
}

fn levels_channel<'a>(levels: &'a mut Levels, channel: &str) -> &'a mut LevelsChannel {
    match channel {
        "r" => &mut levels.red,
        "g" => &mut levels.green,
        "b" => &mut levels.blue,
        _ => &mut levels.master,
    }
}

fn curves_channel<'a>(curves: &'a mut Curves, channel: &str) -> &'a mut Vec<(f32, f32)> {
    match channel {
        "r" => &mut curves.red,
        "g" => &mut curves.green,
        "b" => &mut curves.blue,
        _ => &mut curves.master,
    }
}

/// Gives entry `layer` a mask: showing everything (`reveal`), nothing (`hide`), or what `selection` selects, word for
/// word at the selection's depth, its tiles copied one at a time.
fn masked(stack: &mut Stack, layer: LayerId, from: &str, selection: &Selection) -> Result<Rect, StackError> {
    match from {
        "reveal" => stack.add_mask(layer, selection.depth(), true),
        "hide" => stack.add_mask(layer, selection.depth(), false),
        _ => {
            let mut changed = stack.add_mask(layer, selection.depth(), selection.background() > 0.0)?;
            let side = selection.tile_size().side() as i32;
            let keys: Vec<(i32, i32)> = selection.mask().stored(selection.bounds()).map(|(key, _)| key).collect();
            for (tx, ty) in keys {
                let rect = Rect::new(tx * side, ty * side, (tx + 1) * side, (ty + 1) * side);
                // A tile's values are within every limit a stack has; a read past one is said as the stack's own.
                let values = selection.read(rect).map_err(|e| match e {
                    SelectionError::PastLimit(refusal) => StackError::PastLimit(refusal),
                    other => unreachable!("reading a tile refuses only past a limit: {other}"),
                })?;
                changed = changed.union(stack.write_mask(layer, rect, &values)?);
            }
            Ok(changed)
        }
    }
}

/// A curve's points as raster's curves hold them, from the parameter's value.
pub(crate) fn curve_points(value: &Value) -> Vec<(f32, f32)> {
    match value {
        Value::Curve(curve) => curve.points().iter().map(|&(x, y)| (x as f32, y as f32)).collect(),
        _ => Vec::new(),
    }
}

/// A curve written `x,y;x,y;…` (a command's words are split at spaces), at most [`MOST_CURVE_POINTS`] points, each
/// coordinate a finite number within 0 to 1 as given, before it is narrowed to `f32`, `x` ascending: core's
/// [`rocketfactory_core::Curve`]. Points far enough apart are raster's to check, which it says in its own sentence.
pub(crate) fn parse_curve(id: &str, name: &str, text: &str) -> Result<rocketfactory_core::Curve, String> {
    let shape = || format!("{id}'s {name} is points written x,y with ; between, 2 to {MOST_CURVE_POINTS} of them.");
    // Counted before anything is read, so the work is bounded by what a curve may hold.
    if text.split(';').count() > MOST_CURVE_POINTS {
        return Err(shape());
    }
    let mut points = Vec::with_capacity(MOST_CURVE_POINTS);
    for pair in text.split(';') {
        let (x, y) = pair.split_once(',').ok_or_else(shape)?;
        let (Ok(x), Ok(y)) = (x.parse::<f64>(), y.parse::<f64>()) else { return Err(shape()) };
        // Checked as given, before any narrowing to raster's f32: 1.00000001 and -1e-50 would round into 0 to 1.
        if !(x.is_finite() && y.is_finite()) {
            return Err(format!("{id}'s {name}: {}", rocketfactory_core::CurveError::NotFinite));
        }
        if !((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)) {
            return Err(format!("{id}'s {name} has the point {x},{y}: every coordinate is within 0 to 1."));
        }
        points.push((x, y));
    }
    rocketfactory_core::Curve::new(&points).map_err(|e| format!("{id}'s {name}: {e}"))
}

/// An entry as the session's state says it: its id, name and kind (`pixel`, `adjustment` or `group`), blend mode,
/// opacity, whether it shows and has a mask, and an adjustment layer's parameters by channel (`rgb`, `r`, `g`, `b`):
/// levels as `[input black, input white, gamma, output black, output white]`, curves as their points.
pub(crate) fn entry_json(entry: &Entry, quote: &dyn Fn(&str) -> String) -> String {
    let kind = match entry {
        Entry::Layer(_) => "pixel",
        Entry::Adjustment(_) => "adjustment",
        Entry::Group(_) => "group",
    };
    let blend = blend_of(entry).unwrap_or_default().name();
    let opacity = opacity_of(entry).unwrap_or(1.0);
    let adjust = entry.as_adjustment().map_or_else(String::new, |adjusting| {
        let levels = |c: &LevelsChannel| {
            format!("[{},{},{},{},{}]", c.input_black, c.input_white, c.gamma, c.output_black, c.output_white)
        };
        let curve = |points: &[(f32, f32)]| {
            let points: Vec<String> = points.iter().map(|(x, y)| format!("[{x},{y}]")).collect();
            format!("[{}]", points.join(","))
        };
        match adjusting.adjustment() {
            Adjustment::Levels(l) => format!(
                ",\"adjust\":{{\"kind\":\"levels\",\"rgb\":{},\"r\":{},\"g\":{},\"b\":{}}}",
                levels(&l.master),
                levels(&l.red),
                levels(&l.green),
                levels(&l.blue)
            ),
            Adjustment::Curves(c) => format!(
                ",\"adjust\":{{\"kind\":\"curves\",\"rgb\":{},\"r\":{},\"g\":{},\"b\":{}}}",
                curve(&c.master),
                curve(&c.red),
                curve(&c.green),
                curve(&c.blue)
            ),
            Adjustment::HueSaturation(h) => format!(
                ",\"adjust\":{{\"kind\":\"hue-saturation\",\"hue\":{},\"saturation\":{},\"lightness\":{}}}",
                h.hue, h.saturation, h.lightness
            ),
        }
    });
    format!(
        "{{\"id\":{},\"name\":{},\"kind\":\"{kind}\",\"blend\":\"{blend}\",\"opacity\":{opacity},\"visible\":{},\"mask\":{}{adjust}}}",
        entry.id().0,
        quote(entry.name()),
        entry.visible(),
        entry.mask().is_some()
    )
}
