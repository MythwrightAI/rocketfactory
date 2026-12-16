//! A box's header, read and written by the same code.
//!
//! A header is eight bytes: a 32-bit size, the whole box's, then four letters. A size of 1 says a 64-bit size follows
//! the letters, sixteen bytes in all; it is read only then, so a reader reading headers one by one reads eight bytes and
//! eight more for a 64-bit size alone, never a byte of what follows an ordinary header. A size of 0 says the box runs to
//! the end of the file, which only a last `mdat` may: whether that holds is the reader's to say, where it knows what is
//! last. A size of 2 to 7, or a 64-bit size under 16, is refused: no box is smaller than its header.
//!
//! The muxer writes a box's header with a 32-bit size wherever it fits, and a 64-bit one only where it does not. While
//! it streams samples into `mdat`, whose size it learns last, it writes [`Header::PLACEHOLDER`]: a 64-bit size of 0,
//! which a reader refuses at that header, so a movie whose writing was cut off is refused whatever its samples spell.

use std::fmt;

/// A box's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// Its four letters.
    pub name: [u8; 4],
    /// Its size.
    pub size: Size,
    /// Bytes of the header itself: 8, or 16 with a 64-bit size.
    pub length: u8,
}

/// A box's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// So many bytes, its header included.
    Of(u64),
    /// To the end of the file (a size of 0).
    ToEnd,
}

/// What a header's first eight bytes say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Small {
    /// The whole header.
    Whole(Header),
    /// A box of these letters whose 64-bit size is in the next eight bytes, to be read by [`Header::large`].
    Large([u8; 4]),
}

/// A header refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    /// A size smaller than the header it is in: 2 to 7, or a 64-bit size under 16.
    Size {
        /// The box's letters.
        name: [u8; 4],
        /// The size it says.
        size: u64,
    },
    /// A box to be written whose size is smaller than its header.
    Short {
        /// The box's letters.
        name: [u8; 4],
        /// The size asked for.
        size: u64,
    },
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size { name, size } => {
                write!(f, "The box {} says its size is {size} bytes, less than its own header.", Letters(*name))
            }
            Self::Short { name, size } => write!(
                f,
                "The box {} was to be written {size} bytes long, less than its own header: the writer is wrong.",
                Letters(*name)
            ),
        }
    }
}

impl std::error::Error for HeaderError {}

/// Four letters as a person reads them, a byte that is not a printable letter as its number.
struct Letters([u8; 4]);

impl fmt::Display for Letters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.iter().all(|it| it.is_ascii_graphic() || *it == b' ') {
            write!(f, "'{}'", self.0.iter().map(|&it| char::from(it)).collect::<String>())
        } else {
            write!(f, "{:?}", self.0)
        }
    }
}

impl Header {
    /// What `mdat`'s header says while its samples are streamed: a 64-bit size of 0, which [`Header::large`] refuses.
    pub const PLACEHOLDER: [u8; 16] = *b"\0\0\0\x01mdat\0\0\0\0\0\0\0\0";

    /// What a header's first eight bytes say.
    ///
    /// # Errors
    ///
    /// [`HeaderError::Size`] for a size of 2 to 7.
    pub fn small(head: [u8; 8]) -> Result<Small, HeaderError> {
        let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let name = [head[4], head[5], head[6], head[7]];
        match size {
            0 => Ok(Small::Whole(Self { name, size: Size::ToEnd, length: 8 })),
            1 => Ok(Small::Large(name)),
            2..=7 => Err(HeaderError::Size { name, size: u64::from(size) }),
            size => Ok(Small::Whole(Self { name, size: Size::Of(u64::from(size)), length: 8 })),
        }
    }

    /// The header of a box of `name` whose 64-bit size is `large`, the eight bytes after its first eight.
    ///
    /// # Errors
    ///
    /// [`HeaderError::Size`] for a size under 16, [`Header::PLACEHOLDER`]'s 0 among them.
    pub fn large(name: [u8; 4], large: [u8; 8]) -> Result<Self, HeaderError> {
        let size = u64::from_be_bytes(large);
        if size < 16 {
            return Err(HeaderError::Size { name, size });
        }
        Ok(Self { name, size: Size::Of(size), length: 16 })
    }

    /// Writes the header of a box of `name` and `size` bytes, its header included, into `out`, giving how many bytes
    /// it took: 8 where the size fits 32 bits, else 16.
    ///
    /// # Errors
    ///
    /// [`HeaderError::Short`] for a size less than the header it would be in.
    pub fn write(name: [u8; 4], size: u64, out: &mut [u8; 16]) -> Result<usize, HeaderError> {
        if size < 8 {
            return Err(HeaderError::Short { name, size });
        }
        out[4..8].copy_from_slice(&name);
        match u32::try_from(size) {
            Ok(small) => {
                out[..4].copy_from_slice(&small.to_be_bytes());
                Ok(8)
            }
            Err(_) => Ok(Self::write_large(name, size, out)),
        }
    }

    /// Writes the header of a box of `name` and `size` bytes with a 64-bit size, whatever its size, giving 16. A box
    /// written this way may be given its size after what it holds is written (`mdat`'s, patched over
    /// [`Header::PLACEHOLDER`]).
    ///
    /// # Errors
    ///
    /// [`HeaderError::Short`] for a size under 16.
    pub fn write_wide(name: [u8; 4], size: u64, out: &mut [u8; 16]) -> Result<usize, HeaderError> {
        if size < 16 {
            return Err(HeaderError::Short { name, size });
        }
        Ok(Self::write_large(name, size, out))
    }

    fn write_large(name: [u8; 4], size: u64, out: &mut [u8; 16]) -> usize {
        out[..4].copy_from_slice(&1u32.to_be_bytes());
        out[4..8].copy_from_slice(&name);
        out[8..].copy_from_slice(&size.to_be_bytes());
        16
    }
}
