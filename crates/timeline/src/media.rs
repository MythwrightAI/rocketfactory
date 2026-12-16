//! What a timeline knows of a file: what it has, and never the file.

use std::sync::Arc;

use rocketfactory_core::time::FrameRate;

use crate::clock::check_rate;
use crate::{TimelineError, limits};

/// The pictures a media has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pictures {
    /// Frames a second; for a file whose frames have no one rate, the one it is to be counted at.
    pub rate: FrameRate,
    /// How many there are, or `None` for a still or a colour, which never ends and has no start.
    pub count: Option<i64>,
}

/// The sound a media has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sound {
    /// Samples a second.
    pub rate: i64,
    /// How many there are, or `None` for a tone or silence, which never ends and has no start.
    pub count: Option<i64>,
}

/// A media: something outside the timeline with pictures, sound or both, their first frame and first sample at its
/// instant zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Media {
    /// What a person calls it.
    pub name: Arc<str>,
    /// Where it is, in the words of whoever opens it. Nothing here reads it.
    pub target: Arc<str>,
    /// Its pictures.
    pub pictures: Option<Pictures>,
    /// Its sound.
    pub sound: Option<Sound>,
    /// The number of its first frame by its own timecode, for labels alone.
    pub first: i64,
}

impl Media {
    /// Media of `count` frames at `rate`, and no sound.
    #[must_use]
    pub fn of_pictures(name: &str, rate: FrameRate, count: Option<i64>) -> Self {
        let pictures = Some(Pictures { rate, count });
        Self { name: name.into(), target: "".into(), pictures, sound: None, first: 0 }
    }

    /// Media of `count` samples at `rate`, and no pictures.
    #[must_use]
    pub fn of_sound(name: &str, rate: i64, count: Option<i64>) -> Self {
        Self { name: name.into(), target: "".into(), pictures: None, sound: Some(Sound { rate, count }), first: 0 }
    }

    /// The same, with this sound beside its pictures.
    #[must_use]
    pub fn with_sound(self, rate: i64, count: Option<i64>) -> Self {
        Self { sound: Some(Sound { rate, count }), ..self }
    }

    pub(crate) fn check(&self) -> Result<(), TimelineError> {
        check_text(&self.name)?;
        check_text(&self.target)?;
        if let Some(pictures) = self.pictures {
            check_rate(pictures.rate)?;
        }
        if self.sound.is_some_and(|sound| sound.rate < 1 || sound.rate > limits::RATE) {
            return Err(TimelineError::Rate);
        }
        let counts = [self.pictures.and_then(|it| it.count), self.sound.and_then(|it| it.count)];
        if counts.into_iter().flatten().any(|count| !(1..=limits::TICKS).contains(&count))
            || self.first.saturating_abs() > limits::TICKS
        {
            return Err(TimelineError::Length);
        }
        Ok(())
    }
}

/// Holds a name, or a place, to its bytes.
pub(crate) fn check_text(text: &str) -> Result<(), TimelineError> {
    if text.len() > limits::TEXT {
        return Err(TimelineError::TooMany { what: "bytes in a name or a place", limit: limits::TEXT as u64 });
    }
    Ok(())
}
