//! What a file comes to, and the line pinned for it in `outcomes.txt`.
//!
//! A line is tab-separated: the file's name, then `drawn`; or `refused` and what the reader said; or `differs`, its kind,
//! its figures and a sentence. The kinds: `sampling` (a right drawing the rule still fails, held to `rule::sampling`),
//! `blending` (only through `picture`, which lays in linear light), `reference` (resvg is not what SVG says),
//! `no-reference` (a file resvg's harness does not draw) and `known` (ours is wrong; the sentence names the card).

use rocketfactory_readers::ReadError;

use crate::OUTCOMES;
use crate::manifest::Entry;
use crate::pictures::{self, Picture};
use crate::rule;

/// What a file came to.
#[derive(Debug)]
pub(crate) enum Outcome {
    /// Drawn as its reference.
    Drawn,
    /// Refused, and what the reader said.
    Refused(String),
    /// Drawn and other than its reference, or with none: its figures, and whether it may be listed as `sampling`.
    Differs { figures: String, sampling: Result<(), String> },
}

impl Outcome {
    /// What the pinned line says of it, its kind and sentence aside.
    pub(crate) fn said(&self) -> String {
        match self {
            Self::Drawn => "drawn".into(),
            Self::Refused(why) => format!("refused\t{why}"),
            Self::Differs { figures, .. } => format!("differs\t{figures}"),
        }
    }
}

/// What `svg` comes to against `reference`, drawn 300 pixels wide or, for `own`, at its own size: refused as
/// [`svg::picture_of`](rocketfactory_readers::svg::picture_of) refuses it, or compared.
pub(crate) fn of(svg: &[u8], reference: Option<&Picture>, own: bool) -> Outcome {
    let read = match pictures::read(svg) {
        Ok(read) => read,
        Err(why) => return Outcome::Refused(refused(&why)),
    };
    let size = resvg_or(reference, read.drawing.size, own);
    let ours = match pictures::ours(&read, size.0, size.1, 0.0) {
        Ok(ours) => ours,
        Err(why) => return Outcome::Refused(refused(&why)),
    };
    let Some(reference) = reference else {
        let figures = format!("no reference, {} pixels covered", ours.covered());
        return Outcome::Differs { figures, sampling: Err("it has no reference".into()) };
    };
    let theirs = pictures::resvg_size(read.drawing.size, own);
    if theirs != size {
        let figures = format!("size {}x{} against {}x{}", theirs.0, theirs.1, size.0, size.1);
        return Outcome::Differs { figures, sampling: Err("its size is not its reference's".into()) };
    }
    let figures = rule::compare(&ours, reference);
    if figures.passes() {
        return Outcome::Drawn;
    }
    Outcome::Differs { figures: figures.to_string(), sampling: rule::sampling(&ours, reference) }
}

/// What a refusal is pinned as: what was left out, by its name, or the reader's sentence.
pub(crate) fn refused(why: &ReadError) -> String {
    match why {
        ReadError::LeftOut { what, .. } => format!("left out: {what}"),
        other => other.to_string(),
    }
}

/// The reference's size where there is one, else the size resvg would draw at.
fn resvg_or(reference: Option<&Picture>, size: (f64, f64), own: bool) -> (u32, u32) {
    reference.map_or_else(|| pictures::resvg_size(size, own), |r| (r.width as u32, r.height as u32))
}

/// What a file of the manifest comes to.
pub(crate) fn of_entry(entry: &Entry) -> Outcome {
    let reference = entry.reference.map(|(png, w, h)| pictures::reference(png, w, h));
    of(entry.svg, reference.as_ref(), entry.own_size())
}

/// A pinned line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pinned {
    pub(crate) name: &'static str,
    /// `drawn`, `refused` or `differs`, and its third field: what was said, or the kind.
    pub(crate) outcome: &'static str,
    pub(crate) third: Option<&'static str>,
    pub(crate) figures: Option<&'static str>,
}

impl Pinned {
    pub(crate) fn differs(&self) -> bool {
        self.outcome == "differs"
    }

    fn said(&self) -> String {
        match (self.outcome, self.third, self.figures) {
            ("drawn", None, None) => "drawn".into(),
            ("refused", Some(why), None) => format!("refused\t{why}"),
            ("differs", Some(_), Some(figures)) => format!("differs\t{figures}"),
            _ => unreachable!("read() keeps only lines of these shapes"),
        }
    }
}

const KINDS: [&str; 5] = ["sampling", "blending", "reference", "no-reference", "known"];

/// Every pinned line, in its order.
pub(crate) fn pinned() -> Vec<Pinned> {
    OUTCOMES
        .lines()
        .enumerate()
        .map(|(i, text)| {
            let f: Vec<&'static str> = text.split('\t').collect();
            let line = i + 1;
            match *f.as_slice() {
                [name, "drawn"] => Pinned { name, outcome: "drawn", third: None, figures: None },
                [name, "refused", why] => Pinned { name, outcome: "refused", third: Some(why), figures: None },
                [name, "differs", kind, figures, sentence] => {
                    assert!(
                        KINDS.contains(&kind),
                        "line {line} of outcomes.txt has the kind {kind:?}, not one of {KINDS:?}"
                    );
                    assert!(sentence.len() > 20, "line {line} of outcomes.txt gives no sentence for its difference");
                    Pinned { name, outcome: "differs", third: Some(kind), figures: Some(figures) }
                }
                _ => panic!("line {line} of outcomes.txt is not a line of drawn, refused or differs: {text:?}"),
            }
        })
        .collect()
}

/// Whether `outcome` is what `pin` says, and the line to write where it is not.
pub(crate) fn holds(pin: &Pinned, outcome: &Outcome, has_reference: bool, through_picture: bool) -> Result<(), String> {
    let said = outcome.said();
    if pin.said() != said {
        let kind = pin.third.filter(|_| pin.differs()).unwrap_or("<kind>");
        let line = match outcome {
            Outcome::Differs { figures, .. } => format!("{}\tdiffers\t{kind}\t{figures}\t<sentence>", pin.name),
            _ => format!("{}\t{said}", pin.name),
        };
        return Err(format!("{}: pinned `{}`, now `{said}`; the line to write: {line}", pin.name, pin.said()));
    }
    match (pin.third, outcome) {
        (Some("sampling"), Outcome::Differs { sampling: Err(why), .. }) if pin.differs() => {
            Err(format!("{} is listed as sampling, but {why}", pin.name))
        }
        (Some("blending"), _) if pin.differs() && !through_picture => {
            Err(format!("{} is listed as blending, which only a file drawn through picture may be", pin.name))
        }
        (Some("no-reference"), _) if pin.differs() && has_reference => {
            Err(format!("{} is listed as having no reference, but it has one", pin.name))
        }
        _ => Ok(()),
    }
}
