//! A layered document as its writer makes it, read back, for the tests alone (the module above says why).

use std::collections::BTreeMap;

use super::Bytes;

/// What a layered document holds.
pub(crate) struct Document {
    pub(crate) channels: u16,
    pub(crate) height: u32,
    pub(crate) width: u32,
    pub(crate) depth: u16,
    pub(crate) mode: u16,
    pub(crate) resources: BTreeMap<u16, Vec<u8>>,
    /// The layer count as written: negative when the composite's fourth channel is its transparency.
    pub(crate) count: i16,
    /// Whether the records were in an `Lr16` block, the main layer information left empty.
    pub(crate) in_lr16: bool,
    pub(crate) layers: Vec<Layer>,
    /// The composite's channels, each its samples row by row.
    pub(crate) composite: Vec<Vec<u16>>,
}

/// A layer record and its channels.
pub(crate) struct Layer {
    /// Top, left, bottom, right.
    pub(crate) edges: [i32; 4],
    pub(crate) key: [u8; 4],
    pub(crate) opacity: u8,
    pub(crate) clipping: u8,
    pub(crate) flags: u8,
    /// The mask's edges and its colour outside them, where it has one.
    pub(crate) mask: Option<([i32; 4], u8)>,
    pub(crate) name: Vec<u8>,
    pub(crate) blocks: BTreeMap<[u8; 4], Vec<u8>>,
    /// Each channel by its id: its compression and its samples row by row.
    pub(crate) channels: Vec<(i16, u16, Vec<u16>)>,
    /// Each PackBits-coded row's declared length, beside the row's own.
    pub(crate) packed_rows: Vec<(u64, u64)>,
}

pub(crate) fn read(data: &[u8]) -> Document {
    let mut b = Bytes::new(data);
    assert_eq!(b.take(4), b"8BPS", "the signature");
    assert_eq!(b.u16(), 1, "version 1");
    assert_eq!(b.take(6), [0; 6], "reserved");
    let (channels, height, width, depth, mode) = (b.u16(), b.u32(), b.u32(), b.u16(), b.u16());
    assert_eq!(b.u32(), 0, "no colour mode data");
    let resources_end = b.u32() as usize + b.at;
    let mut resources = BTreeMap::new();
    while b.at < resources_end {
        assert_eq!(b.take(4), b"8BIM", "a resource's signature");
        let id = b.u16();
        let name = b.u8() as usize;
        b.take(name + (name + 1) % 2);
        let size = b.u32() as usize;
        resources.insert(id, b.take(size).to_vec());
        b.take(size % 2);
    }
    assert_eq!(b.at, resources_end, "the resources' length");
    let section_end = b.u32() as usize + b.at;
    let info_length = b.u32() as usize;
    let (mut count, mut layers, mut in_lr16) = (0, Vec::new(), false);
    if info_length > 0 {
        let end = b.at + info_length;
        (count, layers) = layer_info(&mut b, depth);
        assert!(b.at <= end && end - b.at < 2, "the layer information's length, padded to two");
        b.at = end;
    }
    assert_eq!(b.u32(), 0, "no global layer mask");
    while b.at < section_end {
        assert_eq!(b.take(4), b"8BIM", "a block's signature");
        let key = b.take(4);
        let length = b.u32() as usize;
        let end = b.at + length;
        if key == b"Lr16" {
            assert_eq!(info_length, 0, "Lr16 instead of the main layer information");
            (count, layers) = layer_info(&mut b, depth);
            in_lr16 = true;
        }
        assert!(b.at <= end, "a block's length");
        b.at = end;
    }
    assert_eq!(b.at, section_end, "the layers and masks section's length");
    assert_eq!(b.u16(), 0, "the composite raw");
    let plane = width as usize * height as usize;
    let composite = (0..channels).map(|_| samples(b.take(plane * usize::from(depth / 8)), depth)).collect();
    assert_eq!(b.at, data.len(), "nothing after the composite");
    Document { channels, height, width, depth, mode, resources, count, in_lr16, layers, composite }
}

fn samples(bytes: &[u8], depth: u16) -> Vec<u16> {
    if depth == 16 {
        bytes.as_chunks::<2>().0.iter().map(|b| u16::from_be_bytes(*b)).collect()
    } else {
        bytes.iter().map(|b| u16::from(*b)).collect()
    }
}

fn layer_info(b: &mut Bytes<'_>, depth: u16) -> (i16, Vec<Layer>) {
    let count = b.i16();
    let mut layers = Vec::new();
    let mut lengths = Vec::new();
    for _ in 0..count.unsigned_abs() {
        let edges = [b.i32(), b.i32(), b.i32(), b.i32()];
        let n = b.u16();
        let ids: Vec<(i16, u32)> = (0..n).map(|_| (b.i16(), b.u32())).collect();
        assert_eq!(b.take(4), b"8BIM", "a blend mode's signature");
        let key: [u8; 4] = b.take(4).try_into().expect("four");
        let (opacity, clipping, flags) = (b.u8(), b.u8(), b.u8());
        assert_eq!(b.u8(), 0, "filler");
        let extra_end = b.u32() as usize + b.at;
        let mask_length = b.u32();
        let mask = match mask_length {
            0 => None,
            20 => {
                let edges = [b.i32(), b.i32(), b.i32(), b.i32()];
                let colour = b.u8();
                assert_eq!(b.take(3), [0, 0, 0], "a mask's flags and padding");
                Some((edges, colour))
            }
            other => panic!("a mask of {other} bytes"),
        };
        assert_eq!(b.u32(), 0, "no blending ranges");
        let length = usize::from(b.u8());
        let name = b.take(length).to_vec();
        b.take((4 - (length + 1) % 4) % 4);
        let mut blocks = BTreeMap::new();
        while b.at < extra_end {
            assert_eq!(b.take(4), b"8BIM", "a block's signature");
            let key: [u8; 4] = b.take(4).try_into().expect("four");
            let size = b.u32() as usize;
            assert_eq!(size % 4, 0, "a block padded to four");
            blocks.insert(key, b.take(size).to_vec());
        }
        assert_eq!(b.at, extra_end, "the extra data's length");
        lengths.push(ids.clone());
        layers.push(Layer {
            edges,
            key,
            opacity,
            clipping,
            flags,
            mask,
            name,
            blocks,
            channels: Vec::new(),
            packed_rows: Vec::new(),
        });
    }
    for (layer, ids) in layers.iter_mut().zip(lengths) {
        for (id, length) in ids {
            let start = b.at;
            let edges = if id == -2 { layer.mask.expect("a mask").0 } else { layer.edges };
            let (rows, columns) = ((edges[2] - edges[0]) as usize, (edges[3] - edges[1]) as usize);
            let line = columns * usize::from(depth / 8);
            let compression = b.u16();
            let values = match compression {
                0 => samples(b.take(rows * line), depth),
                1 => {
                    let counts: Vec<usize> = (0..rows).map(|_| usize::from(b.u16())).collect();
                    let mut out = Vec::with_capacity(rows * line);
                    for count in counts {
                        layer.packed_rows.push((count as u64, line as u64));
                        let row = unpack(b.take(count));
                        assert_eq!(row.len(), line, "a row unpacks to its length");
                        out.extend(row);
                    }
                    samples(&out, depth)
                }
                other => panic!("compression {other}"),
            };
            assert_eq!(b.at - start, length as usize, "channel {id}'s length");
            layer.channels.push((id, compression, values));
        }
    }
    (count, layers)
}

/// PackBits undone.
pub(crate) fn unpack(mut coded: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some((&header, rest)) = coded.split_first() {
        let n = header as i8;
        if n >= 0 {
            out.extend_from_slice(&rest[..n as usize + 1]);
            coded = &rest[n as usize + 1..];
        } else {
            assert!(n != -128, "-128 is no op, and no writer here sends it");
            out.extend(std::iter::repeat_n(rest[0], (1 - i16::from(n)) as usize));
            coded = &rest[1..];
        }
    }
    out
}
