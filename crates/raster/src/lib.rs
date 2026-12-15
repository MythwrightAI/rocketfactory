//! Raster: an image as tiles, a stack of layers, groups and adjustment layers, a selection, and undo.
//!
//! Raster 1 to 6, the first slices of raster M1 (docs/spec.md, Pieces and sizes; cards rocketfactory-33 to 37 and
//! 40), and selection M1 (card rocketfactory-42), and what their decisions 0006 to 0010, 0012 and 0013 say of their
//! shape:
//!
//! - **Tiles of 16-bit words.** A layer's [`Pixels`] are square tiles over an unbounded canvas, 256 pixels a side
//!   unless the stack asks for another [`TileSize`], each pixel four 16-bit words, straight alpha. What the words mean
//!   is the stack's [`Format`]: half floats in the document's linear working space (the default), or a 16-bit
//!   document's own integers, every word kept exactly in the file's encoding (not composited until the stack can name
//!   it). A tile nothing was written to does not exist, and a tile all of whose pixels are the same is kept as one
//!   pixel's words.
//! - **Copy on write.** Tiles, and each layer's map of tiles, are shared until written. Copying a [`Stack`] copies
//!   pointers; writing to a copy copies the map of the layer it writes once and then each tile it writes.
//! - **The stack is a plain value.** [`Stack`] holds its [`Entry`]s bottom first: pixel [`Layer`]s, each with its
//!   opacity, fill, blend mode, visibility, lock, clipping and [`Mask`], and [`Group`]s of entries, pass-through or
//!   isolated, nested. Inserting, moving, removing and every change to an entry is a method that returns the region
//!   that looks different or says in a sentence why it was refused ([`StackError`]), having changed nothing.
//! - **Every change an undoable step.** [`Document`] keeps the stack as it was before each change, which costs only
//!   what the change copied, and counts what it all holds ([`Memory`]); its steps are held to a count and to bytes.
//! - **Tiles out of memory.** A stack given a [`Spill`] keeps its pixel tiles within a budget of bytes, the tile read
//!   longest ago going to a [`Disk`] and read back when it is next read (card rocketfactory-39).
//! - **Blend modes.** A layer mixes with what is below it in one of 17 [`BlendMode`]s, W3C's sixteen and add, each a
//!   CPU oracle and a WGSL function ([`BlendMode::WGSL`]) that `rocketfactory-gpu` holds to it within
//!   [`F16_TOLERANCE`] (raster 2, decision 0007).
//! - **Adjustment layers.** An [`AdjustmentLayer`] applies an [`Adjustment`] (levels, curves, hue and saturation) to
//!   what is below it, masked and clipped as a layer is; its parameters are plain values, checked when given, and
//!   [`Adjustment::WGSL`] is the same arithmetic for the GPU (raster 4, decision 0009).
//! - **A CPU oracle.** [`composite`] runs the stack's [`Plan`] ([`plan`]): groups, masks, clipping and every mode as
//!   a few operations on buffers, which `rocketfactory-gpu` runs too and holds to this within [`F16_TOLERANCE`].
//! - **Views.** [`view`] cuts the composite into tiles at mip levels and holds the CPU oracle of drawing a view from
//!   them, which `rocketfactory-gpu`'s viewer is held to (raster 5, decision 0010).
//! - **A selection.** A [`Selection`] is one channel of mask tiles over the unbounded canvas, its background selecting
//!   nothing or everything: marquees and lassos ([`Shape`]) met with it as [`Combine`] says, the [`Wand`], feather,
//!   grow and shrink, invert, select all and none, and an [`Affine`] transform with resampling, each exact or held to
//!   a stated rule, and kept beside the stack in every undo step of a [`Document`] (decision 0012).
//! - **Tiles kept on a device.** A layer's and a mask's stored tiles are read as they are ([`Pixels::stored`],
//!   [`Mask::stored`]), each with a place that stays its pixels for as long as a [`Held`] of it is kept, so a device
//!   keeps a copy of each and sends it once (raster 6, decision 0013).
//! - **A session** ([`session`]) answers commands as data, each a handle of the manifest ([`session::register`]),
//!   and draws frames of a view from kept tiles for a host: the WebAssembly worker and the native host (host M1).
//! - **Bounded before allocating.** Every change, read ([`Stack::read`], [`Stack::read_mask`]) and composite is held
//!   to the stack's limits, pixels and bytes, and refused in a sentence past them.
//!
//! Pure Rust, no `unsafe`, and the same numbers natively and in WebAssembly: ./check builds and runs the tests for
//! both. Ideas are taken from Argo's `argo-raster` and its editor's history as contracts, each module saying which.

mod adjust;
mod blend;
mod composite;
mod error;
mod history;
mod layer;
mod mask;
mod pixels;
mod sample;
mod selection;
pub mod session;
mod spill;
mod stack;
mod stored;
mod tile;
pub mod view;

pub use adjust::{
    Adjustment, AdjustmentError, Curves, HueSaturation, LEAST_GAP, Levels, LevelsChannel, Prepared, Spline,
};
pub use blend::{BlendMode, F16_TOLERANCE};
pub use composite::{Op, Plan, composite, plan};
pub use error::StackError;
pub use history::{Document, Memory, Undone};
pub use layer::{AdjustmentLayer, Entry, Group, Layer, LayerId};
pub use mask::{Mask, MaskDepth};
pub use pixels::Pixels;
pub use sample::Format;
pub use selection::{
    Affine, Combine, EVERYWHERE, Feather, MOST_COORDINATE, MOST_FEATHER, MOST_GROW, MOST_POINTS, MOST_SHRINK, Sample,
    Selection, SelectionError, Shape, Source, Wand,
};
#[cfg(not(target_arch = "wasm32"))]
pub use spill::FileDisk;
pub use spill::{Disk, MemoryDisk, Spill, SpillCounts};
pub use stack::Stack;
pub use stored::{Held, Shared, Stored, StoredMask, Values};
pub use tile::TileSize;
