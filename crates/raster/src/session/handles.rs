//! The session's handles: each command a host may send, as the manifest lists it (docs/spec.md, How agents see the
//! handles).

use rocketfactory_core::handle::{Cost, Handle, Kind, Param, Rung, Undo};

pub(crate) const OPEN_TEST: &str = "raster.document.open-test-image";
pub(crate) const LAYER_ADD: &str = "raster.layer.add";
pub(crate) const UNDO: &str = "raster.history.undo";
pub(crate) const REDO: &str = "raster.history.redo";

/// Every handle a [`Session`](super::Session) answers, in the order of their ids.
pub const HANDLES: &[Handle] = &[
    Handle {
        id: OPEN_TEST,
        kind: Kind::Command,
        title: "Open a test picture",
        summary: "Opens a picture the engine makes itself, gradients and rings over noise, as a document of one layer: what a file would open as, until reading files is admitted.",
        takes: &[],
        gives: None,
        params: &[
            Param::scalar("width", "Width", 1.0, 16_384.0, 1.0, 8192.0),
            Param::scalar("height", "Height", 1.0, 16_384.0, 1.0, 8192.0),
            Param::scalar("seed", "Seed", 0.0, 4_294_967_295.0, 1.0, 7.0),
        ],
        rungs: &[Rung::Cpu],
        cost: Cost::PerPixel,
        undo: Undo::None,
        cases: &[],
    },
    Handle {
        id: REDO,
        kind: Kind::Command,
        title: "Redo",
        summary: "Makes again the last change undone.",
        takes: &[],
        gives: None,
        params: &[],
        rungs: &[Rung::Cpu],
        cost: Cost::Constant,
        undo: Undo::None,
        cases: &[],
    },
    Handle {
        id: UNDO,
        kind: Kind::Command,
        title: "Undo",
        summary: "Takes back the last change to the document.",
        takes: &[],
        gives: None,
        params: &[],
        rungs: &[Rung::Cpu],
        cost: Cost::Constant,
        undo: Undo::None,
        cases: &[],
    },
    Handle {
        id: LAYER_ADD,
        kind: Kind::Command,
        title: "New layer",
        summary: "Adds an empty layer at the top of the document.",
        takes: &[],
        gives: None,
        params: &[],
        rungs: &[Rung::Cpu],
        cost: Cost::Constant,
        undo: Undo::Step,
        cases: &[],
    },
];
