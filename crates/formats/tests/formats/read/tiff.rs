//! A TIFF as the TIFF writer makes it, read back, for the tests alone (the module above says why).

use std::collections::BTreeMap;

use super::inflate::unzlib;

/// What a TIFF holds.
pub(crate) struct Tiff {
    /// Each field: its type, its count and its values' bytes.
    pub(crate) fields: BTreeMap<u16, (u16, u32, Vec<u8>)>,
    /// The tags in the order the directory has them.
    pub(crate) order: Vec<u16>,
    /// Every sample, row by row, channel by channel, differencing undone.
    pub(crate) samples: Vec<u16>,
}

impl Tiff {
    /// A field's values as numbers.
    pub(crate) fn numbers(&self, tag: u16) -> Vec<u32> {
        let (kind, _, bytes) = &self.fields[&tag];
        match kind {
            3 => bytes.as_chunks::<2>().0.iter().map(|b| u32::from(u16::from_le_bytes(*b))).collect(),
            4 | 5 => bytes.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect(),
            other => panic!("type {other} is not a number"),
        }
    }

    pub(crate) fn number(&self, tag: u16) -> u32 {
        self.numbers(tag)[0]
    }
}

fn le16(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn le32(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().expect("four"))
}

pub(crate) fn read(data: &[u8]) -> Tiff {
    assert_eq!(&data[..4], b"II*\0", "little-endian TIFF");
    let ifd = le32(data, 4) as usize;
    assert_eq!(ifd % 2, 0, "the directory on a word's edge");
    let count = usize::from(le16(data, ifd));
    let (mut fields, mut order) = (BTreeMap::new(), Vec::new());
    for i in 0..count {
        let at = ifd + 2 + 12 * i;
        let (tag, kind, n) = (le16(data, at), le16(data, at + 2), le32(data, at + 4));
        let size = match kind {
            2 | 7 => 1,
            3 => 2,
            4 => 4,
            5 => 8,
            other => panic!("field type {other}"),
        };
        let bytes = size * n as usize;
        let from = if bytes <= 4 { at + 8 } else { le32(data, at + 8) as usize };
        if bytes > 4 {
            assert_eq!(from % 2, 0, "tag {tag}'s values on a word's edge");
        }
        fields.insert(tag, (kind, n, data[from..from + bytes].to_vec()));
        order.push(tag);
    }
    assert_eq!(le32(data, ifd + 2 + 12 * count), 0, "one directory");
    let mut tiff = Tiff { fields, order, samples: Vec::new() };
    let (width, height) = (tiff.number(256) as usize, tiff.number(257) as usize);
    let bits = tiff.numbers(258);
    let channels = bits.len();
    let bytes_a_sample = bits[0] as usize / 8;
    let (offsets, counts) = (tiff.numbers(273), tiff.numbers(279));
    let deflated = tiff.number(259) == 8;
    let rows_per_strip = tiff.number(278) as usize;
    assert_eq!(offsets.len(), height.div_ceil(rows_per_strip), "one strip for each rows a strip");
    let mut samples = Vec::with_capacity(width * height * channels);
    for (offset, count) in offsets.iter().zip(&counts) {
        let strip = &data[*offset as usize..(*offset + *count) as usize];
        let raw = if deflated { unzlib(strip).0 } else { strip.to_vec() };
        let mut values: Vec<u16> = if bytes_a_sample == 2 {
            raw.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect()
        } else {
            raw.iter().map(|b| u16::from(*b)).collect()
        };
        assert_eq!(values.len() % (width * channels), 0, "whole rows in a strip");
        if tiff.fields.contains_key(&317) && tiff.number(317) == 2 {
            for row in values.chunks_exact_mut(width * channels) {
                for i in channels..row.len() {
                    row[i] = if bytes_a_sample == 2 {
                        row[i].wrapping_add(row[i - channels])
                    } else {
                        u16::from((row[i] as u8).wrapping_add(row[i - channels] as u8))
                    };
                }
            }
        }
        samples.extend(values);
    }
    assert_eq!(samples.len(), width * height * channels, "every sample");
    tiff.samples = samples;
    tiff
}
