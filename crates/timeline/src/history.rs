//! Undo: the timeline as it was before each step, which shares all that the step did not touch.

use std::collections::VecDeque;

use crate::{Edit, Refused, Said, Timeline};

/// A step that can be undone or redone: what it was called, and the timeline on its other side.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// What it was called as it was made.
    pub label: String,
    timeline: Timeline,
}

/// A timeline with what it was.
#[derive(Clone, Debug)]
pub struct History {
    now: Timeline,
    past: VecDeque<Step>,
    future: Vec<Step>,
    limit: usize,
}

impl History {
    /// How many steps are kept unless it is told another number. A step of one cut keeps the run it cut and a list of
    /// the track's runs, some kilobytes.
    pub const STEPS: usize = 1_000;

    /// `timeline`, with nothing to undo.
    #[must_use]
    pub fn new(timeline: Timeline) -> Self {
        Self { now: timeline, past: VecDeque::new(), future: Vec::new(), limit: Self::STEPS }
    }

    /// The same, keeping at most `limit` steps, the oldest let go first.
    #[must_use]
    pub fn with_steps(mut self, limit: usize) -> Self {
        self.limit = limit;
        self.trim();
        self
    }

    /// The timeline as it stands.
    #[must_use]
    pub const fn now(&self) -> &Timeline {
        &self.now
    }

    /// Makes `edits` as one step called `label`, and lets go what could be redone.
    ///
    /// # Errors
    ///
    /// What [`Timeline::edited`] refuses; then nothing is changed and there is no step.
    pub fn edit(&mut self, label: &str, edits: &[Edit]) -> Result<Said, Refused> {
        let (timeline, said) = self.now.edited(edits)?;
        self.put(label, timeline);
        Ok(said)
    }

    /// Puts another timeline in this one's place as a step called `label`.
    pub fn put(&mut self, label: &str, timeline: Timeline) {
        let before = std::mem::replace(&mut self.now, timeline);
        self.past.push_back(Step { label: label.to_owned(), timeline: before });
        self.future.clear();
        self.trim();
    }

    /// Puts the timeline back as it was before the last step, and gives what the step was called.
    pub fn undo(&mut self) -> Option<&str> {
        let step = self.past.pop_back()?;
        let after = std::mem::replace(&mut self.now, step.timeline);
        self.future.push(Step { label: step.label, timeline: after });
        self.future.last().map(|step| step.label.as_str())
    }

    /// Makes the last step undone again, and gives what it was called.
    pub fn redo(&mut self) -> Option<&str> {
        let step = self.future.pop()?;
        let before = std::mem::replace(&mut self.now, step.timeline);
        self.past.push_back(Step { label: step.label, timeline: before });
        self.past.back().map(|step| step.label.as_str())
    }

    /// The steps that can be undone, the last first, and those that can be redone, the next first.
    pub fn steps(&self) -> (impl Iterator<Item = &Step>, impl Iterator<Item = &Step>) {
        (self.past.iter().rev(), self.future.iter().rev())
    }

    fn trim(&mut self) {
        while self.past.len() > self.limit {
            self.past.pop_front();
        }
    }
}
