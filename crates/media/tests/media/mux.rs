//! Read both writers with the independent parser. The parser omits language
//! and handler name, so those are checked directly in the byte stream.
use rocketfactory_media::{Budget, mp4::*};
use rocketfactory_readers::mp4::read;
use std::io::{self, Cursor, Seek, SeekFrom, Write};

const M: MovieSpec = MovieSpec { timescale: 1000 };
const L: MovieLimits = MovieLimits::DEFAULT;

fn video() -> TrackSpec {
    TrackSpec {
        id: 7,
        kind: Kind::Video,
        handler: *b"vide",
        handler_name: "Camera".into(),
        timescale: 1000,
        matrix: [65536, 0, 0, 0, 65536, 0, 0, 0, 1 << 30],
        language: *b"eng",
        place: 0,
        skip: 0,
        length: None,
    }
}
fn entry() -> Description {
    Description {
        code: *b"test",
        shape: Shape::Video { width: 16, height: 9 },
        boxes: vec![Child { name: *b"data", bytes: vec![1, 2, 3] }],
    }
}
fn frame(i: i64) -> Unit<'static> {
    Unit { bytes: b"abc", duration: 400, presentation: 1024 + 400 * i, sync: i == 0, description: 1 }
}
fn whole(
    t: &TrackSpec,
    descriptions: &[Description],
    units: &[Unit<'_>],
    limits: &MovieLimits,
    room: u64,
) -> Result<Vec<u8>, MuxError> {
    let mut out = vec![];
    let mut b = Budget::new(room);
    let result = write_whole(&mut out, &M, &[Whole { spec: t, descriptions, units }], limits, &mut b);
    assert_eq!(b.charged(), 0);
    let written = result?;
    assert_eq!(written.bytes, out.len() as u64);
    Ok(out)
}
fn movie(units: &[Unit<'_>]) -> Result<Vec<u8>, MuxError> {
    whole(&video(), &[entry()], units, &L, L.kept)
}
#[derive(Default)]
struct Sink {
    file: Cursor<Vec<u8>>,
    flushed: Vec<Vec<u8>>,
    fail: usize,
}
impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.file.write(data)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.flushed.push(self.file.get_ref().clone());
        if self.flushed.len() == self.fail {
            return Err(io::Error::other("flush failed"));
        }
        Ok(())
    }
}
impl Seek for Sink {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.file.seek(p)
    }
}
fn stream(
    s: &mut Sink,
    t: TrackSpec,
    d: &[Description],
    units: &[Unit<'_>],
    b: &mut Budget,
) -> Result<Written, MuxError> {
    let mut mux = Muxer::new(s, M, t, &L, b)?;
    for (i, x) in d.iter().enumerate() {
        if let Err(e) = mux.describe(i as u32 + 1, x.clone(), b) {
            mux.abandon(b);
            return Err(e);
        }
    }
    for &u in units {
        if let Err(e) = mux.push(u, b) {
            mux.abandon(b);
            return Err(e);
        }
    }
    mux.finish(b)
}
fn word(data: &[u8], at: usize) -> usize {
    u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize
}
fn find(data: &[u8], name: &[u8]) -> usize {
    data.windows(name.len()).position(|w| w == name).unwrap()
}

#[test]
fn reordered_pictures_and_description_changes_round_trip_both_layouts() {
    let t = TrackSpec { place: 900, ..video() };
    let d = [entry(), Description { code: *b"also", ..entry() }];
    let units = [
        frame(0),
        Unit { bytes: b"second", description: 2, ..frame(2) },
        Unit { description: 2, ..frame(1) },
        frame(3),
    ];
    let mut sink = Sink::default();
    let mut b = Budget::new(L.kept);
    let written = stream(&mut sink, t.clone(), &d, &units, &mut b).unwrap();
    assert_eq!(b.charged(), 0);
    assert_eq!(written.bytes, sink.file.get_ref().len() as u64);
    for file in [sink.file.into_inner(), whole(&t, &d, &units, &L, L.kept).unwrap()] {
        let m = read(file.as_slice()).unwrap();
        assert_eq!(m.timescale, M.timescale);
        let r = &m.tracks[0];
        assert_eq!((r.id, r.kind, r.handler, r.matrix, r.timescale), (t.id, t.kind, t.handler, t.matrix, t.timescale));
        assert_eq!(r.descriptions, d);
        assert_eq!(r.edits, [Edit { duration: 900, media_time: -1 }, Edit { duration: 1600, media_time: 400 }]);
        assert_eq!((r.duration, r.stated, r.samples()), (1600, 1600, 4));
        for (i, (sample, u)) in r.walk().zip(units).enumerate() {
            assert_eq!(sample.decode, i as u64 * 400);
            assert_eq!(sample.presentation - 400, u.presentation - 1024);
            assert_eq!((sample.sync, sample.description), (u.sync, u.description));
            let at = sample.offset as usize;
            assert_eq!(&file[at..at + sample.size as usize], u.bytes);
        }
        assert_eq!(word(&file, find(&file, b"co64") + 8), 3);
        let h = find(&file, b"hdlr");
        assert_eq!(&file[h + 28..h + 35], b"Camera\0");
        let h = find(&file, b"mdhd");
        assert_eq!(&file[h + 36..h + 40], &[0x15, 0xc7, 0, 0]);
    }
}

#[test]
fn every_prefix_fails_even_with_a_movie_inside_the_payload() {
    let nested = movie(&[frame(0)]).unwrap();
    let units = [Unit { bytes: &nested, ..frame(0) }];
    let complete = movie(&units).unwrap();
    let mut sink = Sink::default();
    stream(&mut sink, video(), &[entry()], &units, &mut Budget::new(L.kept)).unwrap();
    assert_eq!(sink.flushed.len(), 2);
    let before = &sink.flushed[0];
    assert_eq!(&before[24..40], &Header::PLACEHOLDER);
    assert_eq!(&before[40..40 + nested.len()], nested);
    assert_eq!(sink.file.get_ref(), &sink.flushed[1]);
    // With a complete placeholder the scanner must stop at mdat, even
    // once the nested movie is present and the real moov has been written.
    for n in 40..=before.len() {
        assert!(read(&before[..n]).unwrap_err().to_string().contains("box size is 0"));
    }
    for file in [before, &sink.flushed[1], &complete] {
        for n in 0..file.len() {
            assert!(read(&file[..n]).is_err(), "cut {n}");
        }
    }
    let boundary = 24 + word(&complete, 24);
    assert!(read(&complete[..boundary]).unwrap_err().to_string().contains("not wholly within the media"));
    // The scanner labels short headers and short bodies separately.
    for (start, end, header) in [(0, 24, 8), (24, boundary, 8), (boundary, complete.len(), 16)] {
        for n in start + 1..end {
            let error = read(&complete[..n]).unwrap_err();
            if n >= 8 {
                let expected = if n - start < header { "box header" } else { "box" };
                assert!(
                    matches!(error,rocketfactory_readers::ReadError::Truncated{what,..} if what==expected),
                    "{n}: {error}"
                );
            }
        }
    }
    read(complete.as_slice()).unwrap();
    read(sink.flushed[1].as_slice()).unwrap();
}

#[test]
fn flush_failures_release_only_the_stream_charge() {
    for fail in [1, 2] {
        let mut sink = Sink { fail, ..Sink::default() };
        let mut b = Budget::new(L.kept);
        b.charge(17).unwrap();
        assert!(matches!(stream(&mut sink, video(), &[entry()], &[frame(0)], &mut b), Err(MuxError::Io(_))));
        assert_eq!(sink.flushed.len(), fail);
        assert_eq!(read(sink.file.get_ref().as_slice()).is_ok(), fail == 2);
        assert_eq!(b.charged(), 17);
    }
}

#[test]
fn frame_grid_window_and_ctts_boundary() {
    for (f, ok) in [((1 << 30) - 1, true), (1 << 30, false)] {
        let units = [0, 2, 1].map(|i| Unit { duration: f, presentation: i * i64::from(f), ..frame(i) });
        let result = movie(&units);
        assert_eq!(result.is_ok(), ok);
        if let Ok(file) = result {
            let m = read(file.as_slice()).unwrap();
            let second = m.tracks[0].sample(1).unwrap();
            assert_eq!(second.presentation - second.decode as i64, i64::from(i32::MAX) - 1);
            assert_eq!(word(&file, find(&file, b"co64") + 8), 3);
        }
    }
    let mut seq: Vec<_> = (0..19).map(frame).collect();
    seq.swap(1, 17);
    read(movie(&seq).unwrap().as_slice()).unwrap();
    seq.swap(1, 18);
    assert!(movie(&seq).unwrap_err().to_string().contains("16 frames"));
    for (bad, reason) in [
        (frame(-1), "precedes"),
        (frame(0), "duplicated"),
        (frame(2), "missing"),
        (Unit { presentation: 1025, ..frame(1) }, "grid"),
        (Unit { duration: 800, ..frame(1) }, "variable"),
        (Unit { duration: 0, ..frame(1) }, "zero duration"),
        (Unit { bytes: &[], ..frame(1) }, "empty"),
        (Unit { description: 2, ..frame(1) }, "undeclared"),
    ] {
        assert!(movie(&[frame(0), bad]).unwrap_err().to_string().contains(reason), "{reason}");
    }
    assert!(movie(&[]).is_err());
    assert!(
        movie(&[Unit { presentation: i64::MIN, ..frame(0) }, Unit { presentation: i64::MAX, ..frame(1) }]).is_err()
    );
}

#[test]
fn descriptions_are_stable_and_streams_share_a_budget() {
    let mut b = Budget::new(L.kept);
    let mut first = Muxer::new(Cursor::new(vec![]), M, video(), &L, &mut b).unwrap();
    first.describe(1, entry(), &mut b).unwrap();
    let held = b.charged();
    first.describe(1, entry(), &mut b).unwrap();
    assert_eq!(b.charged(), held);
    for i in [0, 3] {
        let mut other = Muxer::new(Cursor::new(vec![]), M, video(), &L, &mut b).unwrap();
        assert!(other.describe(i, entry(), &mut b).is_err());
        other.abandon(&mut b);
        assert_eq!(b.charged(), held);
    }
    let mut changed = entry();
    changed.boxes[0].bytes[0] ^= 1;
    assert!(first.describe(1, changed, &mut b).is_err());
    assert!(first.finish(&mut b).is_err());
    assert_eq!(b.charged(), 0);
}

#[test]
fn sound_has_one_exact_edit_and_chunks_interleave_by_time() {
    let sound = TrackSpec {
        id: 6,
        handler: *b"soun",
        kind: Kind::Audio,
        timescale: 48000,
        skip: 12,
        length: Some(1600),
        ..video()
    };
    let d =
        Description { code: *b"snd1", shape: Shape::Audio { channels: 2, bits: 16, rate: 48000 << 16 }, boxes: vec![] };
    let audio = [
        Unit { presentation: 0, duration: 48000, ..frame(0) },
        Unit { presentation: 48000, duration: 28812, ..frame(1) },
    ];
    let mut out = vec![];
    write_whole(
        &mut out,
        &M,
        &[
            Whole { spec: &video(), descriptions: &[entry()], units: &[frame(0), frame(1), frame(2), frame(3)] },
            Whole { spec: &sound, descriptions: std::slice::from_ref(&d), units: &audio },
        ],
        &L,
        &mut Budget::new(L.kept),
    )
    .unwrap();
    let m = read(out.as_slice()).unwrap();
    let v = &m.tracks[0];
    let s = &m.tracks[1];
    assert_eq!(s.duration, 76812);
    assert_eq!(s.descriptions, std::slice::from_ref(&d));
    assert_eq!(s.edits, [Edit { duration: 1600, media_time: 12 }]);
    assert!(s.sample(0).unwrap().offset < v.sample(0).unwrap().offset);
    assert!(s.sample(0).unwrap().offset < v.sample(2).unwrap().offset);
    assert!(v.sample(3).unwrap().offset < s.sample(1).unwrap().offset);
    for bad in [
        TrackSpec { timescale: 44100, ..sound.clone() },
        TrackSpec { place: 1, ..sound.clone() },
        TrackSpec { length: None, ..sound.clone() },
        TrackSpec { skip: 13, ..sound.clone() },
    ] {
        assert!(whole(&bad, std::slice::from_ref(&d), &audio, &L, L.kept).is_err());
    }
}

#[test]
fn every_movie_limit_and_the_shared_allowance_bind() {
    let t = TrackSpec { place: 3, ..video() };
    let run = |l: &MovieLimits, b| whole(&t, &[entry()], &[frame(0)], l, b);
    let file = run(&L, L.kept).unwrap();
    let moov = word(&file, 24) as u64 - 8;
    let mut lo = 0;
    let mut hi = L.kept;
    while lo + 1 < hi {
        let mid = (hi + lo) / 2;
        if run(&L, mid).is_ok() { hi = mid } else { lo = mid }
    }
    let exact = MovieLimits { kept: hi, top: 3, moov, tracks: 1, edits: 2, sizes: 1, descriptions: 1, child: 3, ..L };
    assert_eq!(run(&exact, hi).unwrap(), file);
    assert!(matches!(run(&exact, lo), Err(MuxError::Budget(_))));
    for limit in [
        MovieLimits { kept: lo, ..exact },
        MovieLimits { top: 2, ..exact },
        MovieLimits { moov: moov - 1, ..exact },
        MovieLimits { tracks: 0, ..exact },
        MovieLimits { edits: 1, ..exact },
        MovieLimits { sizes: 0, ..exact },
        MovieLimits { descriptions: 0, ..exact },
        MovieLimits { child: 2, ..exact },
        MovieLimits { boxes: 0, ..exact },
    ] {
        assert!(run(&limit, hi).is_err(), "{limit:?}");
    }
    assert!(matches!(run(&MovieLimits { kept: lo, ..exact }, lo), Err(MuxError::Invalid(_))));
    assert_eq!(hi, if usize::BITS == 64 { 2592 } else { 2272 });
    assert_eq!(file, include_bytes!("one.mp4"));
}

#[test]
fn stream_charges_owned_blocks_and_releases_on_every_exit() {
    use rocketfactory_core::BLOCK;
    let mut b = Budget::new(L.kept);
    let mut sink = Sink::default();
    let mut mux = Muxer::new(&mut sink, M, video(), &L, &mut b).unwrap();
    let name = 8 + 6 + BLOCK;
    assert_eq!(b.charged(), name as u64);
    mux.describe(1, entry(), &mut b).unwrap();
    let described = name + size_of::<Child>() + 3 + 4 * size_of::<Description>() + 3 * BLOCK;
    assert_eq!(b.charged(), described as u64);
    mux.push(frame(0), &mut b).unwrap();
    assert_eq!(b.charged(), (described + 4 * (16 + 8) + 2 * BLOCK) as u64);
    mux.abandon(&mut b);
    assert_eq!(b.charged(), 0);
    assert!(sink.flushed.is_empty());
    assert_eq!(&sink.file.get_ref()[40..], b"abc");
    let run = |room| {
        let mut b = Budget::new(room);
        let ok = stream(&mut Sink::default(), video(), &[entry()], &[frame(0)], &mut b).is_ok();
        assert_eq!(b.charged(), 0);
        ok
    };
    let mut low = 0;
    let mut high = 8192;
    assert!(run(high));
    while low + 1 < high {
        let mid = (low + high) / 2;
        if run(mid) { high = mid } else { low = mid }
    }
    for room in 0..high {
        assert!(!run(room));
    }
    assert_eq!(high, if usize::BITS == 64 { 2321 } else { 2017 });
}

#[test]
fn invalid_metadata_and_empty_tracks_are_refused() {
    let mut b = Budget::new(L.kept);
    assert!(write_whole(io::sink(), &M, &[], &L, &mut b).is_err());
    assert!(stream(&mut Sink::default(), video(), &[entry()], &[], &mut b).is_err());
    for t in [
        TrackSpec { id: 0, ..video() },
        TrackSpec { timescale: 999, ..video() },
        TrackSpec { place: u64::MAX, ..video() },
        TrackSpec { language: *b"EN!", ..video() },
        TrackSpec { length: Some(0), ..video() },
    ] {
        assert!(stream(&mut Sink::default(), t, &[entry()], &[frame(0)], &mut b).is_err());
    }
    for d in [
        Description { code: *b"encv", ..entry() },
        Description { shape: Shape::Video { width: 0, height: 1 }, ..entry() },
        Description { boxes: vec![Child { name: *b"sinf", bytes: vec![] }], ..entry() },
    ] {
        assert!(stream(&mut Sink::default(), video(), &[d], &[frame(0)], &mut b).is_err());
    }
    assert_eq!(b.charged(), 0);
}

#[test]
fn whole_writes_each_payload_once_and_chunks_at_one_second() {
    struct Counter {
        writes: usize,
    }
    impl Write for Counter {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            if data == b"abc" {
                self.writes += 1;
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter { writes: 0 };
    let units: Vec<_> = (0..4096).map(|i| Unit { presentation: i * 250, duration: 250, ..frame(i) }).collect();
    let tracks = [Whole { spec: &video(), descriptions: &[entry()], units: &units }];
    write_whole(&mut counter, &M, &tracks, &L, &mut Budget::new(L.kept)).unwrap();
    assert_eq!(counter.writes, units.len());
    let file = movie(&units).unwrap();
    assert_eq!(word(&file, find(&file, b"co64") + 8), 1024);
    let m = read(file.as_slice()).unwrap();
    assert!(m.tracks[0].edits.is_empty());
    assert_eq!(m.tracks[0].walk().count(), units.len());
}

#[test]
fn sound_coverage_rounds_up_only_the_required_samples() {
    let t =
        TrackSpec { kind: Kind::Audio, handler: *b"soun", timescale: 48000, length: Some(8008), skip: 312, ..video() };
    let d =
        Description { code: *b"snd1", shape: Shape::Audio { channels: 2, bits: 16, rate: 48000 << 16 }, boxes: vec![] };
    for (duration, ok) in [(1913, false), (1914, true)] {
        let mut b = Budget::new(L.kept);
        let mut out = vec![];
        let result = write_whole(
            &mut out,
            &MovieSpec { timescale: 240000 },
            &[Whole { spec: &t, descriptions: std::slice::from_ref(&d), units: &[Unit { duration, ..frame(0) }] }],
            &L,
            &mut b,
        );
        assert_eq!(result.is_ok(), ok);
        assert_eq!(b.charged(), 0);
        if ok {
            let m = read(out.as_slice()).unwrap();
            assert_eq!(m.tracks[0].edits, [Edit { duration: 8008, media_time: 312 }]);
        }
    }
    for presentation in [1423, 1425] {
        let mut b = Budget::new(L.kept);
        assert!(matches!(
            stream(
                &mut Sink::default(),
                TrackSpec { length: Some(10), ..t.clone() },
                std::slice::from_ref(&d),
                &[frame(0), Unit { presentation, ..frame(1) }],
                &mut b
            ),
            Err(MuxError::Duration("sound packets have a gap or overlap"))
        ));
    }
}

#[test]
fn permutations_preserve_every_sample_and_use_the_least_delay() {
    let mut seed = 73u32;
    for count in 1..=97 {
        let mut units: Vec<_> = (0..count).map(frame).collect();
        for group in units[1..].chunks_mut(17) {
            for i in 1..group.len() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                group.swap(i, seed as usize % (i + 1));
            }
        }
        let delay = units.iter().enumerate().map(|(i, u)| 400 * i as i64 + 1024 - u.presentation).max().unwrap();
        let file = movie(&units).unwrap();
        let m = read(file.as_slice()).unwrap();
        let t = &m.tracks[0];
        assert_eq!(t.edits.first().map_or(0, |e| e.media_time), delay);
        assert_eq!(t.samples(), count as u64);
        for (i, (s, u)) in t.walk().zip(&units).enumerate() {
            assert_eq!(s.presentation, u.presentation - 1024 + delay);
            assert_eq!(s.decode, 400 * i as u64);
            assert_eq!(s.offset, file.len() as u64 - 3 * (count as u64 - i as u64));
        }
    }
}

#[test]
fn encoder_packets_must_cover_the_pre_skip_and_the_whole_second() {
    let sound =
        TrackSpec { kind: Kind::Audio, handler: *b"soun", timescale: 48000, length: Some(1000), skip: 312, ..video() };
    let entries = [Description {
        code: *b"snd1",
        shape: Shape::Audio { channels: 2, bits: 16, rate: 48000 << 16 },
        boxes: vec![],
    }];
    // Card 94's browser probe at 44.1 kHz gave fifty 20 ms packets.
    let mut clock = rocketfactory_media::opus::PacketClock::default();
    let packets: Vec<_> = (0..56).map(|_| clock.packet(&[0xfc, 0xff, 0xfe]).unwrap()).collect();
    assert!(matches!(
        whole(&sound, &entries, &packets[..50], &L, L.kept),
        Err(MuxError::Duration("the samples do not cover the edit"))
    ));
    // Six extra packets model the worker's 120 ms of padding.
    let bytes = whole(&sound, &entries, &packets, &L, L.kept).unwrap();
    let movie = read(bytes.as_slice()).unwrap();
    let track = &movie.tracks[0];
    assert_eq!(track.edits, [Edit { duration: 1000, media_time: 312 }]);
    for i in 0..56 {
        assert_eq!(track.sample(i).unwrap().presentation, i as i64 * 960);
    }
}
