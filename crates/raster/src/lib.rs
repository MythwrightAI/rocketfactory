//! Raster: an image as tiles, a stack of pixel layers, and undo.
//!
//! Raster 1 and 2, the first slices of raster M1 (docs/spec.md, Pieces and sizes; cards rocketfactory-33 and 34), and
//! what their decisions 0008 and 0009 say of their shape:
//!
//! - **Tiles of 16-bit words.** A layer's [`Pixels`] are square tiles over an unbounded canvas, 256 pixels a side
//!   unless the stack asks for another [`TileSize`], each pixel four 16-bit words, straight alpha. What the words mean
//!   is the stack's [`Format`]: half floats in the document's linear working space (the default), or a 16-bit
//!   document's own integers, every word kept exactly in the file's encoding (not composited until the stack can name
//!   it). A tile nothing was written to does not exist, and a tile all of whose pixels are the same is kept as one
//!   pixel's words.
//! - **Copy on write.** Tiles, and each layer's map of tiles, are shared until written. Copying a [`Stack`] copies
//!   pointers; writing to a copy copies the map of the layer it writes once and then each tile it writes.
//! - **The stack is a plain value.** [`Stack`] holds the layers, bottom first, each with its opacity, fill, blend
//!   mode, visibility and lock; inserting, moving, removing and every change to a layer is a method that returns the
//!   region that looks different or says in a sentence why it was refused ([`StackError`]), having changed nothing.
//! - **Every change an undoable step.** [`Document`] keeps the stack as it was before each change, which costs only
//!   what the change copied, and counts what it all holds ([`Memory`]).
//! - **Blend modes.** A layer mixes with what is below it in one of 17 [`BlendMode`]s, W3C's sixteen and add, each a
//!   CPU oracle and a WGSL function ([`BlendMode::WGSL`]) that `rocketfactory-gpu` holds to it within
//!   [`F16_TOLERANCE`] (raster 2, decision 0009).
//! - **A CPU oracle.** [`composite`] composites the visible layers, as the GPU's composite is to be held to.
//! - **Bounded before allocating.** Every change, read ([`Stack::read`]) and composite is held to the stack's
//!   limits, pixels and bytes, and refused in a sentence past them.
//!
//! Pure Rust, no `unsafe`, and the same numbers natively and in WebAssembly: ./check builds and runs the tests for
//! both. Ideas are taken from Argo's `argo-raster` and its editor's history as contracts, each module saying which.

mod blend;
mod composite;
mod error;
mod history;
mod pixels;
mod sample;
mod stack;
mod tile;

pub use blend::{BlendMode, F16_TOLERANCE};
pub use composite::composite;
pub use error::StackError;
pub use history::{Document, Memory, Undone};
pub use pixels::Pixels;
pub use sample::Format;
pub use stack::{Layer, LayerId, Stack};
pub use tile::TileSize;
