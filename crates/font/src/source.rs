//! A font's file: its bytes, held to the limits, known by the allowlist, hashed once for its identity, and the places of
//! its faces' directories, every one checked to lie in the file before any face is read.

use std::sync::Arc;

use rocketfactory_core::{ContentHash, Format, identify};

use crate::cursor::Cursor;
use crate::error::{FontError, Where, invalid, within};
use crate::kept::{Kept, Steps};
use crate::{FontLimits, Tag, directory};

/// The bytes hashed for one step of a read: a block of SHA-256.
pub const HASHED_A_STEP: u64 = 64;

/// A font's file, a single face or a collection of them. Faces of one file share its bytes, which are hashed once,
/// here, however many of them are read.
#[derive(Clone, Debug)]
pub struct Source {
    bytes: Arc<[u8]>,
    hash: ContentHash,
    faces: Box<[u32]>,
    signed: bool,
    kept: u64,
    steps: u64,
}

impl Source {
    /// The file `bytes`, checked as far as its faces' directories.
    ///
    /// # Errors
    ///
    /// [`FontError::PastLimit`] for a file of more bytes, or more faces, than `limits` allows; [`FontError::NotAllowed`]
    /// and [`FontError::NotAFont`] for a file the allowlist does not know as a font; and whatever its header or a
    /// face's directory breaks.
    pub fn new(bytes: Arc<[u8]>, limits: &FontLimits) -> Result<Self, FontError> {
        let len = bytes.len() as u64;
        within("bytes", Some(len), limits.bytes)?;
        match identify(&bytes) {
            Ok(Format::Font) => {}
            Ok(_) => return Err(FontError::NotAFont),
            Err(refusal) => return Err(FontError::NotAllowed(refusal)),
        }
        let mut kept = Kept::new(limits.kept);
        kept.things::<Self>(1)?;
        let mut steps = Steps::new(limits.budget(len));
        steps.take(len.div_ceil(HASHED_A_STEP), Where::File)?;
        let (faces, signed) = if bytes.starts_with(b"ttcf") {
            collection(&bytes, limits, &mut kept, &mut steps)?
        } else {
            kept.things::<u32>(1)?;
            (Box::from([0u32]), false)
        };
        for &face in &faces {
            directory::walk(&bytes, face, limits, &mut steps, |_| Ok(()))?;
        }
        let hash = ContentHash::of(&bytes);
        Ok(Self { bytes, hash, faces, signed, kept: kept.now(), steps: steps.used() })
    }

    /// Its bytes.
    #[must_use]
    pub fn bytes(&self) -> &Arc<[u8]> {
        &self.bytes
    }

    /// The hash of its bytes, what its faces are known by.
    #[must_use]
    pub const fn hash(&self) -> ContentHash {
        self.hash
    }

    /// How many faces it has: 1 for a single font.
    #[must_use]
    pub fn faces(&self) -> u32 {
        self.faces.len() as u32
    }

    /// Where face `face`'s directory begins.
    pub(crate) fn directory(&self, face: u32) -> Result<u32, FontError> {
        self.faces.get(face as usize).copied().ok_or(FontError::NoSuchFace { face, faces: self.faces() })
    }

    /// Whether it is a collection whose header carries a digital signature, which is not checked.
    #[must_use]
    pub const fn signed(&self) -> bool {
        self.signed
    }

    /// The bytes it keeps beside the file, itself included, with what the allocator may round each block up to.
    #[must_use]
    pub const fn kept(&self) -> u64 {
        self.kept
    }

    /// The steps it took: a step for each 64 bytes hashed and one for each table record of each face.
    #[must_use]
    pub const fn steps(&self) -> u64 {
        self.steps
    }
}

/// A collection's header: the places of its faces' directories, and whether it says it is signed.
fn collection(
    bytes: &[u8],
    limits: &FontLimits,
    kept: &mut Kept,
    steps: &mut Steps,
) -> Result<(Box<[u32]>, bool), FontError> {
    let place = Where::Collection;
    let mut at = Cursor::new(bytes, 0, bytes.len() as u64, place, "the header")?;
    at.skip(4, "the header's tag")?;
    let major = at.u16("the header's version")?;
    if !(1..=2).contains(&major) {
        return invalid(place, "the major version", major.into());
    }
    at.skip(2, "the header's version")?;
    let count = at.u32("the count of faces")?;
    if count == 0 {
        return invalid(place, "the count of faces", 0);
    }
    within("faces", Some(count.into()), limits.faces.into())?;
    at.holds(count.into(), 4, "the places of its faces")?;
    steps.take(count.into(), place)?;
    kept.things::<u32>(count as usize)?;
    let mut faces = Vec::with_capacity(count as usize);
    for _ in 0..count {
        faces.push(at.u32("the place of a face")?);
    }
    let signed = if major == 2 {
        let tag = at.tag("the signature's tag")?;
        at.skip(8, "the signature's place")?;
        tag != Tag([0; 4])
    } else {
        false
    };
    Ok((faces.into_boxed_slice(), signed))
}
