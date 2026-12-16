//! Effects: what is done to what a clip shows, as a handle's id and its settings.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::keys::ONE_KIND;
use crate::media::check_text;
use crate::{EffectId, Key, Keys, Setting, TimelineError, limits};

/// What a parameter of an effect is.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    /// The same all along the clip.
    Fixed(Setting),
    /// Changing along it.
    Keyed(Keys),
}

impl Param {
    /// What it is at `at` ticks of the clip's own time.
    #[must_use]
    pub fn at(&self, at: i64) -> Setting {
        match self {
            Self::Fixed(setting) => setting.clone(),
            Self::Keyed(keys) => keys.at(at),
        }
    }
}

/// An effect on a clip.
///
/// It is data: the id of a handle an engine offers ([`rocketfactory_core::handle`]) and settings by the names of its
/// parameters. The timeline says what they are at a frame and never runs one, nor knows which handles there are. So
/// what a clip's opacity or its place on the canvas is, is an effect too.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    /// What it is known by on its clip; 0 to be given one as it is put. Both halves of a split clip keep it.
    pub id: EffectId,
    /// The handle's id, as `raster.adjust.curves`.
    pub handle: Arc<str>,
    /// Whether it is applied.
    pub enabled: bool,
    /// Its parameters by name; one left out is as the handle has it.
    pub params: BTreeMap<Arc<str>, Param>,
}

impl Effect {
    /// The effect of `handle`, its parameters as the handle has them.
    #[must_use]
    pub fn new(handle: &str) -> Self {
        Self { id: EffectId(0), handle: handle.into(), enabled: true, params: BTreeMap::new() }
    }

    /// The same, with a parameter set.
    #[must_use]
    pub fn with(mut self, name: &str, param: Param) -> Self {
        self.params.insert(name.into(), param);
        self
    }

    pub(crate) fn check(&self) -> Result<(), TimelineError> {
        check_text(&self.handle)?;
        check_names(self.params.keys(), self.params.len())?;
        self.params.values().try_for_each(|param| match param {
            // Keys were checked as they were made.
            Param::Keyed(_) => Ok(()),
            Param::Fixed(setting) => setting.checked().map(|_| ()),
        })
    }

    /// The same, each setting in its one spelling, made in place: nothing is copied.
    ///
    /// # Errors
    ///
    /// What is wrong with a setting.
    pub fn tidy(mut self) -> Result<Self, TimelineError> {
        for param in self.params.values_mut() {
            if let Param::Fixed(setting) = param {
                *setting = setting.checked()?;
            }
        }
        Ok(self)
    }

    /// Whether each setting is in its one spelling already. Keys always are, being checked as they are made.
    pub(crate) fn spelled(&self) -> bool {
        self.params.values().all(|param| match param {
            Param::Fixed(setting) => setting.spelled(),
            Param::Keyed(_) => true,
        })
    }

    /// With the keys of each setting sent through `to`.
    pub(crate) fn moved(
        &self,
        to: &mut impl FnMut(&Keys) -> Result<Keys, TimelineError>,
    ) -> Result<Self, TimelineError> {
        let mut sent = |param: &Param| match param {
            Param::Keyed(keys) => to(keys).map(Param::Keyed),
            Param::Fixed(_) => Ok(param.clone()),
        };
        let params = self.params.iter().map(|(name, param)| Ok((Arc::clone(name), sent(param)?)));
        Ok(Self { params: params.collect::<Result<_, TimelineError>>()?, ..self.clone() })
    }

    /// Puts a key on a parameter, which was fixed or not set until then, or not.
    pub(crate) fn key(&mut self, name: &Arc<str>, key: Key) -> Result<(), TimelineError> {
        let keys = match self.params.get(name) {
            Some(Param::Keyed(keys)) => keys.with(key)?,
            Some(Param::Fixed(was)) if !was.alike(&key.value) => return Err(TimelineError::Keys(ONE_KIND)),
            _ => Keys::new(&[key])?,
        };
        self.params.insert(Arc::clone(name), Param::Keyed(keys));
        Ok(())
    }

    /// Takes a key off a parameter. The last leaves it fixed as that was.
    pub(crate) fn unkey(&mut self, name: &Arc<str>, at: i64) -> Result<(), TimelineError> {
        let none = || TimelineError::NoSuchKey { name: Arc::clone(name), at };
        let Some(Param::Keyed(keys)) = self.params.get(name) else { return Err(none()) };
        let mut left = keys.all().to_vec();
        let gone = left.remove(left.iter().position(|key| key.at == at).ok_or_else(none)?);
        let param = if left.is_empty() { Param::Fixed(gone.value) } else { Param::Keyed(Keys::new(&left)?) };
        self.params.insert(Arc::clone(name), param);
        Ok(())
    }
}

/// Holds a clip's effects to what they must be, and their count.
pub(crate) fn check(effects: &[Effect]) -> Result<(), TimelineError> {
    if effects.len() > limits::EFFECTS {
        return Err(TimelineError::TooMany { what: "effects on one clip", limit: limits::EFFECTS as u64 });
    }
    effects.iter().try_for_each(Effect::check)
}

/// That each of a clip's effects has an id of its own.
pub(crate) fn own_ids(effects: &[Effect]) -> Result<(), TimelineError> {
    let ids: BTreeSet<EffectId> = effects.iter().map(|it| it.id).collect();
    if ids.len() == effects.len() { Ok(()) } else { Err(TimelineError::EffectTwice) }
}

/// Holds the names of settings to their bytes, and their count.
pub(crate) fn check_names<'a>(
    mut names: impl Iterator<Item = &'a Arc<str>>,
    count: usize,
) -> Result<(), TimelineError> {
    if count > limits::PARAMS {
        return Err(TimelineError::TooMany { what: "settings of one effect", limit: limits::PARAMS as u64 });
    }
    names.try_for_each(|name| check_text(name))
}
