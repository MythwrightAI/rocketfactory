//! Handles: what each engine offers, as data an agent can read and put together.
//!
//! Ported in part from Argo's `argo-core` (`registry.rs`), Copyright (c) 2026 The Argo Contributors, MIT OR Apache-2.0.
//!
//! Every engine registers its tools, adjustments, filters, commands and nodes as [`Handle`]s in a
//! [`HandleRegistry`], and the registry is written out as a [`Manifest`] (`rocketfactory handles`, and the WebAssembly
//! module at load). moonglass registers each handle as a command and draws its parameters; Mythwright offers it as a
//! command, a tool and a route; an agent reads the manifest to compose an editor (docs/spec.md, How agents see the
//! handles). Argo's node registry, whose parameter descriptions this grows from, offered node types to its graph;
//! here a handle is offered to whoever composes, and the graph stays Argo's.
//!
//! A handle is checked when it is registered, not when it is used: its id, ports, parameters, defaults, rungs and
//! cases must make sense, or it is refused in a sentence. So whatever is in a manifest can be trusted to be well
//! formed by whoever reads it.

mod check;
mod manifest;
mod registry;

pub use check::{HandleError, Problem};
pub use manifest::Manifest;
pub use registry::HandleRegistry;

/// The most bytes a text parameter's value holds.
pub const MOST_TEXT: usize = check::TEXT_MAX;

use crate::colour::Rgba;
use crate::curve::Curve;
use crate::time::RationalTime;
use crate::value::{Value, ValueTypeId};

/// One thing an engine offers. Declared as a constant: every field is static data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    /// Stable and namespaced, never a label: `raster.adjust.curves`. Lowercase words of letters, digits and inner
    /// hyphens, joined by dots, at least two of them.
    pub id: &'static str,
    /// What kind of thing it is.
    pub kind: Kind,
    /// What a person reads in a palette: `Curves`.
    pub title: &'static str,
    /// One sentence on what it does, for the `?` sheet and for an agent.
    pub summary: &'static str,
    /// The values it takes, in order.
    pub takes: &'static [Port],
    /// The kind of value it gives, if it gives one.
    pub gives: Option<ValueTypeId>,
    /// What a person or an agent sets.
    pub params: &'static [Param],
    /// Where it runs. Every handle runs on the CPU, the oracle the others are held to; the rest are faster rungs.
    pub rungs: &'static [Rung],
    /// What its work grows with, for a scheduler and an agent to weigh.
    pub cost: Cost,
    /// Where its undo step falls.
    pub undo: Undo,
    /// Golden inputs and outputs, as paths relative to the engine's crate: the oracle's cases, so an agent can check
    /// what it put together. Only named here; nothing in core reads them.
    pub cases: &'static [&'static str],
}

/// What kind of thing a handle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// Used by pointing on the canvas: a brush, a marquee.
    Tool,
    /// A live change to a layer, kept as a layer of its own: levels, curves.
    Adjustment,
    /// A change made to pixels or samples once: a blur, a sharpen.
    Filter,
    /// Done once when asked: export, flatten.
    Command,
    /// A step in a graph of steps.
    Node,
}

/// Where a handle runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Rung {
    /// WebGPU compute, in a browser or natively.
    WebGpu,
    /// WebGL2 fragment passes.
    WebGl2,
    /// The CPU, the oracle every other rung is held to.
    Cpu,
}

/// What a handle's work grows with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cost {
    /// Nothing that grows: a setting, a query.
    Constant,
    /// Pixels in the region asked for.
    PerPixel,
    /// Audio samples in the interval asked for.
    PerSample,
    /// Frames in the interval asked for.
    PerFrame,
    /// Segments of the paths it is given.
    PerSegment,
    /// Glyphs of the text it is given.
    PerGlyph,
    /// Bytes of the file it reads or writes.
    PerByte,
}

/// Where a handle's undo step falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Undo {
    /// It changes nothing a person would undo: a query, an export.
    None,
    /// Each use is one step.
    Step,
    /// A whole gesture is one step: a stroke, a slider's drag.
    Gesture,
}

/// A value a handle takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port {
    /// Its name, a lowercase word: `layer`, `selection`.
    pub name: &'static str,
    /// The kind of value it accepts, namespaced: `raster.layer`.
    pub accepts: ValueTypeId,
    /// Whether it may be left unjoined.
    pub optional: bool,
}

impl Port {
    /// A port that must be joined.
    #[must_use]
    pub const fn required(name: &'static str, accepts: ValueTypeId) -> Self {
        Self { name, accepts, optional: false }
    }

    /// A port that may be left unjoined.
    #[must_use]
    pub const fn optional(name: &'static str, accepts: ValueTypeId) -> Self {
        Self { name, accepts, optional: true }
    }
}

/// A parameter a handle reads, described so an editor can draw it and an agent can set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    /// Its name, a lowercase word with inner underscores: `points`, `blur_radius`.
    pub name: &'static str,
    /// What a person reads beside its control.
    pub label: &'static str,
    /// The kind of value it takes, with its default and, for a number, its range.
    pub kind: ParamKind,
}

/// The kind of value a parameter takes, with its default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamKind {
    /// A number in `min..=max`, offered in steps of `step`.
    Scalar {
        /// The least it may be.
        min: f64,
        /// The most it may be.
        max: f64,
        /// The step an editor offers.
        step: f64,
        /// Its value when none is set.
        default: f64,
    },
    /// A truth.
    Bool {
        /// Its value when none is set.
        default: bool,
    },
    /// Text.
    Text {
        /// Its value when none is set.
        default: &'static str,
    },
    /// One of a fixed set of words.
    Choice {
        /// The words, in the order offered.
        options: &'static [&'static str],
        /// The index of its value when none is set.
        default: usize,
    },
    /// A linear, straight-alpha colour.
    Colour {
        /// Its value when none is set.
        default: Rgba,
    },
    /// A curve's points; see [`Curve`].
    Curve {
        /// Its points when none are set.
        default: &'static [(f64, f64)],
    },
    /// An instant or a duration.
    Time {
        /// Its value when none is set.
        default: RationalTime,
    },
}

impl ParamKind {
    /// Its stable name, as the manifest writes it: `scalar`, `bool`, `text`, `choice`, `colour`, `curve`, `time`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Scalar { .. } => "scalar",
            Self::Bool { .. } => "bool",
            Self::Text { .. } => "text",
            Self::Choice { .. } => "choice",
            Self::Colour { .. } => "colour",
            Self::Curve { .. } => "curve",
            Self::Time { .. } => "time",
        }
    }
}

impl Param {
    /// A number in `min..=max`, offered in steps of `step`.
    #[must_use]
    pub const fn scalar(name: &'static str, label: &'static str, min: f64, max: f64, step: f64, default: f64) -> Self {
        Self { name, label, kind: ParamKind::Scalar { min, max, step, default } }
    }

    /// A truth.
    #[must_use]
    pub const fn bool(name: &'static str, label: &'static str, default: bool) -> Self {
        Self { name, label, kind: ParamKind::Bool { default } }
    }

    /// Text.
    #[must_use]
    pub const fn text(name: &'static str, label: &'static str, default: &'static str) -> Self {
        Self { name, label, kind: ParamKind::Text { default } }
    }

    /// One of `options`, the one at `default` when none is set.
    #[must_use]
    pub const fn choice(
        name: &'static str,
        label: &'static str,
        options: &'static [&'static str],
        default: usize,
    ) -> Self {
        Self { name, label, kind: ParamKind::Choice { options, default } }
    }

    /// A colour.
    #[must_use]
    pub const fn colour(name: &'static str, label: &'static str, default: Rgba) -> Self {
        Self { name, label, kind: ParamKind::Colour { default } }
    }

    /// A curve, `default` when none is set.
    #[must_use]
    pub const fn curve(name: &'static str, label: &'static str, default: &'static [(f64, f64)]) -> Self {
        Self { name, label, kind: ParamKind::Curve { default } }
    }

    /// An instant or a duration.
    #[must_use]
    pub const fn time(name: &'static str, label: &'static str, default: RationalTime) -> Self {
        Self { name, label, kind: ParamKind::Time { default } }
    }

    /// The value this parameter has when none is set. For a registered handle it is always one
    /// [`Param::accepts`].
    #[must_use]
    pub fn default_value(&self) -> Value {
        match self.kind {
            ParamKind::Scalar { default, .. } => Value::Scalar(default),
            ParamKind::Bool { default } => Value::Bool(default),
            ParamKind::Text { default } => Value::Text(default.into()),
            ParamKind::Choice { options, default } => Value::Text(options.get(default).copied().unwrap_or("").into()),
            ParamKind::Colour { default } => Value::Colour(default),
            ParamKind::Curve { default } => {
                Curve::new(default).map_or_else(|_| Value::Curve(Curve::identity()), Value::Curve)
            }
            ParamKind::Time { default } => Value::Time(default),
        }
    }

    /// Whether `value` may be set on this parameter: of its kind, finite, and inside its range or among its words.
    #[must_use]
    pub fn accepts(&self, value: &Value) -> bool {
        match (self.kind, value) {
            (ParamKind::Scalar { min, max, .. }, Value::Scalar(v)) => v.is_finite() && (min..=max).contains(v),
            (ParamKind::Bool { .. }, Value::Bool(_)) => true,
            (ParamKind::Text { .. }, Value::Text(t)) => t.len() <= check::TEXT_MAX && !t.chars().any(char::is_control),
            (ParamKind::Choice { options, .. }, Value::Text(t)) => options.contains(&&**t),
            (ParamKind::Colour { .. }, Value::Colour(c)) => c.is_finite(),
            (ParamKind::Curve { .. }, Value::Curve(_)) | (ParamKind::Time { .. }, Value::Time(_)) => true,
            _ => false,
        }
    }
}

impl Rung {
    /// Its stable name: `webgpu`, `webgl2` or `cpu`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::WebGpu => "webgpu",
            Self::WebGl2 => "webgl2",
            Self::Cpu => "cpu",
        }
    }
}

impl Kind {
    /// Its stable name: `tool`, `adjustment`, `filter`, `command` or `node`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tool => "tool",
            Self::Adjustment => "adjustment",
            Self::Filter => "filter",
            Self::Command => "command",
            Self::Node => "node",
        }
    }
}

impl Cost {
    /// Its stable name: `constant`, `per-pixel`, `per-sample`, `per-frame`, `per-segment`, `per-glyph` or
    /// `per-byte`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Constant => "constant",
            Self::PerPixel => "per-pixel",
            Self::PerSample => "per-sample",
            Self::PerFrame => "per-frame",
            Self::PerSegment => "per-segment",
            Self::PerGlyph => "per-glyph",
            Self::PerByte => "per-byte",
        }
    }
}

impl Undo {
    /// Its stable name: `none`, `step` or `gesture`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Step => "step",
            Self::Gesture => "gesture",
        }
    }
}

#[cfg(test)]
pub(crate) mod examples {
    //! Handles as an engine would declare them, for the tests of this module and its manifest.

    use super::*;

    pub(crate) const LAYER: ValueTypeId = ValueTypeId("raster.layer");
    pub(crate) const SELECTION: ValueTypeId = ValueTypeId("raster.selection");

    pub(crate) const CURVES: Handle = Handle {
        id: "raster.adjust.curves",
        kind: Kind::Adjustment,
        title: "Curves",
        summary: "Remaps each channel's tones through a curve.",
        takes: &[Port::required("layer", LAYER), Port::optional("selection", SELECTION)],
        gives: Some(LAYER),
        params: &[
            Param::curve("points", "Points", Curve::IDENTITY),
            Param::choice("channel", "Channel", &["rgb", "r", "g", "b"], 0),
        ],
        rungs: &[Rung::WebGpu, Rung::WebGl2, Rung::Cpu],
        cost: Cost::PerPixel,
        undo: Undo::Step,
        cases: &["cases/curves-s.toml"],
    };

    pub(crate) const BLUR: Handle = Handle {
        id: "raster.filter.gaussian-blur",
        kind: Kind::Filter,
        title: "Gaussian blur",
        summary: "Softens a layer by a Gaussian of the given radius.",
        takes: &[Port::required("layer", LAYER)],
        gives: Some(LAYER),
        params: &[
            Param::scalar("radius", "Radius", 0.0, 250.0, 0.1, 2.0),
            Param::bool("preserve_alpha", "Preserve transparency", false),
        ],
        rungs: &[Rung::Cpu],
        cost: Cost::PerPixel,
        undo: Undo::Step,
        cases: &[],
    };

    pub(crate) const EXPORT: Handle = Handle {
        id: "media.export",
        kind: Kind::Command,
        title: "Export \"movie\"",
        summary: "Writes the timeline's span to a file in C:\\Exports, quotes and backslashes escaped.",
        takes: &[],
        gives: None,
        params: &[
            Param::text("name", "File name", "untitled"),
            Param::colour("matte", "Matte", Rgba::BLACK),
            Param::time("start", "Start", RationalTime::new(1001, 24000)),
        ],
        rungs: &[Rung::Cpu],
        cost: Cost::PerFrame,
        undo: Undo::None,
        cases: &[],
    };
}

#[cfg(test)]
mod tests {
    use super::examples::*;
    use super::*;

    #[test]
    fn every_parameter_has_a_default_it_accepts() {
        for handle in [CURVES, BLUR, EXPORT] {
            for param in handle.params {
                assert!(param.accepts(&param.default_value()), "{}.{}", handle.id, param.name);
            }
        }
        assert_eq!(CURVES.params[1].default_value().as_text(), Some("rgb"));
        assert_eq!(CURVES.params[0].default_value().as_curve(), Some(&Curve::identity()));
    }

    #[test]
    fn a_parameter_accepts_only_its_own_kind_in_range() {
        let radius = BLUR.params[0];
        assert!(radius.accepts(&Value::from(250.0)));
        assert!(!radius.accepts(&Value::from(250.1)), "past its range");
        assert!(!radius.accepts(&Value::from(f64::NAN)));
        assert!(!radius.accepts(&Value::from(true)), "not its kind");
        let channel = CURVES.params[1];
        assert!(channel.accepts(&Value::from("g")));
        assert!(!channel.accepts(&Value::from("alpha")), "not among its words");
        let name = EXPORT.params[0];
        assert!(!name.accepts(&Value::from("a\nb")), "no control characters");
        assert!(!name.accepts(&Value::from("x".repeat(check::TEXT_MAX + 1).as_str())));
        assert!(!EXPORT.params[1].accepts(&Value::from(Rgba::new(f32::INFINITY, 0.0, 0.0, 1.0))));
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(
            [Kind::Tool, Kind::Adjustment, Kind::Filter, Kind::Command, Kind::Node].map(Kind::name),
            ["tool", "adjustment", "filter", "command", "node"]
        );
        assert_eq!([Rung::WebGpu, Rung::WebGl2, Rung::Cpu].map(Rung::name), ["webgpu", "webgl2", "cpu"]);
        assert_eq!([Undo::None, Undo::Step, Undo::Gesture].map(Undo::name), ["none", "step", "gesture"]);
        assert_eq!(Cost::PerPixel.name(), "per-pixel");
        assert_eq!(ParamKind::Curve { default: Curve::IDENTITY }.name(), "curve");
    }
}
