//! A track's items: clips and gaps in order, each with a length and no place.
//!
//! They are kept in runs of at most [`RUN`], each behind one pointer with its length summed, so a list is copied by
//! copying its runs' pointers, and what is at a tick is found by a search of the sums and a walk along one run.

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::sync::Arc;

use crate::{Clip, ClipId, LinkId, SequenceId, Source, TimelineError, limits};

/// The most items in one run.
const RUN: usize = 128;

/// One item of a track.
#[derive(Clone, Debug, PartialEq)]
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

/// The items of one run, and of each what an edit looks for, side by side so that looking is quick.
#[derive(Debug)]
struct Body {
    items: Vec<Item>,
    length: i64,
    /// Each item's clip's id, and what it is linked with; 0 where there is none.
    ids: Vec<ClipId>,
    links: Vec<LinkId>,
    /// The lowest and the highest of those links, so that a run with none that is looked for is passed over.
    span: Option<(LinkId, LinkId)>,
    /// The sequences its clips show, each once.
    nests: Vec<SequenceId>,
    /// Whether a clip of it keeps a transition.
    turns: bool,
}

impl Body {
    fn new(items: Vec<Item>) -> Self {
        let of = |item: &Item| item.clip().map(|clip| (clip.id, clip.link.unwrap_or_default())).unwrap_or_default();
        let (ids, links) = items.iter().map(of).unzip();
        let links: Vec<LinkId> = links;
        let real = || links.iter().copied().filter(|&it| it != LinkId(0));
        let span = real().min().zip(real().max());
        let mut nests: Vec<SequenceId> = items.iter().filter_map(nested).collect();
        nests.sort_unstable();
        nests.dedup();
        let turns = items.iter().filter_map(Item::clip).any(|it| it.opens.is_some() || it.closes.is_some());
        Self { length: items.iter().map(Item::length).sum(), ids, links, span, nests, turns, items }
    }
}

#[derive(Clone, Debug)]
struct Run {
    /// The ticks, and the items, before it.
    start: i64,
    before: usize,
    body: Arc<Body>,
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

/// What the allocator may round a block up to beyond what was asked, at most, made high: its own header and the rest of
/// the step of sizes it hands out. A block is charged this beside its bytes.
pub const BLOCK: usize = 4 * size_of::<usize>();

impl Items {
    /// The bytes a list of `len` items holds beside each item's own and its id and link: the shared list of its runs,
    /// and for each started run of 128 its place in that list, its body, and the four lists its body keeps, each block
    /// with what the allocator rounds it up to. Made high, for whoever charges what is kept before it is made.
    #[must_use]
    pub const fn cost(len: usize) -> usize {
        let runs = len.div_ceil(RUN);
        let list = 2 * size_of::<usize>() + BLOCK;
        let run = size_of::<Run>() + 2 * size_of::<usize>() + size_of::<Body>() + 5 * BLOCK;
        list + runs * run
    }

    /// `items` in order, gaps beside each other made one, and one at the end left out.
    ///
    /// # Errors
    ///
    /// [`TimelineError::Length`] for an item of no length or a list past [`limits::TICKS`], and
    /// [`TimelineError::TooMany`] for more than [`limits::ITEMS`].
    pub fn new(items: impl IntoIterator<Item = Item>) -> Result<Self, TimelineError> {
        let tidy = tidy(items, true)?;
        Self::of(tidy.chunks(RUN).map(|items| Arc::new(Body::new(items.to_vec()))))
    }

    /// The list of these runs, in order.
    fn of(bodies: impl Iterator<Item = Arc<Body>>) -> Result<Self, TimelineError> {
        let (mut length, mut count) = (0i64, 0);
        let mut runs = Vec::with_capacity(bodies.size_hint().0);
        for body in bodies {
            let run = Run { start: length, before: count, body };
            // Each run's own length was held to the most as it was made, so two never pass 64 bits.
            (length, count) = (length + run.body.length, count + run.body.items.len());
            if length > limits::TICKS {
                return Err(TimelineError::Length);
            }
            runs.push(run);
        }
        if count > limits::ITEMS {
            return Err(TimelineError::TooMany { what: "clips and gaps on a track", limit: limits::ITEMS as u64 });
        }
        Ok(Self { runs: runs.into(), length, count })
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
        self.runs.iter().flat_map(|run| run.body.items.iter()).map(move |item| {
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
        for (i, item) in run.body.items.iter().enumerate() {
            if ticks < start + item.length() {
                return Some((run.before + i, start, item));
            }
            start += item.length();
        }
        None
    }

    /// The sequences its clips show, some perhaps more than once.
    pub(crate) fn nests(&self) -> impl Iterator<Item = SequenceId> + '_ {
        self.runs.iter().flat_map(|run| run.body.nests.iter().copied())
    }

    /// Whether any clip keeps a transition.
    pub(crate) fn turns(&self) -> bool {
        self.runs.iter().any(|run| run.body.turns)
    }

    /// Whether a frame of this list could come to more layers than one of `before`, which it was: it has a transition
    /// where that had none, or shows a sequence that did not. Nothing else makes a track wider.
    pub(crate) fn wider_than(&self, before: Option<&Self>) -> bool {
        if before.is_some_and(|it| Arc::ptr_eq(&it.runs, &self.runs)) {
            return false;
        }
        let there: BTreeSet<SequenceId> = before.into_iter().flat_map(Self::nests).collect();
        (self.turns() && !before.is_some_and(Self::turns)) || self.nests().any(|it| !there.contains(&it))
    }

    /// The item at place `index` of the list.
    pub(crate) fn item(&self, index: usize) -> Option<&Item> {
        let run = &self.runs[self.runs.partition_point(|run| run.before <= index).checked_sub(1)?];
        run.body.items.get(index - run.before)
    }

    /// The item at place `index` of the list, and the tick it starts at.
    pub(crate) fn nth(&self, index: usize) -> Option<(i64, &Item)> {
        let run = &self.runs[self.runs.partition_point(|run| run.before <= index).checked_sub(1)?];
        let items = &run.body.items;
        let item = items.get(index - run.before)?;
        Some((run.start + items[..index - run.before].iter().map(Item::length).sum::<i64>(), item))
    }

    /// The place in the list of the clip with this id.
    pub(crate) fn find(&self, id: ClipId) -> Option<usize> {
        self.runs.iter().find_map(|run| Some(run.before + run.body.ids.iter().position(|&it| it == id)?))
    }

    /// The places in the list of the clips linked by `link`.
    pub(crate) fn linked(&self, link: LinkId) -> impl Iterator<Item = usize> + '_ {
        let places = move |run: &Run| run.before..run.before + run.body.links.len();
        let near = move |run: &&Run| run.body.span.is_some_and(|it| it.0 <= link && it.1 >= link);
        self.runs.iter().filter(near).flat_map(move |run| {
            places(run).zip(&run.body.links).filter(move |(_, it)| **it == link).map(|(place, _)| place)
        })
    }

    /// The lowest and the highest link of each run that has an item at `places` and any that is linked.
    pub(crate) fn spans(&self, places: Range<usize>) -> impl Iterator<Item = (LinkId, LinkId)> + '_ {
        self.runs_at(places).filter_map(|run| run.body.span)
    }

    /// Each linked clip at `places` with its own place, in order, but for those of the runs whose links are all outside
    /// what `near` says.
    pub(crate) fn links<'a>(
        &'a self,
        places: Range<usize>,
        near: &'a Spans,
    ) -> impl Iterator<Item = (usize, ClipId, LinkId)> + 'a {
        self.runs_at(places.clone()).filter(|run| run.body.span.is_some_and(|it| near.meets(it))).flat_map(move |run| {
            let each = (run.before..).zip(run.body.ids.iter().zip(&run.body.links));
            let places = places.clone();
            each.map(|(place, (&id, &link))| (place, id, link))
                .filter(move |it| places.contains(&it.0) && it.2 != LinkId(0))
        })
    }

    fn runs_at(&self, places: Range<usize>) -> impl Iterator<Item = &Run> {
        let first = self.runs.partition_point(|run| run.before + run.body.items.len() <= places.start);
        self.runs[first..].iter().take_while(move |run| run.before < places.end)
    }

    /// The place in the list, and the tick it starts at, of the first clip that starts at or after `ticks`.
    pub(crate) fn clip_from(&self, ticks: i64) -> Option<(usize, i64)> {
        let (index, start) = match self.at(ticks) {
            Some((index, start, _)) => (index, start),
            None if ticks < 0 => (0, 0),
            None => return None,
        };
        // At most three are looked at: what is there, a gap after it, and the clip after that.
        let mut start = start;
        for index in index..self.count {
            let (_, item) = self.nth(index)?;
            if start >= ticks && item.clip().is_some() {
                return Some((index, start));
            }
            start += item.length();
        }
        None
    }

    /// The list with the items at places `range` replaced by `with`, every run they are not in shared with this one.
    pub(crate) fn splice(&self, range: Range<usize>, with: Vec<Item>) -> Result<Self, TimelineError> {
        // One more either side, so that a gap beside what is put in is made one with it.
        let (from, to) = (range.start.saturating_sub(1), (range.end + 1).min(self.count));
        let kept = |places: Range<usize>| places.filter_map(|index| Some(self.nth(index)?.1.clone()));
        let first = self.runs.partition_point(|run| run.before + run.body.items.len() <= from);
        let mut last = self.runs.partition_point(|run| run.before < to).max(first);
        let mut items: Vec<Item> = Vec::new();
        if last > first {
            let run = &self.runs[first];
            items.extend_from_slice(&run.body.items[..from - run.before]);
        }
        items.extend(kept(from..range.start).chain(with).chain(kept(range.end..to)));
        if last > first {
            let run = &self.runs[last - 1];
            items.extend_from_slice(&run.body.items[to - run.before..]);
        }
        // A short run takes the next one in, so that many small edits do not leave many small runs.
        if items.len() < RUN / 2
            && let Some(next) = self.runs.get(last)
        {
            items.extend_from_slice(&next.body.items);
            last += 1;
        }
        let items = tidy(items, last == self.runs.len())?;
        let each = items.len().div_ceil(items.len().div_ceil(RUN).max(1)).max(1);
        let made = items.chunks(each).map(|items| Arc::new(Body::new(items.to_vec())));
        let shared = |runs: &[Run]| runs.iter().map(|run| Arc::clone(&run.body)).collect::<Vec<_>>();
        Self::of(shared(&self.runs[..first]).into_iter().chain(made).chain(shared(&self.runs[last..])))
    }

    /// The places of this list's runs that `other` has not, and of one item on either side of each, in order. Nothing is
    /// different at any other place, nor beside it.
    pub(crate) fn unshared(&self, other: &Self) -> Vec<Range<usize>> {
        let there: HashSet<*const Body> = other.runs.iter().map(|run| Arc::as_ptr(&run.body)).collect();
        let mut places: Vec<Range<usize>> = Vec::new();
        for run in self.runs.iter().filter(|run| !there.contains(&Arc::as_ptr(&run.body))) {
            let end = (run.before + run.body.items.len() + 1).min(self.count);
            match places.last_mut() {
                Some(last) if last.end >= run.before => last.end = end,
                _ => places.push(run.before.saturating_sub(1)..end),
            }
        }
        // A run taken out with nothing in its place: the two that meet now did not.
        let met = |pair: &[Run]| [Arc::as_ptr(&pair[0].body), Arc::as_ptr(&pair[1].body)];
        let before: HashSet<_> = other.runs.windows(2).map(met).collect();
        for pair in self.runs.windows(2).filter(|pair| !before.contains(&met(pair))) {
            places.push(pair[1].before.saturating_sub(1)..pair[1].before + 1);
        }
        let ends =
            |runs: &[Run]| (runs.first().map(|it| Arc::as_ptr(&it.body)), runs.last().map(|it| Arc::as_ptr(&it.body)));
        let (mine, theirs) = (ends(&self.runs), ends(&other.runs));
        if mine.0 != theirs.0 && self.count > 0 {
            places.push(0..1);
        }
        if mine.1 != theirs.1 && self.count > 0 {
            places.push(self.count - 1..self.count);
        }
        places
    }

    /// How many of this list's runs are shared with `other`, of how many.
    #[must_use]
    pub fn shared_with(&self, other: &Self) -> (usize, usize) {
        let shared = |run: &&Run| other.runs.iter().any(|it| Arc::ptr_eq(&it.body, &run.body));
        (self.runs.iter().filter(shared).count(), self.runs.len())
    }
}

/// Runs' lowest and highest links, kept so that whether one more run could share a link with any of them is a search.
pub(crate) struct Spans {
    /// In the order of their lowest, each with the highest of those so far.
    each: Vec<(LinkId, LinkId)>,
}

impl Spans {
    pub(crate) fn new(spans: impl Iterator<Item = (LinkId, LinkId)>) -> Self {
        let mut each: Vec<(LinkId, LinkId)> = spans.collect();
        each.sort_unstable();
        let mut highest = LinkId(0);
        for span in &mut each {
            highest = highest.max(span.1);
            span.1 = highest;
        }
        Self { each }
    }

    /// What any span at all meets.
    pub(crate) fn every() -> Self {
        Self { each: vec![(LinkId(0), LinkId(u64::MAX))] }
    }

    /// Whether `span` overlaps any.
    fn meets(&self, span: (LinkId, LinkId)) -> bool {
        let below = self.each.partition_point(|it| it.0 <= span.1);
        below > 0 && self.each[below - 1].1 >= span.0
    }
}

/// `items` with each of a length there may be, gaps beside each other made one, and one that ends the list left out.
fn tidy(items: impl IntoIterator<Item = Item>, ends: bool) -> Result<Vec<Item>, TimelineError> {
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
    if ends && let Some(Item::Gap(_)) = tidy.last() {
        tidy.pop();
    }
    Ok(tidy)
}

fn nested(item: &Item) -> Option<SequenceId> {
    match item.clip()?.source {
        Source::Sequence(id) => Some(id),
        Source::Media(_) => None,
    }
}
