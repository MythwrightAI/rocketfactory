//! A clip: a stretch of a source, and how it is run through.

use std::sync::Arc;

use rocketfactory_core::RationalTime;
use rocketfactory_core::time::FrameRate;

use crate::clock::check_rate;
use crate::speed::moved;
use crate::{ClipId, Clock, Effect, LinkId, Marker, MediaId, SequenceId, Speed, TimelineError, Transition, limits};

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
#[derive(Clone, Debug, PartialEq)]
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
    /// The transition at its start: from the clip before it, or from nothing.
    pub opens: Option<Transition>,
    /// The transition at its end, out to nothing. One into the clip after it is that clip's.
    pub closes: Option<Transition>,
    /// Its markers, in the order of their places in its own time; those outside what it shows are kept.
    pub markers: Arc<[Marker]>,
    /// What is done to what it shows, the first first.
    pub effects: Arc<[Effect]>,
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
            opens: None,
            closes: None,
            markers: Arc::default(),
            effects: Arc::default(),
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

    /// The clip at another speed, showing at its head the frame it showed; its zero moves to its head, and its
    /// markers and its keys stay as far into it as they were. Two cases are their own:
    /// - turned about, it starts from where it ended, so it shows the same stretch the other way, its last frame first.
    ///   It is turned where it ran one way at its head and at its end, and is to begin the other way;
    /// - given a ramp where it has one, its zero stays, and the new speeds are at places in the same time.
    ///
    /// The source's instant there becomes the clip's start. Written exactly it divides by the sequence's rate and the
    /// old speed's denominator, so speeds in tenths of a percent keep it within [`limits::SOURCE_RATE`] however often
    /// they change. Where it would pass that, or come out of a ramp at a fraction past it, it is put to the start of the
    /// frame of the source that is to be shown, counted at `own`, the source's own rate, or to that frame's end where it
    /// is then run backwards. Where the clip stood still there, or stands still from there, it is put there too if the
    /// instant would show another frame: which side of a boundary a freeze shows is by how it was come to, and the
    /// instant does not say. The second value is true where it was put, so it can be said.
    ///
    /// One frame may be another for it: a ramp that turns about within the clip and is at a boundary at its head keeps
    /// the instant, and shows the frame on the side it is now to run to.
    ///
    /// # Errors
    ///
    /// What [`Clip::place`] refuses, and [`TimelineError::Speed`] for a speed past its limits.
    pub fn sped(&self, clock: Clock, speed: Speed, own: FrameRate) -> Result<(Self, bool), TimelineError> {
        let (clip, about) = self.leads(clock, 0, &speed, own)?;
        Ok((clip, about.was_put()))
    }

    /// [`Clip::sped`] for a clip that starts at `start` of its sequence, and what those linked with it go by.
    pub(crate) fn leads(
        &self,
        clock: Clock,
        start: i64,
        speed: &Speed,
        own: FrameRate,
    ) -> Result<(Self, About), TimelineError> {
        check_rate(own)?;
        speed.check(self.start)?;
        if matches!((&self.speed, speed), (Speed::Ramp(_), Speed::Ramp(_))) {
            let zero = start - self.head;
            return Ok((Self { speed: speed.clone(), ..self.clone() }, About { moment: zero, zero, put: Put::Not }));
        }
        let (first, last) = (self.speed.way(self.head), self.speed.way(self.head + self.length - 1));
        let turned = first == last && first * speed.way(0) < 0;
        let moment = start + if turned { self.length } else { 0 };
        let at = self.head + moment - start;
        let shown = self.place(clock, 0, own)?;
        let shown = if turned { self.speed.ended(self.start.reduced(), clock.hz(), at, own, first) } else { shown };
        let exact = self.speed.instant(self.start.reduced(), clock.hz(), at);
        // Which side of a boundary is shown is for the speed to say, so it is asked and not worked out again here.
        let from = |instant| self.with_zero(start, start, instant, speed);
        let shows = |instant: &RationalTime| from(*instant).place(clock, 0, own) == Ok(shown);
        let still = first == 0 || speed.way(0) == 0;
        let kept = exact.filter(|exact| !still || shows(exact));
        let edges = [shown, shown.saturating_add(1)].map(|frame| own.frame_time(frame).reduced());
        let instant = kept.or_else(|| edges.into_iter().find(shows)).unwrap_or(edges[0]);
        speed.check(instant)?;
        let put = match (kept, exact) {
            (Some(_), _) => Put::Not,
            (None, Some(exact)) => Put::By(instant.minus(exact)),
            (None, None) => Put::Fine(FINE.ticks(instant) - self.fine(clock, at)),
        };
        Ok((from(instant).with_keys(self.head)?, About { moment, zero: start, put }))
    }

    /// The clip at another speed beside one it is linked with that was changed about a moment: worked out from where it is
    /// itself in its source at that moment, put by as much as the other was, with its zero where the other's is. So the
    /// two are as far from each other in their sources as they were, at every moment. The second value is true where its
    /// own place could not be written exactly, or was put.
    pub(crate) fn follows(
        &self,
        clock: Clock,
        start: i64,
        speed: &Speed,
        about: &About,
    ) -> Result<(Self, bool), TimelineError> {
        speed.check(self.start)?;
        let at = self.head + about.moment - start;
        if at.saturating_abs() > limits::TICKS {
            return Err(TimelineError::Length);
        }
        let exact = self.speed.instant(self.start.reduced(), clock.hz(), at).and_then(|exact| match about.put {
            Put::Not => Some(exact),
            Put::By(by) => moved(exact, by.value().into(), by.rate().into()),
            Put::Fine(_) => None,
        });
        let instant = exact.unwrap_or_else(|| {
            let put = match about.put {
                Put::Not => 0,
                Put::By(by) => FINE.ticks(by),
                Put::Fine(ticks) => ticks,
            };
            RationalTime::new(self.fine(clock, at) + put, FINE.0).reduced()
        });
        speed.check(instant)?;
        let rounded = exact.is_none() || about.put != Put::Not;
        let clip = self.with_zero(start, about.zero, instant, speed);
        Ok((clip.with_keys(self.head + about.zero - start)?, rounded))
    }

    /// Where it is in its source at `at` of its own time, in ticks of [`FINE`].
    fn fine(&self, clock: Clock, at: i64) -> i64 {
        // Running forwards it is the tick begun, whichever way it runs.
        self.speed.ended(self.start.reduced(), clock.hz(), at, FrameRate::integer(FINE.0), -1)
    }

    /// The clip with the keys of its effects `by` ticks earlier in its own time, where its zero has gone `by` later.
    fn with_keys(self, by: i64) -> Result<Self, TimelineError> {
        let effects = self.effects.iter().map(|it| it.moved(&mut |keys| keys.back(by))).collect::<Result<_, _>>()?;
        Ok(Self { effects, ..self })
    }

    /// The clip, which starts at `start` of its sequence, with its zero at `zero` of it, where its source is at `instant`.
    fn with_zero(&self, start: i64, zero: i64, instant: RationalTime, speed: &Speed) -> Self {
        let by = self.head + zero - start;
        let markers = self.markers.iter().map(|it| Marker { at: it.at - by, ..it.clone() }).collect();
        Self { start: instant, head: start - zero, speed: speed.clone(), markers, ..self.clone() }
    }
}

/// What a change of a clip's speed was worked out about, for those linked with it.
pub(crate) struct About {
    /// The moment of the sequence at which both are asked where they are in their sources.
    moment: i64,
    /// Where in the sequence the new zero is.
    zero: i64,
    put: Put,
}

impl About {
    pub(crate) fn was_put(&self) -> bool {
        self.put != Put::Not
    }
}

/// How far a clip was put from its exact place, to the edge of a frame.
#[derive(Clone, Copy, PartialEq)]
enum Put {
    Not,
    By(RationalTime),
    /// From a place that could not be written, in ticks of [`FINE`].
    Fine(i64),
}

/// The rate a place is kept at that cannot be written exactly: a sixteen millionth of a second.
struct Fine(i64);

const FINE: Fine = Fine(limits::ASKED);

impl Fine {
    /// An instant's tick, down to a whole one.
    fn ticks(&self, instant: RationalTime) -> i64 {
        let instant = instant.reduced();
        (i128::from(instant.value()) * i128::from(self.0)).div_euclid(i128::from(instant.rate())) as i64
    }
}
