//! What makes a handle well formed, checked when it is registered.

use super::{Handle, ParamKind, Rung};
use crate::curve::Curve;
use crate::value::ValueTypeId;
use std::fmt;

/// The longest id or kind of value, in bytes.
pub(crate) const ID_MAX: usize = 96;
/// The longest word of an id, a kind of value, a port's or parameter's name, or a choice, in bytes.
pub(crate) const WORD_MAX: usize = 64;
/// The longest title or label, in characters.
pub(crate) const TITLE_MAX: usize = 64;
/// The longest summary, in characters.
pub(crate) const SUMMARY_MAX: usize = 400;
/// The longest text a text parameter holds, in bytes.
pub(crate) const TEXT_MAX: usize = 1024;
/// The longest case path, in bytes.
pub(crate) const CASE_MAX: usize = 256;
/// The most ports, parameters, words of a choice, or cases a handle has.
pub(crate) const LIST_MAX: usize = 64;

/// Why a handle was not registered, said in a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandleError {
    /// The id of the handle refused, as it was given.
    pub id: &'static str,
    /// What is wrong with it.
    pub problem: Problem,
}

impl fmt::Display for HandleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The handle {:?} was not registered: {}.", self.id, self.problem)
    }
}

impl std::error::Error for HandleError {}

/// What is wrong with a handle. Each names the part at fault, as the handle gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The id is not two or more words joined by dots, at most 96 bytes in all, each word of 1 to 64 bytes of `a` to
    /// `z`, `0` to `9` and hyphens, starting with a letter and not ending in a hyphen.
    Id,
    /// Another handle already has the id.
    Duplicate,
    /// The title is empty, too long, or more than one line.
    Title,
    /// The summary is empty, too long, or more than one line.
    Summary,
    /// More than 64 ports, parameters, words of a choice, or cases.
    TooMany(&'static str),
    /// A port's name is not a lowercase word.
    PortName(&'static str),
    /// Two ports share a name.
    DuplicatePort(&'static str),
    /// A kind of value (a port's, or what the handle gives) is not lowercase words joined by dots.
    ValueType(&'static str),
    /// A parameter's name is not a lowercase word.
    ParamName(&'static str),
    /// Two parameters share a name.
    DuplicateParam(&'static str),
    /// A parameter's label is empty, too long, or more than one line.
    Label(&'static str),
    /// A number parameter's range is not finite numbers from least to most, or its step is not above zero.
    Range(&'static str),
    /// A choice offers no words, a word twice, or a word that is not lowercase.
    Words(&'static str),
    /// A parameter's default is one it would not accept.
    Default(&'static str),
    /// No rung is the CPU.
    NoCpu,
    /// A rung is named twice.
    DuplicateRung,
    /// A case is not a relative path inside the engine's crate.
    Case(&'static str),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id => write!(
                f,
                "its id must be two or more words joined by dots, at most {ID_MAX} bytes in all, each word of 1 to \
                 {WORD_MAX} bytes of a to z, 0 to 9 and hyphens, starting with a letter and not ending in a hyphen"
            ),
            Self::Duplicate => f.write_str("a handle with this id is already registered"),
            Self::Title => write!(f, "its title must be one line of 1 to {TITLE_MAX} characters"),
            Self::Summary => write!(f, "its summary must be one line of 1 to {SUMMARY_MAX} characters"),
            Self::TooMany(what) => write!(f, "it has more than {LIST_MAX} {what}"),
            Self::PortName(name) => write!(f, "its port {name:?} is not named by a lowercase word"),
            Self::DuplicatePort(name) => write!(f, "it has two ports named {name:?}"),
            Self::ValueType(kind) => write!(f, "the kind of value {kind:?} is not lowercase words joined by dots"),
            Self::ParamName(name) => write!(f, "its parameter {name:?} is not named by a lowercase word"),
            Self::DuplicateParam(name) => write!(f, "it has two parameters named {name:?}"),
            Self::Label(name) => {
                write!(f, "its parameter {name:?} must have a label of one line of 1 to {TITLE_MAX} characters")
            }
            Self::Range(name) => write!(
                f,
                "its parameter {name:?} must have a range of finite numbers, least first, and a step above zero"
            ),
            Self::Words(name) => {
                write!(f, "its parameter {name:?} must offer 1 to {LIST_MAX} different lowercase words")
            }
            Self::Default(name) => write!(f, "its parameter {name:?} has a default it would not accept"),
            Self::NoCpu => f.write_str("it does not run on the CPU, the oracle every other rung is held to"),
            Self::DuplicateRung => f.write_str("it names a rung twice"),
            Self::Case(path) => write!(f, "its case {path:?} is not a relative path inside its crate"),
        }
    }
}

/// Every check a handle must pass, but whether its id is taken.
pub(crate) fn check(handle: &Handle) -> Result<(), Problem> {
    if !is_id(handle.id) {
        return Err(Problem::Id);
    }
    if !is_line(handle.title, TITLE_MAX) {
        return Err(Problem::Title);
    }
    if !is_line(handle.summary, SUMMARY_MAX) {
        return Err(Problem::Summary);
    }
    for (what, len) in
        [("ports", handle.takes.len()), ("parameters", handle.params.len()), ("cases", handle.cases.len())]
    {
        if len > LIST_MAX {
            return Err(Problem::TooMany(what));
        }
    }
    for (i, port) in handle.takes.iter().enumerate() {
        if !is_word(port.name, b'_') {
            return Err(Problem::PortName(port.name));
        }
        if handle.takes[..i].iter().any(|other| other.name == port.name) {
            return Err(Problem::DuplicatePort(port.name));
        }
        if !is_id(port.accepts.0) {
            return Err(Problem::ValueType(port.accepts.0));
        }
    }
    if let Some(ValueTypeId(gives)) = handle.gives
        && !is_id(gives)
    {
        return Err(Problem::ValueType(gives));
    }
    for (i, param) in handle.params.iter().enumerate() {
        if !is_word(param.name, b'_') {
            return Err(Problem::ParamName(param.name));
        }
        if handle.params[..i].iter().any(|other| other.name == param.name) {
            return Err(Problem::DuplicateParam(param.name));
        }
        if !is_line(param.label, TITLE_MAX) {
            return Err(Problem::Label(param.name));
        }
        check_kind(param.name, param.kind)?;
        if !param.accepts(&param.default_value()) {
            return Err(Problem::Default(param.name));
        }
    }
    if !handle.rungs.contains(&Rung::Cpu) {
        return Err(Problem::NoCpu);
    }
    if handle.rungs.iter().enumerate().any(|(i, rung)| handle.rungs[..i].contains(rung)) {
        return Err(Problem::DuplicateRung);
    }
    if let Some(case) = handle.cases.iter().find(|case| !is_case(case)) {
        return Err(Problem::Case(case));
    }
    Ok(())
}

fn check_kind(name: &'static str, kind: ParamKind) -> Result<(), Problem> {
    match kind {
        ParamKind::Scalar { min, max, step, .. } => {
            if !(min.is_finite() && max.is_finite() && step.is_finite() && min <= max && step > 0.0) {
                return Err(Problem::Range(name));
            }
        }
        ParamKind::Choice { options, default } => {
            let distinct = options.iter().enumerate().all(|(i, word)| !options[..i].contains(word));
            if options.is_empty() || options.len() > LIST_MAX || !distinct || !options.iter().all(|w| is_word(w, b'-'))
            {
                return Err(Problem::Words(name));
            }
            if default >= options.len() {
                return Err(Problem::Default(name));
            }
        }
        ParamKind::Curve { default } => {
            if Curve::check(default).is_err() {
                return Err(Problem::Default(name));
            }
        }
        ParamKind::Bool { .. } | ParamKind::Text { .. } | ParamKind::Colour { .. } | ParamKind::Time { .. } => {}
    }
    Ok(())
}

/// Two or more words joined by dots, at most [`ID_MAX`] bytes in all, each an [`is_word`] with inner hyphens:
/// `raster.adjust.curves`. [`Problem::Id`]'s refusal says this rule, and the spec's `id` line says it the same.
fn is_id(id: &str) -> bool {
    id.len() <= ID_MAX && id.split('.').count() >= 2 && id.split('.').all(|word| is_word(word, b'-'))
}

/// A lowercase letter, then lowercase letters, digits and `inner`, not ending in `inner`, at most [`WORD_MAX`] bytes.
fn is_word(word: &str, inner: u8) -> bool {
    let bytes = word.as_bytes();
    matches!(bytes.first(), Some(b'a'..=b'z'))
        && bytes.len() <= WORD_MAX
        && bytes.last() != Some(&inner)
        && bytes.iter().all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == inner)
}

/// One line of 1 to `max` characters, with no control character and no space at either end.
fn is_line(text: &str, max: usize) -> bool {
    !text.is_empty() && text.trim() == text && text.chars().count() <= max && !text.chars().any(char::is_control)
}

/// A relative path of plain names, `/` between them: no root, no `.` or `..`, nothing empty, nothing but letters,
/// digits, `.`, `-` and `_`.
fn is_case(path: &str) -> bool {
    path.len() <= CASE_MAX
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        })
}

#[cfg(test)]
mod tests {
    use super::super::examples::*;
    use super::super::{Param, Port};
    use super::*;

    fn problem(handle: Handle) -> Option<Problem> {
        check(&handle).err()
    }

    #[test]
    fn well_formed_handles_pass() {
        for handle in [CURVES, BLUR, EXPORT] {
            assert_eq!(check(&handle), Ok(()), "{}", handle.id);
        }
    }

    #[test]
    fn an_id_is_lowercase_words_joined_by_dots() {
        for good in ["raster.blur", "raster.adjust.curves", "vector.boolean.union-2", "a.b"] {
            assert!(is_id(good), "{good}");
        }
        for bad in [
            "",
            "blur",
            "Raster.blur",
            "raster..blur",
            ".raster.blur",
            "raster.blur.",
            "raster.-blur",
            "raster.blur-",
            "raster.2blur",
            "raster.gaussian blur",
            "raster.blur\n",
            "raster.flou-é",
        ] {
            assert_eq!(problem(Handle { id: bad, ..BLUR }), Some(Problem::Id), "{bad:?}");
        }
        assert_eq!(problem(Handle { id: "a.".repeat(60).leak(), ..BLUR }), Some(Problem::Id), "too long");
    }

    #[test]
    fn titles_summaries_and_labels_are_one_line() {
        assert_eq!(problem(Handle { title: "", ..BLUR }), Some(Problem::Title));
        assert_eq!(problem(Handle { title: " Blur", ..BLUR }), Some(Problem::Title));
        assert_eq!(problem(Handle { title: "Gaussian\nblur", ..BLUR }), Some(Problem::Title));
        assert_eq!(problem(Handle { title: "é".repeat(TITLE_MAX).leak(), ..BLUR }), None, "characters, not bytes");
        assert_eq!(problem(Handle { title: "x".repeat(TITLE_MAX + 1).leak(), ..BLUR }), Some(Problem::Title));
        assert_eq!(problem(Handle { summary: "", ..BLUR }), Some(Problem::Summary));
        let params = const { &[Param::bool("on", "", true)] };
        assert_eq!(problem(Handle { params, ..BLUR }), Some(Problem::Label("on")));
    }

    #[test]
    fn ports_are_named_once_and_typed() {
        let takes = const { &[Port::required("Layer", LAYER)] };
        assert_eq!(problem(Handle { takes, ..BLUR }), Some(Problem::PortName("Layer")));
        let takes = const { &[Port::required("layer", LAYER), Port::optional("layer", SELECTION)] };
        assert_eq!(problem(Handle { takes, ..BLUR }), Some(Problem::DuplicatePort("layer")));
        let takes = const { &[Port::required("layer", ValueTypeId("layer"))] };
        assert_eq!(problem(Handle { takes, ..BLUR }), Some(Problem::ValueType("layer")));
        assert_eq!(problem(Handle { gives: Some(ValueTypeId("Layer")), ..BLUR }), Some(Problem::ValueType("Layer")));
    }

    #[test]
    fn parameters_are_named_once_with_sound_ranges_and_defaults() {
        let check_params = |params: &'static [Param]| problem(Handle { params, ..BLUR });
        assert_eq!(check_params(const { &[Param::bool("on-off", "On", true)] }), Some(Problem::ParamName("on-off")));
        assert_eq!(
            check_params(const { &[Param::bool("on", "On", true), Param::bool("on", "Again", true)] }),
            Some(Problem::DuplicateParam("on"))
        );
        assert_eq!(check_params(const { &[Param::scalar("r", "R", 1.0, 0.0, 0.1, 0.5)] }), Some(Problem::Range("r")));
        assert_eq!(
            check_params(const { &[Param::scalar("r", "R", 0.0, f64::INFINITY, 0.1, 0.5)] }),
            Some(Problem::Range("r"))
        );
        assert_eq!(check_params(const { &[Param::scalar("r", "R", 0.0, 1.0, 0.0, 0.5)] }), Some(Problem::Range("r")));
        assert_eq!(check_params(const { &[Param::scalar("r", "R", 0.0, 1.0, 0.1, 1.5)] }), Some(Problem::Default("r")));
        assert_eq!(
            check_params(const { &[Param::scalar("r", "R", 0.0, 1.0, 0.1, f64::NAN)] }),
            Some(Problem::Default("r"))
        );
        assert_eq!(check_params(const { &[Param::choice("c", "C", &[], 0)] }), Some(Problem::Words("c")));
        assert_eq!(check_params(const { &[Param::choice("c", "C", &["a", "a"], 0)] }), Some(Problem::Words("c")));
        assert_eq!(check_params(const { &[Param::choice("c", "C", &["A"], 0)] }), Some(Problem::Words("c")));
        assert_eq!(check_params(const { &[Param::choice("c", "C", &["a", "b"], 2)] }), Some(Problem::Default("c")));
        assert_eq!(check_params(const { &[Param::curve("p", "P", &[(0.0, 0.0)])] }), Some(Problem::Default("p")));
        assert_eq!(check_params(const { &[Param::text("t", "T", "two\nlines")] }), Some(Problem::Default("t")));
    }

    #[test]
    fn every_handle_runs_on_the_cpu_and_names_each_rung_once() {
        assert_eq!(problem(Handle { rungs: &[Rung::WebGpu], ..BLUR }), Some(Problem::NoCpu));
        assert_eq!(problem(Handle { rungs: &[], ..BLUR }), Some(Problem::NoCpu));
        assert_eq!(problem(Handle { rungs: &[Rung::Cpu, Rung::Cpu], ..BLUR }), Some(Problem::DuplicateRung));
    }

    #[test]
    fn a_case_stays_inside_its_crate() {
        for good in ["cases/curves-s.toml", "a", "fixtures/g042/in_1.png"] {
            assert!(is_case(good), "{good}");
        }
        for bad in ["", "/etc/passwd", "../secret", "cases/../../x", "cases//x", "cases/./x", "cases\\x", "c:x", "a b"]
        {
            assert!(!is_case(bad), "{bad:?}");
        }
        assert_eq!(problem(Handle { cases: &["../x"], ..BLUR }), Some(Problem::Case("../x")));
    }

    #[test]
    fn a_refusal_is_a_sentence_naming_the_handle_and_the_part() {
        let error = HandleError { id: "raster.blur", problem: Problem::Default("radius") };
        assert_eq!(
            error.to_string(),
            "The handle \"raster.blur\" was not registered: its parameter \"radius\" has a default it would not accept."
        );
        let id = HandleError { id: "Raster.blur", problem: Problem::Id };
        assert_eq!(
            id.to_string(),
            "The handle \"Raster.blur\" was not registered: its id must be two or more words joined by dots, at most \
             96 bytes in all, each word of 1 to 64 bytes of a to z, 0 to 9 and hyphens, starting with a letter and not \
             ending in a hyphen."
        );
        let hostile = HandleError { id: "x\n\u{1b}[2J", problem: Problem::Id };
        assert!(!hostile.to_string().contains('\n'), "a hostile id is escaped, not printed raw");
    }
}
