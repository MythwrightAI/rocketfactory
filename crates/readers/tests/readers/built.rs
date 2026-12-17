//! Files built by hand, byte by byte, as no writer here makes them: small layered documents and TIFFs to which a test
//! adds one thing.

/// A layered document's one layer, two pixels side by side, and what it says of itself.
pub(crate) struct Layer {
    pub(crate) flags: u8,
    /// The mask data, whole: none where empty.
    pub(crate) mask: Vec<u8>,
    pub(crate) ranges: Vec<u8>,
    /// Its channels' ids: alpha, red, green and blue, and the mask's where it has a mask, unless they are given.
    pub(crate) channels: Option<Vec<i16>>,
    /// Tagged blocks: each key, its data and how many zeros pad it, which its length does not count.
    pub(crate) blocks: Vec<([u8; 4], Vec<u8>, usize)>,
    /// The red channel's data whole, its compression word first, in place of its two raw bytes.
    pub(crate) red: Option<Vec<u8>>,
}

impl Layer {
    pub(crate) fn plain() -> Self {
        Self { flags: 8, mask: Vec::new(), ranges: Vec::new(), channels: None, blocks: Vec::new(), red: None }
    }

    /// With one tagged block.
    pub(crate) fn with(key: &[u8; 4], data: &[u8]) -> Self {
        Self { blocks: vec![(*key, data.to_vec(), 0)], ..Self::plain() }
    }
}

/// The header, with no colour mode data and no resources.
fn header(channels: u16, width: u32, height: u32, depth: u16) -> Vec<u8> {
    let mut out = b"8BPS".to_vec();
    out.extend(1u16.to_be_bytes());
    out.extend([0; 6]);
    out.extend(channels.to_be_bytes());
    out.extend(height.to_be_bytes());
    out.extend(width.to_be_bytes());
    out.extend(depth.to_be_bytes());
    out.extend(3u16.to_be_bytes());
    out.extend([0; 8]);
    out
}

/// `data` after its length.
fn section(out: &mut Vec<u8>, data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
}

fn blocks(out: &mut Vec<u8>, blocks: &[([u8; 4], Vec<u8>, usize)]) {
    for (key, data, padding) in blocks {
        out.extend(b"8BIM");
        out.extend(key);
        section(out, data);
        out.extend(vec![0; *padding]);
    }
}

/// The layer information of `layer`: red 200 then 100, green 100 then 50, blue 50 then 25, its alpha 255 then 128.
pub(crate) fn information(layer: &Layer, count: i16) -> Vec<u8> {
    let mut out = count.to_be_bytes().to_vec();
    for edge in [0i32, 0, 1, 2] {
        out.extend(edge.to_be_bytes());
    }
    let held = |id: i16| match id {
        -2 => [255u8, 0],
        -1 => [255, 128],
        c => [200 >> c, 100 >> c],
    };
    let mask: &[i16] = if layer.mask.is_empty() { &[] } else { &[-2] };
    let ids = layer.channels.clone().unwrap_or_else(|| [&[-1, 0, 1, 2], mask].concat());
    let data = |id: i16| match (&layer.red, id) {
        (Some(red), 0) => red.clone(),
        _ => [[0, 0], held(id)].concat(),
    };
    let channels: Vec<(i16, Vec<u8>)> = ids.into_iter().map(|id| (id, data(id))).collect();
    out.extend((channels.len() as u16).to_be_bytes());
    for (id, data) in &channels {
        out.extend(id.to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
    }
    out.extend(b"8BIMnorm");
    out.extend([255, 0, layer.flags, 0]);
    let mut extra = Vec::new();
    section(&mut extra, &layer.mask);
    section(&mut extra, &layer.ranges);
    extra.extend([1, b'a', 0, 0]);
    blocks(&mut extra, &layer.blocks);
    section(&mut out, &extra);
    for (_, data) in &channels {
        out.extend(data);
    }
    out.extend(vec![0; out.len() % 2]);
    out
}

/// A layered document of 8 bits, two pixels by one: its layer information, the document's own blocks, and a raw composite
/// of `channels`.
pub(crate) fn document(information: &[u8], tail: &[([u8; 4], Vec<u8>, usize)], channels: u16) -> Vec<u8> {
    let mut out = header(channels, 2, 1, 8);
    let mut info = Vec::new();
    section(&mut info, information);
    info.extend([0; 4]);
    blocks(&mut info, tail);
    section(&mut out, &info);
    out.extend([0, 0]);
    for c in 0..channels {
        out.extend([200 >> c.min(3), 100 >> c.min(3)]);
    }
    out
}

/// A layered document of no layers, 5 pixels by 3, its composite's `channels` raw or PackBits-coded. Channel `c` is
/// `10 c + 7 x + 50 y`, but for the last row, which is all `200 + c`.
pub(crate) fn flat(channels: u16, packed: bool) -> Vec<u8> {
    let mut out = header(channels, 5, 3, 8);
    out.extend([0; 4]);
    out.extend(u16::from(packed).to_be_bytes());
    let rows: Vec<[u8; 5]> = (0..channels as u8)
        .flat_map(|c| {
            let row = move |y: u8| [0u8, 1, 2, 3, 4].map(|x| 10 * c + 7 * x + 50 * y);
            [row(0), row(1), [200 + c; 5]]
        })
        .collect();
    if !packed {
        out.extend(rows.iter().flatten());
        return out;
    }
    // Five bytes as they are after a 4; or one byte five times, after 257 - 5.
    let coded: Vec<Vec<u8>> = rows
        .iter()
        .map(|row| if row[0] == row[1] { vec![252, row[0]] } else { [&[4], row.as_slice()].concat() })
        .collect();
    coded.iter().for_each(|row| out.extend((row.len() as u16).to_be_bytes()));
    out.extend(coded.into_iter().flatten());
    out
}

/// A TIFF's field: its tag, its type, how many values and their bytes, little-endian.
pub(crate) type Field = (u16, u16, u32, Vec<u8>);

pub(crate) fn short(tag: u16, value: u16) -> Field {
    (tag, 3, 1, value.to_le_bytes().to_vec())
}

pub(crate) fn longs(tag: u16, values: &[u32]) -> Field {
    (tag, 4, values.len() as u32, values.iter().flat_map(|v| v.to_le_bytes()).collect())
}

/// A field of fractions, each in ten-thousandths.
pub(crate) fn fractions(tag: u16, values: &[u32]) -> Field {
    (tag, 5, values.len() as u32, values.iter().flat_map(|v| [*v, 10_000]).flat_map(u32::to_le_bytes).collect())
}

/// A little-endian TIFF: its header, `data` from byte 8, its fields' longer values, and its directory.
pub(crate) fn tiff(data: &[u8], mut fields: Vec<Field>) -> Vec<u8> {
    let mut out = b"II*\0\0\0\0\0".to_vec();
    out.extend(data);
    fields.sort_by_key(|field| field.0);
    let mut directory = (fields.len() as u16).to_le_bytes().to_vec();
    for (tag, kind, count, values) in fields {
        directory.extend(tag.to_le_bytes());
        directory.extend(kind.to_le_bytes());
        directory.extend(count.to_le_bytes());
        if values.len() <= 4 {
            directory.extend(&values);
            directory.extend(vec![0; 4 - values.len()]);
        } else {
            directory.extend((out.len() as u32).to_le_bytes());
            out.extend(values);
        }
    }
    directory.extend([0; 4]);
    let at = (out.len() as u32).to_le_bytes();
    out[4..8].copy_from_slice(&at);
    out.extend(directory);
    out
}

/// A TIFF of two RGB pixels of 8 bits, raw, with `more` fields.
pub(crate) fn small_tiff(more: Vec<Field>) -> Vec<u8> {
    let mut fields = vec![
        longs(256, &[2]),
        longs(257, &[1]),
        (258, 3, 3, [8u16; 3].iter().flat_map(|b| b.to_le_bytes()).collect()),
        short(262, 2),
        longs(273, &[8]),
        short(277, 3),
        longs(279, &[6]),
    ];
    fields.extend(more);
    tiff(&[200, 100, 50, 100, 50, 25], fields)
}
