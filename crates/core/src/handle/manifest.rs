//! The registry written out: [`Manifest`], as TOML for a person and JSON for a program.
//!
//! Both carry the same data and parse to the same tree: a `manifest` version and a `handle` list, each handle with
//! its id, kind, title, summary, ports, parameters, rungs, cost, undo and cases. They are written by hand, since no
//! dependency is fetched; every string is escaped, and every number is finite because the registry checked it.

use super::{Handle, HandleRegistry, Param, ParamKind, Port};
use crate::hash::ContentHash;
use std::fmt::Write as _;

/// A registry, ready to be written out.
#[derive(Clone, Copy, Debug)]
pub struct Manifest<'a> {
    registry: &'a HandleRegistry,
}

impl<'a> Manifest<'a> {
    /// The version of the manifest's shape. A reader refuses a version it does not know.
    pub const VERSION: i64 = 1;

    pub(crate) const fn new(registry: &'a HandleRegistry) -> Self {
        Self { registry }
    }

    /// As TOML: `manifest = 1`, then a `[[handle]]` table for each handle, in the order of their ids.
    #[must_use]
    pub fn to_toml(&self) -> String {
        let mut out =
            String::from("# The handles rocketfactory's engines offer (docs/spec.md, How agents see the handles).\n");
        let _ = writeln!(out, "manifest = {}", Self::VERSION);
        for handle in self.registry.iter() {
            out.push_str("\n[[handle]]\n");
            for (key, value) in fields(handle) {
                let _ = write!(out, "{key} = ");
                toml_value(&value, &mut out);
                out.push('\n');
            }
        }
        out
    }

    /// As JSON: `{"manifest": 1, "handle": [...]}`, indented, with a newline at the end.
    #[must_use]
    pub fn to_json(&self) -> String {
        let handles = self.registry.iter().map(|handle| Node::Block(fields(handle))).collect();
        let top = Node::Block(vec![("manifest", Node::Int(Self::VERSION)), ("handle", Node::List(handles))]);
        let mut out = String::new();
        json_value(&top, 0, &mut out);
        out.push('\n');
        out
    }

    /// The content hash of the JSON form: whether two engines' builds offer the same handles.
    #[must_use]
    pub fn content_hash(&self) -> ContentHash {
        ContentHash::of(self.to_json().as_bytes())
    }
}

/// One value of the manifest's tree.
enum Node {
    Str(String),
    Int(i64),
    /// A finite number, already written.
    Num(String),
    Bool(bool),
    List(Vec<Node>),
    /// A table written on one line: a port, a parameter.
    Inline(Vec<(&'static str, Node)>),
    /// A table written over several lines: a handle, the manifest.
    Block(Vec<(&'static str, Node)>),
}

fn text(s: &str) -> Node {
    Node::Str(s.to_owned())
}

fn num(v: f64) -> Node {
    Node::Num(format!("{v:?}"))
}

fn words<'s>(list: impl IntoIterator<Item = &'s str>) -> Node {
    Node::List(list.into_iter().map(text).collect())
}

fn fields(handle: &Handle) -> Vec<(&'static str, Node)> {
    let mut out = vec![
        ("id", text(handle.id)),
        ("kind", text(handle.kind.name())),
        ("title", text(handle.title)),
        ("summary", text(handle.summary)),
        ("takes", Node::List(handle.takes.iter().map(port).collect())),
    ];
    if let Some(gives) = handle.gives {
        out.push(("gives", text(gives.0)));
    }
    out.extend([
        ("params", Node::List(handle.params.iter().map(param).collect())),
        ("rungs", words(handle.rungs.iter().map(|rung| rung.name()))),
        ("cost", text(handle.cost.name())),
        ("undo", text(handle.undo.name())),
        ("cases", words(handle.cases.iter().copied())),
    ]);
    out
}

fn port(port: &Port) -> Node {
    let mut out = vec![("name", text(port.name)), ("type", text(port.accepts.0))];
    if port.optional {
        out.push(("optional", Node::Bool(true)));
    }
    Node::Inline(out)
}

fn param(param: &Param) -> Node {
    let mut out = vec![("name", text(param.name)), ("label", text(param.label)), ("type", text(param.kind.name()))];
    match param.kind {
        ParamKind::Scalar { min, max, step, default } => {
            out.extend([("min", num(min)), ("max", num(max)), ("step", num(step)), ("default", num(default))]);
        }
        ParamKind::Bool { default } => out.push(("default", Node::Bool(default))),
        ParamKind::Text { default } => out.push(("default", text(default))),
        ParamKind::Choice { options, default } => {
            out.push(("of", words(options.iter().copied())));
            out.push(("default", text(options.get(default).copied().unwrap_or_default())));
        }
        ParamKind::Colour { default } => {
            let channels = default.to_array().map(|c| Node::Num(format!("{c:?}")));
            out.push(("default", Node::List(channels.into())));
        }
        ParamKind::Curve { default } => {
            let points = default.iter().map(|&(x, y)| Node::List(vec![num(x), num(y)])).collect();
            out.push(("default", Node::List(points)));
        }
        ParamKind::Time { default } => out.push(("default", text(&default.to_string()))),
    }
    Node::Inline(out)
}

/// A string, quoted, with `"`, `\` and every control character escaped: valid in JSON and in a TOML basic string.
fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn scalar(node: &Node, out: &mut String) -> bool {
    match node {
        Node::Str(s) => quote(s, out),
        Node::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Node::Num(n) => out.push_str(n),
        Node::Bool(b) => {
            let _ = write!(out, "{b}");
        }
        Node::List(_) | Node::Inline(_) | Node::Block(_) => return false,
    }
    true
}

/// A TOML value. A list of inline tables is written one to a line; everything else on one line.
fn toml_value(node: &Node, out: &mut String) {
    if scalar(node, out) {
        return;
    }
    match node {
        Node::List(items) if items.iter().any(|item| matches!(item, Node::Inline(_))) => {
            out.push_str("[\n");
            for item in items {
                out.push_str("  ");
                toml_value(item, out);
                out.push_str(",\n");
            }
            out.push(']');
        }
        Node::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                out.push_str(if i == 0 { "" } else { ", " });
                toml_value(item, out);
            }
            out.push(']');
        }
        Node::Inline(entries) | Node::Block(entries) => {
            out.push_str("{ ");
            for (i, (key, value)) in entries.iter().enumerate() {
                let _ = write!(out, "{}{key} = ", if i == 0 { "" } else { ", " });
                toml_value(value, out);
            }
            out.push_str(" }");
        }
        Node::Str(_) | Node::Int(_) | Node::Num(_) | Node::Bool(_) => {}
    }
}

/// A JSON value. Blocks, and lists holding tables, are indented over several lines; the rest is on one line.
fn json_value(node: &Node, indent: usize, out: &mut String) {
    if scalar(node, out) {
        return;
    }
    let pad = |out: &mut String, n: usize| out.extend(std::iter::repeat_n(' ', n));
    match node {
        Node::List(items) if items.iter().any(|item| matches!(item, Node::Inline(_) | Node::Block(_))) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                pad(out, indent + 2);
                json_value(item, indent + 2, out);
            }
            out.push('\n');
            pad(out, indent);
            out.push(']');
        }
        Node::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                out.push_str(if i == 0 { "" } else { ", " });
                json_value(item, indent, out);
            }
            out.push(']');
        }
        Node::Inline(entries) => {
            out.push('{');
            for (i, (key, value)) in entries.iter().enumerate() {
                out.push_str(if i == 0 { "" } else { ", " });
                quote(key, out);
                out.push_str(": ");
                json_value(value, indent, out);
            }
            out.push('}');
        }
        Node::Block(entries) => {
            out.push('{');
            for (i, (key, value)) in entries.iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                pad(out, indent + 2);
                quote(key, out);
                out.push_str(": ");
                json_value(value, indent + 2, out);
            }
            out.push('\n');
            pad(out, indent);
            out.push('}');
        }
        Node::Str(_) | Node::Int(_) | Node::Num(_) | Node::Bool(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::examples::*;
    use super::*;

    fn registry() -> HandleRegistry {
        let mut registry = HandleRegistry::new();
        registry.register_all(&[CURVES, BLUR, EXPORT]).expect("well formed");
        registry
    }

    #[test]
    fn an_empty_registry_is_a_manifest_with_no_handles() {
        let empty = HandleRegistry::new();
        assert!(empty.manifest().to_toml().ends_with("manifest = 1\n"));
        assert_eq!(empty.manifest().to_json(), "{\n  \"manifest\": 1,\n  \"handle\": []\n}\n");
    }

    /// The spec's example handle, as TOML, byte for byte.
    #[test]
    fn a_handle_is_written_as_the_spec_shows_it() {
        let mut registry = HandleRegistry::new();
        registry.register(CURVES).expect("well formed");
        let toml = registry.manifest().to_toml();
        let expected = r#"
[[handle]]
id = "raster.adjust.curves"
kind = "adjustment"
title = "Curves"
summary = "Remaps each channel's tones through a curve."
takes = [
  { name = "layer", type = "raster.layer" },
  { name = "selection", type = "raster.selection", optional = true },
]
gives = "raster.layer"
params = [
  { name = "points", label = "Points", type = "curve", default = [[0.0, 0.0], [1.0, 1.0]] },
  { name = "channel", label = "Channel", type = "choice", of = ["rgb", "r", "g", "b"], default = "rgb" },
]
rungs = ["webgpu", "webgl2", "cpu"]
cost = "per-pixel"
undo = "step"
cases = ["cases/curves-s.toml"]
"#;
        assert!(toml.ends_with(expected), "{toml}");
    }

    #[test]
    fn every_kind_of_parameter_is_written() {
        let json = registry().manifest().to_json();
        for line in [
            r#"{"name": "radius", "label": "Radius", "type": "scalar", "min": 0.0, "max": 250.0, "step": 0.1, "default": 2.0}"#,
            r#"{"name": "preserve_alpha", "label": "Preserve transparency", "type": "bool", "default": false}"#,
            r#"{"name": "name", "label": "File name", "type": "text", "default": "untitled"}"#,
            r#"{"name": "matte", "label": "Matte", "type": "colour", "default": [0.0, 0.0, 0.0, 1.0]}"#,
            r#"{"name": "start", "label": "Start", "type": "time", "default": "1001/24000"}"#,
            r#""takes": [],"#,
            r#""cases": []"#,
        ] {
            assert!(json.contains(line), "{line}\nnot in\n{json}");
        }
        assert!(!json.contains("\"gives\": null"), "a handle that gives nothing has no gives");
    }

    #[test]
    fn strings_are_escaped() {
        let mut out = String::new();
        quote("a\"b\\c\nd\te\u{1}f\u{7f}é", &mut out);
        assert_eq!(out, r#""a\"b\\c\nd\te\u0001f\u007fé""#);
        let toml = registry().manifest().to_toml();
        assert!(toml.contains(r#"title = "Export \"movie\"""#), "{toml}");
        assert!(toml.contains(r#"span to a file in C:\\Exports, quotes"#), "{toml}");
    }

    /// The same registry, however it was filled, is the same bytes and the same hash.
    #[test]
    fn a_manifest_is_the_same_bytes_whatever_the_order_of_registration() {
        let mut other = HandleRegistry::new();
        other.register_all(&[EXPORT, BLUR, CURVES]).expect("well formed");
        assert_eq!(other.manifest().to_json(), registry().manifest().to_json());
        assert_eq!(other.manifest().to_toml(), registry().manifest().to_toml());
        assert_eq!(other.manifest().content_hash(), registry().manifest().content_hash());
        assert_ne!(HandleRegistry::new().manifest().content_hash(), registry().manifest().content_hash());
    }

    /// Brackets and braces balance, outside strings: a cheap check that the writer closes all it opens.
    #[test]
    fn the_json_is_balanced() {
        let json = registry().manifest().to_json();
        let (mut depth, mut in_string, mut escaped) = (0i32, false, false);
        for c in json.chars() {
            match (in_string, escaped, c) {
                (true, true, _) => escaped = false,
                (true, false, '\\') => escaped = true,
                (true, false, '"') | (false, _, '"') => in_string = !in_string,
                (false, _, '[' | '{') => depth += 1,
                (false, _, ']' | '}') => depth -= 1,
                _ => {}
            }
            assert!(depth >= 0);
        }
        assert_eq!((depth, in_string), (0, false));
    }
}
