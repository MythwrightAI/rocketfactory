//! A document made elsewhere taken as the session's own, and a handle's line read by the session's rules for a handle it
//! does not answer (card rocketfactory-91, the open-and-export design). The session never reads a file: a host's reader
//! makes the stack, and the session adopts it with the canvas the file's header gave.

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::handle::Handle;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{Document, Stack};

use crate::{Params, Reply, Session};

/// The most characters of a document's name a reply shows.
pub const MOST_NAME: usize = 200;

/// `name` as a reply shows it: its control characters and its marks of writing direction dropped, cut to
/// [`MOST_NAME`] characters. A direction mark is no control character, yet an override can show a name reversed:
/// `gnp.exe` after one shows as `exe.png`. So the embeddings, overrides and isolates go, and the marks left to right,
/// right to left and the Arabic letter mark.
#[must_use]
pub fn shown_name(name: &str) -> String {
    name.chars().filter(|&c| !c.is_control() && !directs(c)).take(MOST_NAME).collect()
}

/// Whether `c` sets which way text runs: U+202A to U+202E, U+2066 to U+2069, U+200E, U+200F and U+061C.
const fn directs(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

impl Session {
    /// Takes `stack` as the document, a canvas `width` by `height`, named `name`: as opening one does, its history is
    /// empty and no tile is kept. What is shown and made is the canvas; a layer may hang over its edge, and is kept
    /// whole, but nothing past the edge is drawn.
    ///
    /// # Errors
    ///
    /// A sentence, the document open before left as it was: a stack not in linear sRGB, which a frame's colours
    /// assume; a canvas with no pixels, or one past what a tile's place can say.
    pub fn adopt(&mut self, stack: Stack, width: u32, height: u32, name: &str) -> Result<Reply, String> {
        let name = shown_name(name);
        if stack.working_space() != WorkingSpace::LinearSrgb {
            return Err(format!(
                "{name} could not be opened here: its colours are in a working space this editor does not show yet."
            ));
        }
        let most = i32::MAX as u32;
        if width == 0 || height == 0 || width > most || height > most {
            return Err(format!("{name} could not be opened here: its canvas is {width} × {height}."));
        }
        let layers = stack.entries().len();
        self.document = Some(Document::new(stack));
        self.size = (width, height);
        self.tiles.clear();
        self.used.clear();
        self.stroke = None;
        self.active = None;
        self.marked = None;
        self.drawn = None;
        Ok(Reply {
            said: format!("Opened {name}, {width} × {height}, {layers} layer{}.", if layers == 1 { "" } else { "s" }),
            changed: Rect::new(0, 0, width as i32, height as i32),
            selection: false,
        })
    }
}

/// A command's line read by the session's own rules against a handle the session does not answer: a host's own
/// handle (an export, which only the host can write out). Its parameters, their kinds, ranges and defaults, and every
/// refusal, are as for the session's handles, sentence for sentence.
pub struct Line<'h> {
    params: Params<'h>,
}

impl<'h> Line<'h> {
    /// `line`, its first word `handle`'s id and the rest `name=value` words, read against `handle`.
    ///
    /// # Errors
    ///
    /// The sentence the session gives a line it refuses: a parameter not the handle's, given twice, or a value it does
    /// not take; and a line that names another handle.
    pub fn parse(handle: &'h Handle, line: &str) -> Result<Self, String> {
        let mut words = line.split_whitespace();
        match words.next() {
            Some(id) if id == handle.id => Ok(Self { params: Params::parse(handle, words)? }),
            Some(id) => Err(format!("{id} is not {}: a line is read against the handle it names.", handle.id)),
            None => Err("A command names a handle, and this one is empty.".to_owned()),
        }
    }

    /// A number parameter's value, given or its default.
    ///
    /// # Panics
    ///
    /// For a name that is not one of the handle's number parameters.
    #[must_use]
    pub fn scalar(&self, name: &str) -> f64 {
        self.params.scalar(name)
    }

    /// A true-or-false parameter's value, given or its default.
    #[must_use]
    pub fn flag(&self, name: &str) -> bool {
        self.params.flag(name)
    }

    /// A text or choice parameter's value, given or its default.
    #[must_use]
    pub fn text(&self, name: &str) -> &str {
        self.params.text(name)
    }

    /// A colour parameter's value, given or its default.
    ///
    /// # Panics
    ///
    /// For a name that is not one of the handle's colour parameters.
    #[must_use]
    pub fn colour(&self, name: &str) -> Rgba {
        self.params.colour(name)
    }
}
