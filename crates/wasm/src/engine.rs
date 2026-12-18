//! The worker's engine: the session, the open and the export behind wasm-bindgen's exports. Built for WebAssembly
//! alone (`lib.rs`).

use rocketfactory_core::{HandleRegistry, Rect};
use rocketfactory_raster::view::View;
use rocketfactory_session::{FrameStats, Reply, Session, register};
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

use crate::exporting::{self, EXPORT, MOST_EXPORT, PART, Reopen};
use crate::opening::{self, Trap};

#[wasm_bindgen]
extern "C" {
    /// Where an export goes, an object of the worker's: each part of the file as it is made, and each row done.
    pub type Sink;

    /// Takes part `number` of the file. Throwing fails the export, and no file is made.
    #[wasm_bindgen(method, catch)]
    fn part(this: &Sink, number: u32, bytes: Vec<u8>) -> Result<(), JsValue>;

    /// Told each row done, of the rows in all.
    #[wasm_bindgen(method)]
    fn rows(this: &Sink, done: u32, all: u32);
}

/// The manifest of every handle the worker's engine offers, as JSON (`rocketfactory handles --json`'s form).
#[wasm_bindgen]
#[must_use]
pub fn manifest() -> String {
    let mut registry = HandleRegistry::new();
    match register(&mut registry).and_then(|()| registry.register(EXPORT)) {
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
    /// Whether a read may be asked to trap, for the page's check: an engine of a shipped page never is.
    faults: bool,
    /// The most an export may be, lowered for the page's check ([`Self::faults_most`]); [`MOST_EXPORT`] where `None`.
    most: Option<u64>,
}

#[wasm_bindgen]
impl Engine {
    /// A session keeping at most `kept` tiles.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new(kept: u32) -> Self {
        Self {
            session: Session::new(kept as usize),
            stats: FrameStats::default(),
            said: String::new(),
            faults: false,
            most: None,
        }
    }

    /// Lets [`Self::read`] be asked to trap: called only by a page started with its faults on.
    pub fn faults_on(&mut self) {
        self.faults = true;
    }

    /// Holds every export after this to `bytes`, as if that were the most an export may be, so the page's check can see
    /// a file passing it come to no file without writing 1 GiB. Heeded only once [`Self::faults_on`] was called.
    pub fn faults_most(&mut self, bytes: u32) {
        if self.faults {
            self.most = Some(u64::from(bytes));
        }
    }

    /// Reads a file's bytes, named `name`, under the worker's own limits, and makes it the document. `trap` asks the
    /// read to stop the engine on purpose, and is heeded only once [`Self::faults_on`] was called. JSON as
    /// [`Self::command`]'s: "Opened <name>, <w> × <h>, <n> layers.", or the reader's sentence.
    pub fn read(&mut self, bytes: &[u8], name: &str, trap: bool) -> String {
        let trap = if trap && self.faults { Trap::InTheRead } else { Trap::Never };
        replied(opening::open(&mut self.session, bytes, name, trap))
    }

    /// What `raster.document.export` with this line would write, before anything is: JSON with `ok`, `said` (the
    /// refusal, or how it is compressed and why), `raw` (a raw TIFF's bytes, or `null`), and `reopen` (`"opens"`,
    /// `"may not"` or `"will not"`) with `reopen_said`.
    #[must_use]
    pub fn export_plan(&self, line: &str) -> String {
        match exporting::plan(&self.session, line) {
            Ok(plan) => {
                let (reopen, reopen_said) = match &plan.reopen {
                    Reopen::Opens => ("opens", String::new()),
                    Reopen::MayNot(said) => ("may not", said.clone()),
                    Reopen::WillNot(said) => ("will not", said.clone()),
                };
                format!(
                    "{{\"ok\":true,\"said\":{},\"raw\":{},\"reopen\":\"{reopen}\",\"reopen_said\":{}}}",
                    quoted(&plan.compression),
                    plan.raw.map_or_else(|| "null".to_owned(), |raw| raw.to_string()),
                    quoted(&reopen_said)
                )
            }
            Err(refused) => format!("{{\"ok\":false,\"said\":{}}}", quoted(&refused)),
        }
    }

    /// Writes the document as `raster.document.export` with this line asks, each part of 16 MiB handed to `sink` as
    /// it is made, part 0 last, and each row done told to it. JSON: `ok`, `said` (the reply, or why no file was made),
    /// and for a file made its `bytes`, `clipped` pixels and `parts`. Where `ok` is false, the parts handed on are no
    /// file.
    pub fn export(&mut self, line: &str, sink: &Sink) -> String {
        let plan = match exporting::plan(&self.session, line) {
            Ok(plan) => plan,
            Err(refused) => return format!("{{\"ok\":false,\"said\":{}}}", quoted(&refused)),
        };
        let hand = |number: u32, bytes: Vec<u8>| {
            sink.part(number, bytes).map_err(|thrown| {
                let said = thrown.as_string().unwrap_or_else(|| "the page could not take it".to_owned());
                std::io::Error::other(said)
            })
        };
        let most = self.most.unwrap_or(MOST_EXPORT);
        match exporting::export(&self.session, &plan, PART, most, hand, &mut |done, all| sink.rows(done, all)) {
            Ok(made) => format!(
                "{{\"ok\":true,\"said\":{},\"bytes\":{},\"clipped\":{},\"parts\":{}}}",
                quoted(&made.said),
                made.written.bytes,
                made.written.clipped,
                made.parts
            ),
            Err(failed) => format!("{{\"ok\":false,\"said\":{}}}", quoted(&failed)),
        }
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

/// A dedicated audio worker owns one player.
#[wasm_bindgen]
#[derive(Default)]
pub struct AudioPlayer(rocketfactory_player::Player);

#[wasm_bindgen]
impl AudioPlayer {
    /// Start without an active revision.
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    /// One audio frame, without the pipe length.
    pub fn answer(&mut self, frame: &[u8]) -> Vec<u8> {
        self.0.answer(frame)
    }

    /// Supply the staged sequence from a document inside this disposable worker.
    pub fn document(&mut self, id: u64, bytes: &[u8]) -> Result<(), String> {
        use rocketfactory_readers::timeline::{TimelineLimits, read_within};
        let limits = TimelineLimits { bytes: 1 << 24, kept: 1 << 27 };
        match read_within(bytes, &limits) {
            Ok(t) => self.0.document(id, t),
            Err(e) => {
                self.0.interrupt();
                Err(format!("Sequence: {e}"))
            }
        }
    }
}
