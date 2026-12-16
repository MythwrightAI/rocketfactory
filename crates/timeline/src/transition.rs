//! Transitions: spans at a cut, in which what leaves and what arrives are both on.

use std::collections::BTreeMap;
use std::sync::Arc;

use rocketfactory_core::time::Rate;

use crate::effect::check_names;
use crate::media::check_text;
use crate::{Clip, Clock, Edge, Item, Items, Kind, Setting, Timeline, TimelineError, limits};

/// A transition at a cut.
///
/// It starts so many ticks before the cut and ends so many after. The clip that leaves goes on past its end for what
/// is after, and the one that arrives begins ahead of its start for what is before, so each source must have that
/// much more. Where nothing is on one side, it is all on the other: a fade in from nothing, or out to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    /// The id of the handle that makes it, as `video.transition.dissolve`.
    pub handle: Arc<str>,
    /// Ticks before the cut.
    pub before: i64,
    /// Ticks after it.
    pub after: i64,
    /// The handle's parameters by name; one left out is as the handle has it.
    pub settings: BTreeMap<Arc<str>, Setting>,
}

impl Transition {
    /// The transition `handle` makes, `before` ticks before the cut and `after` after it, as the handle has it.
    #[must_use]
    pub fn new(handle: &str, before: i64, after: i64) -> Self {
        Self { handle: handle.into(), before, after, settings: BTreeMap::new() }
    }

    /// The same, each setting in its one spelling, made in place: nothing is copied.
    ///
    /// # Errors
    ///
    /// What is wrong with a setting.
    pub fn tidy(mut self) -> Result<Self, TimelineError> {
        for setting in self.settings.values_mut() {
            *setting = setting.checked()?;
        }
        Ok(self)
    }

    /// Whether each setting is in its one spelling already.
    pub(crate) fn spelled(&self) -> bool {
        self.settings.values().all(Setting::spelled)
    }

    /// How long it is, in ticks.
    #[must_use]
    pub const fn length(&self) -> i64 {
        self.before + self.after
    }
}

/// Where in a transition a layer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Within<'a> {
    /// The transition.
    pub transition: &'a Transition,
    /// Whether this is the clip that leaves; the one that arrives where not.
    pub leaves: bool,
    /// How far through it is, from 0 to 1, taken at the middle of the frame, or of the sample: a dissolve of one frame
    /// is half of each, and one run backwards is the same one.
    pub done: Rate,
}

impl<'a> Within<'a> {
    pub(crate) fn new(transition: &'a Transition, leaves: bool, ticks: i64, unit: i64) -> Self {
        Self { transition, leaves, done: Rate::new(2 * ticks + unit, 2 * transition.length()) }
    }
}

/// The transition at an edge of a clip that is kept with it.
pub(crate) fn kept(clip: &Clip, edge: Edge) -> Option<&Transition> {
    match edge {
        Edge::Start => clip.opens.as_ref(),
        Edge::End => clip.closes.as_ref(),
    }
}

/// The clip with no transition kept at `edge`.
pub(crate) fn without(clip: &Clip, edge: Edge) -> Clip {
    match edge {
        Edge::Start => Clip { opens: None, ..clip.clone() },
        Edge::End => Clip { closes: None, ..clip.clone() },
    }
}

impl Timeline {
    /// Holds the transition a clip keeps at `edge` to its cut: there is a cut for it there, both clips are long enough
    /// beside what else is at their other ends, and both sources have what it takes of them.
    pub(crate) fn check_transition(
        &self,
        (clock, kind): (Clock, Kind),
        items: &Items,
        index: usize,
        edge: Edge,
    ) -> Result<(), TimelineError> {
        let Some(clip) = items.item(index).and_then(Item::clip) else { return Ok(()) };
        let Some(transition) = kept(clip, edge) else { return Ok(()) };
        check_text(&transition.handle)?;
        check_names(transition.settings.keys(), transition.settings.len())?;
        transition.settings.values().try_for_each(|it| it.checked().map(|_| ()))?;
        let (before, after) = (transition.before, transition.after);
        let each = kind.step(clock);
        for ticks in [before, after] {
            if !(0..=limits::TICKS).contains(&ticks) {
                return Err(TimelineError::Length);
            }
            if ticks % each != 0 {
                return Err(TimelineError::NotWhole { ticks, each });
            }
        }
        if before + after == 0 {
            return Err(TimelineError::Length);
        }
        let beside = |index: Option<usize>| index.and_then(|it| items.item(it)).and_then(Item::clip);
        let (leaves, arrives) = match edge {
            Edge::Start => (beside(index.checked_sub(1)), Some(clip)),
            Edge::End => (Some(clip), beside(Some(index + 1))),
        };
        // What the clip beside keeps is held to its limits here too, since its own turn may not have come yet.
        let held =
            |ticks: i64| if (0..=limits::TICKS).contains(&ticks) { Ok(ticks) } else { Err(TimelineError::Length) };
        let opening = |clip: &Clip| held(clip.opens.as_ref().map_or(0, |it| it.after));
        let room = (
            match (leaves, arrives) {
                (Some(leaves), arrives) => {
                    let long = leaves.length - opening(leaves)?;
                    arrives.map_or(long, |it| long.min(self.source_beside((clock, kind), it, Edge::Start, before)))
                }
                (None, _) => 0,
            },
            match (leaves, arrives) {
                (leaves, Some(arrives)) => {
                    // What is at its other end: a transition into the next clip, or out to nothing.
                    let next = items.item(index + 1).and_then(Item::clip).map(|it| it.opens.as_ref());
                    let closing = held(next.unwrap_or(arrives.closes.as_ref()).map_or(0, |it| it.before))?;
                    let long = arrives.length - closing;
                    leaves.map_or(long, |it| long.min(self.source_beside((clock, kind), it, Edge::End, after)))
                }
                (_, None) => 0,
            },
        );
        // One kept at a clip's end is a fade out to nothing; into another clip, that one keeps it.
        if before > room.0 || after > room.1 || (edge == Edge::End && arrives.is_some()) {
            return Err(TimelineError::TransitionRoom { clip: clip.id, edge, asked: (before, after), room });
        }
        Ok(())
    }

    /// How much more of its source a clip could show past an edge, up to `most` ticks, in whole frames for pictures.
    fn source_beside(&self, (clock, kind): (Clock, Kind), clip: &Clip, edge: Edge, most: i64) -> i64 {
        let each = kind.step(clock);
        // Of the clip only where it runs to is asked again at each length, whatever else is on it.
        let has = |more: i64| {
            let head = if edge == Edge::Start { clip.head - more } else { clip.head };
            self.check_run(clock, kind, clip, (head, clip.length + more)).is_ok()
        };
        if has(most) {
            return most;
        }
        let (mut fits, mut past) = (0, most / each);
        while past - fits > 1 {
            let middle = fits + (past - fits) / 2;
            if has(middle * each) { fits = middle } else { past = middle }
        }
        fits * each
    }
}
