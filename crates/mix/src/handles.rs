//! The mixer's handles: what it offers, as the manifest lists it (docs/spec.md, How agents see the handles).
//!
//! - **A clip's gain and pan, and a crossfade**, are the timeline's: an effect of a clip, or a transition, carrying
//!   the handle's id and its setting. The mixer runs them as it mixes ([`Revision`](crate::Revision) checks their
//!   values), and here says what each takes.
//! - **The desk's commands** change a [`Desk`]: a strip's gain, pan, mute and solo by its track, and the master's
//!   gain. [`Desk::command`] runs one, written as a session's commands are, and [`Playing::command`] runs one on a
//!   desk that is playing, each fader then running to its new place.
//!
//! Every one runs on the CPU, and its work grows with the samples mixed.

use rocketfactory_audio::limits;
use rocketfactory_core::handle::{Cost, Handle, Kind, Param, ParamKind, Rung, Undo};
use rocketfactory_core::{HandleError, HandleRegistry};
use rocketfactory_timeline::TrackId;

use crate::desk::{Desk, Playing};
use crate::revision::{CROSSFADE, GAIN, PAN};

/// The handle of a strip's gain, in decibels.
pub(crate) const DESK_GAIN: &str = "audio.desk.gain";
/// The handle of a strip's balance.
pub(crate) const DESK_PAN: &str = "audio.desk.pan";
/// The handle of a strip's mute.
pub(crate) const DESK_MUTE: &str = "audio.desk.mute";
/// The handle of a strip's solo.
pub(crate) const DESK_SOLO: &str = "audio.desk.solo";
/// The handle of the master's gain, in decibels.
pub(crate) const MASTER_GAIN: &str = "audio.master.gain";

/// A gain, in decibels, as a clip's, a strip's and the master's are held.
const DECIBELS: Param = Param::scalar("gain", "Gain (dB)", limits::GAIN_MIN, limits::GAIN_MAX, 0.01, 0.0);
/// A pan, -1 left to 1 right.
const PANNED: Param = Param::scalar("pan", "Pan (-1 left to 1 right)", -1.0, 1.0, 0.01, 0.0);
/// The track a strip's command changes, by its id: always given, since no track is the usual one. An id is a whole
/// number a double holds exactly.
const TRACK: Param = Param::scalar("track", "Track (its id, always given)", 1.0, 9_007_199_254_740_991.0, 1.0, 1.0);

/// A handle of the mixer's: the fields every one shares.
const fn handle(
    id: &'static str,
    kind: Kind,
    undo: Undo,
    (title, summary): (&'static str, &'static str),
    params: &'static [Param],
) -> Handle {
    Handle {
        id,
        kind,
        title,
        summary,
        takes: &[],
        gives: None,
        params,
        rungs: &[Rung::Cpu],
        cost: Cost::PerSample,
        undo,
        cases: &[],
    }
}

/// Every handle the mixer offers, in the order of their ids.
pub const HANDLES: &[Handle] = &[
    handle(
        GAIN,
        Kind::Adjustment,
        Undo::Step,
        (
            "Clip gain",
            "Turns a clip up or down, in decibels, as an effect of the clip whose setting may be keyed; the gains of a clip and of the nested clips it is heard through add, held to -144 to +24 dB.",
        ),
        &[DECIBELS],
    ),
    handle(
        PAN,
        Kind::Adjustment,
        Undo::Step,
        (
            "Clip pan",
            "Places a mono clip between left and right at constant power, or turns down the side a stereo clip is panned away from, as an effect of the clip whose setting may be keyed; the first pan of a clip runs.",
        ),
        &[PANNED],
    ),
    handle(
        DESK_GAIN,
        Kind::Command,
        Undo::None,
        (
            "Strip gain",
            "Sets the gain of a track's strip on the desk, in decibels; a desk that is playing runs to it over a hundredth of a second.",
        ),
        &[TRACK, DECIBELS],
    ),
    handle(
        DESK_MUTE,
        Kind::Command,
        Undo::None,
        (
            "Mute the strip",
            "Mutes a track's strip on the desk, or lets it be heard again; a muted strip is not heard, soloed or not.",
        ),
        &[TRACK, Param::bool("mute", "Muted", true)],
    ),
    handle(
        DESK_PAN,
        Kind::Command,
        Undo::None,
        ("Strip pan", "Sets the balance of a track's strip on the desk, turning down the side it is panned away from."),
        &[TRACK, PANNED],
    ),
    handle(
        DESK_SOLO,
        Kind::Command,
        Undo::None,
        (
            "Solo the strip",
            "Solos a track's strip on the desk, or ends its solo; while any strip is soloed, only soloed strips are heard.",
        ),
        &[TRACK, Param::bool("solo", "Soloed", true)],
    ),
    handle(
        MASTER_GAIN,
        Kind::Command,
        Undo::None,
        ("Master gain", "Sets the gain of the whole mix, in decibels, after every strip."),
        &[DECIBELS],
    ),
    handle(
        CROSSFADE,
        Kind::Adjustment,
        Undo::Step,
        (
            "Crossfade",
            "Fades the clip before a cut out as the clip after it fades in, as a transition between them: at equal power, or in a straight line.",
        ),
        &[Param::choice("curve", "Curve", &["equal-power", "linear"], 0)],
    ),
];

/// Registers the mixer's handles: what `rocketfactory handles` and a host's palette list.
///
/// # Errors
///
/// A handle that is not well formed, or an id another engine claims.
pub fn register(registry: &mut HandleRegistry) -> Result<(), HandleError> {
    registry.register_all(HANDLES)
}

/// What a command's parameter was given as.
#[derive(Clone, Copy)]
enum Given {
    Number(f64),
    Truth(bool),
}

/// The values of `handle`'s parameters from `words`, each `name=value`: a number within the parameter's range, whole
/// where it is stepped by whole numbers, or `true` or `false`. One not given is `None`.
fn given<'w>(handle: &Handle, words: impl Iterator<Item = &'w str>) -> Result<Vec<Option<Given>>, String> {
    let id = handle.id;
    let mut values = vec![None; handle.params.len()];
    for word in words {
        let Some((name, text)) = word.split_once('=') else {
            return Err(format!("{word:?} is not a parameter: write it as name=value."));
        };
        let Some(at) = handle.params.iter().position(|param| param.name == name) else {
            return Err(format!("{id} has no parameter {name:?}."));
        };
        if values[at].is_some() {
            return Err(format!("{id}'s {name} is given twice: give it once."));
        }
        let value = match handle.params[at].kind {
            ParamKind::Scalar { min, max, step, .. } => text
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && (min..=max).contains(v) && (step.fract() != 0.0 || v.fract() == 0.0))
                .map(Given::Number),
            ParamKind::Bool { .. } => text.parse::<bool>().ok().map(Given::Truth),
            _ => None,
        };
        values[at] = Some(value.ok_or_else(|| format!("{text:?} is not a value {id}'s {name} takes."))?);
    }
    Ok(values)
}

impl Desk {
    /// Runs one of the desk's commands: a handle's id and its parameters as `name=value` words, as a session's are
    /// (`audio.desk.gain track=3 gain=-6`). A strip's command always names its track; a value not given is the
    /// handle's own: 0 dB, the middle, muted, soloed.
    ///
    /// # Errors
    ///
    /// A sentence: the id is no command of the desk's, a parameter is not the handle's or its value is not one it
    /// takes, a strip's track is not given, or the desk holds no more strips. A desk refused a command is as it was.
    pub fn command(&mut self, line: &str) -> Result<String, String> {
        let mut words = line.split_whitespace();
        let Some(id) = words.next() else { return Err("A command names a handle, and this one is empty.".to_owned()) };
        let desk = [DESK_GAIN, DESK_PAN, DESK_MUTE, DESK_SOLO, MASTER_GAIN];
        let Some(handle) = HANDLES.iter().find(|handle| handle.id == id && desk.contains(&handle.id)) else {
            return Err(format!("{id} is no command of the desk's: the manifest lists what it offers."));
        };
        let values = given(handle, words)?;
        let value = |name: &str| handle.params.iter().position(|param| param.name == name).and_then(|at| values[at]);
        let number = |name: &str| match value(name) {
            Some(Given::Number(number)) => number,
            _ => 0.0,
        };
        let truth = |name: &str| !matches!(value(name), Some(Given::Truth(false)));
        if id == MASTER_GAIN {
            let gain = number("gain");
            self.set_master(gain).map_err(|error| error.to_string())?;
            return Ok(format!("Set the master to {gain} dB."));
        }
        let Some(Given::Number(track)) = value("track") else {
            return Err(format!("{id} changes one track's strip: give its track, as track=3."));
        };
        let track = TrackId(track as u64);
        let (done, said) = match id {
            DESK_GAIN => (self.set_gain(track, number("gain")), format!("to {} dB", number("gain"))),
            DESK_PAN => (self.set_pan(track, number("pan")), format!("to a pan of {}", number("pan"))),
            DESK_MUTE => {
                (self.set_mute(track, truth("mute")), format!("{}muted", if truth("mute") { "" } else { "not " }))
            }
            _ => (self.set_solo(track, truth("solo")), format!("{}soloed", if truth("solo") { "" } else { "not " })),
        };
        done.map_err(|error| error.to_string())?;
        Ok(format!("Set the strip of {track} {said}."))
    }
}

impl Playing {
    /// Runs one of the desk's commands ([`Desk::command`]) on the desk that is playing: from the first frame mixed
    /// after it, every fader it moves runs to its new place.
    ///
    /// # Errors
    ///
    /// What [`Desk::command`] refuses, the desk then playing on as it was.
    pub fn command(&mut self, line: &str) -> Result<String, String> {
        let mut desk = self.desk().clone();
        let said = desk.command(line)?;
        self.set(desk).map_err(|error| error.to_string())?;
        Ok(said)
    }
}
