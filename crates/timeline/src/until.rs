//! What is heard at a sample, and the first later sample at which that may change: so a mixer asks once a change, not
//! once a sample.
//!
//! What is heard changes where an item of a track begins or ends, where a transition begins or ends, and, inside a
//! nested sequence, where the same happens there. The first two are found on each track at the tick asked. For a nested
//! sequence, the samples of it over which what is heard stays the same are found the same way, first, and then the
//! first sample of the sequence outside at which the clip's place leaves them. A clip's place only rises, only falls,
//! or stands between two of its speed's turns, so that is a search of each such stretch from the one asked about: two
//! places asked a stretch, and halving within the one it leaves in. The whole tree is walked, as [`Timeline::heard`]
//! walks it, and every step of both walks is paid for before it is taken, at a [`Meter`]: each track stepped over, at
//! any depth, heard or not; each place asked, the one a nested clip is entered at among them; each search of a ramp's
//! speeds for a range, and each speed read in it. The first sample at which a change begins is all a mixer needs of
//! the outermost sequence, so the walk back from the sample asked is taken only inside nested ones.

use std::sync::Arc;

use crate::{Clip, Item, Kind, Layer, Meter, SequenceId, Source, Timeline, TimelineError};

/// What is heard at a sample of a sequence, and until when.
#[derive(Clone, Debug, PartialEq)]
pub struct Until<'a> {
    /// What [`Timeline::heard`] gives there.
    pub layers: Vec<Layer<'a>>,
    /// The first later sample at which what is heard may differ: the clips, and the transitions, at any depth.
    /// `i64::MAX` where nothing ever changes.
    pub next: i64,
    /// The tracks stepped over to find it, in both walks, at every depth, heard or not.
    pub visits: u64,
    /// The places of clips asked to find it, in both walks.
    pub asked: u64,
}

impl Timeline {
    /// What is heard at sample `sample` of a sequence, and the first later sample at which that may change. At every
    /// sample from `sample` to before that one, [`Timeline::heard`] gives the same clips on the same tracks, in the same
    /// transitions, through every nested sequence.
    ///
    /// # Errors
    ///
    /// [`TimelineError::NoSuchSequence`], and what a clip's place refuses.
    pub fn heard_until(&self, sequence: SequenceId, sample: i64) -> Result<Until<'_>, TimelineError> {
        self.heard_until_paid(sequence, sample, &mut Meter::counting())
    }

    /// [`Timeline::heard_until`], each step paid for at `meter` before it is taken. [`Until::visits`] and
    /// [`Until::asked`] are the steps this question took.
    ///
    /// # Errors
    ///
    /// What [`Timeline::heard_until`] refuses, and [`TimelineError::PastBudget`] at the first step that would pass what
    /// `meter` may spend.
    pub fn heard_until_paid(
        &self,
        sequence: SequenceId,
        sample: i64,
        meter: &mut Meter,
    ) -> Result<Until<'_>, TimelineError> {
        let before = meter.steps();
        let layers = self.layers_at(sequence, Kind::Sound, sample, meter)?;
        let (_, next) = self.steady(sequence, Kind::Sound, sample, meter, false)?;
        let after = meter.steps();
        Ok(Until { layers, next, visits: after.tracks - before.tracks, asked: after.places - before.places })
    }

    /// The samples `lo..hi` around `n` of a sequence over which what is on stays the same; `lo` is `n` where `back` is
    /// false. Nested sequences are walked by recursion, held by the nesting a timeline was checked for as it was made.
    fn steady(
        &self,
        id: SequenceId,
        kind: Kind,
        n: i64,
        meter: &mut Meter,
        back: bool,
    ) -> Result<(i64, i64), TimelineError> {
        let sequence = self.sequence(id).ok_or(TimelineError::NoSuchSequence(id))?;
        let (clock, unit) = (sequence.clock, kind.unit(sequence.clock));
        let ticks = n.saturating_mul(unit);
        // In ticks of the sequence: the latest change at or before `ticks`, and the first after it.
        let (mut low, mut high) = (i64::MIN, i64::MAX);
        let mut split = |at: i64| {
            if at <= ticks {
                low = low.max(at);
            } else {
                high = high.min(at);
            }
        };
        // The clips on, each with the tick of the sequence it starts at.
        let mut on: Vec<(&Clip, i64)> = Vec::new();
        fn heard(clip: &Clip, starts: i64) -> Option<(&Clip, i64)> {
            clip.enabled.then_some((clip, starts))
        }
        for track in &sequence.tracks {
            meter.track()?;
            if !track.enabled || track.kind != kind {
                continue;
            }
            let Some((index, start, item)) = track.items.at(ticks) else {
                // Before the first item nothing is on until the track begins; from its end on, nothing ever is.
                split(if ticks < 0 { 0 } else { track.items.length() });
                continue;
            };
            split(start);
            split(start + item.length());
            let Item::Clip(clip) = item else { continue };
            let beside = |index: Option<usize>| track.items.item(index?)?.clip().map(Arc::as_ref);
            let next = beside(Some(index + 1)).and_then(|next| Some((next, next.opens.as_ref()?)));
            let end = start + clip.length;
            [
                clip.opens.as_ref().map(|turn| start + turn.after),
                next.map(|(_, turn)| end - turn.before),
                clip.closes.as_ref().map(|turn| end - turn.before),
            ]
            .into_iter()
            .flatten()
            .for_each(&mut split);
            // Which are on, as `Timeline::heard` has them.
            let (into, past) = (ticks - start, ticks - end);

            if clip.opens.as_ref().is_some_and(|turn| into < turn.after) {
                on.extend(beside(index.checked_sub(1)).and_then(|before| heard(before, start - before.length)));
                on.extend(heard(clip, start));
            } else if let Some((next, _)) = next.filter(|(_, turn)| past >= -turn.before) {
                on.extend(heard(clip, start));
                on.extend(heard(next, end));
            } else {
                on.extend(heard(clip, start));
            }
        }
        let (mut lo, mut hi) = (up(low, unit), up(high, unit));
        for (clip, starts) in on {
            let Source::Sequence(inner) = clip.source else { continue };
            let rate = self.own_rate(kind, clip.source)?;
            let place = |m: i64| clip.place(clock, m * unit - starts, rate);
            meter.place()?;
            let (inner_lo, inner_hi) = self.steady(inner, kind, place(n)?, meter, true)?;
            // Where the clip's place may turn, as samples of this sequence, in order.
            let own = |m: i64| clip.head + m * unit - starts;
            let mut breaks: Vec<i64> = clip
                .speed
                .breaks(own(if back { lo } else { n }), own(hi), meter)?
                .into_iter()
                .map(|at| up(at - clip.head + starts, unit))
                .collect();
            breaks.sort_unstable();
            breaks.dedup();
            let mut inside = |m: i64| -> Result<bool, TimelineError> {
                meter.place()?;
                let at = place(m)?;
                Ok(inner_lo <= at && at < inner_hi)
            };
            hi = leaves_after(n, hi, &breaks, &mut inside)?;
            if back {
                lo = leaves_before(n, lo, &breaks, &mut inside)?;
            }
        }
        Ok((if back { lo } else { n }, hi))
    }
}

/// The first sample of `ticks`: `ticks / unit` rounded up, the ends kept as they are.
fn up(ticks: i64, unit: i64) -> i64 {
    if ticks == i64::MIN || ticks == i64::MAX {
        ticks
    } else {
        ticks.div_euclid(unit) + i64::from(ticks.rem_euclid(unit) != 0)
    }
}

/// The first sample after `n`, before `hi`, at which `inside` is false; `hi` where there is none. Between two breaks
/// `inside` changes at most once each way, since the place there only rises, only falls, or stands.
fn leaves_after(
    n: i64,
    hi: i64,
    breaks: &[i64],
    inside: &mut impl FnMut(i64) -> Result<bool, TimelineError>,
) -> Result<i64, TimelineError> {
    let mut from = n + 1;
    for to in breaks.iter().copied().filter(|&at| at > n + 1 && at < hi).chain([hi]) {
        if from >= hi {
            break;
        }
        // The stretch `from..to`: in at both ends, it is in throughout.
        if !inside(from)? {
            return Ok(from);
        }
        if !inside(to - 1)? {
            let (mut good, mut bad) = (from, to - 1);
            while bad - good > 1 {
                let middle = good + (bad - good) / 2;
                if inside(middle)? { good = middle } else { bad = middle }
            }
            return Ok(bad);
        }
        from = to;
    }
    Ok(hi)
}

/// The first sample of the run of samples before `n`, from `lo` on, at which `inside` is true throughout: one after
/// the last at which it is false, or `lo`.
fn leaves_before(
    n: i64,
    lo: i64,
    breaks: &[i64],
    inside: &mut impl FnMut(i64) -> Result<bool, TimelineError>,
) -> Result<i64, TimelineError> {
    let mut to = n - 1;
    for from in breaks.iter().rev().copied().filter(|&at| at < n && at > lo).chain([lo]) {
        if to < lo {
            break;
        }
        // The stretch `from..=to`.
        if !inside(to)? {
            return Ok(to + 1);
        }
        if !inside(from)? {
            let (mut bad, mut good) = (from, to);
            while good - bad > 1 {
                let middle = bad + (good - bad) / 2;
                if inside(middle)? { good = middle } else { bad = middle }
            }
            return Ok(good);
        }
        to = from - 1;
    }
    Ok(lo)
}
