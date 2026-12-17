//! A document's session, for a host to drive with commands as data and to ask for frames of (host M1, card
//! rocketfactory-44): what the WebAssembly worker and the native host both run, so that the browser and the desktop
//! window see the same engine.
//!
//! - **Commands are data**: a handle's id and its parameters as `name=value` words, one line
//!   (`raster.document.open-test-image width=8192 height=8192`). Every command is a handle of the manifest
//!   ([`register`]), checked against it: an unknown id, parameter or value is refused in a sentence.
//! - **Frames are pixels**: a view drawn from tiles of the composite at mip levels, as [`rocketfactory_raster::view::render`] draws
//!   it, each pixel 8-bit sRGB with straight alpha, for a canvas. A tile not made yet is drawn from the nearest coarser
//!   level made, or left transparent; [`Session::make`] makes a few more of what a view wants, nearest its centre
//!   first, so a host makes tiles between frames and draws whatever is made.
//! - **The canvas bounds what is shown**: a document's size, which a layer may hang over (a file's may). Pixels past it
//!   are cut at level 0, before a coarser tile averages them in, and from what a stroke makes again, so a frame shows
//!   what an export writes.
//! - **Tiles are kept** up to a number of them, the least lately used let go first and the children of a tile made
//!   from them before any (decision 0014). Where a change reaches, a kept tile is marked stale, not let go: it is
//!   drawn, standing in, until its replacement is made, so an edit never shows a hole.

mod adopted;
mod handles;
mod layers;
mod outline;
mod picture;
mod tools;

use std::collections::HashMap;
use std::sync::Arc;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::handle::{Handle, ParamKind};
use rocketfactory_core::{HandleError, HandleRegistry, Rect, Value};

use rocketfactory_raster::view::{
    MOST_LEVEL, TileKey, TileWords, VIEW_TILE, View, composite_tile_in, content, downsample,
};
use rocketfactory_raster::{Document, Format, Stack, StackError, TileSize};

pub use adopted::{Line, MOST_NAME, shown_name};
pub use handles::HANDLES;
pub use outline::{MOST_CELLS, MOST_RUNS, Picture};
pub use picture::{display_word, test_picture};
pub use tools::{SAMPLE_FIELDS, Stroking};

/// The tiles a session keeps unless told another number: 256, 192 MiB (each 512 KiB of half floats and 256 KiB of
/// pixels as a canvas shows them).
pub const KEPT_TILES: usize = 256;

/// The largest test picture a session opens, a side.
pub const MOST_SIDE: u32 = 16_384;

/// Registers the session's handles: what `rocketfactory handles` and a host's palette list.
///
/// # Errors
///
/// A handle that is not well formed, or an id another engine claims.
pub fn register(registry: &mut HandleRegistry) -> Result<(), HandleError> {
    registry.register_all(HANDLES)
}

/// What a command did: a sentence for the person, and the region of the document that looks different.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// What was done, for the foot of the editor.
    pub said: String,
    /// What looks different now; the whole document when one was opened. For a change to the selection, the region
    /// whose selection changed.
    pub changed: Rect,
    /// Whether the selection changed rather than the picture: a view draws its marks again, not its pixels.
    pub selection: bool,
}

/// What a frame showed: tiles drawn from their own level, from a coarser one, or as nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Tiles of the view's level drawn from themselves.
    pub own: usize,
    /// Tiles drawn from a coarser level made.
    pub stood_in: usize,
    /// Tiles with something in them drawn as nothing, neither they nor a coarser one made yet.
    pub blank: usize,
    /// Whether every tile with something in it was its own: the frame is the oracle's.
    pub sharp: bool,
    /// How many levels coarser than the view's its tiles are made at, where the view's own would be more than are
    /// kept: 0 for any view that fits. Its frames are then drawn from that level, never sharp.
    pub coarser: u32,
}

/// A tile kept: its half floats, which coarser tiles are made from, its pixels as a canvas shows them, and whether a
/// change has reached it since it was made.
#[derive(Clone, Debug)]
struct Kept {
    words: Arc<TileWords>,
    shown: Arc<Vec<u32>>,
    stale: bool,
}

/// A document, its kept tiles, and what a host has asked of it.
#[derive(Debug)]
pub struct Session {
    document: Option<Document>,
    size: (u32, u32),
    tiles: HashMap<TileKey, Kept>,
    used: HashMap<TileKey, u64>,
    tick: u64,
    most: usize,
    /// A stroke being drawn: the picture shown is the document's with it on, until it ends as one step.
    stroke: Option<Stroking>,
    /// The layer strokes paint on: the top pixel layer unless one is added.
    active: Option<rocketfactory_raster::LayerId>,
    /// The tight bounds of what is selected, found as the selection changes: a host draws them over the canvas.
    marked: Option<Rect>,
    /// The selection as a host draws it, found as the selection changes.
    drawn: Option<Picture>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new(KEPT_TILES)
    }
}

impl Session {
    /// A session with no document, keeping at most `most` tiles (at least 16).
    #[must_use]
    pub fn new(most: usize) -> Self {
        Self {
            document: None,
            size: (0, 0),
            tiles: HashMap::new(),
            used: HashMap::new(),
            tick: 0,
            most: most.max(16),
            stroke: None,
            active: None,
            marked: None,
            drawn: None,
        }
    }

    /// The document's size in pixels, `(0, 0)` with none open.
    #[must_use]
    pub const fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The document, if one is open.
    #[must_use]
    pub const fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }

    /// Tiles kept now.
    #[must_use]
    pub fn kept(&self) -> usize {
        self.tiles.len()
    }

    /// The session as JSON, for a host's panels: the document's size, its layers top first (each its id, name, kind,
    /// blend mode, opacity, whether it shows and has a mask, and an adjustment layer's parameters), the chosen layer,
    /// whether a selection stands (`selected`) and the bounds of what of the document it selects (`selection`, `null`
    /// where none of it), whether a stroke is being drawn, and what undo and redo would do.
    #[must_use]
    pub fn state_json(&self) -> String {
        let quote = |text: &str| {
            let mut out = String::from("\"");
            for c in text.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('"');
            out
        };
        let list = |items: Vec<String>| format!("[{}]", items.join(","));
        let Some(document) = &self.document else {
            return r#"{"open":false,"width":0,"height":0,"layers":[],"active":null,"selected":false,"selection":null,"stroking":false,"undo":[],"redo":[]}"#
                .to_owned();
        };
        let layers = document.stack().entries().iter().rev().map(|entry| layers::entry_json(entry, &quote)).collect();
        let undo = document.undo_labels().map(quote).collect();
        let redo = document.redo_labels().map(quote).collect();
        let active = self.active_layer().map_or_else(|| "null".to_owned(), |id| id.0.to_string());
        let selection = self
            .selection_bounds()
            .map_or_else(|| "null".to_owned(), |r| format!("[{},{},{},{}]", r.x0, r.y0, r.x1, r.y1));
        format!(
            "{{\"open\":true,\"width\":{},\"height\":{},\"layers\":{},\"active\":{active},\"selected\":{},\"selection\":{selection},\"stroking\":{},\"undo\":{},\"redo\":{}}}",
            self.size.0,
            self.size.1,
            list(layers),
            !document.selection().is_none(),
            self.stroke.is_some(),
            list(undo),
            list(redo)
        )
    }

    /// Runs one command: a handle's id and its parameters as `name=value` words.
    ///
    /// # Errors
    ///
    /// A sentence: the id is no handle's, a parameter is not the handle's or its value does not fit, or the command
    /// cannot be done now (nothing to undo, no document open).
    pub fn command(&mut self, line: &str) -> Result<Reply, String> {
        let mut words = line.split_whitespace();
        let Some(id) = words.next() else { return Err("A command names a handle, and this one is empty.".to_owned()) };
        let Some(handle) = HANDLES.iter().find(|handle| handle.id == id) else {
            return Err(format!("{id} is no handle of this session's: the manifest lists what it offers."));
        };
        if self.stroke.is_some() {
            return Err("A stroke is being drawn: end it first.".to_owned());
        }
        let params = Params::parse(handle, words)?;
        let scalar = |name: &str| params.scalar(name);
        match id {
            handles::OPEN_TEST => {
                let (width, height) = (scalar("width") as u32, scalar("height") as u32);
                self.open(width, height, scalar("seed") as u64)
            }
            handles::LAYER_ADD => {
                let document = self.open_document()?;
                let place = document.stack().entries().len();
                let mut added = None;
                document
                    .change("New layer", |stack| {
                        let id = stack.insert(place, &format!("Layer {}", place + 1))?;
                        added = Some(id);
                        Ok(stack.affected(id))
                    })
                    .map_err(|e| e.to_string())
                    .map(|changed| {
                        self.active = added;
                        self.changed(changed, "Added a layer.")
                    })
            }
            handles::UNDO => {
                let document = self.open_document()?;
                let undone = document.undo().ok_or_else(|| "There is nothing to undo.".to_owned())?;
                let said = format!("Undid {}.", undone.label);
                Ok(if undone.selection {
                    self.selected(undone.dirty, &said)
                } else {
                    self.changed(undone.dirty, &said)
                })
            }
            handles::REDO => {
                let document = self.open_document()?;
                let redone = document.redo().ok_or_else(|| "There is nothing to redo.".to_owned())?;
                let said = format!("Redid {}.", redone.label);
                Ok(if redone.selection {
                    self.selected(redone.dirty, &said)
                } else {
                    self.changed(redone.dirty, &said)
                })
            }
            handles::LAYER_BLEND
            | handles::LAYER_OPACITY
            | handles::LAYER_VISIBLE
            | handles::LAYER_REMOVE
            | handles::LAYER_MOVE
            | handles::MASK
            | handles::MASK_REMOVE
            | handles::LEVELS
            | handles::CURVES
            | handles::HUE_SATURATION => self.layered(id, &params),
            _ => self.tool(id, &params),
        }
    }

    fn open_document(&mut self) -> Result<&mut Document, String> {
        self.document.as_mut().ok_or_else(|| "No document is open: open one first.".to_owned())
    }

    /// Lets go of every kept tile `changed` reaches, at every level, and says so.
    fn changed(&mut self, changed: Rect, said: &str) -> Reply {
        if !changed.is_empty() {
            for (key, kept) in &mut self.tiles {
                if !key.rect().intersect(changed).is_empty() {
                    kept.stale = true;
                }
            }
        }
        Reply { said: said.to_owned(), changed, selection: false }
    }

    /// Says the selection changed in `changed`: no tile is let go, since a selection is not drawn into the picture.
    fn selected(&mut self, changed: Rect, said: &str) -> Reply {
        self.marked = self.find_selection_bounds();
        self.drawn = self.document.as_ref().and_then(|document| Picture::of(document.selection(), self.size));
        Reply { said: said.to_owned(), changed, selection: true }
    }

    /// The selection as a host draws it over the canvas (marching ants, a tinted mask), or `None` where nothing is
    /// selected.
    #[must_use]
    pub const fn selection_picture(&self) -> Option<&Picture> {
        self.drawn.as_ref()
    }

    /// The document's canvas: what is shown, made and exported. A layer may hang over its edge (a layered document's
    /// may), and nothing past the edge is drawn at any level: level-0 tiles are cut to it before any coarser tile is
    /// made from them, and so is what a stroke makes again (card rocketfactory-91, the open-and-export design).
    pub(crate) fn canvas(&self) -> Rect {
        Rect::new(0, 0, self.size.0 as i32, self.size.1 as i32)
    }

    /// Where `stack` has anything to show within the canvas: a tile outside it is transparent, and is neither made nor
    /// drawn.
    fn bounds(&self, stack: &Stack) -> Rect {
        content(stack).intersect(self.canvas())
    }

    /// The stack a frame shows: the document's, or the stroke being drawn on it.
    fn shown_stack(&self) -> Option<&Stack> {
        self.stroke.as_ref().map(Stroking::live).or_else(|| self.document.as_ref().map(Document::stack))
    }

    /// Opens the test picture, `width` by `height`, as a document of one layer.
    fn open(&mut self, width: u32, height: u32, seed: u64) -> Result<Reply, String> {
        if width == 0 || height == 0 || width > MOST_SIDE || height > MOST_SIDE {
            return Err(format!("A test picture is 1 to {MOST_SIDE} pixels a side, and {width} × {height} is not."));
        }
        let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
        let layer = stack.insert(0, "Test picture").map_err(|e| e.to_string())?;
        // Written a band of tile rows at a time: what is held besides the stack is one band of pixels.
        let band = VIEW_TILE as i32;
        for top in (0..height as i32).step_by(band as usize) {
            let rect = Rect::new(0, top, width as i32, (top + band).min(height as i32));
            let pixels = test_picture(rect, width, height, seed);
            stack.write(layer, rect, &pixels).map_err(|e| e.to_string())?;
        }
        self.document = Some(Document::new(stack));
        self.size = (width, height);
        self.tiles.clear();
        self.used.clear();
        self.active = None;
        self.marked = None;
        self.drawn = None;
        Ok(Reply {
            said: format!("Opened a test picture, {width} × {height}."),
            changed: Rect::new(0, 0, width as i32, height as i32),
            selection: false,
        })
    }

    /// Makes up to `most` tiles of what `view` wants that are not kept: its own tiles nearest its centre first, each
    /// made from the tiles below it, depth first. The number made; 0 once the view is sharp, or once it is made as far
    /// as what is kept allows. A view that would hold more tiles at once than are kept is made a level coarser, or as
    /// many as it takes, and drawn from there: no view [`View::check`] passes is refused for its tile count.
    ///
    /// # Errors
    ///
    /// As [`View::check`], and as [`composite_tile_in`].
    pub fn make(&mut self, view: &View, most: usize) -> Result<usize, StackError> {
        let Some(stack) = self.shown_stack().cloned() else { return Ok(0) };
        view.check()?;
        let (keys, _) = self.fitted(view, &stack);
        let bounds = self.bounds(&stack);
        let started = self.tick;
        let mut made = 0;
        for key in by_nearness(view, keys.first().map_or(0, |key| key.level), keys) {
            while made < most {
                let Some(next) = self.next_piece(key, bounds) else { break };
                self.make_one(&stack, next, started)?;
                made += 1;
            }
            if made == most {
                break;
            }
        }
        Ok(made)
    }

    /// The tiles `view` is made from: its own, or those of the first coarser level that cover them all and fit what
    /// is kept at once, and how many levels coarser they are. Each coarser tile is one of the view's own tiles' parents,
    /// so none of the view's tiles is left without one to stand in for it. At the coarsest level a view of any size
    /// [`View::check`] passes holds a few tiles.
    fn fitted(&self, view: &View, stack: &Stack) -> (Vec<TileKey>, u32) {
        let bounds = self.bounds(stack);
        let own: Vec<TileKey> =
            view.tiles().into_iter().filter(|key| !key.rect().intersect(bounds).is_empty()).collect();
        let level = view.level();
        let mut coarser = 0;
        loop {
            let mut keys: Vec<TileKey> = own
                .iter()
                .map(|key| TileKey { level: level + coarser, x: key.x >> coarser, y: key.y >> coarser })
                .collect();
            keys.sort_unstable();
            keys.dedup();
            if View::held_at_once(keys.len() as u64, level + coarser) <= self.most as u64
                || level + coarser >= MOST_LEVEL
            {
                return (keys, coarser);
            }
            coarser += 1;
        }
    }

    /// The next tile toward `key` to make, depth first, or none once it is kept or has nothing in it.
    fn next_piece(&self, key: TileKey, bounds: Rect) -> Option<TileKey> {
        if self.tiles.get(&key).is_some_and(|kept| !kept.stale) || key.rect().intersect(bounds).is_empty() {
            return None;
        }
        let Some(children) = key.children() else { return Some(key) };
        children.into_iter().find_map(|child| self.next_piece(child, bounds)).or(Some(key))
    }

    /// Makes `key`, whose children are kept or empty, and keeps it, letting go of what it must to make room.
    fn make_one(&mut self, stack: &Stack, key: TileKey, started: u64) -> Result<(), StackError> {
        let made = match key.children() {
            None => composite_tile_in(stack, key, self.canvas())?,
            Some(children) => {
                // A child outside what the stack holds is nothing, whatever an old tile of it still says: the rule
                // `next_piece` makes by, so an erased edge never comes back in a coarser tile.
                let bounds = self.bounds(stack);
                let made = children.map(|child| {
                    if child.rect().intersect(bounds).is_empty() {
                        None
                    } else {
                        self.tiles.get(&child).map(|kept| Arc::clone(&kept.words))
                    }
                });
                let tile = downsample([0, 1, 2, 3].map(|k| made[k].as_deref()));
                // Children made into their parent go first (decision 0014).
                for child in children {
                    if let Some(used) = self.used.get_mut(&child) {
                        *used = 0;
                    }
                }
                tile
            }
        };
        while self.tiles.len() >= self.most && !self.tiles.contains_key(&key) {
            // The least lately used tile not touched since this make began; children made into a parent first. Of tiles
            // as old, the first by key: an order of the tiles' own, never the map's, so the same work keeps the same
            // tiles in every session and on every machine.
            let victim = self
                .used
                .iter()
                .filter(|(_, used)| **used == 0 || **used <= started)
                .min_by_key(|(key, used)| (**used, **key))
                .map(|(key, _)| *key);
            let Some(victim) = victim else { break };
            self.tiles.remove(&victim);
            self.used.remove(&victim);
        }
        self.tick += 1;
        let shown = made.iter().map(|words| u32::from_le_bytes(display_word(*words))).collect();
        self.tiles.insert(key, Kept { words: Arc::new(made), shown: Arc::new(shown), stale: false });
        self.used.insert(key, self.tick);
        Ok(())
    }

    /// Draws `view` into `out`: a pixel a word, its four bytes (little-endian) 8-bit sRGB red, green, blue and
    /// straight alpha, row by row, each pixel the nearest of the view's level from its own tile, or from the nearest
    /// coarser tile kept, or transparent.
    ///
    /// # Errors
    ///
    /// As [`View::check`].
    pub fn frame(&mut self, view: &View, out: &mut Vec<u32>) -> Result<FrameStats, StackError> {
        view.check()?;
        let (width, height) = (view.width as usize, view.height as usize);
        out.clear();
        out.resize(width * height, 0);
        let Some(stack) = self.shown_stack() else { return Ok(FrameStats { sharp: true, ..FrameStats::default() }) };
        let bounds = self.bounds(stack);
        let (_, coarser) = self.fitted(view, stack);
        let level = view.level();
        let side = VIEW_TILE as i32;
        let mut stats = FrameStats::default();
        let keys = view.tiles();
        let (Some(first), Some(last)) = (keys.first().copied(), keys.last().copied()) else { return Ok(stats) };
        let cols = (last.x - first.x + 1) as usize;
        // What draws each tile of the view: its own, a coarser one and how much coarser, or nothing, row by row.
        let mut drawn: Vec<Drawn> = Vec::with_capacity(keys.len());
        for key in &keys {
            if key.rect().intersect(bounds).is_empty() {
                drawn.push(None);
                continue;
            }
            let found = (0..=MOST_LEVEL.saturating_sub(level)).find_map(|coarser| {
                let at = TileKey { level: level + coarser, x: key.x >> coarser, y: key.y >> coarser };
                self.tiles.get(&at).map(|kept| (at, Arc::clone(&kept.shown), coarser, kept.stale))
            });
            match &found {
                Some((_, _, 0, false)) => stats.own += 1,
                Some(_) => stats.stood_in += 1,
                None => stats.blank += 1,
            }
            drawn.push(found.map(|(at, shown, by, _)| {
                // A tile finer than the level the view is made at is drawn while it lasts, and not marked as used:
                // marked, it would outlast the coarser tiles the view needs, which would be made and let go for good.
                if by >= coarser {
                    self.tick += 1;
                    self.used.insert(at, self.tick);
                }
                (shown, by)
            }));
        }
        stats.sharp = stats.stood_in == 0 && stats.blank == 0;
        stats.coarser = coarser;
        // The view's columns in runs that fall in one tile column, each run whether its columns step by one.
        let (columns, rows) = (view.columns(), view.rows());
        let mut runs: Vec<(usize, usize, usize, bool)> = Vec::new();
        for (x, &column) in columns.iter().enumerate() {
            let tile = (column.div_euclid(side) - first.x) as usize;
            match runs.last_mut() {
                Some(run) if run.2 == tile => {
                    run.3 &= column == columns[x - 1] + 1;
                    run.1 = x + 1;
                }
                _ => runs.push((x, x + 1, tile, true)),
            }
        }
        for (y, &row) in rows.iter().enumerate() {
            let line = &mut out[y * width..(y + 1) * width];
            let ty = (row.div_euclid(side) - first.y) as usize;
            let tiles = &drawn[ty * cols..(ty + 1) * cols];
            for &(start, end, tile, stepping) in &runs {
                let Some((shown, coarser)) = &tiles[tile] else { continue };
                let at = (((row >> coarser) & (side - 1)) * side) as usize;
                if *coarser == 0 && stepping {
                    let from = at + (columns[start] & (side - 1)) as usize;
                    line[start..end].copy_from_slice(&shown[from..from + end - start]);
                } else {
                    for x in start..end {
                        line[x] = shown[at + ((columns[x] >> coarser) & (side - 1)) as usize];
                    }
                }
            }
        }
        Ok(stats)
    }

    /// Every handle the session answers.
    #[must_use]
    pub const fn handles() -> &'static [Handle] {
        HANDLES
    }
}

/// What draws a tile of a frame: a kept tile's pixels and how many levels coarser it is than the view's, or nothing.
type Drawn = Option<(Arc<Vec<u32>>, u32)>;

/// `keys`, tiles of `level`, ordered nearest the view's centre first.
fn by_nearness(view: &View, level: u32, mut keys: Vec<TileKey>) -> Vec<TileKey> {
    let side = f64::from(VIEW_TILE) * f64::from(1u32 << level);
    let (cx, cy) = (
        f64::from(view.x) + f64::from(view.width) * f64::from(view.scale) / 2.0,
        f64::from(view.y) + f64::from(view.height) * f64::from(view.scale) / 2.0,
    );
    let far = |k: &TileKey| ((f64::from(k.x) + 0.5) * side - cx).powi(2) + ((f64::from(k.y) + 0.5) * side - cy).powi(2);
    keys.sort_by(|a, b| far(a).total_cmp(&far(b)));
    keys
}

/// A command's parameters: each the value given, or its default.
pub(crate) struct Params<'h> {
    handle: &'h Handle,
    values: Vec<Value>,
}

impl<'h> Params<'h> {
    /// `words`, each `name=value`, read against `handle`'s parameters.
    pub(crate) fn parse<'w>(handle: &'h Handle, words: impl Iterator<Item = &'w str>) -> Result<Self, String> {
        let id = handle.id;
        let mut values: Vec<Value> = handle.params.iter().map(|param| param.default_value()).collect();
        let mut given = vec![false; values.len()];
        for word in words {
            let Some((name, text)) = word.split_once('=') else {
                return Err(format!("{word:?} is not a parameter: write it as name=value."));
            };
            let Some(at) = handle.params.iter().position(|param| param.name == name) else {
                return Err(format!("{id} has no parameter {name:?}."));
            };
            if std::mem::replace(&mut given[at], true) {
                return Err(format!("{id}'s {name} is given twice: give it once."));
            }
            let param = &handle.params[at];
            let value = match param.kind {
                // A parameter stepped by whole numbers takes whole numbers alone: 100.7 is not a width.
                ParamKind::Scalar { step, .. } => text
                    .parse::<f64>()
                    .ok()
                    .filter(|v| step < 1.0 || step.fract() != 0.0 || (v / step).fract() == 0.0)
                    .map(Value::Scalar),
                ParamKind::Bool { .. } => text.parse::<bool>().ok().map(Value::Bool),
                ParamKind::Text { .. } | ParamKind::Curve { .. }
                    if text.len() > rocketfactory_core::handle::MOST_TEXT =>
                {
                    let most = rocketfactory_core::handle::MOST_TEXT;
                    let what = if matches!(param.kind, ParamKind::Curve { .. }) {
                        "a curve holds at most 16 points"
                    } else if name == "points" {
                        "draw it with fewer turns, or in parts, adding each with Shift"
                    } else {
                        "give a shorter one"
                    };
                    return Err(format!(
                        "{id}'s {name} is {} characters, more than the {most} a parameter holds: {what}.",
                        text.len()
                    ));
                }
                ParamKind::Text { .. } | ParamKind::Choice { .. } => Some(Value::Text(text.into())),
                ParamKind::Colour { .. } => picture::colour(text).map(Value::Colour),
                ParamKind::Curve { .. } => Some(Value::Curve(layers::parse_curve(id, name, text)?)),
                _ => None,
            };
            match value {
                Some(value) if param.accepts(&value) => values[at] = value,
                _ => return Err(format!("{text:?} is not a value {id}'s {name} takes.")),
            }
        }
        Ok(Self { handle, values })
    }

    fn at(&self, name: &str) -> &Value {
        let at = self.handle.params.iter().position(|param| param.name == name).expect("the handle's own parameter");
        &self.values[at]
    }

    pub(crate) fn scalar(&self, name: &str) -> f64 {
        self.at(name).as_scalar().expect("a scalar parameter holds a number")
    }

    pub(crate) fn flag(&self, name: &str) -> bool {
        matches!(self.at(name), Value::Bool(true))
    }

    pub(crate) fn text(&self, name: &str) -> &str {
        match self.at(name) {
            Value::Text(text) => text,
            _ => "",
        }
    }

    /// A curve parameter's points, as raster's curves hold them.
    pub(crate) fn curve(&self, name: &str) -> Vec<(f32, f32)> {
        layers::curve_points(self.at(name))
    }

    pub(crate) fn colour(&self, name: &str) -> rocketfactory_core::Rgba {
        self.at(name).as_colour().expect("a colour parameter holds a colour")
    }
}
