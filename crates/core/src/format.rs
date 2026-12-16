//! The allowlist of formats, each known by its magic bytes.
//!
//! [`identify`] is the one way a file becomes a [`Format`]. It is given the file's first bytes and nothing else: no
//! name, extension or media type, so none can be asked. The signatures are unambiguous (no two match the same
//! bytes), so nothing is guessed at by probing.
//!
//! A format on this list is only recognised here, never read: reading it takes a parser, and ./check refuses a crate
//! whose role is `parser` unless the gate's fuzzer runs it (AGENTS.md, Fuzzing from the start). `rocketfactory-readers`
//! joins each format to its parser.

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
    /// A timeline's own document, as the timeline crate writes it: JSON whose first key is the same in every one.
    Timeline,
    /// A font: TrueType or CFF outlines in the sfnt wrapping OpenType gives them, or a collection of such faces. The
    /// packings for the web (WOFF and WOFF2) and the older Apple wrapping are not on the list.
    Font,
    /// SVG, a text format in XML. XML has no signature of its own: it is known by how such a file begins, and its
    /// reader refuses one whose outermost element is not SVG's.
    Svg,
    /// A timeline in the shape of OpenTimelineIO's schema: JSON whose first key names its schema, as every writer of it
    /// puts it, in one of the three spacings they write.
    Interchange,
}

/// Each format's signatures: the bytes a file of it begins with. A format may have more than one.
const SIGNATURES: &[(Format, &[u8])] = &[
    (Format::Png, b"\x89PNG\r\n\x1a\n"),
    (Format::Tiff, b"II*\0"),
    (Format::Tiff, b"MM\0*"),
    (Format::Psd, b"8BPS"),
    (Format::Timeline, b"{\"rocketfactory-timeline\":"),
    // TrueType outlines (sfnt version 1.0), CFF outlines, and a collection of faces.
    (Format::Font, b"\0\x01\0\0"),
    (Format::Font, b"OTTO"),
    (Format::Font, b"ttcf"),
    (Format::Svg, b"<svg"),
    (Format::Svg, b"<?xml"),
    (Format::Svg, b"<!--"),
    (Format::Svg, b"<!DOCTYP"),
    (Format::Svg, b"\xef\xbb\xbf<svg"),
    (Format::Svg, b"\xef\xbb\xbf<?xml"),
    (Format::Interchange, b"{\"OTIO_SCHEMA\":\"Timeline."),
    (Format::Interchange, b"{\"OTIO_SCHEMA\": \"Timeline."),
    (Format::Interchange, b"{\n    \"OTIO_SCHEMA\": \"Timeline."),
];

impl Format {
    /// Every format on the allowlist.
    pub const ALL: &[Self] =
        &[Self::Png, Self::Tiff, Self::Psd, Self::Timeline, Self::Font, Self::Svg, Self::Interchange];

    /// The most bytes [`identify`] needs to tell any format.
    pub const HEAD: usize = 32;

    /// The limits a file of this format is held to. Each format declares its own; they start from the defaults and
    /// grow only where the format needs it.
    #[must_use]
    pub const fn limits(self) -> Limits {
        match self {
            Self::Png | Self::Tiff | Self::Svg => Limits { layers: 1, ..Limits::DEFAULT },
            Self::Psd => Limits::DEFAULT,
            // Of a timeline only the bytes of the file are held here; the timeline crate holds what it makes to its own.
            Self::Timeline | Self::Interchange => {
                Limits { pixels: 0, layers: 0, frames: 0, tiles: 0, decompressed_bytes: 1 << 28, ..Limits::DEFAULT }
            }
            // Of a font only its bytes are held here, 128 MiB at most; the font crate holds what it keeps and does to
            // its own limits.
            Self::Font => {
                Limits { pixels: 0, layers: 0, frames: 0, tiles: 0, decompressed_bytes: 1 << 27, ..Limits::DEFAULT }
            }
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
        for head in [
            &b""[..],
            b"\x89PNG",
            b"II*",
            b"8BP",
            b"<sv",
            b" <svg",
            b"<html>",
            b"\xef\xbb\xbf",
            b"GIF89a",
            b"\0\0\0\0\0\0\0\0",
            b"{\"timeline\":1",
            b" {\"rocketfactory-timeline\":",
            b"true\0\x0b",
            b"wOFF\0\x01\0\0",
            b"wOF2\0\x01\0\0",
            b"\0\x01\0",
            b"\0\x02\0\0",
            b"{\"OTIO_SCHEMA\":\"Clip.",
            b"{\n  \"OTIO_SCHEMA\": \"Timeline.",
        ] {
            assert_eq!(identify(head), Err(Refusal::NotAllowed), "{head:?}");
        }
    }

    #[test]
    fn single_layer_formats_hold_one_layer() {
        assert_eq!(Format::Png.limits().layers, 1);
        assert_eq!(Format::Tiff.limits().layers, 1);
        assert_eq!(Format::Svg.limits().layers, 1);
        assert!(Format::Psd.limits().layers > 1);
    }
}
