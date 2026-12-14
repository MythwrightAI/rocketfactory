//! Writing an ICC profile: the header, the tag table and the tag types this crate's profiles use.
//!
//! Only writing: nothing here reads a profile, and nothing in this crate does (a parser waits for the fuzzing tool,
//! AGENTS.md, Security). The layout is the one Little CMS 2.19 writes (tags in the order they were made, each at an
//! offset aligned to four bytes, linked tags sharing their target's data), so a profile this crate makes from Argo's
//! specification is Argo's profile byte for byte, and its SHA-256 is the one Argo's receipt records.
//!
//! Ported from Argo's `argo-colour` (`synth.rs`, its header normalisation and fixed creation date), Copyright (c)
//! 2026 The Argo Contributors, MIT OR Apache-2.0.

use super::clut::Clut16;
use super::curve::Curve;
use super::fixed::{s15_fixed16, u16_fixed16};
use crate::lab::ICC_D50;
use crate::matrix::Chromaticity;

/// The creation date every profile this crate makes carries: 2026-09-14T00:00:00Z, Argo's.
///
/// ICC `dateTimeNumber`: six big-endian `u16` fields: year, month, day, hour, minute, second. A profile's bytes are
/// a function of its specification alone, never of the clock, so its hash is its identity.
pub const FIXTURE_TIMESTAMP: [u8; 12] = [0x07, 0xEA, 0x00, 0x09, 0x00, 0x0E, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

/// What the header says of a profile.
pub(crate) struct Header {
    /// Version, as the header encodes it (`0x04400000` is 4.4).
    pub(crate) version: u32,
    /// Device class: `mntr` or `prtr`.
    pub(crate) class: [u8; 4],
    /// Data colour space: `RGB ` or `CMYK`.
    pub(crate) space: [u8; 4],
    /// Connection space: `XYZ ` or `Lab `.
    pub(crate) pcs: [u8; 4],
    /// Rendering intent: 0 perceptual, 1 relative colorimetric.
    pub(crate) intent: u32,
}

/// A tag's content: its own bytes, or the index of an earlier tag whose bytes it shares.
pub(crate) enum Body {
    /// The tag's bytes, unpadded.
    Data(Vec<u8>),
    /// Shares the data of the tag at this index.
    Link(usize),
}

/// A profile of `tags`, in order, under `header`.
pub(crate) fn profile(header: &Header, tags: &[([u8; 4], Body)]) -> Vec<u8> {
    let mut out = vec![0u8; 128];
    out.extend_from_slice(&(tags.len() as u32).to_be_bytes());
    let table = out.len();
    out.resize(table + 12 * tags.len(), 0);
    let mut placed: Vec<(u32, u32)> = Vec::with_capacity(tags.len());
    for (i, (signature, body)) in tags.iter().enumerate() {
        let (offset, size) = match body {
            Body::Data(bytes) => {
                align(&mut out);
                let offset = out.len() as u32;
                out.extend_from_slice(bytes);
                (offset, bytes.len() as u32)
            }
            Body::Link(target) => placed[*target],
        };
        placed.push((offset, size));
        let entry = table + 12 * i;
        out[entry..entry + 4].copy_from_slice(signature);
        out[entry + 4..entry + 8].copy_from_slice(&offset.to_be_bytes());
        out[entry + 8..entry + 12].copy_from_slice(&size.to_be_bytes());
    }
    align(&mut out);
    let size = out.len() as u32;
    let h = &mut out[..128];
    h[0..4].copy_from_slice(&size.to_be_bytes());
    h[4..8].copy_from_slice(b"lcms");
    h[8..12].copy_from_slice(&header.version.to_be_bytes());
    h[12..16].copy_from_slice(&header.class);
    h[16..20].copy_from_slice(&header.space);
    h[20..24].copy_from_slice(&header.pcs);
    h[24..36].copy_from_slice(&FIXTURE_TIMESTAMP);
    h[36..40].copy_from_slice(b"acsp");
    h[40..44].copy_from_slice(b"APPL");
    h[64..68].copy_from_slice(&header.intent.to_be_bytes());
    h[68..80].copy_from_slice(&xyz_numbers(ICC_D50));
    h[80..84].copy_from_slice(b"lcms");
    out
}

fn align(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

fn xyz_numbers(xyz: [f64; 3]) -> Vec<u8> {
    xyz.iter().flat_map(|v| s15_fixed16(*v).to_be_bytes()).collect()
}

fn typed(signature: &[u8; 4]) -> Vec<u8> {
    let mut out = signature.to_vec();
    out.extend_from_slice(&[0; 4]);
    out
}

/// `multiLocalizedUnicodeType`, one record in en-US.
pub(crate) fn mluc(text: &str) -> Vec<u8> {
    let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut out = typed(b"mluc");
    for n in [1u32, 12] {
        out.extend_from_slice(&n.to_be_bytes());
    }
    out.extend_from_slice(b"enUS");
    out.extend_from_slice(&(utf16.len() as u32).to_be_bytes());
    out.extend_from_slice(&28u32.to_be_bytes());
    out.extend_from_slice(&utf16);
    out
}

/// `XYZType`, one value.
pub(crate) fn xyz(value: [f64; 3]) -> Vec<u8> {
    let mut out = typed(b"XYZ ");
    out.extend_from_slice(&xyz_numbers(value));
    out
}

/// `s15Fixed16ArrayType` of a 3×3 matrix, row by row (the `chad` tag).
pub(crate) fn sf32(m: &[[f64; 3]; 3]) -> Vec<u8> {
    let mut out = typed(b"sf32");
    for row in m {
        out.extend_from_slice(&xyz_numbers(*row));
    }
    out
}

/// `parametricCurveType`.
pub(crate) fn para(curve: &Curve) -> Vec<u8> {
    let mut out = typed(b"para");
    out.extend_from_slice(&curve.icc_type().to_be_bytes());
    out.extend_from_slice(&[0; 2]);
    for p in curve.parameters() {
        out.extend_from_slice(&s15_fixed16(p).to_be_bytes());
    }
    out
}

/// `chromaticityType` of three phosphors given as chromaticities (phosphor type 0: unknown).
pub(crate) fn chrm(primaries: &[Chromaticity; 3]) -> Vec<u8> {
    let mut out = typed(b"chrm");
    out.extend_from_slice(&3u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    for p in primaries {
        out.extend_from_slice(&u16_fixed16(p.x).to_be_bytes());
        out.extend_from_slice(&u16_fixed16(p.y).to_be_bytes());
    }
    out
}

/// `lutAToBType` (`mAB `) or `lutBToAType` (`mBA `) of one table between identity curves, as Little CMS writes a
/// curves, table, curves pipeline: the device-side ("A") curves, the table, then the connection-side ("B") curves.
pub(crate) fn lut_ab(signature: &[u8; 4], table: &Clut16) -> Vec<u8> {
    let (inputs, outputs) = (table.inputs(), table.outputs());
    let a_curves = if signature == b"mAB " { inputs } else { outputs };
    let b_curves = inputs + outputs - a_curves;
    let identity = para(&Curve::Gamma(1.0));
    let mut out = typed(signature);
    out.push(inputs as u8);
    out.push(outputs as u8);
    out.extend_from_slice(&[0; 2]);
    out.extend_from_slice(&[0; 20]);
    let a = out.len();
    for _ in 0..a_curves {
        out.extend_from_slice(&identity);
        align(&mut out);
    }
    let clut = out.len();
    let mut grid = [0u8; 16];
    grid[..inputs].fill(table.grid() as u8);
    out.extend_from_slice(&grid);
    out.extend_from_slice(&[2, 0, 0, 0]);
    out.extend(table.nodes().iter().flat_map(|n| n.to_be_bytes()));
    align(&mut out);
    let b = out.len();
    for _ in 0..b_curves {
        out.extend_from_slice(&identity);
        align(&mut out);
    }
    for (slot, offset) in [(12, b), (24, clut), (28, a)] {
        out[slot..slot + 4].copy_from_slice(&(offset as u32).to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_aligned_links_share_and_the_header_records_the_size() {
        let header = Header { version: 0x0440_0000, class: *b"mntr", space: *b"RGB ", pcs: *b"XYZ ", intent: 0 };
        let bytes = profile(
            &header,
            &[(*b"desc", Body::Data(mluc("abc"))), (*b"wtpt", Body::Data(xyz(ICC_D50))), (*b"bkpt", Body::Link(1))],
        );
        assert_eq!(bytes.len() % 4, 0);
        assert_eq!(u32::from_be_bytes(bytes[0..4].try_into().unwrap()) as usize, bytes.len());
        assert_eq!(&bytes[36..40], b"acsp");
        assert_eq!(&bytes[24..36], &FIXTURE_TIMESTAMP);
        // desc at 128 + 4 + 36, 34 bytes; wtpt after it on a four-byte boundary; bkpt shares wtpt.
        assert_eq!(&bytes[132..144], &[b'd', b'e', b's', b'c', 0, 0, 0, 168, 0, 0, 0, 34]);
        assert_eq!(&bytes[148..152], &[0, 0, 0, 204]);
        assert_eq!(bytes[148..156], bytes[160..168]);
        assert_eq!(&bytes[204..208], b"XYZ ");
    }
}
