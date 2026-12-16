//! A clip: a stretch of a source, and how it is run through.

use std::sync::Arc;

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;

use crate::clock::check_rate;
use crate::{ClipId, Clock, LinkId, MediaId, SequenceId, Speed, TimelineError, limits};

/// What a clip shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// A media of the timeline.
    Media(MediaId),
    /// Another sequence of the timeline, as it stands: pictures on a track of pictures, sound on one of sound.
    Sequence(SequenceId),
}

/// A clip, as a plain value. A timeline hands its clips out to be read and never to be written, so one is changed by
/// laying another.
///
/// A clip has a time of its own, in ticks of its sequence's clock, whose zero shows the source at [`Clip::start`].
/// What is on screen is the stretch of it from [`Clip::head`] of [`Clip::length`] ticks. **So a trim changes the head
/// and the length and never the source's instant**: no number of trims makes it any longer to write, and a trim put
/// back is the clip as it was. The places of a [`Ramp`](crate::Ramp) are in that time too, and no trim moves them
/// against the picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    /// What it is known by; 0 to be given one as it is laid.
    pub id: ClipId,
    /// What a person calls it.
    pub name: Arc<str>,
    /// What it shows.
    pub source: Source,
    /// The source's instant at the clip's zero, counted from the source's first frame or sample.
    pub start: RationalTime,
    /// Where in the clip's own time it starts to show, in ticks; below zero where it was drawn out past its zero.
    pub head: i64,
    /// How long it shows for, in ticks.
    pub length: i64,
    /// How fast it runs.
    pub speed: Speed,
    /// Whether it is shown at all.
    pub enabled: bool,
    /// What it is linked with: every clip of its sequence that carries the same.
    pub link: Option<LinkId>,
}

impl Clip {
    /// A clip of `source` from `start`, `length` ticks long, at the source's own speed.
    #[must_use]
    pub fn new(source: Source, start: RationalTime, length: i64) -> Self {
        Self {
            id: ClipId(0),
            name: "".into(),
            source,
            start,
            head: 0,
            length,
            speed: Speed::default(),
            enabled: true,
            link: None,
        }
    }

    /// The same, at `speed`.
    #[must_use]
    pub fn with_speed(self, speed: Speed) -> Self {
        Self { speed, ..self }
    }

    /// The same, called `name`.
    #[must_use]
    pub fn named(self, name: &str) -> Self {
        Self { name: name.into(), ..self }
    }

    /// The same, showing from `head` of its own time for `length` ticks: what a trim does.
    #[must_use]
    pub fn trimmed(self, head: i64, length: i64) -> Self {
        Self { head, length, ..self }
    }

    /// The frame of the source on screen `into` ticks after the clip starts, counted at `asked` from the source's
    /// first: the one that holds the source instants just after that moment.
    ///
    /// `asked` is whatever the source is counted in: its frames, its samples, or the ticks its file keeps time in,
    /// for a source whose frames have no one rate. Nothing is rounded on the way to the answer.
    ///
    /// # Errors
    ///
    /// [`TimelineError::Rate`] for an `asked` past [`limits::ASKED`], [`TimelineError::Length`] for a moment or a
    /// head past [`limits::TICKS`], and what is wrong with the clip's start or speed where it is past its limits.
    pub fn place(&self, clock: Clock, into: i64, asked: FrameRate) -> Result<i64, TimelineError> {
        if asked.num() > limits::ASKED || asked.den() > limits::RATE_DENOMINATOR {
            return Err(TimelineError::Rate);
        }
        if self.head.saturating_abs() > limits::TICKS || into.saturating_abs() > limits::TICKS {
            return Err(TimelineError::Length);
        }
        self.speed.check(self.start)?;
        Ok(self.speed.place(self.start.reduced(), clock.hz(), self.head + into, asked))
    }

    /// The clip at another speed, its head showing what it showed. Its zero moves to its head.
    ///
    /// The source's instant at the head becomes the clip's start. Written exactly it divides by the sequence's rate and
    /// the old speed's denominator, so speeds in tenths of a percent keep it within [`limits::SOURCE_RATE`] however
    /// often they change. Where it would pass that, or come out of a ramp at a fraction past it, it is put back to the
    /// start of the frame of the source that the head shows, counted at `own`, the source's own rate. The frame at the
    /// head is then the same, and the second value is true, so it can be said.
    ///
    /// # Errors
    ///
    /// What [`Clip::place`] refuses, and [`TimelineError::Speed`] for a speed past its limits.
    pub fn sped(&self, clock: Clock, speed: Speed, own: FrameRate) -> Result<(Self, bool), TimelineError> {
        check_rate(own)?;
        let shown = self.place(clock, 0, own)?;
        let exact = self.speed.instant(self.start.reduced(), clock.hz(), self.head);
        let start = exact.unwrap_or_else(|| own.frame_time(shown).reduced());
        speed.check(start)?;
        Ok((Self { start, head: 0, speed, ..self.clone() }, exact.is_none()))
    }
}
