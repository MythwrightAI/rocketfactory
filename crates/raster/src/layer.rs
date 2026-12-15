//! What a stack holds: pixel layers and groups of them, each an entry with an id, a name and how it shows.

use rocketfactory_core::Rect;

use crate::{Adjustment, BlendMode, Mask, Pixels};

/// An entry's name in its stack, a layer's or a group's: given once, never reused by that stack value, kept as it
/// moves. The next id is part of the stack, so undoing an insert takes its id back, and the next insert may give it
/// again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(pub u64);

/// A pixel layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub(crate) id: LayerId,
    pub(crate) name: String,
    pub(crate) opacity: f32,
    pub(crate) fill: f32,
    pub(crate) blend: BlendMode,
    pub(crate) visible: bool,
    pub(crate) locked: bool,
    pub(crate) clipped: bool,
    pub(crate) mask: Option<Mask>,
    pub(crate) pixels: Pixels,
}

impl Layer {
    /// Its id.
    #[must_use]
    pub const fn id(&self) -> LayerId {
        self.id
    }

    /// Its name, as a person gave it.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How much of the layer shows, 0 to 1: its pixels and, when layers have effects, those too; and, where it is the
    /// base of layers clipped to it, them too.
    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    /// How much of its own pixels show, 0 to 1, apart from its effects and the layers clipped to it.
    #[must_use]
    pub const fn fill(&self) -> f32 {
        self.fill
    }

    /// How it mixes with what is below it.
    #[must_use]
    pub const fn blend(&self) -> BlendMode {
        self.blend
    }

    /// Whether it is composited.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    /// Whether it refuses changes to its pixels, its opacity, fill and blend mode, its mask and clipping, and being
    /// removed. A locked layer may still be shown, hidden, renamed, moved and unlocked.
    #[must_use]
    pub const fn locked(&self) -> bool {
        self.locked
    }

    /// Whether it is clipped to the layer below it: shown only where that layer is, as decision 0008 says.
    #[must_use]
    pub const fn clipped(&self) -> bool {
        self.clipped
    }

    /// Its mask, if it has one: how much of each of its pixels shows.
    #[must_use]
    pub const fn mask(&self) -> Option<&Mask> {
        self.mask.as_ref()
    }

    /// Its pixels.
    #[must_use]
    pub const fn pixels(&self) -> &Pixels {
        &self.pixels
    }
}

/// A group of entries, composited together.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub(crate) id: LayerId,
    pub(crate) name: String,
    pub(crate) opacity: f32,
    pub(crate) blend: BlendMode,
    pub(crate) pass_through: bool,
    pub(crate) visible: bool,
    pub(crate) locked: bool,
    pub(crate) mask: Option<Mask>,
    pub(crate) children: Vec<Entry>,
}

impl Group {
    /// Its id.
    #[must_use]
    pub const fn id(&self) -> LayerId {
        self.id
    }

    /// Its name, as a person gave it.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How much of what it composites shows, 0 to 1.
    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    /// How an isolated group mixes with what is below it. A pass-through group has none of its own: its entries
    /// mix with what is below the group, each in its own mode.
    #[must_use]
    pub const fn blend(&self) -> BlendMode {
        self.blend
    }

    /// Whether its entries are composited straight onto what is below it (pass-through, a new group's way), or
    /// first on their own, the result then mixed in the group's mode (isolated).
    #[must_use]
    pub const fn pass_through(&self) -> bool {
        self.pass_through
    }

    /// Whether it is composited.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    /// Whether it refuses changes to itself and to everything in it, but being shown, hidden, renamed, moved and
    /// unlocked.
    #[must_use]
    pub const fn locked(&self) -> bool {
        self.locked
    }

    /// Its mask, if it has one: how much of what it composites shows.
    #[must_use]
    pub const fn mask(&self) -> Option<&Mask> {
        self.mask.as_ref()
    }

    /// Its entries, bottom first.
    #[must_use]
    pub fn children(&self) -> &[Entry] {
        &self.children
    }
}

/// An adjustment layer: an [`Adjustment`] applied to what is below it, as decision 0009 says.
#[derive(Clone, Debug, PartialEq)]
pub struct AdjustmentLayer {
    pub(crate) id: LayerId,
    pub(crate) name: String,
    pub(crate) opacity: f32,
    pub(crate) blend: BlendMode,
    pub(crate) visible: bool,
    pub(crate) locked: bool,
    pub(crate) clipped: bool,
    pub(crate) mask: Option<Mask>,
    pub(crate) adjustment: Adjustment,
}

impl AdjustmentLayer {
    /// Its id.
    #[must_use]
    pub const fn id(&self) -> LayerId {
        self.id
    }

    /// Its name, as a person gave it.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// How much of the adjusted colour shows over the colour below, 0 to 1.
    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    /// How the adjusted colour mixes with the colour below.
    #[must_use]
    pub const fn blend(&self) -> BlendMode {
        self.blend
    }

    /// Whether it is composited.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    /// Whether it refuses changes to its adjustment, opacity, blend mode, mask and clipping, and being removed.
    #[must_use]
    pub const fn locked(&self) -> bool {
        self.locked
    }

    /// Whether it is clipped to the layer below it: it adjusts only that layer's set.
    #[must_use]
    pub const fn clipped(&self) -> bool {
        self.clipped
    }

    /// Its mask, if it has one: where it adjusts and how much.
    #[must_use]
    pub const fn mask(&self) -> Option<&Mask> {
        self.mask.as_ref()
    }

    /// What it does.
    #[must_use]
    pub const fn adjustment(&self) -> &Adjustment {
        &self.adjustment
    }
}

/// One entry of a stack or a group: a layer, an adjustment layer, or a group of entries.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A pixel layer.
    Layer(Layer),
    /// A group.
    Group(Group),
    /// An adjustment layer.
    Adjustment(AdjustmentLayer),
}

impl Entry {
    /// Its id.
    #[must_use]
    pub const fn id(&self) -> LayerId {
        match self {
            Self::Layer(layer) => layer.id,
            Self::Group(group) => group.id,
            Self::Adjustment(adjustment) => adjustment.id,
        }
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Layer(layer) => &layer.name,
            Self::Group(group) => &group.name,
            Self::Adjustment(adjustment) => &adjustment.name,
        }
    }

    /// Whether it is composited.
    #[must_use]
    pub const fn visible(&self) -> bool {
        match self {
            Self::Layer(layer) => layer.visible,
            Self::Group(group) => group.visible,
            Self::Adjustment(adjustment) => adjustment.visible,
        }
    }

    /// Whether it is locked itself (a group's lock holds its entries too).
    #[must_use]
    pub const fn locked(&self) -> bool {
        match self {
            Self::Layer(layer) => layer.locked,
            Self::Group(group) => group.locked,
            Self::Adjustment(adjustment) => adjustment.locked,
        }
    }

    /// The layer, if it is one.
    #[must_use]
    pub const fn as_layer(&self) -> Option<&Layer> {
        match self {
            Self::Layer(layer) => Some(layer),
            _ => None,
        }
    }

    /// The group, if it is one.
    #[must_use]
    pub const fn as_group(&self) -> Option<&Group> {
        match self {
            Self::Group(group) => Some(group),
            _ => None,
        }
    }

    /// The adjustment layer, if it is one.
    #[must_use]
    pub const fn as_adjustment(&self) -> Option<&AdjustmentLayer> {
        match self {
            Self::Adjustment(adjustment) => Some(adjustment),
            _ => None,
        }
    }

    /// Whether it is clipped to the layer below it (a layer or an adjustment layer; a group never is).
    #[must_use]
    pub const fn clipped(&self) -> bool {
        match self {
            Self::Layer(layer) => layer.clipped,
            Self::Adjustment(adjustment) => adjustment.clipped,
            Self::Group(_) => false,
        }
    }

    /// Its mask, if it has one.
    #[must_use]
    pub const fn mask(&self) -> Option<&Mask> {
        match self {
            Self::Layer(layer) => layer.mask.as_ref(),
            Self::Group(group) => group.mask.as_ref(),
            Self::Adjustment(adjustment) => adjustment.mask.as_ref(),
        }
    }

    /// Whether it is, or holds, an adjustment layer, which changes what is below it wherever that is.
    #[must_use]
    pub fn adjusts(&self) -> bool {
        match self {
            Self::Adjustment(_) => true,
            Self::Group(group) => group.children.iter().any(Self::adjusts),
            Self::Layer(_) => false,
        }
    }

    /// The smallest rect holding every stored tile of its pixels (a group's: of every layer in it), whole; empty for
    /// an adjustment layer, which has no pixels of its own (the stack says what it changes).
    #[must_use]
    pub fn bounds(&self) -> Rect {
        match self {
            Self::Layer(layer) => layer.pixels.bounds(),
            Self::Group(group) => group.children.iter().fold(Rect::EMPTY, |bounds, entry| bounds.union(entry.bounds())),
            Self::Adjustment(_) => Rect::EMPTY,
        }
    }

    /// Every layer in it, bottom first, groups opened.
    pub(crate) fn layers<'a>(&'a self, out: &mut Vec<&'a Layer>) {
        match self {
            Self::Layer(layer) => out.push(layer),
            Self::Group(group) => group.children.iter().for_each(|entry| entry.layers(out)),
            Self::Adjustment(_) => {}
        }
    }

    /// How many entries it is, itself and everything in it.
    pub(crate) fn count(&self) -> usize {
        match self {
            Self::Layer(_) | Self::Adjustment(_) => 1,
            Self::Group(group) => 1 + group.children.iter().map(Self::count).sum::<usize>(),
        }
    }

    /// How deep its groups nest, itself counted (a layer is 0).
    pub(crate) fn depth(&self) -> usize {
        match self {
            Self::Layer(_) | Self::Adjustment(_) => 0,
            Self::Group(group) => 1 + group.children.iter().map(Self::depth).max().unwrap_or(0),
        }
    }

    pub(crate) fn mask_mut(&mut self) -> &mut Option<Mask> {
        match self {
            Self::Layer(layer) => &mut layer.mask,
            Self::Group(group) => &mut group.mask,
            Self::Adjustment(adjustment) => &mut adjustment.mask,
        }
    }
}

/// How the composite reads a list of entries, bottom first: in runs, each a group or an adjustment layer alone, or a
/// layer and the clipped entries (layers and adjustment layers) right above it, whose base it is (a clipped layer with
/// no layer under it starts a run of its own and is the base of those above it; a clipped adjustment layer with none
/// adjusts as if unclipped). The plan composites by these runs and the stack's regions are found by them, one function
/// for both, so the two cannot drift apart.
pub(crate) fn runs(entries: &[Entry]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        let mut end = i + 1;
        if matches!(entries[i], Entry::Layer(_)) {
            while end < entries.len() && entries[end].clipped() {
                end += 1;
            }
        }
        out.push(i..end);
        i = end;
    }
    out
}
