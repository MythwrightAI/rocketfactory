//! Movies written by hand, from values: a box tree a test may change before it is written out, and the tracks that
//! make one. The fuzzer's seeds are written here, and each test that breaks a rule breaks it in the tree.

/// How a box says its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Size {
    /// In 32 bits, as most boxes do.
    Small,
    /// As 1, and in 64 bits after the name.
    Large,
    /// As 0: to the end of the file.
    Zero,
    /// As this, whatever the box holds.
    Said(u32),
}

/// A box: its name, how it says its size, and its bytes or its boxes.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(crate) name: [u8; 4],
    pub(crate) size: Size,
    pub(crate) bytes: Vec<u8>,
    pub(crate) kids: Vec<Node>,
}

impl Node {
    pub(crate) fn leaf(name: &[u8; 4], bytes: Vec<u8>) -> Self {
        Self { name: *name, size: Size::Small, bytes, kids: Vec::new() }
    }

    /// A full box: its version, no flags, and its fields.
    pub(crate) fn full(name: &[u8; 4], version: u8, fields: &[u8]) -> Self {
        let mut bytes = vec![version, 0, 0, 0];
        bytes.extend_from_slice(fields);
        Self::leaf(name, bytes)
    }

    /// A box of boxes, `bytes` before them.
    pub(crate) fn of(name: &[u8; 4], kids: Vec<Self>) -> Self {
        Self { name: *name, size: Size::Small, bytes: Vec::new(), kids }
    }

    pub(crate) fn len(&self) -> usize {
        let header = if self.size == Size::Large { 16 } else { 8 };
        header + self.bytes.len() + self.kids.iter().map(Self::len).sum::<usize>()
    }

    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        let len = self.len();
        let small = match self.size {
            Size::Small => u32::try_from(len).expect("a small box"),
            Size::Large => 1,
            Size::Zero => 0,
            Size::Said(said) => said,
        };
        out.extend_from_slice(&small.to_be_bytes());
        out.extend_from_slice(&self.name);
        if self.size == Size::Large {
            out.extend_from_slice(&(len as u64).to_be_bytes());
        }
        out.extend_from_slice(&self.bytes);
        for kid in &self.kids {
            kid.write(out);
        }
    }

    /// The `nth` box named `name` within this one, along `path`.
    pub(crate) fn at(&mut self, path: &[(&[u8; 4], usize)]) -> &mut Self {
        let Some(((name, nth), rest)) = path.split_first() else { return self };
        let kid = self.kids.iter_mut().filter(|it| &it.name == *name).nth(*nth);
        kid.unwrap_or_else(|| panic!("no {} {nth}", String::from_utf8_lossy(*name))).at(rest)
    }

    /// The boxes named `name` within this one taken out, the first's place given.
    pub(crate) fn without(&mut self, name: &[u8; 4]) -> usize {
        let at = self.kids.iter().position(|it| &it.name == name).expect("there");
        self.kids.retain(|it| &it.name != name);
        at
    }
}

pub(crate) fn u16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|it| it.to_be_bytes()).collect()
}

pub(crate) fn u32s(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|it| it.to_be_bytes()).collect()
}

/// The identity matrix, as a track header writes it.
pub(crate) const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

/// What a track is made of.
#[derive(Clone, Debug)]
pub(crate) struct Tk {
    pub(crate) id: u32,
    pub(crate) handler: [u8; 4],
    pub(crate) timescale: u32,
    /// Its sample entry, a box whole.
    pub(crate) entry: Node,
    /// Each sample's size, or one size for so many.
    pub(crate) sizes: Sizes,
    /// Samples in each chunk, in order.
    pub(crate) chunks: Vec<u32>,
    /// Runs of decode times: (samples, delta).
    pub(crate) stts: Vec<(u32, u32)>,
    /// The version of its presentation offsets and their runs: (samples, offset).
    pub(crate) ctts: Option<(u8, Vec<(u32, i32)>)>,
    pub(crate) stss: Option<Vec<u32>>,
    /// Its edits: (duration, media time), in version 0 or 1.
    pub(crate) elst: Option<(u8, Vec<(u64, i64)>)>,
    pub(crate) co64: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum Sizes {
    Each(Vec<u32>),
    Uniform(u32, u32),
}

impl Sizes {
    pub(crate) fn of(&self, n: usize) -> u32 {
        match self {
            Self::Each(sizes) => sizes[n],
            Self::Uniform(size, _) => *size,
        }
    }
}

/// A video sample entry, `avc1`, of so many pixels and an `avcC` of a few bytes.
pub(crate) fn video_entry(width: u16, height: u16) -> Node {
    let mut bytes = vec![0; 6];
    bytes.extend(u16s(&[1]));
    bytes.extend([0; 16]);
    bytes.extend(u16s(&[width, height]));
    bytes.extend(u32s(&[0x0048_0000, 0x0048_0000, 0]));
    bytes.extend(u16s(&[1]));
    bytes.extend([0; 32]);
    bytes.extend(u16s(&[24, 0xffff]));
    Node { kids: vec![Node::leaf(b"avcC", vec![1, 0x64, 0, 0x1f, 0xff])], ..Node::leaf(b"avc1", bytes) }
}

/// A sound sample entry, `mp4a`, of so many channels and samples a second, and an `esds` of a few bytes.
pub(crate) fn sound_entry(channels: u16, rate: u16) -> Node {
    let mut bytes = vec![0; 6];
    bytes.extend(u16s(&[1, 0, 0, 0, 0, channels, 16, 0, 0, rate, 0]));
    Node { kids: vec![Node::full(b"esds", 0, &[3, 2, 0, 1])], ..Node::leaf(b"mp4a", bytes) }
}

impl Tk {
    pub(crate) fn video(id: u32, sizes: Vec<u32>, chunks: Vec<u32>, stts: Vec<(u32, u32)>) -> Self {
        Self {
            id,
            handler: *b"vide",
            timescale: 12_800,
            entry: video_entry(640, 360),
            sizes: Sizes::Each(sizes),
            chunks,
            stts,
            ctts: None,
            stss: None,
            elst: None,
            co64: false,
        }
    }

    pub(crate) fn sound(id: u32, size: u32, count: u32, per: u32) -> Self {
        Self {
            id,
            handler: *b"soun",
            timescale: 48_000,
            entry: sound_entry(2, 48_000),
            sizes: Sizes::Uniform(size, count),
            chunks: vec![per; (count / per) as usize],
            stts: vec![(count, 1024)],
            ctts: None,
            stss: None,
            elst: None,
            co64: false,
        }
    }

    /// The bytes of each chunk, in order, each sample's bytes its track's id and its number.
    fn chunk_bytes(&self) -> Vec<Vec<u8>> {
        let mut sample = 0;
        self.chunks
            .iter()
            .map(|&per| {
                let mut out = Vec::new();
                for _ in 0..per {
                    let size = self.sizes.of(sample);
                    out.extend((0..size).map(|k| (self.id as usize * 31 + sample + k as usize) as u8));
                    sample += 1;
                }
                out
            })
            .collect()
    }

    /// Its `trak`, its chunks at `offsets`.
    fn trak(&self, offsets: &[u64]) -> Node {
        let tkhd = {
            let mut fields = u32s(&[0, 0, self.id, 0, 0, 0, 0, 0, 0]);
            fields.extend(u32s(&MATRIX));
            fields.extend(u32s(&[640 << 16, 360 << 16]));
            Node::full(b"tkhd", 0, &fields)
        };
        let mdhd = Node::full(b"mdhd", 0, &[u32s(&[0, 0, self.timescale, u32::MAX]), vec![0x55, 0xc4, 0, 0]].concat());
        let mut hdlr = u32s(&[0]);
        hdlr.extend(self.handler);
        hdlr.extend([0; 13]);
        let dref = Node { kids: vec![Node::full(b"url ", 0, &[]).flags(1)], ..Node::full(b"dref", 0, &u32s(&[1])) };
        let stsd = Node { kids: vec![self.entry.clone()], ..Node::full(b"stsd", 0, &u32s(&[1])) };
        let pairs = |runs: &[(u32, u32)]| {
            let mut out = u32s(&[runs.len() as u32]);
            for &(a, b) in runs {
                out.extend(u32s(&[a, b]));
            }
            out
        };
        let mut stbl = vec![stsd, Node::full(b"stts", 0, &pairs(&self.stts))];
        if let Some((version, runs)) = &self.ctts {
            let runs: Vec<(u32, u32)> = runs.iter().map(|&(n, offset)| (n, offset as u32)).collect();
            stbl.push(Node::full(b"ctts", *version, &pairs(&runs)));
        }
        let mut stsc: Vec<(u32, u32, u32)> = Vec::new();
        for (n, &per) in self.chunks.iter().enumerate() {
            if stsc.last().is_none_or(|it| it.1 != per) {
                stsc.push((n as u32 + 1, per, 1));
            }
        }
        let mut fields = u32s(&[stsc.len() as u32]);
        for (chunk, per, description) in stsc {
            fields.extend(u32s(&[chunk, per, description]));
        }
        stbl.push(Node::full(b"stsc", 0, &fields));
        stbl.push(match &self.sizes {
            Sizes::Each(sizes) => Node::full(b"stsz", 0, &[u32s(&[0, sizes.len() as u32]), u32s(sizes)].concat()),
            Sizes::Uniform(size, count) => Node::full(b"stsz", 0, &u32s(&[*size, *count])),
        });
        stbl.push(if self.co64 {
            let mut fields = u32s(&[offsets.len() as u32]);
            fields.extend(offsets.iter().flat_map(|it| it.to_be_bytes()));
            Node::full(b"co64", 0, &fields)
        } else {
            let offsets: Vec<u32> = offsets.iter().map(|&it| it as u32).collect();
            Node::full(b"stco", 0, &[u32s(&[offsets.len() as u32]), u32s(&offsets)].concat())
        });
        if let Some(sync) = &self.stss {
            stbl.push(Node::full(b"stss", 0, &[u32s(&[sync.len() as u32]), u32s(sync)].concat()));
        }
        let minf = Node::of(
            b"minf",
            vec![Node::full(b"vmhd", 0, &[0; 8]), Node::of(b"dinf", vec![dref]), Node::of(b"stbl", stbl)],
        );
        let mdia = Node::of(b"mdia", vec![mdhd, Node::full(b"hdlr", 0, &hdlr), minf]);
        let mut trak = vec![tkhd];
        if let Some((version, edits)) = &self.elst {
            let mut fields = u32s(&[edits.len() as u32]);
            for &(duration, media_time) in edits {
                if *version == 1 {
                    fields.extend(duration.to_be_bytes());
                    fields.extend(media_time.to_be_bytes());
                } else {
                    fields.extend(u32s(&[duration as u32, media_time as i32 as u32]));
                }
                fields.extend(u32s(&[0x0001_0000]));
            }
            trak.push(Node::of(b"edts", vec![Node::full(b"elst", *version, &fields)]));
        }
        trak.push(mdia);
        Node::of(b"trak", trak)
    }
}

impl Node {
    /// It with these flags.
    pub(crate) fn flags(mut self, flags: u32) -> Self {
        self.bytes[1..4].copy_from_slice(&flags.to_be_bytes()[1..]);
        self
    }
}

/// What a movie is made of.
#[derive(Clone, Debug)]
pub(crate) struct Mv {
    pub(crate) brand: [u8; 4],
    pub(crate) timescale: u32,
    pub(crate) tracks: Vec<Tk>,
    /// Whether `moov` comes after `mdat`, so it may be changed without moving a chunk.
    pub(crate) moov_last: bool,
    /// Whether `mdat` says its size as 0, running to the end, as the last box.
    pub(crate) zero: bool,
}

impl Mv {
    pub(crate) fn of(tracks: Vec<Tk>) -> Self {
        Self { brand: *b"isom", timescale: 1000, tracks, moov_last: true, zero: false }
    }

    /// The movie's top-level boxes: `ftyp`, `moov` and `mdat` in its order.
    pub(crate) fn tree(&self) -> Node {
        let ftyp = Node::leaf(b"ftyp", [self.brand.to_vec(), u32s(&[0x200]), b"isomiso2mp41".to_vec()].concat());
        let chunks: Vec<Vec<Vec<u8>>> = self.tracks.iter().map(Tk::chunk_bytes).collect();
        let payload: Vec<u8> = chunks.iter().flatten().flatten().copied().collect();
        let moov = |offsets: &[Vec<u64>]| {
            let mvhd = Node::full(b"mvhd", 0, &[u32s(&[0, 0, self.timescale, 0, 0x0001_0000]), vec![0; 80]].concat());
            let mut kids = vec![mvhd];
            kids.extend(self.tracks.iter().zip(offsets).map(|(track, offsets)| track.trak(offsets)));
            Node::of(b"moov", kids)
        };
        let offsets = |start: u64| {
            let mut at = start;
            chunks
                .iter()
                .map(|chunks| {
                    chunks
                        .iter()
                        .map(|chunk| {
                            let here = at;
                            at += chunk.len() as u64;
                            here
                        })
                        .collect::<Vec<u64>>()
                })
                .collect::<Vec<_>>()
        };
        let mut mdat = Node::leaf(b"mdat", payload);
        if self.zero {
            mdat.size = Size::Zero;
        }
        let top = if self.moov_last {
            let start = (ftyp.len() + 8) as u64;
            vec![ftyp, mdat, moov(&offsets(start))]
        } else {
            let placed = moov(&offsets(0));
            let start = (ftyp.len() + placed.len() + 8) as u64;
            vec![ftyp, moov(&offsets(start)), mdat]
        };
        Node::of(b"file", top)
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        file(&self.tree())
    }
}

/// A tree's top-level boxes written out.
pub(crate) fn file(tree: &Node) -> Vec<u8> {
    let mut out = Vec::new();
    for kid in &tree.kids {
        kid.write(&mut out);
    }
    out
}

/// Each top-level box of a file: its name, where it begins, where its payload begins and where it ends.
pub(crate) fn top(bytes: &[u8]) -> Vec<([u8; 4], u64, u64, u64)> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 8 <= bytes.len() {
        let small = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("four"));
        let name: [u8; 4] = bytes[at + 4..at + 8].try_into().expect("four");
        let (size, header) = match small {
            0 => (bytes.len() - at, 8),
            1 if at + 16 <= bytes.len() => {
                (u64::from_be_bytes(bytes[at + 8..at + 16].try_into().expect("eight")) as usize, 16)
            }
            small => (small as usize, 8),
        };
        if size < header || at + size > bytes.len() {
            break;
        }
        out.push((name, at as u64, (at + header) as u64, (at + size) as u64));
        at += size;
    }
    out
}

/// The fuzzer's seeds, by name.
pub(crate) fn seeds() -> Vec<(&'static str, Mv)> {
    // Video with B-frames: shown in the order 0, 3, 1, 2, ..., starting at 1024, a sync sample at 1 and 6, and an edit
    // from 1024 so it starts at its first frame.
    let mut video = Tk::video(1, vec![900, 120, 80, 90, 130, 870, 110, 70, 95, 100], vec![3, 3, 4], vec![(10, 512)]);
    video.ctts = Some((0, vec![(1, 1024), (1, 2560), (2, 512), (1, 2560), (1, 1024), (1, 2560), (2, 512), (1, 1024)]));
    video.stss = Some(vec![1, 6]);
    video.elst = Some((0, vec![(400, 1024)]));
    // The same pictures with signed offsets (version 1), each 1024 less, so they are shown from 0 with no edit.
    let signed = Tk {
        ctts: Some((1, vec![(1, 0), (1, 1536), (2, -512), (1, 1536), (1, 0), (1, 1536), (2, -512), (1, 0)])),
        elst: None,
        ..video.clone()
    };
    let sound = Tk::sound(1, 2, 10_000, 1_000);
    let mut wide = Tk::video(1, vec![40, 30, 20, 10], vec![2, 2], vec![(4, 512)]);
    wide.co64 = true;
    let intra = Tk::video(1, vec![50; 6], vec![1, 2, 3], vec![(6, 512)]);
    vec![
        ("b-frames-sync-and-an-edit", Mv { moov_last: false, ..Mv::of(vec![video]) }),
        ("sound-of-one-size", Mv { moov_last: false, ..Mv::of(vec![sound]) }),
        ("co64-and-moov-after-mdat", Mv::of(vec![wide])),
        ("all-intra-and-mdat-to-the-end", Mv { moov_last: false, zero: true, ..Mv::of(vec![intra]) }),
        ("b-frames-of-signed-offsets", Mv { moov_last: false, ..Mv::of(vec![signed]) }),
    ]
}
