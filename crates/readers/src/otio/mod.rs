//! A timeline in the shape of OpenTimelineIO's schema, as the timeline crate writes one ([`Timeline::to_otio`]) or as
//! another tool does, read back.
//!
//! Tracks, clips, gaps, transitions, markers, nested stacks and constant speeds are read. What else a file holds is passed
//! over and said ([`Unread`]): a thing of a schema not read here, a track's own range or effects, other tools' metadata,
//! a time that falls between two ticks and is rounded. Rates written as floats are taken back to the exact ones: by the
//! list the timeline crate writes beside them, or else to a whole number, to a fraction the float is to within its last
//! digits, or to so many thousand over 1001. A rate none of these holds is refused.
//!
//! **Media are joined within a kind.** Two references of pictures to one target and name are one media only where they
//! say the same rate, first frame and count, and so with sound; else each is a media of its own. Sound joins the first
//! media of its target and name in the file whose sound is not yet said, so one file's pictures and its own sound stay
//! one media. A reference with no range of its own counts from the first of a sibling of its rate, where there is one.
//!
//! Every number is worked out as an exact fraction, each step checked ([`numbers`]), and everything kept is charged
//! before it is kept, as the document's own reader charges it, what is said of what was not read among it. What is read
//! is made into a timeline's parts and held to every check a timeline has, once ([`Timeline::from_parts`]).

mod build;
mod numbers;
mod parse;
#[cfg(test)]
mod tests;

use std::fmt;

use rocketfactory_core::{Format, identify};
use rocketfactory_timeline::{Parts, SequenceId, Timeline, limits};

use crate::ReadError;
use crate::error::within;
use crate::json::{Json, Most};
use crate::timeline::TimelineLimits;

const FORMAT: &str = "a timeline in OpenTimelineIO's shape";

/// How deep things may be within each other: a stack within a track within a stack, for every sequence there may be
/// within another, and their clips, references, ranges and times.
const DEEP: usize = 4 * limits::DEPTH + 8;

/// Something a file holds that was not read as it is, said beside the timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// A thing of a schema nothing here reads, passed over; where it had a length on a track, a gap stands for it.
    Schema(String),
    /// A time that falls between two ticks of its sequence's clock, or a length between two frames, put to the nearest.
    Rounded(&'static str),
    /// Markers of a clip that does not run at its source's own speed.
    ClipMarkers(String),
    /// What the file does not say and was taken as the usual.
    Guessed(&'static str),
    /// A clip that shows nothing that is read: a gap of its length stands for it where it has one.
    NoSource {
        /// The clip's name.
        clip: String,
        /// Whether a gap stands for it.
        gap: bool,
    },
    /// A transition into a clip that is not read, left out with it.
    Transition(String),
    /// What a track, or the stack of the whole, says of itself that is not read: its own range, effects or markers.
    Own {
        /// What it is.
        what: &'static str,
        /// Whose: the track's name, or the stack's.
        of: String,
    },
    /// Sound counted in frames, not samples, which is not read as sound.
    Frames(String),
    /// Metadata of other tools, wherever it is, passed over.
    Metadata,
    /// A transition, by its name, after no clip it can close, and before none it opens, left out.
    Unattached(String),
    /// The media references of a clip beside the one it shows, passed over.
    References {
        /// The clip's name.
        clip: String,
        /// How many there are beside it.
        more: u64,
    },
    /// A dissolve, by its type, whose own name is another: read as a dissolve, its name not kept.
    DissolveName(String),
    /// A time warp or freeze of a clip, by the clip's name, switched off: left out.
    WarpOff(String),
    /// The stack of the whole, by its name, switched off: read as on.
    StackOff(String),
    /// A clip whose active reference is named by a key it has no reference of: its first is shown.
    Active {
        /// The clip's name.
        clip: String,
        /// The key it names.
        key: String,
    },
}

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Schema(schema) => write!(f, "A thing of the schema \"{}\" is not read.", schema.escape_debug()),
            Self::Rounded(what) => write!(f, "{what} falls between two ticks of its clock, and is put to the nearest."),
            Self::ClipMarkers(clip) => write!(
                f,
                "The markers of the clip \"{}\" are not read, since it does not run at its source's own speed.",
                clip.escape_debug()
            ),
            Self::Guessed(what) => write!(f, "The file does not say {what}, and the usual one is taken."),
            Self::NoSource { clip, gap: true } => {
                write!(f, "The clip \"{}\" shows nothing that is read, and a gap stands for it.", clip.escape_debug())
            }
            Self::NoSource { clip, gap: false } => write!(
                f,
                "The clip \"{}\" shows nothing that is read and says no length, so nothing stands for it.",
                clip.escape_debug()
            ),
            Self::Transition(clip) => write!(
                f,
                "The transition into the clip \"{}\" is left out, since that clip is not read.",
                clip.escape_debug()
            ),
            Self::Own { what, of } => {
                let are = if what.ends_with('s') { "are" } else { "is" };
                write!(f, "The {what} of \"{}\" {are} not read.", of.escape_debug())
            }
            Self::Frames(clip) => write!(
                f,
                "The sound of the clip \"{}\" is counted in frames, not samples, and is not read.",
                clip.escape_debug()
            ),
            Self::Metadata => write!(f, "Metadata of other tools is passed over."),
            Self::Unattached(name) => write!(
                f,
                "The transition \"{}\" closes no clip just before it and opens none just after, and is left out.",
                name.escape_debug()
            ),
            Self::References { clip, more } => write!(
                f,
                "The clip \"{}\" has {more} media references beside the one it shows, which are passed over.",
                clip.escape_debug()
            ),
            Self::DissolveName(name) => write!(
                f,
                "The dissolve named \"{}\" is read as a dissolve, and its name is not kept.",
                name.escape_debug()
            ),
            Self::WarpOff(clip) => {
                write!(f, "A time warp of the clip \"{}\" is switched off, and is left out.", clip.escape_debug())
            }
            Self::StackOff(stack) => write!(
                f,
                "The stack \"{}\" is switched off, which is not read: it is read as on.",
                stack.escape_debug()
            ),
            Self::Active { clip, key } => write!(
                f,
                "The clip \"{}\" shows the reference \"{}\", which it does not have, so its first is shown.",
                clip.escape_debug(),
                key.escape_debug()
            ),
        }
    }
}

/// The timeline in a file, the sequence its top stack is, and what was not read as it is.
///
/// # Errors
///
/// [`ReadError::NotAllowed`] for a file on no signature of the allowlist, [`ReadError::NotOfKind`] for one of another
/// kind, and what is wrong with the first thing in it that is.
pub fn read(bytes: &[u8]) -> Result<(Timeline, SequenceId, Vec<Unread>), ReadError> {
    read_within(bytes, &TimelineLimits::DEFAULT)
}

/// [`read`], held to other limits than the usual.
///
/// # Errors
///
/// As [`read`].
pub fn read_within(bytes: &[u8], limits: &TimelineLimits) -> Result<(Timeline, SequenceId, Vec<Unread>), ReadError> {
    let (parts, id, unread, _, _) = parts(bytes, limits)?;
    let timeline = Timeline::from_parts(parts).map_err(ReadError::Timeline)?;
    Ok((timeline, id, unread))
}

/// What a file says, as the parts of a timeline, its top sequence, what was not read, the bytes charged for it and the
/// steps taken.
fn parts(bytes: &[u8], limits: &TimelineLimits) -> Result<(Parts, SequenceId, Vec<Unread>, u64, u64), ReadError> {
    if identify(bytes).map_err(ReadError::NotAllowed)? != Format::Interchange {
        return Err(ReadError::NotOfKind { wanted: FORMAT });
    }
    within("bytes", u64::try_from(bytes.len()).ok(), limits.bytes)?;
    let mut json = Json::new(bytes, FORMAT, Most { text: limits::TEXT, names: 1 << 16, kept: limits.kept })?;
    let top = parse::thing(&mut json, 0)?;
    json.end()?;
    if !top.schema.starts_with("Timeline.") {
        return Err(ReadError::NotOfKind { wanted: FORMAT });
    }
    build::Build::new(json).timeline(&top)
}
