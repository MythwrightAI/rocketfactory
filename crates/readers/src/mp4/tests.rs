//! The MP4 reader charged exactly what it keeps, and its work held to the bytes it reads.

use rocketfactory_core::Format;
use rocketfactory_timeline::BLOCK;

use super::scan::Reads;
use super::tables::{Offset, Run, Time};
use super::{Child, Description, Edit, Mp4Limits, Passed, Track};

fn b(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(name);
    out.extend_from_slice(body);
    out
}

fn full(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    b(name, &[&[0, 0, 0, 0][..], body].concat())
}

fn words(values: impl IntoIterator<Item = u32>) -> Vec<u8> {
    values.into_iter().flat_map(|it| it.to_be_bytes()).collect()
}

/// A track's `trak` for a file of `shape` and `n`: a video entry with `n` boxes of 1 KiB each, `n` edits, `n` entries
/// of video, `n` data references, an entry of another kind of `n` bytes, or `n` boxes passed over in its sample table;
/// and its sample table's boxes as given.
fn trak(id: u32, shape: &str, n: u64, mut stbl: Vec<Vec<u8>>) -> Vec<u8> {
    let many = |it: &str| if shape == it { n } else { 0 };
    let (boxes, edits) = (many("boxes"), many("edits"));
    let mut tkhd = words([0, 0, id, 0, 0, 0, 0, 0, 0]);
    tkhd.extend(words([0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000, 64 << 16, 64 << 16]));
    let mut entry = vec![0; 6];
    entry.extend([0, 1]);
    entry.extend([0; 16]);
    entry.extend([0, 64, 0, 64]);
    entry.extend([0; 50]);
    for _ in 0..boxes {
        entry.extend(b(b"colr", &[7; 1016]));
    }
    let entries = if shape == "descriptions" { n } else { 1 };
    let stsd = if shape == "other" {
        let other = [vec![0, 0, 0, 0, 0, 0, 0, 1], vec![9; n as usize]].concat();
        full(b"stsd", &[words([1]), b(b"text", &other)].concat())
    } else {
        let all: Vec<u8> = (0..entries).flat_map(|_| b(b"avc1", &entry)).collect();
        full(b"stsd", &[words([entries as u32]), all].concat())
    };
    let references = if shape == "references" { n } else { 1 };
    let url: Vec<u8> = full(b"url ", &[]).iter().enumerate().map(|(n, &x)| if n == 11 { 1 } else { x }).collect();
    let dref = full(b"dref", &[words([references as u32]), url.repeat(references as usize)].concat());
    for _ in 0..many("passed") {
        stbl.push(b(b"free", &[]));
    }
    let stbl = b(b"stbl", &[vec![stsd], stbl].concat().concat());
    let minf = b(b"minf", &[b(b"dinf", &dref), stbl].concat());
    let handler = if shape == "other" { b"text" } else { b"vide" };
    let hdlr = full(b"hdlr", &[words([0]), handler.to_vec(), vec![0; 13]].concat());
    let mdia = b(b"mdia", &[full(b"mdhd", &words([0, 0, 24, 0, 0])), hdlr, minf].concat());
    let mut parts = vec![full(b"tkhd", &tkhd)];
    if edits > 0 {
        let elst: Vec<u8> = (0..edits).flat_map(|_| words([1, 0, 0x10000])).collect();
        parts.push(b(b"edts", &full(b"elst", &[words([edits as u32]), elst].concat())));
    }
    parts.push(mdia);
    b(b"trak", &parts.concat())
}

/// The file of `shape` with `n` of what it repeats: ftyp, mdat of a byte a sample, then moov.
fn document(shape: &str, n: u64) -> Vec<u8> {
    let brands = if shape == "ftyp" { n } else { 0 };
    let ftyp = b(b"ftyp", &[b"isom\0\0\x02\0isom".to_vec(), b"mp41".repeat(brands as usize)].concat());
    let samples = match shape {
        "sizes" | "chunks" | "times" | "offsets" | "sync" | "mdats" => n,
        "runs" => n + n / 2,
        _ => 1,
    };
    let tracks = if shape == "tracks" { n } else { 1 };
    let payload = (ftyp.len() + 8) as u32;
    let mut mdat = if shape == "mdats" {
        (0..n).flat_map(|_| b(b"mdat", &[0])).collect()
    } else {
        b(b"mdat", &vec![0; (samples * tracks) as usize])
    };
    if shape == "top" {
        for _ in 0..n {
            mdat.extend(b(b"free", &[]));
        }
    }
    let mut traks = Vec::new();
    for t in 0..tracks {
        let at = payload + (t * samples) as u32;
        let stsz = match shape {
            "sizes" => full(b"stsz", &[words([0, n as u32]), words((0..n).map(|_| 1))].concat()),
            _ => full(b"stsz", &words([1, samples as u32])),
        };
        let (stco, stsc) = match shape {
            "chunks" => (
                full(b"stco", &[words([n as u32]), words((0..n).map(|k| at + k as u32))].concat()),
                full(b"stsc", &words([1, 1, 1, 1])),
            ),
            // Each chunk in an mdat of its own, nine bytes after the one before.
            "mdats" => (
                full(b"stco", &[words([n as u32]), words((0..n).map(|k| at + 9 * k as u32))].concat()),
                full(b"stsc", &words([1, 1, 1, 1])),
            ),
            "runs" => {
                let mut offsets = Vec::new();
                let mut runs = Vec::new();
                let mut here = at;
                for k in 0..n as u32 {
                    offsets.push(here);
                    let per = 1 + k % 2;
                    here += per;
                    runs.extend([k + 1, per, 1]);
                }
                (
                    full(b"stco", &[words([n as u32]), words(offsets)].concat()),
                    full(b"stsc", &[words([n as u32]), words(runs)].concat()),
                )
            }
            _ => (full(b"stco", &words([1, at])), full(b"stsc", &words([1, 1, samples as u32, 1]))),
        };
        let stts = match shape {
            "times" => full(b"stts", &[words([n as u32]), words((0..n).flat_map(|_| [1, 1]))].concat()),
            _ => full(b"stts", &words([1, samples as u32, 1])),
        };
        let mut stbl = vec![stts, stsc, stsz, stco];
        if shape == "offsets" {
            stbl.push(full(b"ctts", &[words([n as u32]), words((0..n).flat_map(|_| [1, 0]))].concat()));
        }
        if shape == "sync" {
            stbl.push(full(b"stss", &[words([n as u32]), words((1..=n).map(|k| k as u32))].concat()));
        }
        traks.push(trak(t as u32 + 1, shape, n, stbl));
    }
    let mvhd = full(b"mvhd", &[words([0, 0, 1000, 0, 0x10000]), vec![0; 80]].concat());
    let moov = b(b"moov", &[vec![mvhd], traks].concat().concat());
    [ftyp, mdat, moov].concat()
}

/// What reading a file of `shape` and `n` charges, the steps it takes, and its bytes.
fn read(shape: &str, n: u64) -> (u64, u64, u64) {
    let bytes = document(shape, n);
    let mut kept = super::Kept::new(Mp4Limits::DEFAULT.kept, "bytes of what it says");
    super::parse(&bytes[..], &Mp4Limits::DEFAULT, &Format::Mp4.limits(), &mut kept)
        .unwrap_or_else(|why| panic!("{shape} {n}: {why}"));
    (kept.kept(), kept.steps(), bytes.len() as u64)
}

fn kept(shape: &str, n: u64) -> u64 {
    read(shape, n).0
}

/// One more of each thing a table keeps costs exactly its bytes in moov, held while it is read, and its entry in the
/// list it is kept in, each list made at exactly its room: no more and no less.
#[test]
fn each_thing_kept_is_charged_exactly() {
    let one = |shape: &str, n: u64| kept(shape, n + 1) - kept(shape, n);
    // A size: 4 bytes of moov and 4 of the table; at every 256th, 8 more for its running sum.
    assert_eq!(one("sizes", 254), 8);
    assert_eq!(one("sizes", 256), 16);
    // A chunk's offset: 4 bytes of moov, 8 kept.
    assert_eq!(one("chunks", 10), 4 + 8);
    // A run of decode times, of presentation offsets, a sync sample, an edit.
    assert_eq!(one("times", 10), 8 + size_of::<Time>() as u64);
    assert_eq!(one("offsets", 10), 8 + size_of::<Offset>() as u64);
    assert_eq!(one("sync", 10), 4 + 4);
    assert_eq!(one("edits", 10), 12 + size_of::<Edit>() as u64);
    // A run of samples to chunks beside a chunk: 12 and 4 bytes of moov, and the run and the offset kept.
    assert_eq!(one("runs", 10), 12 + 4 + size_of::<Run>() as u64 + 8);
    // A box of a sample entry: its 1,024 bytes in moov, its 1,016 bytes kept as a block, and room for four in its list
    // before the first, eight before the fifth.
    let child = 1024 + 1016 + BLOCK as u64;
    assert_eq!(one("boxes", 1), child);
    assert_eq!(one("boxes", 4), child + (8 * size_of::<Child>() + BLOCK) as u64);
    assert_eq!(one("boxes", 0), child + (4 * size_of::<Child>() + BLOCK) as u64);
    // An mdat: 9 bytes of file and none of moov, but 4 of the offset and 8 kept of it, and room for its payload's place
    // in the list of them as it grows by doubling, at 4, 8, 16.
    assert_eq!(one("mdats", 5), 4 + 8);
    assert_eq!(one("mdats", 4), 4 + 8 + (8 * size_of::<(u64, u64)>() + BLOCK) as u64);
}

/// The bytes of a file of `shape` and `n + 1` past one of `n`, less those of its media.
fn more(shape: &str, n: u64, media: u64) -> u64 {
    (document(shape, n + 1).len() - document(shape, n).len()) as u64 - media
}

/// The things kept once a track, an entry or a box, and moov's and ftyp's bodies while they are held, each charged
/// exactly: one more costs its bytes of the file and what it is kept as, no more and no less.
#[test]
fn each_thing_kept_beside_the_tables_is_charged_exactly() {
    let one = |shape: &str, n: u64| kept(shape, n + 1) - kept(shape, n);
    let block = BLOCK as u64;
    // A track: its trak's bytes in moov, a byte more of media (not charged), itself in the list of tracks, made at
    // exactly its room, and five lists of one: its chunk, its run of samples to chunks, its run of decode times, its
    // description and its data reference. At the fifth, the list of the traks found grows from four to eight.
    let track = more("tracks", 5, 1) + size_of::<Track>() as u64;
    let lists = (8 + size_of::<Run>() + size_of::<Time>() + size_of::<Description>() + 1) as u64 + 5 * block;
    assert_eq!(one("tracks", 5), track + lists);
    assert_eq!(one("tracks", 4), track + lists + (8 * size_of::<&[u8]>()) as u64 + block);
    // A description: its entry in moov and itself in the list, made at exactly the count.
    assert_eq!(one("descriptions", 3), more("descriptions", 3, 0) + size_of::<Description>() as u64);
    // A data reference: 12 bytes of moov, and a byte kept, the list made at exactly the count.
    assert_eq!(one("references", 3), 12 + 1);
    // An entry of another kind: a byte more of moov, and a byte more of the block it is kept as.
    assert_eq!(one("other", 3), 1 + 1);
    // A compatible brand: four bytes more of ftyp, charged while it is held, though no byte of it is kept.
    assert_eq!(more("ftyp", 3, 0), 4);
    assert_eq!(one("ftyp", 3), 4);
    // A box passed over: its 8 bytes in moov, and its name and where it was, 8 bytes, in a list that grows by doubling.
    let passed = size_of::<Passed>() as u64;
    assert_eq!(passed, 8);
    assert_eq!(one("passed", 5), 8);
    assert_eq!(one("passed", 4), 8 + 8 * passed + block);
    assert_eq!(one("passed", 0), 8 + 4 * passed + block);
}

/// The reads of the file are counted and held to the most a movie within its top-level boxes needs: two a box and two
/// more. No file within the limit of boxes asks one more (`the_file_is_read_in_few_reads_none_into_the_media`), so the
/// count is held here, read by read, and one past it is refused for its own reason.
#[test]
fn a_read_past_the_most_is_refused() {
    let bytes = [0u8; 64];
    let limits = Mp4Limits { top: 3, ..Mp4Limits::DEFAULT };
    let mut reads = Reads::new(&bytes[..], &limits);
    for n in 0..8 {
        reads.read(n * 8, &mut [0; 8]).expect("within the most");
    }
    let why = reads.read(0, &mut [0; 8]).expect_err("one past the most").to_string();
    assert!(why.contains("reads of the file"), "{why}");
}

/// The work a file asks is held to its bytes: the steps of every shape (an entry read, a box visited, a chunk held to the
/// media and each probe of the search for its mdat) are fewer than twice its bytes, and no more a byte at ten times the
/// things than at one. A path that walked all before it for each thing would take ten times as many: each is a fault.
#[test]
fn the_steps_a_file_takes_are_held_to_its_bytes() {
    for shape in
        ["sizes", "chunks", "times", "offsets", "runs", "sync", "boxes", "mdats", "top", "references", "passed"]
    {
        let few = matches!(shape, "boxes" | "mdats" | "top" | "references" | "passed");
        let (most, step) = if few { (4_000, 400) } else { (20_000, 2_000) };
        let (_, small, small_bytes) = read(shape, step);
        let (_, large, large_bytes) = read(shape, most);
        // An mdat of a byte is nine bytes of file and the search for it a dozen probes: twice the bytes for all.
        assert!(large < 2 * large_bytes, "{shape}: {large} steps for {large_bytes} bytes");
        let (a, b) = (large as f64 / large_bytes as f64, small as f64 / small_bytes as f64);
        // The search for an mdat halves, a few probes more at ten times the mdats.
        let room = if shape == "mdats" { 1.5 } else { 1.1 };
        assert!(a <= room * b, "{shape}: {a} steps a byte at {most}, {b} at {step}");
    }
}

#[test]
fn charged_reads_respect_both_limits_and_restore_on_refusal() {
    let file = document("sizes", 256);
    let core = Format::Mp4.limits();
    let limits = Mp4Limits::DEFAULT;
    let expected = super::read(file.as_slice()).unwrap();
    let bytes = kept("sizes", 256);
    for (room, limit) in [(bytes - 1, bytes), (bytes, bytes - 1), (bytes, bytes)] {
        let mut budget = rocketfactory_media::Budget::new(room + 17);
        budget.charge(17).unwrap();
        let before = budget.clone();
        let bounded = Mp4Limits { kept: limit, ..limits };
        let result = super::read_charged(file.as_slice(), &bounded, &core, &mut budget);
        if room == bytes && limit == bytes {
            let movie = result.unwrap();
            let held = movie.held();
            assert_eq!(movie, expected);
            assert_eq!(held, bytes);
            assert_eq!(budget.left(), 0);
            drop(movie);
            budget.release(held).unwrap();
        } else {
            assert!(result.is_err());
        }
        assert_eq!(budget, before);
    }
}

#[test]
fn sequential_walk_matches_lookup_across_table_boundaries() {
    for shape in ["runs", "times", "offsets", "sizes", "sync", "chunks", "mdats"] {
        let file = document(shape, 514);
        let movie = super::read(file.as_slice()).unwrap();
        let track = &movie.tracks[0];
        assert!(track.walk().eq((0..track.samples()).map(|n| track.sample(n).unwrap())), "{shape}");
    }
}

#[test]
fn every_singleton_and_requirement_is_enforced_under_its_parent() {
    use super::boxes::Once;
    use rocketfactory_media::mp4::{BOXES, Need, Needed, needed, once};
    for row in BOXES {
        let parent = row.parent;
        let mut found = Once::new(parent);
        for need in needed(parent) {
            let name = match need {
                Needed::Box(name) => name,
                Needed::OneOf(group) if group.contains(&row.name) => continue,
                Needed::OneOf(group) => group[0],
            };
            if name != row.name {
                found.take(name, &[]).unwrap();
            }
        }
        if row.need != Need::No {
            assert!(found.check().is_err(), "{row:?}");
            found.take(row.name, &[]).unwrap();
            found.check().unwrap();
        }
        if once(parent).any(|name| name == row.name) {
            let mut twice = Once::new(parent);
            assert!(twice.take(row.name, &[]).unwrap());
            assert!(twice.take(row.name, &[]).is_err(), "{row:?}");
        }
    }
}

#[test]
fn charged_refusals_name_the_binding_limit_and_count_only_this_read() {
    use rocketfactory_media::Budget;

    let file = document("sizes", 256);
    let source = file.as_slice();
    let core = Format::Mp4.limits();
    let needed = kept("sizes", 256);
    let short = needed - 1;
    let bounded = Mp4Limits { kept: short, ..Mp4Limits::DEFAULT };
    let format = super::read_within(source, &bounded, &core).unwrap_err();
    assert_eq!(
        format.to_string(),
        format!(
            "The file was not read: it asks for {needed} bytes of what it says, and its format allows at most {short}."
        )
    );

    // A wider budget (even the largest) and a tie must give the ordinary format refusal.
    for most in [short + 5000, 1 << 30, u64::MAX] {
        let mut budget = Budget::new(most);
        budget.charge(5000).unwrap();
        let before = budget.clone();
        let error = super::read_charged(source, &bounded, &core, &mut budget).unwrap_err();
        assert_eq!(budget, before);
        assert_eq!(error, format);
    }

    // The same room, this time only the caller's limit binds.
    for most in [short + 5000, u64::MAX] {
        let mut budget = Budget::new(most);
        budget.charge(most - short).unwrap();
        let before = budget.clone();
        let error = super::read_charged(source, &Mp4Limits::DEFAULT, &core, &mut budget).unwrap_err();
        assert_eq!(error, crate::ReadError::Budget { asked: Some(needed), left: short });
        assert_eq!(budget, before);
        assert_eq!(
            error.to_string(),
            format!(
                "The file was not read: this read needs {needed} bytes, and the caller's budget has {short} bytes left."
            )
        );
    }
}
