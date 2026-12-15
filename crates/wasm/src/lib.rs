//! rocketfactory in a browser's worker (host M1, card rocketfactory-44, decision 0024): a document's session
//! ([`rocketfactory_session`]) behind wasm-bindgen's exports. The worker (`web/worker.ts`) sends commands as
//! data, each a handle's id and its parameters, asks for tiles to be made between frames, and takes frames of a view
//! as pixels to hand to the page's surface. Nothing here reaches outside: no clock, no file, no network.
//!
//! Built for WebAssembly alone: on any other target the crate is empty.
#![cfg(target_arch = "wasm32")]

use rocketfactory_core::{HandleRegistry, Rect};
use rocketfactory_raster::view::View;
use rocketfactory_session::{FrameStats, Reply, Session, register};
use wasm_bindgen::prelude::wasm_bindgen;

/// The manifest of every handle the worker's engine offers, as JSON (`rocketfactory handles --json`'s form).
#[wasm_bindgen]
#[must_use]
pub fn manifest() -> String {
    let mut registry = HandleRegistry::new();
    match register(&mut registry) {
        Ok(()) => registry.manifest().to_json(),
        Err(error) => format!("{{\"error\":{}}}", quoted(&error.to_string())),
    }
}

/// A document's session in the worker.
#[wasm_bindgen]
#[derive(Debug, Default)]
pub struct Engine {
    session: Session,
    stats: FrameStats,
    said: String,
}

#[wasm_bindgen]
impl Engine {
    /// A session keeping at most `kept` tiles.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new(kept: u32) -> Self {
        Self { session: Session::new(kept as usize), stats: FrameStats::default(), said: String::new() }
    }

    /// Runs a command, a handle's id and its parameters as `name=value` words. JSON: whether it was done, the
    /// sentence it said, and the region that looks different (`[x0, y0, x1, y1]`).
    pub fn command(&mut self, line: &str) -> String {
        replied(self.session.command(line))
    }

    /// Begins a stroke of a brush (`paint.brush`, `paint.eraser` or `paint.smudge`) and its parameters as
    /// `name=value` words, on the active layer inside the selection. JSON as [`Self::command`]'s.
    pub fn stroke_begin(&mut self, line: &str) -> String {
        replied(self.session.stroke_begin(line))
    }

    /// Lays the pointer samples since the last call, six numbers each (x, y, pressure, tilt across, tilt down, time
    /// in milliseconds). JSON as [`Self::command`]'s, `changed` the region whose tiles are to be made again.
    pub fn stroke_to(&mut self, samples: &[f32]) -> String {
        replied(self.session.stroke_to(samples))
    }

    /// Ends the stroke, one undo step. JSON as [`Self::command`]'s.
    pub fn stroke_end(&mut self) -> String {
        replied(self.session.stroke_end())
    }

    /// The selection as the page draws it, as JSON (its grid, its edge as an SVG path, whether the edge was too dense to
    /// draw), or `null` where nothing is selected. Its cells are [`Self::selection_cells`].
    #[must_use]
    pub fn selection_picture(&self) -> String {
        self.session.selection_picture().map_or_else(|| "null".to_owned(), rocketfactory_session::Picture::json)
    }

    /// How much of each cell of the selection's grid is selected, 0 to 255, row by row; empty where nothing is.
    #[must_use]
    pub fn selection_cells(&self) -> Vec<u8> {
        self.session.selection_picture().map(|picture| picture.cells.clone()).unwrap_or_default()
    }

    /// The session as JSON: the document's size, its layers top first, and what undo and redo would do.
    #[must_use]
    pub fn state(&self) -> String {
        self.session.state_json()
    }

    /// Makes up to `most` tiles of what the view wants; the number made, 0 once it is sharp, or -1 where the view was
    /// refused (`said` says why).
    pub fn make(&mut self, x: f32, y: f32, scale: f32, width: u32, height: u32, most: u32) -> i32 {
        let view = View { x, y, scale, width, height };
        match self.session.make(&view, most as usize) {
            Ok(made) => made as i32,
            Err(refused) => {
                self.said = refused.to_string();
                -1
            }
        }
    }

    /// The view drawn from what is made: a word a pixel, its bytes 8-bit sRGB red, green, blue and straight alpha,
    /// row by row (a canvas's `ImageData` over the same bytes). Empty where the view was refused (`said` says why).
    /// `stats` says what it showed.
    pub fn frame(&mut self, x: f32, y: f32, scale: f32, width: u32, height: u32) -> Vec<u32> {
        let view = View { x, y, scale, width, height };
        let mut out = Vec::new();
        match self.session.frame(&view, &mut out) {
            Ok(stats) => self.stats = stats,
            Err(refused) => {
                self.said = refused.to_string();
                out.clear();
            }
        }
        out
    }

    /// What the last frame showed, as JSON.
    #[must_use]
    pub fn stats(&self) -> String {
        let s = self.stats;
        format!(
            "{{\"own\":{},\"stood_in\":{},\"blank\":{},\"sharp\":{},\"coarser\":{},\"kept\":{}}}",
            s.own,
            s.stood_in,
            s.blank,
            s.sharp,
            s.coarser,
            self.session.kept()
        )
    }

    /// Why the last view was refused.
    #[must_use]
    pub fn said(&self) -> String {
        self.said.clone()
    }
}

/// A reply as JSON: whether it was done, the sentence it said, the region that looks different (`[x0, y0, x1, y1]`)
/// and whether it was the selection that changed.
fn replied(reply: Result<Reply, String>) -> String {
    match reply {
        Ok(reply) => format!(
            "{{\"ok\":true,\"said\":{},\"changed\":{},\"selection\":{}}}",
            quoted(&reply.said),
            rect(reply.changed),
            reply.selection
        ),
        Err(refused) => format!("{{\"ok\":false,\"said\":{},\"changed\":null,\"selection\":false}}", quoted(&refused)),
    }
}

fn rect(r: Rect) -> String {
    format!("[{},{},{},{}]", r.x0, r.y0, r.x1, r.y1)
}

/// `text` as a JSON string.
fn quoted(text: &str) -> String {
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
}
