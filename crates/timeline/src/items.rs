//! A track's items: clips and gaps in order, each with a length and no place.
//!
//! They are kept in runs of at most [`RUN`], each behind one pointer with its length summed, so a list is copied by
//! copying its runs' pointers, and what is at a tick is found by a search of the sums and a walk along one run.

use std::sync::Arc;

use crate::{Clip, SequenceId, Source, TimelineError, limits};

/// The most items in one run.
const RUN: usize = 128;

/// One item of a track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A clip.
    Clip(Arc<Clip>),
    /// Nothing, for so many ticks.
    Gap(i64),
}

impl Item {
    /// How long it is, in ticks.
    #[must_use]
    pub fn length(&self) -> i64 {
        match self {
            Self::Clip(clip) => clip.length,
            Self::Gap(ticks) => *ticks,
        }
    }

    /// The clip, where it is one.
    #[must_use]
    pub fn clip(&self) -> Option<&Arc<Clip>> {
        if let Self::Clip(clip) = self { Some(clip) } else { None }
    }
}

impl From<Clip> for Item {
    fn from(clip: Clip) -> Self {
        Self::Clip(Arc::new(clip))
    }
}

#[derive(Clone, Debug)]
struct Run {
    /// The ticks, and the items, before it.
    start: i64,
    before: usize,
    items: Arc<[Item]>,
    /// The sequences its clips show, each once.
    nests: Arc<[SequenceId]>,
}

/// The items of a track, in order from its start.
///
/// There is one way to write a list: no gap follows a gap, none is last, and nothing has no length. So two lists that
/// show the same clips at the same ticks are equal.
#[derive(Clone, Debug)]
pub struct Items {
    runs: Arc<[Run]>,
    length: i64,
    count: usize,
}

impl Default for Items {
    fn default() -> Self {
        Self { runs: Arc::new([]), length: 0, count: 0 }
    }
}

impl PartialEq for Items {
    /// By the items, however they are cut into runs; at once where the runs are shared.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.runs, &other.runs)
            || (self.length == other.length && self.count == other.count && self.iter().eq(other.iter()))
    }
}

impl Eq for Items {}

impl Items {
    /// `items` in order, gaps beside each other made one, and one at the end left out.
    ///
    /// # Errors
    ///
    /// [`TimelineError::Length`] for an item of no length or a list past [`limits::TICKS`], and
    /// [`TimelineError::TooMany`] for more than [`limits::ITEMS`].
    pub fn new(items: impl IntoIterator<Item = Item>) -> Result<Self, TimelineError> {
        let mut tidy: Vec<Item> = Vec::new();
        let mut length = 0i64;
        for item in items {
            let ticks = item.length();
            if !(1..=limits::TICKS).contains(&ticks) || length + ticks > limits::TICKS {
                return Err(TimelineError::Length);
            }
            length += ticks;
            if let (Some(Item::Gap(before)), Item::Gap(more)) = (tidy.last_mut(), &item) {
                *before += more;
                continue;
            }
            if tidy.len() == limits::ITEMS {
                return Err(TimelineError::TooMany { what: "clips and gaps on a track", limit: limits::ITEMS as u64 });
            }
            tidy.push(item);
        }
        if let Some(&Item::Gap(last)) = tidy.last() {
            tidy.pop();
            length -= last;
        }
        let (mut start, mut before) = (0, 0);
        let runs = tidy
            .chunks(RUN)
            .map(|items| {
                let mut nests: Vec<SequenceId> = items.iter().filter_map(nested).collect();
                nests.sort_unstable();
                nests.dedup();
                let run = Run { start, before, items: items.into(), nests: nests.into() };
                start += items.iter().map(Item::length).sum::<i64>();
                before += items.len();
                run
            })
            .collect();
        Ok(Self { runs, length, count: tidy.len() })
    }

    /// How many there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Where the last ends, in ticks.
    #[must_use]
    pub fn length(&self) -> i64 {
        self.length
    }

    /// Each with the tick it starts at, in order.
    pub fn iter(&self) -> impl Iterator<Item = (i64, &Item)> {
        let mut start = 0;
        self.runs.iter().flat_map(|run| run.items.iter()).map(move |item| {
            let at = start;
            start += item.length();
            (at, item)
        })
    }

    /// What is at `ticks`, its place in the list and the tick it starts at, or `None` before the first and from the end
    /// on.
    #[must_use]
    pub fn at(&self, ticks: i64) -> Option<(usize, i64, &Item)> {
        if ticks < 0 || ticks >= self.length {
            return None;
        }
        let run = &self.runs[self.runs.partition_point(|run| run.start <= ticks) - 1];
        let mut start = run.start;
        for (i, item) in run.items.iter().enumerate() {
            if ticks < start + item.length() {
                return Some((run.before + i, start, item));
            }
            start += item.length();
        }
        None
    }

    /// The sequences its clips show, some perhaps more than once.
    pub(crate) fn nests(&self) -> impl Iterator<Item = SequenceId> + '_ {
        self.runs.iter().flat_map(|run| run.nests.iter().copied())
    }
}

fn nested(item: &Item) -> Option<SequenceId> {
    match item.clip()?.source {
        Source::Sequence(id) => Some(id),
        Source::Media(_) => None,
    }
}
