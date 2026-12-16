//! What each thing of a timeline is known by.

use std::fmt;

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident, $word:literal;)*) => {$(
        $(#[$doc])*
        ///
        /// Given by the timeline as the thing is added, from one count for all kinds, and never given twice in one
        /// timeline value. 0 is no thing's id: a clip that carries it is given one as it is laid.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u64);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($word, " {}"), self.0)
            }
        }
    )*};
}

ids! {
    /// A [`Media`](crate::Media) of a timeline.
    MediaId, "media";
    /// A [`Sequence`](crate::Sequence) of a timeline.
    SequenceId, "sequence";
    /// A [`Track`](crate::Track) of a sequence.
    TrackId, "track";
    /// A [`Clip`](crate::Clip) of a track.
    ClipId, "clip";
    /// Clips that are edited together: every clip of a sequence that carries the same one.
    LinkId, "link";
    /// A [`Marker`](crate::Marker) of a sequence or of a clip.
    MarkerId, "marker";
    /// An [`Effect`](crate::Effect) of a clip.
    EffectId, "effect";
}
