//! The MP4 reader: what a movie's tables say is what each sample is found to be; every rule the council's design
//! (decision next-the-mp4-container-read-by-its-tables) and its corrections set is broken on purpose and refused for
//! its own reason; every prefix of a movie is refused or read as the whole; and the file is read in few reads, none of
//! them into a media payload.

use std::cell::{Cell, RefCell};

use rocketfactory_core::{Format, Limits};
use rocketfactory_readers::ReadError;
use rocketfactory_readers::mp4::{self, ByteSource, Kind, Movie, Mp4Limits, Passed, Shape, SourceError};

use crate::movies::{Mv, Node, Size, Tk, file, seeds, top, u32s};

fn read(bytes: &[u8]) -> Result<Movie, ReadError> {
    mp4::read(bytes)
}

/// What a refusal says.
fn refused(bytes: &[u8]) -> String {
    match read(bytes) {
        Ok(_) => panic!("read, and should not be"),
        Err(why) => why.to_string(),
    }
}

/// A movie's tree changed by `change`, written out and refused; what it says.
fn changed(movie: &Mv, change: impl FnOnce(&mut Node)) -> Result<Movie, ReadError> {
    let mut tree = movie.tree();
    change(&mut tree);
    read(&file(&tree))
}

fn said(result: Result<Movie, ReadError>) -> String {
    result.map(|_| ()).expect_err("refused").to_string()
}

/// The `stbl` of the first track.
const STBL: [(&[u8; 4], usize); 5] = [(b"moov", 0), (b"trak", 0), (b"mdia", 0), (b"minf", 0), (b"stbl", 0)];

/// A track of three samples in one chunk, its moov after its mdat.
fn small() -> Mv {
    Mv::of(vec![Tk::video(1, vec![10, 20, 30], vec![3], vec![(3, 100)])])
}

/// The seeds the fuzzer keeps are the movies written here, and each is read.
#[test]
fn the_seeds_are_what_is_written_here_and_each_is_read() {
    let kept: [&[u8]; 5] = [
        include_bytes!("../../fuzz/corpus/mp4/b-frames-sync-and-an-edit.mp4"),
        include_bytes!("../../fuzz/corpus/mp4/sound-of-one-size.mp4"),
        include_bytes!("../../fuzz/corpus/mp4/co64-and-moov-after-mdat.mp4"),
        include_bytes!("../../fuzz/corpus/mp4/all-intra-and-mdat-to-the-end.mp4"),
        include_bytes!("../../fuzz/corpus/mp4/b-frames-of-signed-offsets.mp4"),
    ];
    assert_eq!(seeds().len(), kept.len());
    for ((name, movie), kept) in seeds().into_iter().zip(kept) {
        assert!(movie.bytes() == kept, "{name}: the kept seed is not what is written");
        read(kept).unwrap_or_else(|why| panic!("{name}: {why}"));
    }
}

/// Each sample is found where the tables put it: its bytes in the file, its decode and presentation times, its sync,
/// and the sync sample at or before it; the track's header, entry and edit as written.
#[test]
fn each_sample_is_where_its_tables_put_it() {
    let (_, movie) = seeds().remove(0);
    let bytes = movie.bytes();
    let read = read(&bytes).expect("read");
    assert_eq!((read.brand, read.timescale, read.tracks.len()), (*b"isom", 1000, 1));
    let track = &read.tracks[0];
    assert_eq!(
        (track.id, track.kind, track.timescale, track.duration, track.stated),
        (1, Kind::Video, 12_800, 5120, u64::from(u32::MAX))
    );
    assert_eq!(track.matrix.map(|it| it as u32), crate::movies::MATRIX);
    assert_eq!(track.descriptions.len(), 1);
    let entry = &track.descriptions[0];
    assert_eq!((&entry.code, &entry.shape), (b"avc1", &Shape::Video { width: 640, height: 360 }));
    assert_eq!(
        entry.boxes.iter().map(|it| (it.name, it.bytes.clone())).collect::<Vec<_>>(),
        [(*b"avcC", vec![1, 0x64, 0, 0x1f, 0xff])]
    );
    assert_eq!(track.edits, [mp4::Edit { duration: 400, media_time: 1024 }]);
    let payload = top(&bytes).into_iter().find(|it| &it.0 == b"mdat").expect("mdat").2;
    let sizes = [900, 120, 80, 90, 130, 870, 110, 70, 95, 100];
    let offsets = [1024, 2560, 512, 512, 2560, 1024, 2560, 512, 512, 1024];
    let mut at = payload;
    for n in 0..10 {
        let sample = track.sample(n).expect("a sample");
        assert_eq!(sample.offset, at, "{n}");
        assert_eq!(sample.size, sizes[n as usize]);
        assert_eq!(&bytes[at as usize..at as usize + 2], [(31 + n) as u8, (32 + n) as u8]);
        assert_eq!(sample.decode, 512 * n);
        assert_eq!(sample.presentation, (512 * n) as i64 + offsets[n as usize]);
        assert_eq!((sample.sync, sample.description), (n == 0 || n == 5, 1));
        assert_eq!(track.sync_before(n), Some(if n < 5 { 0 } else { 5 }));
        at += u64::from(sample.size);
    }
    assert_eq!(track.sample(10), None);
    assert_eq!(track.sync_before(10), None);
    assert_eq!(track.edges(100), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
}

/// A table of one size for every sample is kept as that, and a sample of it found by its chunk.
#[test]
fn samples_of_one_size_are_found_by_their_chunk() {
    let (_, movie) = seeds().remove(1);
    let bytes = movie.bytes();
    let read = read(&bytes).expect("read");
    let track = &read.tracks[0];
    assert_eq!((track.kind, track.samples(), track.duration), (Kind::Audio, 10_000, 10_240_000));
    assert_eq!(track.descriptions[0].shape, Shape::Audio { channels: 2, bits: 16, rate: 48_000 << 16 });
    let payload = top(&bytes).into_iter().find(|it| &it.0 == b"mdat").expect("mdat").2;
    for n in [0, 1, 999, 1000, 5555, 9999] {
        let sample = track.sample(n).expect("a sample");
        assert_eq!((sample.offset, sample.size, sample.decode, sample.sync), (payload + 2 * n, 2, 1024 * n, true));
    }
}

/// claude's first: an edit's media time is in presentation time, so it is held to the latest presentation end, not to
/// the decode times' sum. A one-frame clip decoded at 0 for 512 and shown at 1024 may be edited from 1024; a first frame
/// shown at 1024 may be edited from 0; past the end, and below −1, is refused.
#[test]
fn an_edit_is_held_to_the_presentation_end() {
    let one = |media_time: i64, version: u8| {
        let mut track = Tk::video(1, vec![10], vec![1], vec![(1, 512)]);
        track.ctts = Some((version, vec![(1, 1024)]));
        track.elst = Some((version, vec![(100, media_time)]));
        read(&Mv::of(vec![track]).bytes())
    };
    for version in [0, 1] {
        one(1024, version).expect("an edit from the one frame's presentation");
        one(0, version).expect("an edit from 0, before the first frame is shown");
        one(1536, version).expect("an edit from the presentation's end");
        one(-1, version).expect("an empty edit");
        assert!(said(one(1537, version)).contains("an edit's media time"));
        assert!(said(one(-2, version)).contains("an edit's media time"));
    }
}

/// opus's: presentation times may be below 0 (version 1 offsets), and are read; every time is held within 2^62 of 0
/// at both ends of every run, decode and presentation. 2^31 samples of a byte each, 2^31 apart, end at 2^62 exactly; the
/// times are checked before the media is, so a file of a few hundred bytes reaches them.
#[test]
fn presentation_times_below_zero_are_read_and_every_time_is_held_to_two_to_the_62() {
    let mut track = Tk::video(1, vec![10, 10, 10], vec![3], vec![(3, 512)]);
    track.ctts = Some((1, vec![(1, -512), (2, 0)]));
    let movie = read(&Mv::of(vec![track]).bytes()).expect("read");
    assert_eq!(movie.tracks[0].sample(0).expect("first").presentation, -512);
    let far = |delta: u32, ctts: Option<(u8, Vec<(u32, i32)>)>| {
        let mut track = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
        track.ctts = ctts;
        let mut tree = Mv::of(vec![track]).tree();
        let stbl = tree.at(&STBL);
        stbl.at(&[(b"stsz", 0)]).bytes = [vec![0; 4], u32s(&[1, 1 << 31])].concat();
        stbl.at(&[(b"stsc", 0)]).bytes = [vec![0; 4], u32s(&[1, 1, 1 << 31, 1])].concat();
        stbl.at(&[(b"stts", 0)]).bytes = [vec![0; 4], u32s(&[1, 1 << 31, delta])].concat();
        said(read(&file(&tree)))
    };
    // Within: refused only later, by the media its samples would need.
    assert!(far(1 << 31, None).contains("not wholly within the media"));
    assert!(far((1 << 31) + 1, None).contains("decode time"));
    let ahead = |offset: i32| Some((1, vec![(1 << 31, offset)]));
    assert!(far(1 << 31, ahead(0)).contains("not wholly within the media"));
    assert!(far(1 << 31, ahead(1)).contains("presentation time"));
    assert!(far(1, ahead(i32::MIN)).contains("not wholly within the media"), "−2^31 is well within");
}

/// claude's second: ftyp's size may not be 0 or 1, though the allowlist knows both; QuickTime's major brand and a still
/// image's are refused by name; a compatible brand alone lets nothing in or out.
#[test]
fn ftyp_is_held_to_its_size_and_its_major_brand() {
    let movie = small();
    let mut tree = movie.tree();
    tree.kids[0].size = Size::Large;
    let large = file(&tree);
    assert_eq!(rocketfactory_core::identify(&large), Ok(Format::Mp4));
    assert!(refused(&large).contains("\"ftyp\" says a 64-bit size"), "{}", refused(&large));
    let mut tree = movie.tree();
    tree.kids[0].size = Size::Zero;
    assert!(said(read(&file(&tree))).contains("only a last mdat may"));
    for brand in [*b"qt  ", *b"mif1", *b"msf1", *b"heic", *b"heix", *b"avif", *b"avis"] {
        let what = refused(&Mv { brand, ..small() }.bytes());
        assert!(what.contains(&format!("\"{}\"", String::from_utf8_lossy(&brand))), "{what}");
    }
    let mut tree = movie.tree();
    // The compatible brands, of the same length, so no chunk moves.
    tree.kids[0].bytes[8..].copy_from_slice(b"qt  heicmif1");
    read(&file(&tree)).expect("compatible brands are no matter");
    let mut tree = movie.tree();
    tree.kids[0].bytes.truncate(6);
    assert!(said(read(&file(&tree))).contains("length of ftyp"));
}

/// claude's third: an entry of no known kind is kept as its bytes after its data reference, whole, at most 1 MiB.
#[test]
fn an_entry_of_another_kind_is_kept_whole() {
    let mut track = Tk::video(1, vec![10], vec![1], vec![(1, 512)]);
    track.handler = *b"text";
    let mut bytes = vec![0, 0, 0, 0, 0, 0, 0, 1];
    bytes.extend(b"its own fields, not boxes");
    track.entry = Node::leaf(b"tx3g", bytes);
    let movie = read(&Mv::of(vec![track.clone()]).bytes()).expect("read");
    let entry = &movie.tracks[0].descriptions[0];
    assert_eq!(
        (movie.tracks[0].kind, &entry.shape, entry.boxes.len()),
        (Kind::Other, &Shape::Other(b"its own fields, not boxes".to_vec()), 0)
    );
    let limits = Mp4Limits { child: 24, ..Mp4Limits::DEFAULT };
    let bytes = Mv::of(vec![track]).bytes();
    let what =
        mp4::read_within(&bytes[..], &limits, &Format::Mp4.limits()).map(|_| ()).expect_err("too long").to_string();
    assert!(what.contains("bytes of a box of a sample entry"), "{what}");
}

/// claude's fourth: only a last mdat may run to the end; a moov that would, as the last box, is refused, and so is any
/// box within moov that says so.
#[test]
fn only_a_last_mdat_runs_to_the_end() {
    let mut tree = small().tree();
    tree.kids[2].size = Size::Zero;
    assert!(said(read(&file(&tree))).contains("\"moov\" runs to the end of the file"));
    let (_, zero) = seeds().remove(3);
    read(&zero.bytes()).expect("a last mdat of size 0");
    let mut tree = small().tree();
    tree.at(&STBL).kids.push(Node { size: Size::Zero, ..Node::leaf(b"udta", Vec::new()) });
    assert!(said(read(&file(&tree))).contains("\"udta\" runs to the end of the file"));
}

/// claude's smaller: a sample of no bytes is no matter where its chunk is; one of a byte is.
#[test]
fn a_chunk_of_no_bytes_is_not_held_to_the_media() {
    let mut track = Tk::video(1, vec![0, 0, 10], vec![2, 1], vec![(3, 100)]);
    track.co64 = true;
    let movie = Mv::of(vec![track]);
    let mut tree = movie.tree();
    let co64 = [(b"moov", 0), (b"trak", 0), (b"mdia", 0), (b"minf", 0), (b"stbl", 0), (b"co64", 0)];
    tree.at(&co64).bytes[8..16].copy_from_slice(&u64::MAX.to_be_bytes());
    read(&file(&tree)).expect("an empty chunk anywhere");
    tree.at(&co64).bytes[16..24].copy_from_slice(&u64::MAX.to_be_bytes());
    assert!(said(read(&file(&tree))).contains("not wholly within the media"));
}

/// claude's smaller: each box a track needs, missing, is refused by its name; each that may be once, given twice, too.
#[test]
fn a_box_missing_or_given_twice_is_refused_by_its_name() {
    let paths: [&[(&[u8; 4], usize)]; 14] = [
        &[(b"moov", 0)],
        &[(b"moov", 0), (b"trak", 0)],
        &[(b"moov", 0), (b"trak", 0)],
        &[(b"moov", 0), (b"trak", 0), (b"mdia", 0)],
        &[(b"moov", 0), (b"trak", 0), (b"mdia", 0)],
        &[(b"moov", 0), (b"trak", 0), (b"mdia", 0)],
        &[(b"moov", 0), (b"trak", 0), (b"mdia", 0), (b"minf", 0)],
        &[(b"moov", 0), (b"trak", 0), (b"mdia", 0), (b"minf", 0), (b"dinf", 0)],
        &[(b"moov", 0), (b"trak", 0), (b"mdia", 0), (b"minf", 0)],
        &STBL,
        &STBL,
        &STBL,
        &STBL,
        &STBL,
    ];
    let names: [&[u8; 4]; 14] = [
        b"mvhd", b"tkhd", b"mdia", b"mdhd", b"hdlr", b"minf", b"dinf", b"dref", b"stbl", b"stsd", b"stts", b"stsc",
        b"stsz", b"stco",
    ];
    for (path, name) in paths.iter().zip(names) {
        let label = String::from_utf8_lossy(name).into_owned();
        let what = said(changed(&small(), |tree| {
            tree.at(path).without(name);
        }));
        assert!(what.contains(&format!("\"{label}\" is missing")), "{label}: {what}");
        let what = said(changed(&small(), |tree| {
            let parent = tree.at(path);
            let twin = parent.kids.iter().find(|it| &it.name == name).expect("there").clone();
            parent.kids.push(twin);
        }));
        assert!(what.contains(&format!("\"{label}\" is given twice")), "{label}: {what}");
    }
    let mut both = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
    both.co64 = true;
    let what = said(changed(&Mv::of(vec![both]), |tree| {
        let co64 = tree.at(&STBL).at(&[(b"co64", 0)]).clone();
        tree.at(&STBL).kids.push(Node { name: *b"stco", ..co64 });
    }));
    assert!(what.contains("\"co64\" is given beside stco"), "{what}");
    for (once, path) in
        [(b"ctts", &STBL[..]), (b"stss", &STBL[..]), (b"elst", &[(b"moov", 0), (b"trak", 0), (b"edts", 0)][..])]
    {
        let mut track = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
        track.ctts = Some((0, vec![(1, 0)]));
        track.stss = Some(vec![1]);
        track.elst = Some((0, vec![(10, 0)]));
        let what = said(changed(&Mv::of(vec![track]), |tree| {
            let parent = tree.at(path);
            let twin = parent.kids.iter().find(|it| &it.name == once).expect("there").clone();
            parent.kids.push(twin);
        }));
        assert!(what.contains("is given twice"), "{what}");
    }
}

/// claude's smaller: a sample of no duration is only the last, alone in its run.
#[test]
fn a_sample_of_no_duration_is_only_the_last() {
    let with = |runs| read(&Mv::of(vec![Tk::video(1, vec![10; 3], vec![3], runs)]).bytes());
    with(vec![(2, 100), (1, 0)]).expect("the last of no duration");
    assert!(said(with(vec![(1, 100), (2, 0)])).contains("before the last has no duration"));
    assert!(said(with(vec![(1, 0), (2, 100)])).contains("before the last has no duration"));
}

/// claude's smaller: the table of sizes is held to its own limit, met before moov's.
#[test]
fn a_table_of_sizes_is_held_to_its_limit() {
    let bytes = small().bytes();
    let core = Format::Mp4.limits();
    mp4::read_within(&bytes[..], &Mp4Limits { sizes: 3, ..Mp4Limits::DEFAULT }, &core).expect("three");
    let what = mp4::read_within(&bytes[..], &Mp4Limits { sizes: 2, ..Mp4Limits::DEFAULT }, &core)
        .map(|_| ())
        .expect_err("past")
        .to_string();
    assert!(what.contains("samples whose sizes are given one by one"), "{what}");
}

/// A source that counts its reads and refuses any into a media payload.
struct Watched<'a> {
    bytes: &'a [u8],
    payloads: Vec<(u64, u64)>,
    reads: Cell<u64>,
    asked: RefCell<Vec<(u64, usize)>>,
}

impl<'a> Watched<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        let payloads = top(bytes).into_iter().filter(|it| &it.0 == b"mdat").map(|it| (it.2, it.3)).collect();
        Self { bytes, payloads, reads: Cell::new(0), asked: RefCell::new(Vec::new()) }
    }
}

impl ByteSource for Watched<'_> {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
        self.reads.set(self.reads.get() + 1);
        self.asked.borrow_mut().push((offset, buf.len()));
        let end = offset + buf.len() as u64;
        if self.payloads.iter().any(|&(from, to)| offset < to && from < end) {
            return Err(SourceError);
        }
        self.bytes.read_at(offset, buf)
    }
}

/// codex's first: a header is read as 8 bytes, and 8 more only for a 64-bit size; no read touches a payload; and there
/// are at most two reads a top-level box, and one each for ftyp's and moov's bodies.
#[test]
fn the_file_is_read_in_few_reads_none_into_the_media() {
    for (name, movie) in seeds() {
        let bytes = movie.bytes();
        let source = Watched::new(&bytes);
        mp4::read(&source).unwrap_or_else(|why| panic!("{name}: {why}"));
        let boxes = top(&bytes).len() as u64;
        assert_eq!(source.reads.get(), boxes + 2, "{name}: a read a header, and ftyp's and moov's bodies");
        assert_eq!(source.asked.borrow().iter().filter(|it| it.1 == 8).count() as u64, boxes, "{name}");
    }
    // moov and 4,093 boxes after it of a 64-bit size, each two reads: 4,096 boxes in all, within the most reads.
    let mut tree = small().tree();
    tree.kids[2].size = Size::Large;
    let free = Node { size: Size::Large, ..Node::leaf(b"free", Vec::new()) };
    tree.kids.extend(std::iter::repeat_n(free, 4093));
    let bytes = file(&tree);
    let source = Watched::new(&bytes);
    mp4::read(&source).expect("read");
    assert_eq!(source.reads.get(), 2 + 2 * 4094 + 2);
    assert!(source.reads.get() <= 2 * 4096 + 2);
    tree.kids.push(Node::leaf(b"free", Vec::new()));
    assert!(refused(&file(&tree)).contains("top-level boxes"));
}

/// codex's second: two tracks over the same ten bytes of an mdat of twenty that runs to the end are read whole; cut to
/// ten, every chunk still lies within it, and the samples' bytes, twenty, are more than it holds, so it is refused.
#[test]
fn tracks_over_the_same_bytes_are_held_to_what_the_media_holds() {
    let mut first = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
    first.co64 = true;
    let second = Tk { id: 2, ..first.clone() };
    let movie = Mv { moov_last: false, zero: true, ..Mv::of(vec![first, second]) };
    let mut tree = movie.tree();
    // Both tracks' chunk at the payload's first byte.
    let payload = (tree.kids[0].len() + tree.kids[1].len() + 8) as u64;
    for track in 0..2 {
        let path = [(b"moov", 0), (b"trak", track), (b"mdia", 0), (b"minf", 0), (b"stbl", 0), (b"co64", 0)];
        tree.at(&path).bytes[8..16].copy_from_slice(&payload.to_be_bytes());
    }
    let bytes = file(&tree);
    assert_eq!(bytes.len() as u64, payload + 20);
    read(&bytes).expect("twenty bytes of samples in twenty");
    let what = refused(&bytes[..bytes.len() - 10]);
    assert!(what.contains("fewer than its samples' bytes in all"), "{what}");
}

/// opus's: every prefix of a movie is refused, or read as the whole is; no exceptions are listed, and none is asked
/// for: whichever prefix is read must be the whole read again.
#[test]
fn every_prefix_is_refused_or_read_as_the_whole() {
    // Beside the seeds, an mdat to the end with five bytes past its last sample, so the five prefixes cut within them
    // read the same; and a free box at the end, so the prefix that ends on the boundary before it reads the same.
    let mut spare = Mv { moov_last: false, zero: true, ..small() }.tree();
    spare.kids[2].bytes.extend([0; 5]);
    let mut free = small().tree();
    free.kids.push(Node::leaf(b"free", vec![0; 12]));
    let mut all: Vec<(String, Vec<u8>)> =
        seeds().into_iter().map(|(name, movie)| (name.to_owned(), movie.bytes())).collect();
    all.push(("an mdat to the end, five bytes spare".to_owned(), file(&spare)));
    all.push(("a free box at the end".to_owned(), file(&free)));
    let mut read_short = Vec::new();
    for (name, bytes) in &all {
        let whole = read(bytes).expect("the whole");
        let mut same = 0;
        for n in 0..bytes.len() {
            match read(&bytes[..n]) {
                Ok(read) => {
                    assert_eq!(read, whole, "{name}: the first {n} bytes read otherwise");
                    same += 1;
                }
                Err(why) => assert!(why.to_string().ends_with('.'), "{name} {n}: {why}"),
            }
        }
        read_short.push(same);
    }
    // The two movies made to have prefixes that read the same have them; the property held either way.
    assert_eq!(read_short, [0, 0, 0, 0, 0, 5, 1]);
}

/// opus's: a track's id is above 0 and its own.
#[test]
fn track_ids_are_above_zero_and_each_its_own() {
    let track = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
    assert!(refused(&Mv::of(vec![Tk { id: 0, ..track.clone() }]).bytes()).contains("track id"));
    let two = Mv::of(vec![track.clone(), track.clone()]);
    assert!(refused(&two.bytes()).contains("two tracks have one id"));
    read(&Mv::of(vec![track.clone(), Tk { id: 7, ..track }]).bytes()).expect("two of their own");
}

/// All three: a track of no samples is read as empty, all its tables empty; any table that gives a sample is refused.
#[test]
fn a_track_of_no_samples_is_empty_in_every_table() {
    let mut empty = Tk::video(1, vec![], vec![], vec![]);
    let movie = read(&Mv::of(vec![empty.clone()]).bytes()).expect("read");
    let track = &movie.tracks[0];
    assert_eq!((track.samples(), track.duration, track.sample(0), track.sync_before(0)), (0, 0, None, None));
    assert_eq!(track.edges(10), Vec::<u64>::new());
    empty.stss = Some(vec![1]);
    assert!(refused(&Mv::of(vec![empty.clone()]).bytes()).contains("sync sample"));
    empty.stss = None;
    empty.stts = vec![(1, 100)];
    assert!(refused(&Mv::of(vec![empty.clone()]).bytes()).contains("decode times give more samples"));
    empty.stts = vec![];
    empty.ctts = Some((0, vec![(1, 0)]));
    assert!(refused(&Mv::of(vec![empty]).bytes()).contains("presentation offsets give more samples"));
}

/// stss missing is every sample sync; stss of none is none, and no sample has a sync before it.
#[test]
fn a_missing_sync_table_is_all_and_an_empty_one_none() {
    let mut track = Tk::video(1, vec![10; 3], vec![3], vec![(3, 100)]);
    let all = read(&Mv::of(vec![track.clone()]).bytes()).expect("read");
    assert!((0..3).all(|n| all.tracks[0].sample(n).expect("one").sync && all.tracks[0].sync_before(n) == Some(n)));
    track.stss = Some(vec![]);
    let none = read(&Mv::of(vec![track.clone()]).bytes()).expect("read");
    assert!((0..3).all(|n| !none.tracks[0].sample(n).expect("one").sync && none.tracks[0].sync_before(n).is_none()));
    for bad in [vec![0], vec![4], vec![2, 2], vec![3, 1]] {
        track.stss = Some(bad);
        assert!(refused(&Mv::of(vec![track.clone()]).bytes()).contains("sync sample"));
    }
}

/// Each rule of the tables broken, refused for its own reason.
#[test]
fn each_rule_of_the_tables_is_refused_for_its_own_reason() {
    let stsc = |runs: &[u32]| {
        let mut tree = Mv::of(vec![Tk::video(1, vec![10; 4], vec![2, 2], vec![(4, 100)])]).tree();
        let mut fields = u32s(&[runs.len() as u32 / 3]);
        fields.extend(u32s(runs));
        tree.at(&STBL).at(&[(b"stsc", 0)]).bytes = [vec![0; 4], fields].concat();
        said(read(&file(&tree)))
    };
    assert!(stsc(&[2, 2, 1]).contains("first chunk of the first run"));
    assert!(stsc(&[1, 2, 1, 1, 2, 1]).contains("do not rise"));
    assert!(stsc(&[1, 2, 1, 3, 2, 1]).contains("first chunk of a run"));
    assert!(stsc(&[1, 0, 1]).contains("samples a chunk"));
    assert!(stsc(&[1, 2, 0]).contains("sample description"));
    assert!(stsc(&[1, 2, 2]).contains("sample description"));
    assert!(stsc(&[1, 3, 1]).contains("another number of samples"));
    assert!(stsc(&[]).contains("given no samples"));
    let runs = |stts: Vec<(u32, u32)>| said(read(&Mv::of(vec![Tk::video(1, vec![10; 4], vec![4], stts)]).bytes()));
    assert!(runs(vec![(4, 100), (0, 100)]).contains("samples of a run of decode times"));
    assert!(runs(vec![(3, 100)]).contains("fewer samples"));
    assert!(runs(vec![(5, 100)]).contains("more samples"));
    let mut track = Tk::video(1, vec![10; 4], vec![4], vec![(4, 100)]);
    track.ctts = Some((0, vec![(4, i32::MIN)]));
    assert!(refused(&Mv::of(vec![track.clone()]).bytes()).contains("presentation offset"));
    track.ctts = Some((0, vec![(4, i32::MAX)]));
    read(&Mv::of(vec![track.clone()]).bytes()).expect("2^31 − 1, the most of version 0");
    track.ctts = Some((1, vec![(4, 0), (0, 1)]));
    assert!(refused(&Mv::of(vec![track]).bytes()).contains("samples of a run of presentation offsets"));
}

/// Every chunk of a byte or more lies wholly in one mdat: not across two side by side, nor over moov.
#[test]
fn a_chunk_lies_wholly_within_one_mdat() {
    let movie = small();
    let mut tree = movie.tree();
    // The mdat split in two side by side: its one chunk now crosses between them.
    let mdat = tree.kids.remove(1);
    let (a, b) = mdat.bytes.split_at(30);
    tree.kids.insert(1, Node::leaf(b"mdat", b.to_vec()));
    tree.kids.insert(1, Node::leaf(b"mdat", a.to_vec()));
    let what = said(read(&file(&tree)));
    assert!(what.contains("not wholly within the media"), "{what}");
    let mut tree = small().tree();
    let stco = tree.at(&STBL).at(&[(b"stco", 0)]);
    stco.bytes[8..12].copy_from_slice(&u32s(&[(file(&small().tree()).len() - 20) as u32]));
    assert!(said(read(&file(&tree))).contains("not wholly within the media"));
}

/// One size for so many samples, over chunks that each lie in the media but all name the same bytes: only the sum of
/// all the samples' bytes, past what the media holds, refuses it.
#[test]
fn a_count_of_one_size_is_held_by_the_media_it_needs() {
    let mut tree = Mv::of(vec![Tk::sound(1, 1, 4, 1)]).tree();
    let stbl = tree.at(&STBL);
    let offset = stbl.at(&[(b"stco", 0)]).bytes[8..12].to_vec();
    stbl.at(&[(b"stsz", 0)]).bytes = [vec![0; 4], u32s(&[1, 16])].concat();
    stbl.at(&[(b"stts", 0)]).bytes = [vec![0; 4], u32s(&[1, 16, 1024])].concat();
    stbl.at(&[(b"stsc", 0)]).bytes = [vec![0; 4], u32s(&[1, 1, 4, 1])].concat();
    stbl.at(&[(b"stco", 0)]).bytes = [vec![0; 4], u32s(&[4]), offset.repeat(4)].concat();
    let what = said(read(&file(&tree)));
    assert!(what.contains("fewer than its samples' bytes in all"), "{what}");
}

/// A data reference in use must be this file's; one no entry uses may be another's.
#[test]
fn samples_in_another_file_are_refused() {
    let dref = [(b"moov", 0), (b"trak", 0), (b"mdia", 0), (b"minf", 0), (b"dinf", 0), (b"dref", 0)];
    let what = said(changed(&small(), |tree| {
        tree.at(&dref).at(&[(b"url ", 0)]).bytes[3] = 0;
    }));
    assert!(what.contains("another file"), "{what}");
    read(&file(&{
        let mut tree = small().tree();
        let node = tree.at(&dref);
        node.bytes[4..8].copy_from_slice(&u32s(&[2]));
        node.kids.push(Node::full(b"url ", 0, b"elsewhere\0"));
        tree
    }))
    .expect("an unused reference to elsewhere");
}

/// A box's size: 2 to 7 is refused, and so is a 64-bit size under 16, at the top and within moov.
#[test]
fn the_least_sizes_of_a_box_are_refused() {
    for said_size in 2..8 {
        let mut tree = small().tree();
        tree.kids.insert(1, Node { size: Size::Said(said_size), ..Node::leaf(b"free", Vec::new()) });
        assert!(refused(&file(&tree)).contains("box size"));
        let mut tree = small().tree();
        tree.at(&[(b"moov", 0)]).kids.push(Node { size: Size::Said(said_size), ..Node::leaf(b"udta", Vec::new()) });
        assert!(refused(&file(&tree)).contains("box size"));
    }
    let mut bytes = small().bytes();
    let at = top(&bytes)[1].1 as usize;
    bytes.splice(at..at, [0, 0, 0, 1, b'f', b'r', b'e', b'e', 0, 0, 0, 0, 0, 0, 0, 15, 0, 0, 0, 0, 0, 0, 0]);
    assert!(refused(&bytes).contains("box size"));
}

/// The edits' durations are summed and the sum held to 2^62; an edit at another rate is not read yet.
#[test]
fn the_edits_are_held_to_their_sum_and_their_rate() {
    let with = |edits: Vec<(u64, i64)>| {
        let mut track = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
        track.elst = Some((1, edits));
        read(&Mv::of(vec![track]).bytes())
    };
    with(vec![(1 << 61, 0), (1 << 61, 0)]).expect("2^62");
    assert!(said(with(vec![(1 << 61, 0), (1 << 61, 0), (1, 0)])).contains("edits' durations"));
    let what = said(changed(
        &Mv::of(vec![Tk { elst: Some((0, vec![(10, 0)])), ..Tk::video(1, vec![10], vec![1], vec![(1, 100)]) }]),
        |tree| {
            let elst = tree.at(&[(b"moov", 0), (b"trak", 0), (b"edts", 0), (b"elst", 0)]);
            let len = elst.bytes.len();
            elst.bytes[len - 4..].copy_from_slice(&u32s(&[0x0002_0000]));
        },
    ));
    assert!(what.contains("edit's rate"), "{what}");
}

/// A picture is held to the format's pixels.
#[test]
fn a_picture_is_held_to_the_pixels() {
    let mut track = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
    track.entry = crate::movies::video_entry(65_535, 65_535);
    let bytes = Mv::of(vec![track]).bytes();
    assert!(refused(&bytes).contains("pixels"));
    let core = Limits { pixels: 65_535 * 65_535, ..Format::Mp4.limits() };
    mp4::read_within(&bytes[..], &Mp4Limits::DEFAULT, &core).expect("held to more");
}

/// What is not read yet is refused by its name.
#[test]
fn what_is_not_read_yet_is_refused_by_its_name() {
    let with_top = |name: &[u8; 4]| {
        let mut tree = small().tree();
        tree.kids.push(Node::leaf(name, vec![0; 8]));
        refused(&file(&tree))
    };
    assert!(with_top(b"moof").contains("\"moof\""));
    assert!(with_top(b"mfra").contains("\"mfra\""));
    for name in [b"mvex", b"cmov"] {
        let what = said(changed(&small(), |tree| tree.at(&[(b"moov", 0)]).kids.push(Node::leaf(name, vec![]))));
        assert!(what.contains(&format!("\"{}\"", String::from_utf8_lossy(name))), "{what}");
    }
    let what = said(changed(&small(), |tree| tree.at(&STBL).kids.push(Node::leaf(b"stz2", vec![]))));
    assert!(what.contains("\"stz2\""), "{what}");
    let mut encrypted = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
    encrypted.entry.name = *b"encv";
    assert!(refused(&Mv::of(vec![encrypted]).bytes()).contains("\"encv\""));
    let mut sound = Tk::sound(1, 2, 4, 2);
    sound.entry.bytes[9] = 1;
    assert!(refused(&Mv::of(vec![sound]).bytes()).contains("version of a sound sample entry"));
    let mut protected = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
    protected.entry.kids.push(Node::leaf(b"sinf", vec![]));
    assert!(refused(&Mv::of(vec![protected]).bytes()).contains("\"sinf\""));
}

/// The top of a movie: ftyp first, moov once and there, held to its limit.
#[test]
fn the_top_level_boxes_are_held_to_their_order_and_number() {
    let mut tree = small().tree();
    tree.kids.remove(2);
    assert!(refused(&file(&tree)).contains("\"moov\" is missing"));
    let mut tree = small().tree();
    let moov = tree.kids[2].clone();
    tree.kids.push(moov);
    assert!(refused(&file(&tree)).contains("\"moov\" is given twice"));
    let mut tree = small().tree();
    let ftyp = tree.kids[0].clone();
    tree.kids.push(ftyp);
    assert!(refused(&file(&tree)).contains("\"ftyp\" is given twice"));
    let bytes = small().bytes();
    let moov = top(&bytes)[2].3 - top(&bytes)[2].2;
    let at =
        |most| mp4::read_within(&bytes[..], &Mp4Limits { moov: most, ..Mp4Limits::DEFAULT }, &Format::Mp4.limits());
    at(moov).expect("moov at its limit");
    assert!(at(moov - 1).map(|_| ()).expect_err("past").to_string().contains("bytes of moov"));
    assert!(matches!(read(b"\0\0\0"), Err(ReadError::NotAllowed(_))));
    assert!(matches!(read(b""), Err(ReadError::NotAllowed(_))));
}

/// A source that fails is said at the byte it failed at, and never tried again.
#[test]
fn a_source_that_fails_is_said_at_its_byte() {
    struct Failing<'a>(&'a [u8], u64, Cell<u64>);
    impl ByteSource for Failing<'_> {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
            self.2.set(self.2.get() + 1);
            if offset >= self.1 { Err(SourceError) } else { self.0.read_at(offset, buf) }
        }
    }
    let bytes = small().bytes();
    let moov = top(&bytes)[2].2;
    let source = Failing(&bytes, moov, Cell::new(0));
    assert_eq!(mp4::read(&source), Err(ReadError::Source { at: moov }));
    assert_eq!(source.2.get(), 5, "ftyp's header and body, mdat's header, moov's header and body: and no more");
}

/// What is kept is charged before it is kept, moov included: a movie is refused at the charge.
#[test]
fn a_movie_is_refused_at_the_charge() {
    let (_, movie) = seeds().remove(1);
    let bytes = movie.bytes();
    let at = |kept| mp4::read_within(&bytes[..], &Mp4Limits { kept, ..Mp4Limits::DEFAULT }, &Format::Mp4.limits());
    at(1 << 20).expect("within");
    let moov = top(&bytes)[1].3 - top(&bytes)[1].2;
    assert!(at(moov).map(|_| ()).expect_err("past").to_string().contains("bytes of what it says"));
}

/// Each limit a movie is held to, lowered, refuses a movie that is within the usual ones, for its own reason: the
/// levels of boxes, the boxes visited, the frames of a track, the bytes of a box of a video entry.
#[test]
fn each_limit_refuses_for_its_own_reason() {
    let bytes = small().bytes();
    let core = Format::Mp4.limits();
    let with = |limits: &Mp4Limits, core: &Limits| {
        mp4::read_within(&bytes[..], limits, core).map(|_| ()).map_err(|it| it.to_string())
    };
    with(&Mp4Limits::DEFAULT, &core).expect("within");
    let deep = with(&Mp4Limits::DEFAULT, &Limits { depth: 5, ..core }).expect_err("deeper");
    assert!(deep.contains("levels of boxes"), "{deep}");
    let visited = with(&Mp4Limits { boxes: 10, ..Mp4Limits::DEFAULT }, &core).expect_err("more boxes");
    assert!(visited.contains("boxes within moov"), "{visited}");
    let frames = with(&Mp4Limits::DEFAULT, &Limits { frames: 2, ..core }).expect_err("more frames");
    assert!(frames.contains("frames"), "{frames}");
    let child = with(&Mp4Limits { child: 4, ..Mp4Limits::DEFAULT }, &core).expect_err("a longer box");
    assert!(child.contains("bytes of a box of a sample entry"), "{child}");
}

/// A timescale of 0, the movie's or a track's, is refused.
#[test]
fn a_timescale_of_nothing_is_refused() {
    let what =
        said(changed(&small(), |tree| tree.at(&[(b"moov", 0), (b"mvhd", 0)]).bytes[12..16].copy_from_slice(&[0; 4])));
    assert!(what.contains("movie timescale"), "{what}");
    let mut track = Tk::video(1, vec![10], vec![1], vec![(1, 100)]);
    track.timescale = 0;
    assert!(refused(&Mv::of(vec![track]).bytes()).contains("track timescale"));
}

/// Samples past a running sum of sizes are found where the sizes put them: each one's place is its chunk's plus the
/// sizes before it in the chunk, summed from the running sum before it.
#[test]
fn samples_past_a_running_sum_are_where_their_sizes_put_them() {
    let sizes: Vec<u32> = (0..700).map(|n| 1 + (n * 7919) % 13).collect();
    let movie = Mv::of(vec![Tk::video(1, sizes.clone(), vec![300, 400], vec![(700, 100)])]);
    let bytes = movie.bytes();
    let read = read(&bytes).expect("read");
    let payload = top(&bytes).into_iter().find(|it| &it.0 == b"mdat").expect("mdat").2;
    let mut at = payload;
    for (n, &size) in sizes.iter().enumerate() {
        let sample = read.tracks[0].sample(n as u64).expect("a sample");
        assert_eq!((sample.offset, sample.size), (at, size), "{n}");
        at += u64::from(size);
    }
}

/// What is read and not carried is named: each box within moov passed over, where it was found, entries past their
/// box's count among them. A track header's flags and size are carried as written.
#[test]
fn every_box_passed_over_is_named_where_it_was_found() {
    let pass = |within: &[u8; 4], name: &[u8; 4]| Passed { within: *within, name: *name };
    let movie = read(&small().bytes()).expect("read");
    let track = &movie.tracks[0];
    assert_eq!((movie.passed.as_slice(), track.passed.as_slice()), (&[][..], &[pass(b"minf", b"vmhd")][..]));
    assert_eq!((track.flags, track.size), (0, [640 << 16, 360 << 16]));
    let mut tree = small().tree();
    let moov = tree.at(&[(b"moov", 0)]);
    moov.kids.insert(1, Node::leaf(b"iods", vec![0; 4]));
    moov.kids.push(Node::leaf(b"udta", vec![1, 2, 3]));
    let trak = tree.at(&[(b"moov", 0), (b"trak", 0)]);
    trak.kids.insert(1, Node::leaf(b"tref", Vec::new()));
    trak.at(&[(b"tkhd", 0)]).bytes[3] = 3;
    let dref = tree.at(&[(b"moov", 0), (b"trak", 0), (b"mdia", 0), (b"minf", 0), (b"dinf", 0), (b"dref", 0)]);
    dref.kids.push(Node::full(b"alis", 0, &[]));
    tree.at(&STBL).kids.push(Node::leaf(b"sgpd", vec![0; 8]));
    let stsd = tree.at(&[STBL.as_slice(), &[(b"stsd", 0)]].concat());
    stsd.kids.push(stsd.kids[0].clone());
    let movie = read(&file(&tree)).expect("read");
    let track = &movie.tracks[0];
    assert_eq!(movie.passed, [pass(b"moov", b"iods"), pass(b"moov", b"udta")]);
    let within = [
        pass(b"trak", b"tref"),
        pass(b"minf", b"vmhd"),
        pass(b"dref", b"alis"),
        pass(b"stbl", b"sgpd"),
        pass(b"stsd", b"avc1"),
    ];
    assert_eq!(track.passed, within);
    assert_eq!((track.flags, track.descriptions.len()), (3, 1));
}
