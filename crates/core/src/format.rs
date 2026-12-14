//! The allowlist of formats, each known by its magic bytes.
//!
//! [`identify`] is the one way a file becomes a [`Format`]. It is given the file's first bytes and nothing else: no
//! name, extension or media type, so none can be asked. The signatures are unambiguous (no two match the same
//! bytes), so nothing is guessed at by probing.
//!
//! A format on this list is only recognised here, never read: reading it takes a parser, and ./check refuses every
//! crate whose role is `parser` until the owner approves the fuzzing tool and a real fuzz run is wired into the gate
//! (AGENTS.md, Fuzzing from the start). Nothing yet joins a format to its parser.

use crate::{Limits, Refusal};

/// A format on the allowlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// PNG.
    Png,
    /// TIFF, either byte order.
    Tiff,
    /// The layered image document format whose signature is `8BPS`. Its large-document variant has the same
    /// signature, so it is known as this format and held to the same limits until a parser tells them apart.
    Psd,
}

/// Each format's signatures: the bytes a file of it begins with. A format may have more than one.
const SIGNATURES: &[(Format, &[u8])] =
    &[(Format::Png, b"\x89PNG\r\n\x1a\n"), (Format::Tiff, b"II*\0"), (Format::Tiff, b"MM\0*"), (Format::Psd, b"8BPS")];

impl Format {
    /// Every format on the allowlist.
    pub const ALL: &[Self] = &[Self::Png, Self::Tiff, Self::Psd];

    /// The most bytes [`identify`] needs to tell any format.
    pub const HEAD: usize = 8;

    /// The limits a file of this format is held to. Each format declares its own; they start from the defaults and
    /// grow only where the format needs it.
    #[must_use]
    pub const fn limits(self) -> Limits {
        match self {
            Self::Png | Self::Tiff => Limits { layers: 1, ..Limits::DEFAULT },
            Self::Psd => Limits::DEFAULT,
        }
    }
}

/// The format whose signature `head` begins with, or a refusal where it is on no signature.
///
/// # Errors
///
/// [`Refusal::NotAllowed`] when `head` begins with no signature on the allowlist, including when it is shorter
/// than every signature it could be the start of.
pub fn identify(head: &[u8]) -> Result<Format, Refusal> {
    SIGNATURES.iter().find(|(_, magic)| head.starts_with(magic)).map(|&(format, _)| format).ok_or(Refusal::NotAllowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_signature_identifies_its_format() {
        for &(format, magic) in SIGNATURES {
            let mut head = magic.to_vec();
            head.extend_from_slice(&[0, 1, 2, 3]);
            assert_eq!(identify(&head), Ok(format));
        }
    }

    #[test]
    fn every_format_has_a_signature_and_only_listed_formats_do() {
        for format in Format::ALL {
            assert!(SIGNATURES.iter().any(|(f, _)| f == format), "{format:?} has no signature");
        }
        for (format, _) in SIGNATURES {
            assert!(Format::ALL.contains(format), "{format:?} has a signature but is not in Format::ALL");
        }
    }

    #[test]
    fn signatures_are_unambiguous() {
        for (i, (a, x)) in SIGNATURES.iter().enumerate() {
            assert!(!x.is_empty() && x.len() <= Format::HEAD, "{a:?}'s signature is empty or longer than HEAD");
            for (b, y) in &SIGNATURES[i + 1..] {
                assert!(!x.starts_with(y) && !y.starts_with(x), "{a:?} and {b:?} have overlapping signatures");
            }
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for head in [&b""[..], b"\x89PNG", b"II*", b"8BP", b"<svg xmlns", b"GIF89a", b"\0\0\0\0\0\0\0\0"] {
            assert_eq!(identify(head), Err(Refusal::NotAllowed), "{head:?}");
        }
    }

    #[test]
    fn single_layer_formats_hold_one_layer() {
        assert_eq!(Format::Png.limits().layers, 1);
        assert_eq!(Format::Tiff.limits().layers, 1);
        assert!(Format::Psd.limits().layers > 1);
    }
}
