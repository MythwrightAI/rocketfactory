//! The top-level boxes: each one's header read, through to the end of the file, `ftyp` read and `moov` read whole.
//! Nothing of a media payload is read, and every read is counted: at most two a top-level box, and one each for the
//! bodies of `ftyp` and `moov`.

use rocketfactory_core::{Format, identify};

use super::{ByteSource, FORMAT, Mp4Limits};
use crate::ReadError;
use crate::error::{invalid, unread, within};
use crate::kept::Kept;

/// The brands of a still image of this family, which is no movie: refused by name where it is the major brand.
const STILL: [&[u8; 4]; 6] = [b"mif1", b"msf1", b"heic", b"heix", b"avif", b"avis"];

/// A source and the reads made of it, its length taken once.
pub(super) struct Reads<'s, S: ByteSource + ?Sized> {
    source: &'s S,
    len: u64,
    reads: u64,
    most: u64,
}

impl<'s, S: ByteSource + ?Sized> Reads<'s, S> {
    pub(super) fn new(source: &'s S, limits: &Mp4Limits) -> Self {
        Self { source, len: source.len(), reads: 0, most: limits.top.saturating_mul(2).saturating_add(2) }
    }

    pub(super) fn read(&mut self, at: u64, buf: &mut [u8]) -> Result<(), ReadError> {
        self.reads += 1;
        within("reads of the file", Some(self.reads), self.most)?;
        self.source.read_at(at, buf).map_err(|_| ReadError::Source { at })
    }

    /// `moov`'s body, read whole and charged while it is held.
    pub(super) fn moov(&mut self, scanned: &Scanned, kept: &mut Kept) -> Result<Vec<u8>, ReadError> {
        let (at, len) = scanned.moov;
        let len = usize::try_from(len).map_err(|_| ReadError::Truncated { format: FORMAT, what: "moov" })?;
        kept.block(len)?;
        let mut body = vec![0; len];
        self.read(at, &mut body)?;
        Ok(body)
    }
}

/// What the top-level boxes said.
pub(super) struct Scanned {
    /// The major brand.
    pub(super) brand: [u8; 4],
    /// Where `moov`'s body is, and its length.
    pub(super) moov: (u64, u64),
    /// Each `mdat`'s payload, from its first byte to past its last, in the file's order.
    pub(super) payloads: Vec<(u64, u64)>,
}

impl Scanned {
    /// Whether `size` bytes from `offset` lie wholly within one payload, found by halving.
    pub(super) fn holds(&self, offset: u64, size: u64, kept: &mut Kept) -> bool {
        let at = self.payloads.partition_point(|&(start, _)| {
            kept.step(1);
            start <= offset
        });
        at > 0 && offset.checked_add(size).is_some_and(|end| end <= self.payloads[at - 1].1)
    }

    /// The bytes of every payload.
    pub(super) fn media(&self) -> u64 {
        self.payloads.iter().map(|(start, end)| end - start).sum()
    }
}

/// The top-level boxes of the file.
pub(super) fn scan<S: ByteSource + ?Sized>(
    from: &mut Reads<'_, S>,
    limits: &Mp4Limits,
    kept: &mut Kept,
) -> Result<Scanned, ReadError> {
    let len = from.len;
    let (mut at, mut boxes) = (0u64, 0u64);
    let (mut brand, mut moov) = (None, None);
    let mut payloads: Vec<(u64, u64)> = Vec::new();
    if len < 8 {
        // Too short for any signature: what there is, refused by the allowlist.
        let mut head = vec![0; len as usize];
        from.read(0, &mut head)?;
        identify(&head).map_err(ReadError::NotAllowed)?;
    }
    while at < len {
        kept.step(1);
        boxes += 1;
        within("top-level boxes", Some(boxes), limits.top)?;
        if len - at < 8 {
            return Err(ReadError::Truncated { format: FORMAT, what: "box header" });
        }
        let mut head = [0; 8];
        from.read(at, &mut head)?;
        if at == 0 && identify(&head).map_err(ReadError::NotAllowed)? != Format::Mp4 {
            return Err(ReadError::NotOfKind { wanted: FORMAT });
        }
        let small = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let name = [head[4], head[5], head[6], head[7]];
        let (size, header) = match small {
            1 => {
                if len - at < 16 {
                    return Err(ReadError::Truncated { format: FORMAT, what: "box header" });
                }
                let mut large = [0; 8];
                from.read(at + 8, &mut large)?;
                let large = u64::from_be_bytes(large);
                if large < 16 {
                    return invalid(FORMAT, "box size", large);
                }
                (large, 16)
            }
            0 => (len - at, 8),
            2..=7 => return invalid(FORMAT, "box size", small),
            small => (u64::from(small), 8),
        };
        if size > len - at {
            return Err(ReadError::Truncated { format: FORMAT, what: "box" });
        }
        let named = |what| ReadError::Named { format: FORMAT, name, what };
        if small == 0 && &name != b"mdat" {
            return Err(named("runs to the end of the file, which only a last mdat may"));
        }
        let body = (at + header, size - header);
        match &name {
            b"ftyp" if at == 0 => {
                if small == 1 {
                    return Err(named("says a 64-bit size, which the first box of a movie may not"));
                }
                brand = Some(self::brand(from, body, kept)?);
            }
            b"ftyp" => return Err(named("is given twice, where it may be once")),
            b"moov" if moov.is_some() => return Err(named("is given twice, where it may be once")),
            b"moov" => moov = Some((body.0, within("bytes of moov", Some(body.1), limits.moov)?)),
            b"mdat" => {
                // The list grows by doubling, each room charged before it is taken.
                if payloads.len() == payloads.capacity() {
                    let room = (2 * payloads.capacity()).max(4);
                    kept.list::<(u64, u64)>(room as u64)?;
                    payloads.reserve_exact(room - payloads.len());
                }
                payloads.push((body.0, body.0 + body.1));
            }
            b"moof" | b"mfra" => return unread(FORMAT, "part of a fragmented movie", name),
            _ => {}
        }
        at += size;
    }
    let (Some(brand), Some(moov)) = (brand, moov) else {
        let name = if brand.is_none() { *b"ftyp" } else { *b"moov" };
        return Err(ReadError::Named { format: FORMAT, name, what: "is missing, and is needed" });
    };
    Ok(Scanned { brand, moov, payloads })
}

/// The major brand of `ftyp`, refused where it is of a movie or a picture not read here.
fn brand<S: ByteSource + ?Sized>(
    from: &mut Reads<'_, S>,
    (at, len): (u64, u64),
    kept: &mut Kept,
) -> Result<[u8; 4], ReadError> {
    // Under 64 KiB, as the allowlist knows it, and charged as any block kept is, though it is let go at once.
    let len = within("bytes of ftyp", Some(len), u64::from(u16::MAX))?;
    kept.block(len as usize)?;
    let mut body = vec![0; len as usize];
    from.read(at, &mut body)?;
    if body.len() < 8 || !body.len().is_multiple_of(4) {
        return invalid(FORMAT, "length of ftyp", len);
    }
    let brand = [body[0], body[1], body[2], body[3]];
    if &brand == b"qt  " {
        return unread(FORMAT, "major brand of a QuickTime movie", brand);
    }
    if STILL.contains(&&brand) {
        return unread(FORMAT, "major brand of a still image", brand);
    }
    Ok(brand)
}
