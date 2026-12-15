//! A PNG as the PNG writer makes it, read back, for the tests alone (the module above says why).

use rocketfactory_formats::Crc32;

use super::Bytes;
use super::inflate::{Kinds, unzlib};

/// What a PNG holds.
pub(crate) struct Png {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) depth: u8,
    pub(crate) colour_type: u8,
    pub(crate) chunks: Vec<[u8; 4]>,
    pub(crate) ancillary: Vec<([u8; 4], Vec<u8>)>,
    pub(crate) filters: Vec<u8>,
    pub(crate) inflated: usize,
    /// Every sample, row by row, channel by channel.
    pub(crate) samples: Vec<u16>,
    pub(crate) kinds: Kinds,
}

pub(crate) fn read(data: &[u8]) -> Png {
    let mut bytes = Bytes::new(data);
    assert_eq!(bytes.take(8), b"\x89PNG\r\n\x1a\n", "the signature");
    let (mut chunks, mut ancillary, mut idat) = (Vec::new(), Vec::new(), Vec::new());
    let mut header = None;
    loop {
        let length = bytes.u32() as usize;
        let kind: [u8; 4] = bytes.take(4).try_into().expect("four");
        let body = bytes.take(length);
        assert_eq!(bytes.u32(), Crc32::new().update(&kind).update(body).value(), "the CRC of {kind:?}");
        chunks.push(kind);
        match &kind {
            b"IHDR" => header = Some(body.to_vec()),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => ancillary.push((kind, body.to_vec())),
        }
    }
    assert_eq!(bytes.at, data.len(), "nothing after IEND");
    let header = header.expect("IHDR");
    let mut h = Bytes::new(&header);
    let (width, height, depth, colour_type) = (h.u32(), h.u32(), h.u8(), h.u8());
    assert_eq!(h.take(3), [0, 0, 0], "deflate, adaptive filtering, no interlace");
    let channels = match colour_type {
        2 => 3,
        6 => 4,
        other => panic!("colour type {other}"),
    };
    let bpp = channels * usize::from(depth / 8);
    let line = width as usize * bpp;
    let (raw, kinds) = unzlib(&idat);
    assert_eq!(raw.len(), height as usize * (line + 1), "the image data's length");
    let mut previous = vec![0u8; line];
    let mut rows = Vec::with_capacity(raw.len());
    let mut filters = Vec::new();
    for row in raw.chunks_exact(line + 1) {
        let filter = row[0];
        filters.push(filter);
        let mut current = vec![0u8; line];
        for i in 0..line {
            let a = if i >= bpp { current[i - bpp] } else { 0 };
            let (b, c) = (previous[i], if i >= bpp { previous[i - bpp] } else { 0 });
            let predicted = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => {
                    let p = i16::from(a) + i16::from(b) - i16::from(c);
                    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                other => panic!("filter {other}"),
            };
            current[i] = row[1 + i].wrapping_add(predicted);
        }
        rows.extend_from_slice(&current);
        previous = current;
    }
    let samples = if depth == 16 {
        rows.as_chunks::<2>().0.iter().map(|b| u16::from_be_bytes(*b)).collect()
    } else {
        rows.iter().map(|b| u16::from(*b)).collect()
    };
    Png { width, height, depth, colour_type, chunks, ancillary, filters, inflated: raw.len(), samples, kinds }
}
