//! A file opened in the worker: its bytes read by the readers, which alone say what a file is, under the worker's own
//! limits, and the stack they make adopted by the session as the document, with the canvas the file's header gave.
//!
//! The worker holds its own limits (the open-and-export design, *Memory*): 768 MiB of decoded samples for each format,
//! not the 1 GiB a reader allows by default, and 1 GiB of tiles. Its memory is wasm32's 4 GiB at most, and the file, its
//! copy, the samples and the tiles may all be held at once while it reads.

use rocketfactory_readers::{ReadOptions, read_sized};
use rocketfactory_session::{Reply, Session};

/// A mebibyte.
pub const MIB: u64 = 1 << 20;

/// The most decoded samples a file may come to in the worker, for each format: an 8192 × 8192 16-bit RGBA PNG inflates
/// to 536,879,104 bytes (its samples and a filter byte a row), so half the readers' default would refuse it.
pub const DECODED: u64 = 768 * MIB;

/// The most bytes of tiles the stack a file makes may come to in the worker.
pub const STACK: u64 = 1 << 30;

/// The most bytes a file may be to be opened here: the page refuses a larger one before reading a byte of it. It is
/// 512 MiB of samples and the most our own writers add to them, so every file this editor exports of up to 8192 × 8192
/// opens again (the design's change 5).
pub const FILE_CAP: u64 = 520 * MIB;

/// What the worker reads with: the readers' defaults, but for the samples and the tiles, held to the worker's own.
#[must_use]
pub fn read_options() -> ReadOptions {
    let mut options = ReadOptions { stack_bytes: STACK, ..ReadOptions::default() };
    options.png.inflated = DECODED;
    options.tiff.decompressed = DECODED;
    options.psd.decompressed = DECODED;
    options
}

/// Whether an open is to stop the engine on purpose, for the page's check that a WebAssembly trap in a read is told
/// apart from a refusal and leaves the document before as it was (the design's change 9). Only an engine started with
/// faults on, asked by the `read` message, ever traps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trap {
    /// A read as every shipped page makes it.
    Never,
    /// A panic, which WebAssembly makes a trap, once the file's bytes are in the module's memory and before the reader
    /// has returned.
    InTheRead,
}

/// Reads `bytes`, a file named `name`, and makes what it holds the session's document, with its canvas. The reply is
/// the session's: "Opened <name>, <w> × <h>, <n> layers."
///
/// # Errors
///
/// The reader's sentence where it refuses the file (not a picture it reads, past a limit, something it does not read
/// yet), or the session's where it will not adopt what was read. The document open before is left as it was.
///
/// # Panics
///
/// Where `trap` is [`Trap::InTheRead`], on purpose.
pub fn open(session: &mut Session, bytes: &[u8], name: &str, trap: Trap) -> Result<Reply, String> {
    let options = read_options();
    // The bytes are in the module's memory here, and the reader has not returned.
    if trap == Trap::InTheRead {
        panic!("the engine was asked to stop inside a read, and did");
    }
    let opened = read_sized(bytes, &options).map_err(|refused| refused.to_string())?;
    session.adopt(opened.stack, opened.width, opened.height, name)
}
