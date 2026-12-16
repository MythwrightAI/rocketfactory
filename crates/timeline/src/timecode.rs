//! Timecode: the label a person reads for a frame, and the frame a label names.
//!
//! A label counts whole frames a second, so at 30000/1001 it runs slower than the clock on the wall, by 3.6 seconds an
//! hour. Drop-frame keeps it in step by leaving out labels, never frames: the first two of each minute but every
//! tenth. (Four at 60000/1001, as each second has twice the frames.)

use std::fmt;

use rocketfactory_core::time::FrameRate;

/// How the frames of a sequence are labelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timecode {
    /// Labels a second: the rate, rounded.
    second: i64,
    /// Labels left out of a minute that leaves any out.
    dropped: i64,
}

/// Why a label, or a way of labelling, was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimecodeError {
    /// Drop-frame asked of a rate that does not need it.
    NoDrop,
    /// Not four numbers as a label has.
    NotALabel,
    /// Minutes, seconds or frames past what one of the next holds.
    PastOne {
        /// "minutes", "seconds" or "frames".
        what: &'static str,
        /// How many one of the next holds.
        holds: i64,
    },
    /// A label drop-frame leaves out.
    LeftOut {
        /// How many labels its minute leaves out, from the first.
        dropped: i64,
    },
}

impl fmt::Display for TimecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDrop => f.write_str(
                "Drop-frame timecode is for 30000/1001 frames a second and its multiples, and no other rate.",
            ),
            Self::NotALabel => f.write_str("A timecode is hours, minutes, seconds and frames, as 01:02:03:04."),
            Self::PastOne { what, holds } => write!(f, "A timecode's {what} run from 0 to {}.", holds - 1),
            Self::LeftOut { dropped } => write!(
                f,
                "Drop-frame timecode has no such label: each minute but every tenth leaves out its first {dropped}."
            ),
        }
    }
}

impl std::error::Error for TimecodeError {}

impl Timecode {
    /// Every label in order, at `rate`, rounded to a whole number a second and at least one.
    #[must_use]
    pub fn of(rate: FrameRate) -> Self {
        Self { second: rate.rounded().max(1), dropped: 0 }
    }

    /// Drop-frame labels, for `rate`.
    ///
    /// # Errors
    ///
    /// [`TimecodeError::NoDrop`] for any rate but 30000/1001 and its multiples.
    pub fn dropping(rate: FrameRate) -> Result<Self, TimecodeError> {
        if rate.den() != 1001 || rate.num() % 30_000 != 0 {
            return Err(TimecodeError::NoDrop);
        }
        Ok(Self { second: rate.num() / 1000, dropped: rate.num() / 15_000 })
    }

    /// Labels a second.
    #[must_use]
    pub const fn second(&self) -> i64 {
        self.second
    }

    /// Whether it leaves labels out.
    #[must_use]
    pub const fn drops(&self) -> bool {
        self.dropped != 0
    }

    /// The label of frame `frame`: `01:02:03:04`, with `;` before the frames where it is drop-frame, and `-` before
    /// the whole where the frame is below zero. Hours go on past 24, since an edit has no midnight.
    #[must_use]
    pub fn label(&self, frame: i64) -> String {
        let [hours, minutes, seconds, frames] = self.parts(frame);
        let digits = if self.second > 100 { 3 } else { 2 };
        let (sign, mark) = (if frame < 0 { "-" } else { "" }, if self.drops() { ';' } else { ':' });
        format!("{sign}{hours:02}:{minutes:02}:{seconds:02}{mark}{frames:0digits$}")
    }

    /// The hours, minutes, seconds and frames a frame is labelled with, whichever side of zero it is.
    fn parts(&self, frame: i64) -> [i128; 4] {
        let n = i128::from(frame).abs();
        let (second, dropped) = (i128::from(self.second), i128::from(self.dropped));
        let minute = second * 60;
        let ten = minute * 10 - dropped * 9;
        let (tens, rest) = (n / ten, n % ten);
        // The first minute of ten is whole; each of the nine after is short by what it leaves out.
        let short = if rest < minute { 0 } else { (rest - minute) / (minute - dropped) + 1 };
        let n = n + dropped * (9 * tens + short);
        [n / minute / 60, n / minute % 60, n / second % 60, n % second]
    }

    /// The frame labelled `to` as this labels `frame`: the same hours, minutes and seconds, and as far into the second,
    /// down to a whole frame.
    ///
    /// `to` drops labels only where this does, and then it has the label: what it drops of a minute is the same part of
    /// a second.
    pub(crate) fn carried(&self, frame: i64, to: Self) -> i64 {
        let [hours, minutes, seconds, frames] = self.parts(frame);
        let frames = frames * i128::from(to.second) / i128::from(self.second);
        let all = hours * 60 + minutes;
        let dropped = i128::from(to.dropped) * (all - all / 10);
        let n = (all * 60 + seconds) * i128::from(to.second) + frames - dropped;
        // Held to what a sequence's first frame may be, which is far within 64 bits at any rate.
        n.min(i128::from(i64::MAX)) as i64 * frame.signum()
    }

    /// The frame a label names. Either mark is taken before the frames.
    ///
    /// # Errors
    ///
    /// What is wrong with the label ([`TimecodeError`]), a label that drop-frame leaves out among it.
    pub fn frame(&self, label: &str) -> Result<i64, TimecodeError> {
        let (sign, digits) = label.strip_prefix('-').map_or((1, label), |rest| (-1, rest));
        let mut parts = [0i64; 4];
        let mut count = 0;
        for part in digits.split([':', ';']) {
            let number = !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit());
            if count == 4 || !number {
                return Err(TimecodeError::NotALabel);
            }
            parts[count] = part.parse().map_err(|_| TimecodeError::NotALabel)?;
            count += 1;
        }
        if count != 4 || digits[..digits.rfind([':', ';']).unwrap_or(0)].contains(';') {
            return Err(TimecodeError::NotALabel);
        }
        let [hours, minutes, seconds, frames] = parts;
        for (value, what, holds) in
            [(minutes, "minutes", 60), (seconds, "seconds", 60), (frames, "frames", self.second)]
        {
            if value >= holds {
                return Err(TimecodeError::PastOne { what, holds });
            }
        }
        if minutes % 10 != 0 && seconds == 0 && frames < self.dropped {
            return Err(TimecodeError::LeftOut { dropped: self.dropped });
        }
        let all = hours * 60 + minutes;
        Ok(sign * ((all * 60 + seconds) * self.second + frames - self.dropped * (all - all / 10)))
    }
}
