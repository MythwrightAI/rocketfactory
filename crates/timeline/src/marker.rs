//! Markers: what a person notes at a place, on a sequence or on a clip.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::media::check_text;
use crate::{MarkerId, TimelineError, limits};

/// A note at a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    /// What it is known by; 0 to be given one as it is put.
    pub id: MarkerId,
    /// Where: in ticks of the sequence, or of the clip's own time, where a trim does not move it against the picture.
    pub at: i64,
    /// How long what it marks is, in ticks; 0 for a moment.
    pub length: i64,
    /// Its words, short.
    pub name: Arc<str>,
    /// More words.
    pub note: Arc<str>,
    /// The name of its colour, in the words of whoever draws it.
    pub colour: Arc<str>,
}

impl Marker {
    /// A marker at `at`, called `name`.
    #[must_use]
    pub fn new(at: i64, name: &str) -> Self {
        Self { id: MarkerId(0), at, length: 0, name: name.into(), note: "".into(), colour: "".into() }
    }

    /// Holds one to its limits; on a sequence it is not before the start.
    pub(crate) fn check(&self, on_sequence: bool) -> Result<(), TimelineError> {
        for text in [&self.name, &self.note, &self.colour] {
            check_text(text)?;
        }
        let first = if on_sequence { 0 } else { -limits::TICKS };
        if !(first..=limits::TICKS).contains(&self.at) || !(0..=limits::TICKS).contains(&self.length) {
            return Err(TimelineError::Length);
        }
        Ok(())
    }
}

/// Holds the markers of one thing to what they must be: each within its limits, in the order of their places, each with
/// an id of its own, and no more than there may be.
pub(crate) fn check(markers: &[Marker], on_sequence: bool) -> Result<(), TimelineError> {
    if markers.len() > limits::MARKERS {
        return Err(TimelineError::TooMany { what: "markers on one thing", limit: limits::MARKERS as u64 });
    }
    markers.iter().try_for_each(|it| it.check(on_sequence))?;
    let ids: BTreeSet<MarkerId> = markers.iter().map(|it| it.id).collect();
    if ids.len() < markers.len() {
        return Err(TimelineError::MarkerTwice);
    }
    if markers.windows(2).any(|pair| (pair[0].at, pair[0].id) > (pair[1].at, pair[1].id)) {
        return Err(TimelineError::Disorder);
    }
    Ok(())
}

/// `markers` in the order of their places, checked and no more than there may be.
pub(crate) fn sorted(mut markers: Vec<Marker>, on_sequence: bool) -> Result<Arc<[Marker]>, TimelineError> {
    if markers.len() > limits::MARKERS {
        return Err(TimelineError::TooMany { what: "markers on one thing", limit: limits::MARKERS as u64 });
    }
    markers.iter().try_for_each(|it| it.check(on_sequence))?;
    markers.sort_by_key(|it| (it.at, it.id));
    Ok(markers.into())
}

/// `markers` with the start of each sent through `start`, and the end of one that has a length through `end`; `None`
/// where nothing moves, so nothing is written.
pub(crate) fn moved(
    markers: &Arc<[Marker]>,
    start: impl Fn(i64) -> i64,
    end: impl Fn(i64) -> i64,
) -> Option<Vec<Marker>> {
    let sent = |it: &Marker| {
        let at = start(it.at);
        let length = if it.length == 0 { 0 } else { end(it.at + it.length).saturating_sub(at).max(0) };
        Marker { at, length, ..it.clone() }
    };
    let moves = |it: &Marker| start(it.at) != it.at || (it.length > 0 && end(it.at + it.length) != it.at + it.length);
    markers.iter().any(moves).then(|| markers.iter().map(sent).collect())
}
