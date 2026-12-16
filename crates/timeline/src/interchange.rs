//! A sequence in the shape of OpenTimelineIO's schema, so that other tools can read it.
//!
//! What that shape holds is written as it is: tracks, clips, gaps, transitions, markers, nested sequences and constant
//! speeds. Every time is written exactly: a place on whole frames at the frame rate, any other at the clock's own ticks,
//! and a source instant at its own rate where the media's does not hold it whole. The rates written as floats are listed
//! again, exactly, in the timeline's metadata, so a reader takes each float back to the rate it was.
//!
//! What the shape cannot hold is listed as it is written ([`Uncarried`]): nothing is left out without a word.
//! `rocketfactory-readers` reads it back; this crate reads no file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;

use crate::speed::lowest;
use crate::written::Out;
use crate::{
    Clip, ClipId, Clock, Item, Kind, Marker, Media, Sequence, SequenceId, Source, Speed, Timeline, TimelineError,
    Track, TrackId, Transition, limits,
};

/// Something of a sequence that OpenTimelineIO's shape does not hold, said as it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Uncarried {
    /// A clip's ramp, written as no change of speed.
    Ramp(ClipId),
    /// The settings and keys of a clip's effects; their handles are written.
    Settings(ClipId),
    /// The settings of a transition a clip keeps; its handle is written.
    TransitionSettings(ClipId),
    /// That a clip is linked with others.
    Link(ClipId),
    /// The markers of a clip that does not run at its source's own speed, or that shows a sequence.
    ClipMarkers(ClipId),
    /// That a track is locked.
    Locked(TrackId),
    /// That a track is not kept in step.
    OutOfStep(TrackId),
    /// A sequence shown by more than one clip: each shows a copy of it.
    Copied(SequenceId),
    /// Where in its source a clip starts, which no number of a float's width holds: the nearest is written.
    Instant(ClipId),
    /// Where a marker of a clip is in its source, which no number of a float's width holds: the nearest is written.
    MarkerInstant(ClipId),
}

impl fmt::Display for Uncarried {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ramp(clip) => write!(f, "The ramp of the {clip} is written as no change of speed."),
            Self::Settings(clip) => {
                write!(f, "The settings of the {clip}'s effects are not written, only their handles.")
            }
            Self::TransitionSettings(clip) => {
                write!(f, "The settings of the transition the {clip} keeps are not written, only its handle.")
            }
            Self::Link(clip) => write!(f, "That the {clip} is linked with others is not written."),
            Self::ClipMarkers(clip) => {
                write!(f, "The markers of the {clip} are not written, since it does not run at its source's own speed.")
            }
            Self::Locked(track) => write!(f, "That the {track} is locked is not written."),
            Self::OutOfStep(track) => write!(f, "That the {track} is not kept in step is not written."),
            Self::Copied(sequence) => {
                write!(f, "The {sequence} is shown more than once, and is written as a copy for each.")
            }
            Self::Instant(clip) => {
                write!(f, "Where the {clip} starts in its source is written to the nearest that can be.")
            }
            Self::MarkerInstant(clip) => {
                write!(f, "Where a marker of the {clip} is in its source is written to the nearest that can be.")
            }
        }
    }
}

impl Timeline {
    /// Sequence `id`, with what it shows, in the shape of OpenTimelineIO's schema, and what that shape could not hold.
    ///
    /// # Errors
    ///
    /// [`TimelineError::NoSuchSequence`], or [`TimelineError::TooMany`] where what would be written, each sequence once
    /// for every clip that shows it, comes to more than [`limits::WRITTEN`] bytes.
    pub fn to_otio(&self, id: SequenceId) -> Result<(String, Vec<Uncarried>), TimelineError> {
        self.to_otio_within(id, limits::WRITTEN)
    }

    /// [`Timeline::to_otio`], to at most `most` bytes. Writing stops soon after it passes them, so no more than a clip's
    /// worth past them is ever held.
    ///
    /// # Errors
    ///
    /// As [`Timeline::to_otio`], at `most` bytes.
    pub fn to_otio_within(&self, id: SequenceId, most: u64) -> Result<(String, Vec<Uncarried>), TimelineError> {
        let sequence = self.sequence(id).ok_or(TimelineError::NoSuchSequence(id))?;
        let most = usize::try_from(most).unwrap_or(usize::MAX);
        let mut it = Otio {
            timeline: self,
            out: Out(String::new()),
            rates: BTreeSet::new(),
            shown: BTreeMap::new(),
            most,
            full: false,
            past: false,
            refused: None,
        };
        let mut lost = Vec::new();
        it.out.raw("{\"OTIO_SCHEMA\":\"Stack.1\",\"name\":\"tracks\",\"markers\":");
        it.markers(&sequence.markers, sequence.clock, 0);
        it.out.raw(",\"children\":[");
        it.tracks(sequence, &mut lost);
        it.out.raw("]}");
        if let Some(refused) = it.refused.take() {
            return Err(refused);
        }
        let what = "bytes written out, a sequence written again for each clip that shows it";
        if it.full() {
            return Err(TimelineError::TooMany { what, limit: most as u64 });
        }
        let body = std::mem::take(&mut it.out.0);
        for (&sequence, &times) in &it.shown {
            if times > 1 {
                lost.push(Uncarried::Copied(sequence));
            }
        }
        let mut head = Otio { out: Out(String::new()), ..it };
        head.out.raw("{\"OTIO_SCHEMA\":\"Timeline.1\",\"name\":").text(&sequence.name);
        let rate = sequence.clock.rate();
        head.out.raw(",\"global_start_time\":");
        head.time_at(sequence.first, rate);
        let out = &mut head.out;
        out.raw(",\"metadata\":{\"rocketfactory\":{\"rate\":");
        out.text(&format!("{}/{}", rate.num(), rate.den())).raw(",\"samples\":").whole(sequence.clock.samples());
        out.raw(",\"labels\":").whole(sequence.timecode.second()).raw(",\"drop\":").whole(sequence.timecode.drops());
        let rates = head.rates.clone();
        out.raw(",\"rates\":").list(&rates, |out, (num, den)| {
            out.text(&format!("{num}/{den}"));
        });
        out.raw("}},\n\"tracks\":").raw(&body).raw("}\n");
        if head.out.0.len() > most {
            return Err(TimelineError::TooMany { what, limit: most as u64 });
        }
        Ok((head.out.0, lost))
    }
}

struct Otio<'a> {
    timeline: &'a Timeline,
    out: Out,
    /// The rates written as floats that are no whole number, to be listed exactly.
    rates: BTreeSet<(i64, i64)>,
    /// How many clips show each sequence, among those written.
    shown: BTreeMap<SequenceId, usize>,
    /// The most bytes to write, and whether they are passed: once they are, nothing more is written.
    most: usize,
    full: bool,
    /// Whether a frame just written is past what 64 bits count; and the refusal of the whole it makes.
    past: bool,
    refused: Option<TimelineError>,
}

impl Otio<'_> {
    fn full(&mut self) -> bool {
        self.full |= self.out.0.len() > self.most;
        self.full
    }

    fn rate(&mut self, rate: FrameRate) {
        if rate.den() != 1 {
            self.rates.insert((rate.num(), rate.den()));
        }
        self.out.float(rate.num() as f64 / rate.den() as f64);
    }

    /// `value` frames at `rate`.
    fn time_at(&mut self, value: i64, rate: FrameRate) {
        self.out.raw("{\"OTIO_SCHEMA\":\"RationalTime.1\",\"rate\":");
        self.rate(rate);
        self.out.raw(",\"value\":").float(value as f64).raw("}");
    }

    /// `ticks` of `clock`: whole frames at its frame rate where they are, its own ticks where not.
    fn time(&mut self, ticks: i64, clock: Clock) {
        let frame = clock.frame();
        if ticks % frame == 0 {
            self.time_at(ticks / frame, clock.rate());
        } else {
            self.time_at(ticks, FrameRate::integer(clock.hz()));
        }
    }

    fn range(&mut self, start: impl FnOnce(&mut Self), length: i64, clock: Clock) {
        self.out.raw("{\"OTIO_SCHEMA\":\"TimeRange.1\",\"start_time\":");
        start(self);
        self.out.raw(",\"duration\":");
        self.time(length, clock);
        self.out.raw("}");
    }

    /// A source instant, counted at `rate` from a first frame numbered `first`. Where that rate does not hold it whole,
    /// the place, first frame and all, is written exactly at its own rate in lowest terms, where that rate is one a
    /// source instant may have and a float holds the place; else at the nearest frame, which for a clip's head
    /// (`head`) is held to the source's limit. Whether it was written exactly.
    fn instant(&mut self, instant: RationalTime, rate: FrameRate, first: i64, head: bool) -> bool {
        let instant = instant.reduced();
        let (value, per) = (i128::from(instant.value()), i128::from(instant.rate()));
        let (num, den) = (i128::from(rate.num()), i128::from(rate.den()));
        // value / per × num / den frames, and the first's number: each part below 2^84, since a rate's numerator is
        // within 2^20 and its denominator within 2^16.
        let (frames, bottom) = (value * num, per * den);
        if frames % bottom == 0 {
            let at = frames / bottom + i128::from(first);
            let written = self.held(at);
            self.time_at(written, rate);
            return at.unsigned_abs() < 1 << 53;
        }
        // value / per + first × den / num seconds from the media's frame 0, in lowest terms: nothing divided away, so
        // a first frame that is not whole at the instant's rate moves nothing.
        let place = i128::from(first).checked_mul(bottom).and_then(|it| it.checked_add(frames));
        let place = place.zip(per.checked_mul(num)).map(|(top, bottom)| lowest(top, bottom));
        let own = place.and_then(|(at, own)| Some((at, i64::try_from(own).ok()?)));
        if let Some((at, own)) = own.filter(|&(at, own)| own <= limits::SOURCE_RATE && at.unsigned_abs() < 1 << 53) {
            let written = self.held(at);
            self.time_at(written, FrameRate::integer(own));
            return true;
        }
        self.nearest((value, per), rate, first, head);
        false
    }

    /// The frame at `rate`, numbered from `first`, nearest to `seconds`, a fraction: its top and its bottom, a half
    /// rounded up. Every step is checked; where one does not hold, the whole is refused ([`Otio::held`]). A clip's
    /// head (`head`) is held to the source's limit on the frame as rounded ([`Otio::within`]).
    fn nearest(&mut self, (top, bottom): (i128, i128), rate: FrameRate, first: i64, head: bool) {
        let frames = top.checked_mul(i128::from(rate.num())).zip(bottom.checked_mul(i128::from(rate.den())));
        let at = frames.and_then(|(top, bottom)| {
            Some(top.checked_mul(2)?.checked_add(bottom)?.div_euclid(bottom.checked_mul(2)?))
        });
        if head && let Some(at) = at {
            self.within(at, rate);
        }
        let written = self.held(at.and_then(|at| at.checked_add(i128::from(first))).unwrap_or(i128::MAX));
        self.time_at(written, rate);
    }

    /// That a head's frame, as rounded and before its first frame is added, is within [`limits::SOURCE_SECONDS`] of the
    /// source's start, as the reader takes it; else the write is refused as the clip is ended.
    fn within(&mut self, frame: i128, rate: FrameRate) {
        let most = i128::from(limits::SOURCE_SECONDS) * i128::from(rate.num());
        if frame.checked_mul(i128::from(rate.den())).is_none_or(|it| it.abs() > most) {
            self.past = true;
        }
    }

    /// A frame's number, where 64 bits count it. Where they do not, the write is refused as the clip is ended
    /// ([`TimelineError::Unwritable`]), so the 0 put in its place is never read. Every frame within the limits is far
    /// within 2^53, so the float it is written as is that frame: a head within [`limits::SOURCE_SECONDS`] is at most
    /// 2^42 frames, and a media's first at most [`limits::TICKS`], 2^41.
    fn held(&mut self, at: i128) -> i64 {
        i64::try_from(at).unwrap_or_else(|_| {
            self.past = true;
            0
        })
    }

    /// The write refused for `clip`, where a frame written of it was past what may be written: before the clips of a
    /// sequence it shows are written, so each refusal names its own clip.
    fn ended(&mut self, clip: ClipId) {
        if std::mem::take(&mut self.past) {
            self.refused.get_or_insert(TimelineError::Unwritable(clip));
        }
    }

    /// A clip's head, exactly where it can be, else to the nearest frame; whether it was written exactly.
    fn head(&mut self, head: Head<'_>, rate: FrameRate, first: i64) -> bool {
        match head {
            Head::Exact(at) => self.instant(at, rate, first, true),
            Head::Near { speed, start, hz, at } => {
                let frame = speed.nearest(start, hz, at, rate);
                self.within(frame, rate);
                let written = self.held(frame.checked_add(i128::from(first)).unwrap_or(i128::MAX));
                self.time_at(written, rate);
                false
            }
        }
    }

    /// Things beside each other, in a list.
    fn each<T>(&mut self, all: impl IntoIterator<Item = T>, mut each: impl FnMut(&mut Self, T)) {
        self.out.raw("[");
        for (n, it) in all.into_iter().enumerate() {
            if self.full() {
                break;
            }
            if n > 0 {
                self.out.raw(",");
            }
            each(self, it);
        }
        self.out.raw("]");
    }

    fn markers(&mut self, markers: &[Marker], clock: Clock, from: i64) {
        self.each(markers, |me, it| me.marker(it, clock, from));
    }

    fn tracks(&mut self, sequence: &Sequence, lost: &mut Vec<Uncarried>) {
        for (n, track) in sequence.tracks.iter().enumerate() {
            if self.full() {
                break;
            }
            self.out.raw(if n == 0 { "\n" } else { ",\n" });
            self.track(sequence.clock, track, lost);
        }
    }

    fn track(&mut self, clock: Clock, track: &Track, lost: &mut Vec<Uncarried>) {
        if track.locked {
            lost.push(Uncarried::Locked(track.id));
        }
        if !track.in_step {
            lost.push(Uncarried::OutOfStep(track.id));
        }
        let kind = if track.kind == Kind::Pictures { "Video" } else { "Audio" };
        self.out.raw("{\"OTIO_SCHEMA\":\"Track.1\",\"name\":").text(&track.name);
        self.out.raw(",\"kind\":\"").raw(kind).raw("\",\"enabled\":").whole(track.enabled).raw(",\"children\":[");
        let mut first = true;
        let mut next = |me: &mut Self| {
            me.out.raw(if first { "\n" } else { ",\n" });
            first = false;
        };
        for (_, item) in track.items.iter() {
            if self.full() {
                break;
            }
            match item {
                Item::Gap(ticks) => {
                    next(self);
                    self.out.raw("{\"OTIO_SCHEMA\":\"Gap.1\",\"source_range\":");
                    self.range(|me| me.time(0, clock), *ticks, clock);
                    self.out.raw("}");
                }
                Item::Clip(clip) => {
                    if let Some(turn) = &clip.opens {
                        next(self);
                        self.transition(clip.id, turn, clock, lost);
                    }
                    next(self);
                    self.clip(clip, clock, track.kind, lost);
                    if let Some(turn) = &clip.closes {
                        next(self);
                        self.transition(clip.id, turn, clock, lost);
                    }
                }
            }
        }
        self.out.raw("]}");
    }

    fn transition(&mut self, clip: ClipId, turn: &Transition, clock: Clock, lost: &mut Vec<Uncarried>) {
        if !turn.settings.is_empty() {
            lost.push(Uncarried::TransitionSettings(clip));
        }
        let kind = if turn.handle.as_ref() == DISSOLVE { "SMPTE_Dissolve" } else { "Custom_Transition" };
        self.out.raw("{\"OTIO_SCHEMA\":\"Transition.1\",\"name\":").text(&turn.handle);
        self.out.raw(",\"transition_type\":\"").raw(kind).raw("\",\"in_offset\":");
        self.time(turn.before, clock);
        self.out.raw(",\"out_offset\":");
        self.time(turn.after, clock);
        self.out.raw("}");
    }

    fn clip(&mut self, clip: &Clip, clock: Clock, kind: Kind, lost: &mut Vec<Uncarried>) {
        if clip.link.is_some() {
            lost.push(Uncarried::Link(clip.id));
        }
        if clip.effects.iter().any(|it| !it.params.is_empty()) {
            lost.push(Uncarried::Settings(clip.id));
        }
        // Where the clip starts in its source: the instant at its head.
        let speed = match &clip.speed {
            Speed::Constant(rate) => Some(*rate),
            Speed::Ramp(_) => {
                lost.push(Uncarried::Ramp(clip.id));
                None
            }
        };
        // The instant at its head; where no instant within the limits is it, the frame nearest it, found as it is written.
        let at_head = match clip.speed.instant(clip.start, clock.hz(), clip.head) {
            Some(at) => Head::Exact(at),
            None => Head::Near { speed: &clip.speed, start: clip.start, hz: clock.hz(), at: clip.head },
        };
        let own = speed.is_some_and(|it| it.num() == it.den());
        match clip.source {
            Source::Media(id) => {
                let media = self.timeline.media(id).cloned().unwrap_or_else(|| Media::of_pictures("", ONE, None));
                let (rate, count, first) = counted(&media, kind);
                self.out.raw("{\"OTIO_SCHEMA\":\"Clip.2\",\"name\":").text(&clip.name);
                self.out.raw(",\"source_range\":");
                let mut exact = true;
                self.range(|me| exact = me.head(at_head, rate, first), clip.length, clock);
                if !exact {
                    lost.push(Uncarried::Instant(clip.id));
                }
                self.out.raw(",\"media_references\":{\"DEFAULT_MEDIA\":{\"OTIO_SCHEMA\":\"ExternalReference.1\"");
                // The rate it is counted at, exactly, and the number of its first, which where it has no range are said
                // nowhere else; and which media it is, which its name and place do not always tell.
                self.out.raw(",\"metadata\":{\"rocketfactory\":{\"rate\":");
                self.out.text(&format!("{}/{}", rate.num(), rate.den())).raw(",\"first\":").whole(first);
                self.out.raw(",\"media\":").whole(id.0).raw("}}");
                self.out.raw(",\"name\":").text(&media.name).raw(",\"target_url\":").text(&media.target);
                self.out.raw(",\"available_range\":");
                match count {
                    Some(count) => {
                        self.out.raw("{\"OTIO_SCHEMA\":\"TimeRange.1\",\"start_time\":");
                        self.time_at(first, rate);
                        self.out.raw(",\"duration\":");
                        self.time_at(count, rate);
                        self.out.raw("}");
                    }
                    None => {
                        self.out.raw("null");
                    }
                }
                self.out.raw("}},\"active_media_reference_key\":\"DEFAULT_MEDIA\"");
                if own {
                    self.out.raw(",\"markers\":");
                    let mut exact = true;
                    self.each(clip.markers.iter(), |me, it| {
                        exact &= me.clip_marker(it, clock, clip.start, rate, first)
                    });
                    if !exact {
                        lost.push(Uncarried::MarkerInstant(clip.id));
                    }
                }
                self.ended(clip.id);
            }
            Source::Sequence(id) => {
                *self.shown.entry(id).or_default() += 1;
                let Some(inner) = self.timeline.sequence(id) else { return };
                // The stack is the clip, named as it is; the sequence's own name is beside it, for whoever reads it back.
                self.out.raw("{\"OTIO_SCHEMA\":\"Stack.1\",\"name\":").text(&clip.name);
                self.out.raw(",\"source_range\":");
                let mut exact = true;
                self.range(|me| exact = me.head(at_head, inner.clock.rate(), 0), clip.length, clock);
                self.ended(clip.id);
                if !exact {
                    lost.push(Uncarried::Instant(clip.id));
                }
                let rate = inner.clock.rate();
                self.out.raw(",\"metadata\":{\"rocketfactory\":{\"sequence\":").text(&inner.name);
                self.out.raw(",\"rate\":").text(&format!("{}/{}", rate.num(), rate.den()));
                self.out.raw(",\"samples\":").whole(inner.clock.samples());
                // Its own labels, as the timeline's are written: from which frame, how many a second, and whether some
                // are left out.
                self.out.raw(",\"first\":").whole(inner.first).raw(",\"labels\":").whole(inner.timecode.second());
                self.out.raw(",\"drop\":").whole(inner.timecode.drops()).raw("}},\"markers\":");
                self.markers(&inner.markers, inner.clock, 0);
                self.out.raw(",\"children\":[");
                self.tracks(inner, lost);
                self.out.raw("]");
            }
        }
        if !own && !clip.markers.is_empty() || matches!(clip.source, Source::Sequence(_)) && !clip.markers.is_empty() {
            lost.push(Uncarried::ClipMarkers(clip.id));
        }
        self.out.raw(",\"enabled\":").whole(clip.enabled).raw(",\"effects\":[");
        let mut first = true;
        let mut comma = |out: &mut Out| {
            if !first {
                out.raw(",");
            }
            first = false;
        };
        match speed {
            Some(rate) if rate.num() == 0 => {
                comma(&mut self.out);
                self.out.raw("{\"OTIO_SCHEMA\":\"FreezeFrame.1\",\"effect_name\":\"FreezeFrame\",\"time_scalar\":0.0}");
            }
            Some(rate) if rate.num() != rate.den() => {
                comma(&mut self.out);
                self.out
                    .raw("{\"OTIO_SCHEMA\":\"LinearTimeWarp.1\",\"effect_name\":\"LinearTimeWarp\",\"time_scalar\":");
                self.out.float(rate.num() as f64 / rate.den() as f64).raw("}");
            }
            _ => {}
        }
        for effect in clip.effects.iter() {
            if self.full() {
                break;
            }
            comma(&mut self.out);
            self.out.raw("{\"OTIO_SCHEMA\":\"Effect.1\",\"effect_name\":").text(&effect.handle);
            self.out.raw(",\"enabled\":").whole(effect.enabled).raw("}");
        }
        self.out.raw("]}");
    }

    /// A marker of a sequence, at its own clock's ticks from `from`.
    fn marker(&mut self, it: &Marker, clock: Clock, from: i64) {
        self.marker_head(it);
        self.range(|me| me.time(it.at - from, clock), it.length, clock);
        self.out.raw("}");
    }

    /// A marker of a clip at its source's own speed, in its source's time as the clip's range is; whether it was written
    /// exactly.
    fn clip_marker(&mut self, it: &Marker, clock: Clock, start: RationalTime, rate: FrameRate, first: i64) -> bool {
        self.marker_head(it);
        let at = start.plus(clock.time(it.at));
        let mut exact = true;
        self.range(|me| exact = me.instant(at, rate, first, false), it.length, clock);
        self.out.raw("}");
        exact
    }

    fn marker_head(&mut self, it: &Marker) {
        self.out.raw("{\"OTIO_SCHEMA\":\"Marker.2\",\"name\":").text(&it.name);
        self.out.raw(",\"comment\":").text(&it.note).raw(",\"color\":").text(&it.colour).raw(",\"marked_range\":");
    }
}

/// Where in its source a clip's head is: an instant, or a fraction of seconds no instant within the limits is.
#[derive(Clone, Copy)]
enum Head<'a> {
    Exact(RationalTime),
    /// Its speed, its source's start, the clock's ticks a second and its head's place, from which its nearest frame
    /// is found at the rate it is written at.
    Near {
        speed: &'a Speed,
        start: RationalTime,
        hz: i64,
        at: i64,
    },
}

/// The handle of a dissolve, the one transition OpenTimelineIO names.
pub const DISSOLVE: &str = "video.transition.dissolve";

const ONE: FrameRate = FrameRate::integer(1);

/// The rate a media is counted at on a track of `kind`, how many it has, and the number of its first.
fn counted(media: &Media, kind: Kind) -> (FrameRate, Option<i64>, i64) {
    match (kind, media.pictures, media.sound) {
        (Kind::Pictures, Some(it), _) => (it.rate, it.count, media.first),
        (Kind::Sound, _, Some(it)) => {
            (FrameRate::integer(it.rate), it.count, if media.pictures.is_some() { 0 } else { media.first })
        }
        _ => (ONE, None, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame past what 64 bits count refuses the write, naming its own clip, and is never written as another. No
    /// timeline within the limits reaches it: a head within the source's seconds is at most 2^42 frames, a marker at
    /// most 2^61 and a media's first 2^41. So it is held here, frame by frame.
    #[test]
    fn a_frame_past_64_bits_refuses_the_write() {
        let timeline = Timeline::new();
        let mut it = Otio {
            timeline: &timeline,
            out: Out(String::new()),
            rates: BTreeSet::new(),
            shown: BTreeMap::new(),
            most: usize::MAX,
            full: false,
            past: false,
            refused: None,
        };
        assert_eq!(it.held(i128::from(i64::MAX)), i64::MAX);
        it.ended(ClipId(1));
        assert_eq!(it.refused, None);
        it.held(i128::from(i64::MAX) + 1);
        it.ended(ClipId(2));
        it.held(i128::from(i64::MIN) - 1);
        it.ended(ClipId(3));
        assert_eq!(it.refused, Some(TimelineError::Unwritable(ClipId(2))));
    }
}
