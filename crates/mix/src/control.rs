//! What a voice's gains, pans and crossfades come to: factors at the two ends of each 32-sample interval of the absolute
//! grid, and a law for each transition on its path.
//!
//! - **Gains** add in decibels down a path, the gains of one clip among them. A value between keys past what a gain may
//!   be is held to it, as is the sum, and each hold is said.
//! - **One pan a clip**: the first that is on. A mono leaf is panned at its own clip, a stereo one balanced; each
//!   nested clip above balances the stereo it makes. A value between keys past -1 or 1 is held, and said.
//! - The laws are worked out at the interval's two ends, and the voice's whole left and right factors, gains and pans
//!   together, are interpolated between them a sample at a time.
//! - **A crossfade's** law is kept at every sample, from where in it the sample's middle stands, the fraction carried
//!   down counted: equal power (`√t`) or linear. A transition the mixer does not know is the cut it stands on.

use std::sync::Arc;

use rocketfactory_audio::laws;
use rocketfactory_timeline::{ClipId, Setting, TimelineError};

use crate::pass::Pass;
use crate::report::What;
use crate::revision::{self, CROSSFADE, GAIN, PAN};
use crate::voice::{Bound, Voice};

/// How a voice in a transition is weighed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Law {
    /// `√t` arriving, `√(1 − t)` leaving: the power is constant.
    EqualPower,
    /// `t` arriving, `1 − t` leaving.
    Linear,
    /// The cut the transition stands on: what leaves is heard before it, what arrives from it. The cut is this far
    /// through the transition.
    Cut(f64),
}

impl Law {
    /// The weight of a voice `done` of the way through, leaving or arriving.
    pub(crate) fn weight(self, done: f64, leaves: bool) -> f64 {
        let t = if leaves { 1.0 - done } else { done };
        match self {
            Self::EqualPower => t.sqrt(),
            Self::Linear => t,
            Self::Cut(at) => f64::from(u8::from((done < at) == leaves)),
        }
    }
}

/// A transition on a voice's path: at which level, whether its clip leaves, and its law.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fade {
    pub(crate) level: usize,
    pub(crate) leaves: bool,
    pub(crate) law: Law,
}

/// A voice's factors over one interval: left and right at its two ends, and its transitions.
#[derive(Clone, Debug)]
pub(crate) struct Factors {
    pub(crate) ends: [(f64, f64); 2],
    pub(crate) fades: Vec<Fade>,
}

impl Factors {
    /// The left and right factors `w` of the way through the interval.
    pub(crate) fn at(&self, w: f64) -> (f64, f64) {
        let ([a, b], [c, d]) = ([self.ends[0].0, self.ends[1].0], [self.ends[0].1, self.ends[1].1]);
        (a + (b - a) * w, c + (d - c) * w)
    }
}

/// What a voice of `channels` channels is weighed by over the interval its [`Bound`] is of, each effect visited and
/// each setting read paid for at `pass`, what is held or not run said there, met at `first`.
pub(crate) fn factors(
    pass: &mut Pass<'_, '_>,
    voice: &Voice<'_>,
    bound: &Bound,
    channels: usize,
    first: i64,
) -> Result<Factors, TimelineError> {
    let mut ends = [(0.0, 0.0); 2];
    for (end, factors) in ends.iter_mut().enumerate() {
        let (mut decibels, mut pans) = (0.0, Vec::new());
        for (level, places) in voice.levels.iter().zip(&bound.ends) {
            pass.unknown(level.clip.id, first)?;
            let own = level.clip.head + level.ticks(places[end])?.0 - level.starts;
            let (gain, pan) = settings(pass, level.clip.id, &level.clip.effects, own, first)?;
            decibels += gain;
            pans.push(pan);
        }
        let leaf = voice.clip().id;
        let held = hold(pass, leaf, "gain down the path", decibels, GAIN, first)?;
        let gain = laws::gain(held).map_err(|_| TimelineError::NotANumber)?;
        let last = pans.len() - 1;
        let law = if channels == 1 { laws::pan } else { laws::balance };
        let (mut left, mut right) = law(pans[last]).map_err(|_| TimelineError::NotANumber)?;
        for &pan in pans[..last].iter().rev() {
            let (l, r) = laws::balance(pan).map_err(|_| TimelineError::NotANumber)?;
            (left, right) = (left * l, right * r);
        }
        *factors = (left * gain, right * gain);
    }
    let mut fades = Vec::new();
    for (index, level) in voice.levels.iter().enumerate() {
        let Some(cross) = level.cross else { continue };
        let transition = cross.transition;
        let cut = Law::Cut(transition.before as f64 / transition.length() as f64);
        let law = if &*transition.handle == CROSSFADE {
            let mut law = Law::EqualPower;
            for (name, setting) in &transition.settings {
                pass.setting()?;
                match (&**name, setting) {
                    ("curve", Setting::Text(curve)) if &**curve == "equal-power" => law = Law::EqualPower,
                    ("curve", Setting::Text(curve)) if &**curve == "linear" => law = Law::Linear,
                    _ => {
                        let what =
                            What::UnknownSetting { handle: Arc::clone(&transition.handle), setting: Arc::clone(name) };
                        pass.note(level.clip.id, what, first)?;
                        if &**name == "curve" {
                            law = cut;
                        }
                    }
                }
            }
            law
        } else {
            pass.note(level.clip.id, What::NotRun { handle: Arc::clone(&transition.handle) }, first)?;
            cut
        };
        fades.push(Fade { level: index, leaves: cross.leaves, law });
    }
    Ok(Factors { ends, fades })
}

/// One clip's gain, in decibels, and its pan, at `own` ticks of its own time.
fn settings(
    pass: &mut Pass<'_, '_>,
    clip: ClipId,
    effects: &[rocketfactory_timeline::Effect],
    own: i64,
    first: i64,
) -> Result<(f64, f64), TimelineError> {
    let (mut gain, mut pan) = (0.0, None);
    for effect in effects {
        pass.effect()?;
        if !effect.enabled {
            continue;
        }
        let handle = &effect.handle;
        let known = &**handle == GAIN || (&**handle == PAN && pan.is_none());
        if !known {
            pass.note(clip, What::NotRun { handle: Arc::clone(handle) }, first)?;
            continue;
        }
        // The one known setting, by its name: a setting the effect does not know was found as the revision was handed
        // over, and is said once a call ([`Pass::unknown`]), never looked at here.
        let name = if &**handle == GAIN { "gain" } else { "pan" };
        let mut panned = 0.0;
        if let Some(param) = effect.params.get(name) {
            pass.setting()?;
            // A value not a number was found as the revision was handed over, and the clip is not heard.
            if let Setting::Number(value) = param.at(own) {
                if &**handle == GAIN {
                    gain += hold(pass, clip, "gain", value, GAIN, first)?;
                } else {
                    panned = hold(pass, clip, "pan", value, PAN, first)?;
                }
            }
        }
        if &**handle == PAN {
            pan = Some(panned);
        }
    }
    Ok((gain, pan.unwrap_or(0.0)))
}

/// `value` held to what `handle`'s setting may be, the hold said.
fn hold(
    pass: &mut Pass<'_, '_>,
    clip: ClipId,
    setting: &'static str,
    value: f64,
    handle: &str,
    first: i64,
) -> Result<f64, TimelineError> {
    let name = if handle == GAIN { "gain" } else { "pan" };
    let (low, high) = revision::range(handle, name).unwrap_or((value, value));
    if (low..=high).contains(&value) {
        return Ok(value);
    }
    pass.note(clip, What::Held { setting, value }, first)?;
    Ok(value.clamp(low, high))
}
