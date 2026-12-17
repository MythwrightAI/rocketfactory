//! The allowlist of formats, each known by its magic bytes.
//!
//! [`identify`] is the one way a file becomes a [`Format`]. It is given the file's first bytes and nothing else: no
//! name, extension or media type, so none can be asked. A signature is bytes each fixed or any, as an MP4's size is
//! any before its `ftyp`. The signatures are unambiguous (no two match the same bytes, position by position), so nothing
//! is guessed at by probing.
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
    /// A movie in the ISO base media file format (MP4): a file whose first box is `ftyp` and under 64 KiB. Other
    /// formats of that family (a still image, a QuickTime movie) begin the same way, so they are known as this one and
    /// refused by their brand, the boxes they hold or the entries their tracks use, never guessed at.
    Mp4,
}

/// A signature: bytes a file begins with, those at the positions set in `any` matching any byte.
struct Signature {
    bytes: &'static [u8],
    any: u64,
}

impl Signature {
    const fn exact(bytes: &'static [u8]) -> Self {
        Self { bytes, any: 0 }
    }

    const fn is_any(&self, at: usize) -> bool {
        at < 64 && self.any & (1 << at) != 0
    }

    /// Whether `head` begins with it.
    fn matches(&self, head: &[u8]) -> bool {
        head.len() >= self.bytes.len()
            && self.bytes.iter().enumerate().all(|(at, &byte)| self.is_any(at) || head[at] == byte)
    }

    /// Whether some bytes begin with both: at every position both have, their bytes are equal or one is any.
    #[cfg(test)]
    fn overlaps(&self, other: &Self) -> bool {
        (0..self.bytes.len().min(other.bytes.len()))
            .all(|at| self.is_any(at) || other.is_any(at) || self.bytes[at] == other.bytes[at])
    }
}

/// Each format's signatures: the bytes a file of it begins with. A format may have more than one.
const SIGNATURES: &[(Format, Signature)] = &[
    (Format::Png, Signature::exact(b"\x89PNG\r\n\x1a\n")),
    (Format::Tiff, Signature::exact(b"II*\0")),
    (Format::Tiff, Signature::exact(b"MM\0*")),
    (Format::Psd, Signature::exact(b"8BPS")),
    (Format::Timeline, Signature::exact(b"{\"rocketfactory-timeline\":")),
    // TrueType outlines (sfnt version 1.0), CFF outlines, and a collection of faces.
    (Format::Font, Signature::exact(b"\0\x01\0\0")),
    (Format::Font, Signature::exact(b"OTTO")),
    (Format::Font, Signature::exact(b"ttcf")),
    (Format::Svg, Signature::exact(b"<svg")),
    (Format::Svg, Signature::exact(b"<?xml")),
    (Format::Svg, Signature::exact(b"<!--")),
    (Format::Svg, Signature::exact(b"<!DOCTYP")),
    (Format::Svg, Signature::exact(b"\xef\xbb\xbf<svg")),
    (Format::Svg, Signature::exact(b"\xef\xbb\xbf<?xml")),
    (Format::Interchange, Signature::exact(b"{\"OTIO_SCHEMA\":\"Timeline.")),
    (Format::Interchange, Signature::exact(b"{\"OTIO_SCHEMA\": \"Timeline.")),
    (Format::Interchange, Signature::exact(b"{\n    \"OTIO_SCHEMA\": \"Timeline.")),
    // The first box's size, its two high bytes zero and any two after, and its type.
    (Format::Mp4, Signature { bytes: b"\0\0..ftyp", any: 0b1100 }),
];

impl Format {
    /// Every format on the allowlist.
    pub const ALL: &[Self] =
        &[Self::Png, Self::Tiff, Self::Psd, Self::Timeline, Self::Font, Self::Svg, Self::Interchange, Self::Mp4];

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
            // A track may have a sample for every value of its 32-bit count, each at least a byte of the file.
            Self::Mp4 => Limits { layers: 0, frames: 1 << 32, ..Limits::DEFAULT },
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
    SIGNATURES.iter().find(|(_, magic)| magic.matches(head)).map(|&(format, _)| format).ok_or(Refusal::NotAllowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_signature_identifies_its_format() {
        for (format, magic) in SIGNATURES {
            // Each position it takes any byte at given two bytes other than its own.
            for fill in [0x00, 0xff] {
                let mut head: Vec<u8> =
                    magic.bytes.iter().enumerate().map(|(at, &b)| if magic.is_any(at) { fill } else { b }).collect();
                head.extend_from_slice(&[0, 1, 2, 3]);
                assert_eq!(identify(&head), Ok(*format));
            }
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
            let len = x.bytes.len();
            assert!(len > 0 && len <= Format::HEAD, "{a:?}'s signature is empty or longer than HEAD");
            assert!(x.any >> len == 0, "{a:?}'s signature takes any byte past its end");
            for (b, y) in &SIGNATURES[i + 1..] {
                assert!(!x.overlaps(y) && !y.overlaps(x), "{a:?} and {b:?} have overlapping signatures");
            }
        }
    }

    /// Overlap is told position by position, a byte any on either side matching all: a signature of any four bytes
    /// and then `ftyp` would take a TIFF's first bytes, and is caught, both ways round.
    #[test]
    fn an_overlap_through_a_byte_any_is_caught() {
        let wide = Signature { bytes: b"....ftyp", any: 0b1111 };
        let tiff = Signature::exact(b"II*\0");
        assert!(wide.overlaps(&tiff) && tiff.overlaps(&wide));
        let mp4 = Signature { bytes: b"\0\0..ftyp", any: 0b1100 };
        assert!(!mp4.overlaps(&tiff) && !tiff.overlaps(&mp4));
        assert!(mp4.overlaps(&Signature::exact(b"\0\0\x01\x02")));
    }

    /// An MP4 is its first box's `ftyp` of under 64 KiB, the size's two low bytes any.
    #[test]
    fn an_mp4_is_known_by_its_first_box() {
        assert_eq!(identify(b"\0\0\0\x18ftypisom"), Ok(Format::Mp4));
        assert_eq!(identify(b"\0\0\xff\xffftypmp42"), Ok(Format::Mp4));
        assert_eq!(identify(b"\0\0\0\x01ftyp"), Ok(Format::Mp4));
        for head in [&b"\0\x01\0\x18ftypisom"[..], b"\0\0\0\x18moov", b"\0\0\0\x18ftu", b"\0\0\0\x18fty"] {
            assert_eq!(identify(head), Err(Refusal::NotAllowed), "{head:?}");
        }
        assert_eq!(Format::Mp4.limits().frames, 1 << 32);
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
