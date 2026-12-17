//! The session's handles: each command a host may send, as the manifest lists it (docs/spec.md, How agents see the
//! handles).

use rocketfactory_core::handle::{Cost, Handle, Kind, Param, Rung, Undo};
use rocketfactory_core::{Curve, Rgba};

pub(crate) const OPEN_TEST: &str = "raster.document.open-test-image";
pub(crate) const LAYER_ADD: &str = "raster.layer.add";
pub(crate) const LAYER_CHOOSE: &str = "raster.layer.choose";
pub(crate) const LAYER_BLEND: &str = "raster.layer.blend";
pub(crate) const LAYER_OPACITY: &str = "raster.layer.opacity";
pub(crate) const LAYER_VISIBLE: &str = "raster.layer.visible";
pub(crate) const LAYER_REMOVE: &str = "raster.layer.remove";
pub(crate) const LAYER_MOVE: &str = "raster.layer.move";
pub(crate) const MASK: &str = "raster.layer.mask";
pub(crate) const MASK_REMOVE: &str = "raster.layer.mask-remove";
pub(crate) const LEVELS: &str = "raster.adjust.levels";
pub(crate) const CURVES: &str = "raster.adjust.curves";
pub(crate) const HUE_SATURATION: &str = "raster.adjust.hue-saturation";
pub(crate) const UNDO: &str = "raster.history.undo";
pub(crate) const REDO: &str = "raster.history.redo";
pub(crate) const BRUSH: &str = "paint.brush";
pub(crate) const ERASER: &str = "paint.eraser";
pub(crate) const SMUDGE: &str = "paint.smudge";
pub(crate) const MARQUEE: &str = "raster.select.marquee";
pub(crate) const LASSO: &str = "raster.select.lasso";
pub(crate) const WAND: &str = "raster.select.wand";
pub(crate) const FEATHER: &str = "raster.select.feather";
pub(crate) const INVERT: &str = "raster.select.invert";
pub(crate) const ALL: &str = "raster.select.all";
pub(crate) const NONE: &str = "raster.select.none";
pub(crate) const GROW: &str = "raster.select.grow";
pub(crate) const SHRINK: &str = "raster.select.shrink";
pub(crate) const TRANSFORM: &str = "raster.select.transform";

/// How a new selection meets the one standing: the marquee's, the lasso's and the wand's `combine`.
const COMBINE: Param = Param::choice("combine", "Combine", &["replace", "add", "subtract", "intersect"], 0);
/// A tool's size, pressure and tilt, the brushes' alike.
const RADIUS: Param = Param::scalar("radius", "Size (radius)", 0.5, 1000.0, 0.5, 12.0);
const HARDNESS: Param = Param::scalar("hardness", "Hardness", 0.0, 1.0, 0.01, 0.6);
const PRESSURE: Param = Param::bool("pressure", "Size follows pressure", true);
const TILT: Param = Param::scalar("tilt", "Tilt flattens", 0.0, 1.0, 0.01, 0.5);

/// The entry a layer's command changes, by its id: 0, the default, is the chosen one.
const LAYER: Param = Param::scalar("layer", "Layer (0: the chosen one)", 0.0, 4_294_967_295.0, 1.0, 0.0);
/// The adjustment layer an adjustment's command changes, by its id: 0, the default, adds a new one.
const ADJUSTED: Param = Param::scalar("layer", "Adjustment layer (0: a new one)", 0.0, 4_294_967_295.0, 1.0, 0.0);
/// Which channel levels and curves change: all three together, or one.
const CHANNEL: Param = Param::choice("channel", "Channel", &["rgb", "r", "g", "b"], 0);
/// The blend modes, as raster names them (`BlendMode::name`), in the order a picker shows them.
pub(crate) const BLENDS: &[&str] = &[
    "normal",
    "multiply",
    "screen",
    "overlay",
    "hard-light",
    "soft-light",
    "darken",
    "lighten",
    "colour-burn",
    "colour-dodge",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "colour",
    "luminosity",
    "add",
];

/// A change to the layers or an adjustment: one undo step, costing nothing until the picture is composited again.
const fn layered(
    id: &'static str,
    kind: Kind,
    title: &'static str,
    summary: &'static str,
    params: &'static [Param],
) -> Handle {
    Handle { cost: Cost::Constant, ..handle(id, kind, title, summary, params) }
}

/// A tool, a command or a filter of the session's: the fields every one of its handles shares.
const fn handle(
    id: &'static str,
    kind: Kind,
    title: &'static str,
    summary: &'static str,
    params: &'static [Param],
) -> Handle {
    Handle {
        id,
        kind,
        title,
        summary,
        takes: &[],
        gives: None,
        params,
        rungs: &[Rung::Cpu],
        cost: Cost::PerPixel,
        undo: Undo::Step,
        cases: &[],
    }
}

/// Every handle a [`Session`](super::Session) answers, in the order of their ids.
pub const HANDLES: &[Handle] = &[
    Handle {
        undo: Undo::Gesture,
        ..handle(
            BRUSH,
            Kind::Tool,
            "Brush",
            "Paints the brush's colour along a stroke of pointer samples, its size following pressure and its dab flattened by tilt, inside the selection; the stroke is one undo step.",
            &[
                RADIUS,
                HARDNESS,
                Param::scalar("opacity", "Opacity", 0.0, 1.0, 0.01, 1.0),
                Param::scalar("flow", "Flow", 0.01, 1.0, 0.01, 1.0),
                Param::colour("colour", "Colour", Rgba { r: 0.8, g: 0.15, b: 0.05, a: 1.0 }),
                PRESSURE,
                TILT,
            ],
        )
    },
    Handle {
        undo: Undo::Gesture,
        ..handle(
            ERASER,
            Kind::Tool,
            "Eraser",
            "Takes away the layer's pixels along a stroke of pointer samples, inside the selection; the stroke is one undo step.",
            &[RADIUS, HARDNESS, Param::scalar("opacity", "Opacity", 0.0, 1.0, 0.01, 1.0), PRESSURE, TILT],
        )
    },
    Handle {
        undo: Undo::Gesture,
        ..handle(
            SMUDGE,
            Kind::Tool,
            "Smudge",
            "Drags the layer's pixels along a stroke of pointer samples, inside the selection; the stroke is one undo step.",
            &[RADIUS, HARDNESS, Param::scalar("strength", "Strength", 0.0, 1.0, 0.01, 0.6), PRESSURE, TILT],
        )
    },
    handle(
        CURVES,
        Kind::Adjustment,
        "Curves",
        "Remaps each channel's tones through a curve of 2 to 16 points within 0 to 1, as an adjustment layer above the chosen layer (masked by the selection) or the one named.",
        &[ADJUSTED, Param::curve("points", "Points (x,y;x,y;…)", Curve::IDENTITY), CHANNEL],
    ),
    handle(
        HUE_SATURATION,
        Kind::Adjustment,
        "Hue/Saturation",
        "Turns the hue and moves the saturation and lightness, as an adjustment layer above the chosen layer (masked by the selection) or the one named.",
        &[
            ADJUSTED,
            Param::scalar("hue", "Hue (degrees)", -180.0, 180.0, 1.0, 0.0),
            Param::scalar("saturation", "Saturation", -1.0, 1.0, 0.01, 0.0),
            Param::scalar("lightness", "Lightness", -1.0, 1.0, 0.01, 0.0),
        ],
    ),
    handle(
        LEVELS,
        Kind::Adjustment,
        "Levels",
        "Sets the input black and white points, the midtones' gamma and the output range of a channel, as an adjustment layer above the chosen layer (masked by the selection) or the one named.",
        &[
            ADJUSTED,
            CHANNEL,
            Param::scalar("input_black", "Input black", 0.0, 1.0, 0.001, 0.0),
            Param::scalar("input_white", "Input white", 0.0, 1.0, 0.001, 1.0),
            Param::scalar("gamma", "Gamma", 0.1, 10.0, 0.01, 1.0),
            Param::scalar("output_black", "Output black", 0.0, 1.0, 0.001, 0.0),
            Param::scalar("output_white", "Output white", 0.0, 1.0, 0.001, 1.0),
        ],
    ),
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
    layered(
        LAYER_BLEND,
        Kind::Command,
        "Blend mode",
        "Sets how a layer mixes with what is below it: one of the 17 blend modes.",
        &[LAYER, Param::choice("mode", "Mode", BLENDS, 0)],
    ),
    Handle {
        cost: Cost::Constant,
        undo: Undo::None,
        ..handle(
            LAYER_CHOOSE,
            Kind::Command,
            "Choose the layer",
            "Chooses the layer strokes paint on and the layer commands change, by its id; it is no step of the history.",
            &[Param::scalar("layer", "Layer", 1.0, 4_294_967_295.0, 1.0, 1.0)],
        )
    },
    layered(
        MASK,
        Kind::Command,
        "Add a layer mask",
        "Gives a layer a mask that shows all of it, hides all of it, or shows what is selected, in place of any it had.",
        &[LAYER, Param::choice("from", "From", &["reveal", "hide", "selection"], 0)],
    ),
    layered(
        MASK_REMOVE,
        Kind::Command,
        "Delete the layer mask",
        "Takes a layer's mask away, showing all of it.",
        &[LAYER],
    ),
    layered(
        LAYER_MOVE,
        Kind::Command,
        "Move the layer",
        "Moves a layer up or down one place, or to the top or the bottom of the layers.",
        &[LAYER, Param::choice("to", "To", &["up", "down", "top", "bottom"], 0)],
    ),
    layered(
        LAYER_OPACITY,
        Kind::Command,
        "Layer opacity",
        "Sets how much of a layer shows over what is below it, 0 to 1.",
        &[LAYER, Param::scalar("opacity", "Opacity", 0.0, 1.0, 0.01, 1.0)],
    ),
    layered(LAYER_REMOVE, Kind::Command, "Delete the layer", "Takes a layer out of the document.", &[LAYER]),
    layered(
        LAYER_VISIBLE,
        Kind::Command,
        "Show or hide the layer",
        "Shows a layer, or hides it so that it changes nothing in the picture.",
        &[LAYER, Param::bool("visible", "Visible", true)],
    ),
    handle(ALL, Kind::Command, "Select all", "Selects every pixel of the document.", &[]),
    handle(
        FEATHER,
        Kind::Filter,
        "Feather the selection",
        "Softens the selection's edge by a Gaussian blur of the radius given.",
        &[Param::scalar("radius", "Radius", 0.0, 250.0, 0.5, 8.0)],
    ),
    handle(
        GROW,
        Kind::Filter,
        "Grow the selection",
        "Selects as far again as the radius past the selection's edge, round its corners.",
        &[Param::scalar("radius", "Radius", 0.0, 500.0, 0.5, 4.0)],
    ),
    handle(INVERT, Kind::Command, "Invert the selection", "Selects what was not selected, and the reverse.", &[]),
    handle(
        LASSO,
        Kind::Tool,
        "Lasso",
        "Selects what a closed path of points encloses, met with the selection as combine says.",
        &[Param::text("points", "Points (x,y;x,y;…)", ""), COMBINE],
    ),
    handle(
        MARQUEE,
        Kind::Tool,
        "Marquee",
        "Selects a rectangle or the ellipse inside it, met with the selection as combine says.",
        &[
            Param::scalar("x0", "Left", -16_777_216.0, 16_777_216.0, 1.0, 0.0),
            Param::scalar("y0", "Top", -16_777_216.0, 16_777_216.0, 1.0, 0.0),
            Param::scalar("x1", "Right", -16_777_216.0, 16_777_216.0, 1.0, 0.0),
            Param::scalar("y1", "Bottom", -16_777_216.0, 16_777_216.0, 1.0, 0.0),
            Param::choice("shape", "Shape", &["rectangle", "ellipse"], 0),
            COMBINE,
        ],
    ),
    handle(NONE, Kind::Command, "Select none", "Lets the selection go: nothing selected.", &[]),
    handle(
        SHRINK,
        Kind::Filter,
        "Shrink the selection",
        "Lets go of the selection as far as the radius in from its edge.",
        &[Param::scalar("radius", "Radius", 0.0, 500.0, 0.5, 4.0)],
    ),
    handle(
        TRANSFORM,
        Kind::Command,
        "Transform the selection",
        "Scales the selection about a point, turns it about the same point, then moves it, resampling its edge.",
        &[
            Param::scalar("sx", "Scale across", -64.0, 64.0, 0.001, 1.0),
            Param::scalar("sy", "Scale down", -64.0, 64.0, 0.001, 1.0),
            Param::scalar("angle", "Turn (degrees, clockwise)", -360.0, 360.0, 0.01, 0.0),
            Param::scalar("cx", "About x", -16_777_216.0, 16_777_216.0, 0.01, 0.0),
            Param::scalar("cy", "About y", -16_777_216.0, 16_777_216.0, 0.01, 0.0),
            Param::scalar("dx", "Move across", -16_777_216.0, 16_777_216.0, 0.01, 0.0),
            Param::scalar("dy", "Move down", -16_777_216.0, 16_777_216.0, 0.01, 0.0),
        ],
    ),
    handle(
        WAND,
        Kind::Tool,
        "Magic wand",
        "Selects the colours like the one at a point, within a tolerance, joined to it or anywhere, as what the layers composite to.",
        &[
            Param::scalar("x", "x", -16_777_216.0, 16_777_216.0, 0.01, 0.0),
            Param::scalar("y", "y", -16_777_216.0, 16_777_216.0, 0.01, 0.0),
            Param::scalar("tolerance", "Tolerance", 0.0, 1.0, 0.01, 0.12),
            Param::bool("contiguous", "Joined only", true),
            COMBINE,
        ],
    ),
];
