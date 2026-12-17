//! The worker's open and export, natively and as WebAssembly under node, the library built without its exports (card rocketfactory-91, the open-and-export
//! design): `opened` holds a file read under the worker's own limits and adopted, and a refusal leaving the document
//! before; `exported` holds the export's line, its compression and its word on opening again before a byte is written,
//! the file joined from its parts byte for byte, and a writer that fails partway never handing on a whole file.

mod exported;
mod opened;

use rocketfactory_colour::WorkingSpace;
use rocketfactory_core::{Rect, Rgba};
use rocketfactory_raster::{Format, Stack, TileSize};
use rocketfactory_session::{Session, test_picture};

/// A session whose document is `stack` on a canvas of `width` × `height`.
fn adopted(stack: Stack, width: u32, height: u32) -> Session {
    let mut session = Session::default();
    session.adopt(stack, width, height, "picture.psd").expect("adopted");
    session
}

/// A stack of one layer, the session's test picture over `rect`.
fn picture(rect: Rect) -> Stack {
    let mut stack = Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb);
    let id = stack.insert(0, "Layer 1").expect("inserted");
    stack.write(id, rect, &test_picture(rect, rect.width(), rect.height(), 7)).expect("written");
    stack
}

/// A stack with no layer yet.
fn empty_stack() -> Stack {
    Stack::new(Format::F16, TileSize::DEFAULT, WorkingSpace::LinearSrgb)
}

/// A stack of one empty layer, for a canvas whose pixels are never read.
fn empty() -> Stack {
    let mut stack = empty_stack();
    stack.insert(0, "Layer 1").expect("inserted");
    stack
}

/// A straight-alpha pixel.
fn rgba(r: f32, g: f32, b: f32, a: f32) -> Rgba {
    Rgba { r, g, b, a }
}
