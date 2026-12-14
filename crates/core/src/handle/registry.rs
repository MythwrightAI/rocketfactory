//! The registry every engine's handles go into.

use super::check::{HandleError, Problem, check};
use super::{Handle, Manifest};
use std::collections::BTreeMap;

/// Every handle the engines built in offer, each checked as it is registered, kept in the order of their ids so
/// that a manifest is the same bytes however the engines were registered.
#[derive(Clone, Debug, Default)]
pub struct HandleRegistry {
    handles: BTreeMap<&'static str, Handle>,
}

impl HandleRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Checks `handle` and adds it.
    ///
    /// # Errors
    ///
    /// A [`HandleError`] naming what is wrong with it, or that its id is taken. A refused handle is not added.
    pub fn register(&mut self, handle: Handle) -> Result<(), HandleError> {
        let refuse = |problem| HandleError { id: handle.id, problem };
        check(&handle).map_err(refuse)?;
        if self.handles.contains_key(handle.id) {
            return Err(refuse(Problem::Duplicate));
        }
        self.handles.insert(handle.id, handle);
        Ok(())
    }

    /// Checks and adds every one of `handles`, all or none: the first refusal stops it and leaves the registry as it
    /// was.
    ///
    /// # Errors
    ///
    /// The first [`HandleError`], as [`Self::register`] gives it.
    pub fn register_all(&mut self, handles: &[Handle]) -> Result<(), HandleError> {
        let mut next = self.clone();
        for handle in handles {
            next.register(*handle)?;
        }
        *self = next;
        Ok(())
    }

    /// The handle with this id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Handle> {
        self.handles.get(id)
    }

    /// Every handle, in the order of their ids.
    pub fn iter(&self) -> impl Iterator<Item = &Handle> {
        self.handles.values()
    }

    /// How many handles there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.handles.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }

    /// The registry, as a manifest to write out.
    #[must_use]
    pub const fn manifest(&self) -> Manifest<'_> {
        Manifest::new(self)
    }
}

#[cfg(test)]
mod tests {
    use super::super::examples::*;
    use super::*;

    #[test]
    fn handles_are_kept_in_the_order_of_their_ids() {
        let mut registry = HandleRegistry::new();
        assert!(registry.is_empty());
        for handle in [EXPORT, CURVES, BLUR] {
            registry.register(handle).expect("well formed");
        }
        let ids: Vec<_> = registry.iter().map(|h| h.id).collect();
        assert_eq!(ids, ["media.export", "raster.adjust.curves", "raster.filter.gaussian-blur"]);
        assert_eq!(registry.len(), 3);
        assert_eq!(registry.get("raster.adjust.curves"), Some(&CURVES));
        assert_eq!(registry.get("raster.adjust"), None);
    }

    #[test]
    fn an_id_is_registered_once() {
        let mut registry = HandleRegistry::new();
        registry.register(BLUR).expect("well formed");
        let again = registry.register(Handle { title: "Another blur", ..BLUR });
        assert_eq!(again, Err(HandleError { id: BLUR.id, problem: Problem::Duplicate }));
        assert_eq!(registry.get(BLUR.id).map(|h| h.title), Some("Gaussian blur"), "the first stays");
    }

    #[test]
    fn a_refused_handle_is_not_added() {
        let mut registry = HandleRegistry::new();
        let bad = Handle { rungs: &[], ..BLUR };
        assert_eq!(registry.register(bad), Err(HandleError { id: BLUR.id, problem: Problem::NoCpu }));
        assert!(registry.is_empty());
    }

    /// An engine's handles go in together or not at all, so a registry is never half an engine.
    #[test]
    fn registering_several_is_all_or_none() {
        let mut registry = HandleRegistry::new();
        registry.register(EXPORT).expect("well formed");
        let refused = registry.register_all(&[CURVES, Handle { id: "Bad", ..BLUR }]);
        assert_eq!(refused, Err(HandleError { id: "Bad", problem: Problem::Id }));
        assert_eq!(registry.len(), 1, "neither was added");
        registry.register_all(&[CURVES, BLUR]).expect("well formed");
        assert_eq!(registry.len(), 3);
    }
}
