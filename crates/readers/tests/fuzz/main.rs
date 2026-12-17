//! The gate's fuzzer (decision 0022): for each format the readers read, every
//! kept seed and every kept crash, then a fixed budget of mutations of the seeds, made with the format's structure in
//! mind (`mutate`), each read under tight limits. A read may succeed or be refused in a sentence; anything else is a
//! crash: a panic, a refusal that is not a sentence, a stack of more tiles than it was allowed, a canvas not its
//! header's, or a seed not read.
//!
//! It is seeded, so the same inputs are tried on every run and every target: ./check runs it natively and in
//! WebAssembly. Natively a crash is caught, its input kept under the build's scratch folder, and the test fails saying
//! where, so it can be kept as a test in `fuzz/crashes/<format>/`. In WebAssembly a panic stops the binary, which
//! fails the gate; the same input is found natively by the same seed. A planted fault shows the fuzzer can find one.

mod asked;
mod corpus;
mod mutate;

use rocketfactory_core::{Format, Limits, identify};
use rocketfactory_formats::limits::{PngLimits, PsdLimits, TiffLimits};
use rocketfactory_raster::Memory;
use rocketfactory_readers::mp4::{self, Mp4Limits};
use rocketfactory_readers::otio;
use rocketfactory_readers::svg::{SvgLimits, read as read_drawing};
use rocketfactory_readers::timeline::{TimelineLimits, read_within};
use rocketfactory_readers::{Opened, ReadError, ReadOptions, read_sized};

mod asked_svg;

use mutate::Random;

/// Mutated inputs tried for each format, on every run of the gate.
const BUDGET: usize = 10_000;

/// The budget and the seed of mutations, which a longer run by hand may raise and move natively
/// (`RF_FUZZ_BUDGET`, `RF_FUZZ_SEED`); the gate gives neither, and WebAssembly reads no environment.
fn budget(seed: u64) -> (usize, u64) {
    let given = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    (given("RF_FUZZ_BUDGET").map_or(BUDGET, |b| b as usize), given("RF_FUZZ_SEED").map_or(seed, |s| s ^ seed))
}

/// What a read under fuzzing is held to: small, so a mutated size is refused or read quickly.
fn tight() -> ReadOptions {
    let limits = Limits { pixels: 1 << 20, decompressed_bytes: 64 << 20, ..Limits::DEFAULT };
    ReadOptions {
        limits,
        stack_bytes: 64 << 20,
        png: PngLimits { pixels: 1 << 20, inflated: 16 << 20, ..PngLimits::DEFAULT },
        tiff: TiffLimits { pixels: 1 << 20, decompressed: 16 << 20, ..TiffLimits::DEFAULT },
        svg: SvgLimits { bytes: 1 << 20, elements: 1 << 12, segments: 1 << 14, text: 1 << 22, ..SvgLimits::DEFAULT },
        psd: PsdLimits { pixels: 1 << 20, decompressed: 64 << 20, layers: 64, ..PsdLimits::DEFAULT },
        ..ReadOptions::default()
    }
}

/// How an input went.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Read,
    Refused,
    Broken(String),
}

/// The readers' verdict on `bytes`: read, refused in a sentence, or broken.
fn readers(bytes: &[u8]) -> Verdict {
    match read_sized(bytes, &tight()) {
        Ok(Opened { stack, width, height }) => {
            let (made, most) = (Memory::of([&stack]), tight().stack_bytes);
            if let Some(broken) = canvas(bytes, width, height) {
                Verdict::Broken(broken)
            } else if made.pixel_bytes + made.mask_bytes <= most {
                Verdict::Read
            } else {
                Verdict::Broken(format!(
                    "a stack of {} bytes of tiles, past the {most} allowed",
                    made.pixel_bytes + made.mask_bytes
                ))
            }
        }
        Err(error) => sentence(&error),
    }
}

/// Where an accepted picture's canvas is not what its header says, why. A PNG's is in its first chunk, at bytes 16 to
/// 24, and a layered document's at 14 to 22, height first, so each is read here apart from the reader. An SVG's is its
/// drawing's size, each side rounded up, read here as a drawing apart from the picture. A TIFF's is in a directory
/// anywhere in the file, so it is held to what any canvas must be: a pixel at least, within the limit. Every canvas is
/// a pixel at least.
fn canvas(bytes: &[u8], width: u32, height: u32) -> Option<String> {
    let at = |i: usize| u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let header = match identify(bytes) {
        Ok(Format::Png) => Some((at(16), at(20))),
        Ok(Format::Psd) => Some((at(18), at(14))),
        Ok(Format::Svg) => read_drawing(bytes, tight().space, &tight().svg)
            .ok()
            .map(|svg| (svg.drawing.size.0.ceil() as u32, svg.drawing.size.1.ceil() as u32)),
        _ => None,
    };
    match header {
        _ if width == 0 || height == 0 => Some(format!("a canvas of {width} × {height}")),
        Some(said) if said != (width, height) => Some(format!("a canvas of {width} × {height}, its header {said:?}")),
        None if width == 0 || height == 0 || u64::from(width) * u64::from(height) > tight().tiff.pixels => {
            Some(format!("a canvas of {width} × {height}"))
        }
        _ => None,
    }
}

/// The verdict on a timeline's document. One that is read is written and read again the same, and answers whatever it is
/// asked ([`asked`]).
fn timelines(bytes: &[u8]) -> Verdict {
    let limits = TimelineLimits { bytes: 1 << 20, kept: 4 << 20 };
    let timeline = match read_within(bytes, &limits) {
        Ok(timeline) => timeline,
        Err(error) => return sentence(&error),
    };
    let text = timeline.to_json();
    match read_within(text.as_bytes(), &limits) {
        Ok(again) if again == timeline && again.to_json() == text => {}
        Ok(_) => return Verdict::Broken("written and read again it is another".to_owned()),
        Err(error) => return Verdict::Broken(format!("what is written of it is not read: {error}")),
    }
    // What it is asked is as random as it is, and the same on every run.
    let seed = bytes.iter().fold(bytes.len() as u64, |seed, &b| seed.wrapping_mul(31).wrapping_add(b.into()));
    if let Some(why) = asked::asked(&timeline, seed) {
        return Verdict::Broken(why);
    }
    Verdict::Read
}

/// The SVG reader's verdict on `bytes`, as a drawing: one that comes to more than its limits, that the writer cannot
/// write, that does not read back the same or that holds what the file had no business bringing is broken. What is read
/// is also read as a picture, by [`readers`].
fn drawings(bytes: &[u8]) -> Verdict {
    let (space, limits) = (tight().space, tight().svg);
    let svg = match read_drawing(bytes, space, &limits) {
        Ok(svg) => svg,
        Err(error) => return sentence(&error),
    };
    if let Some(why) = asked_svg::asked(&svg, &limits) {
        return Verdict::Broken(why);
    }
    match readers(bytes) {
        Verdict::Broken(why) => Verdict::Broken(why),
        _ => Verdict::Read,
    }
}

/// The verdict on a file in OpenTimelineIO's shape. One that is read says in sentences what it did not read, is written
/// in the shape again and read again, unless what it would be written as is too much, and answers whatever it is asked.
fn interchanges(bytes: &[u8]) -> Verdict {
    let limits = TimelineLimits { bytes: 1 << 20, kept: 4 << 20 };
    let (timeline, id, unread) = match otio::read_within(bytes, &limits) {
        Ok(it) => it,
        Err(error) => return sentence(&error),
    };
    if let Some(it) = unread.iter().find(|it| !it.to_string().ends_with('.')) {
        return Verdict::Broken(format!("what was not read is said in no sentence: {it}"));
    }
    // Written with heads other than 0, as a timeline edited after it is read has.
    let seed = bytes.iter().fold(bytes.len() as u64, |seed, &b| seed.wrapping_mul(31).wrapping_add(b.into()));
    let edited = asked::trimmed(&timeline, seed);
    if let Ok((text, lost)) = edited.to_otio(id) {
        match otio::read_within(text.as_bytes(), &TimelineLimits { bytes: 64 << 20, kept: 64 << 20 }) {
            // Where nothing was said to be lost either way, it shows and plays what it did, and is labelled so.
            Ok((back, again, said)) if lost.is_empty() && said.is_empty() => {
                asked::PLAYED.with(|it| it.set(it.get() + 1));
                if let Some(why) = asked::played(&edited, id, &back, again) {
                    return Verdict::Broken(format!("written and read again, it differs with nothing said: {why}"));
                }
            }
            Ok(_) | Err(ReadError::Refused(_)) => {}
            Err(error) => return Verdict::Broken(format!("what is written of it is not read: {error}")),
        }
    }
    match asked::asked(&timeline, seed) {
        Some(why) => Verdict::Broken(why),
        None => Verdict::Read,
    }
}

/// The verdict on a movie. One that is read is asked for a bounded set of its samples, the ends of every run of its
/// tables and of every chunk and 64 more by the input: each of a byte or more lies within an mdat's payload, found here
/// apart from the reader; decode times rise; presentation times are within 2^62 of 0; each description is one there
/// is; and the sync sample at or before each is a sync sample, and the last.
fn movies(bytes: &[u8]) -> Verdict {
    let limits = Mp4Limits { kept: 16 << 20, moov: 4 << 20, ..Mp4Limits::DEFAULT };
    let movie = match mp4::read_within(bytes, &limits, &rocketfactory_core::Format::Mp4.limits()) {
        Ok(movie) => movie,
        Err(error) => return sentence(&error),
    };
    let mut payloads = Vec::new();
    let mut at = 0usize;
    while at + 8 <= bytes.len() {
        let small = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("four")) as usize;
        let (size, header) = match small {
            0 => (bytes.len() - at, 8),
            1 => (u64::from_be_bytes(bytes[at + 8..at + 16].try_into().expect("eight")) as usize, 16),
            small => (small, 8),
        };
        if &bytes[at + 4..at + 8] == b"mdat" {
            payloads.push(((at + header) as u64, (at + size) as u64));
        }
        at += size;
    }
    let seed = bytes.iter().fold(bytes.len() as u64, |seed, &b| seed.wrapping_mul(31).wrapping_add(b.into()));
    let mut random = mutate::Random::new(seed);
    for track in &movie.tracks {
        let count = track.samples();
        let mut asked = track.edges(4_096);
        if count > 0 {
            asked.extend((0..64).map(|_| random.next() % count));
        }
        asked.sort_unstable();
        asked.dedup();
        let mut before: Option<u64> = None;
        for n in asked {
            let Some(sample) = track.sample(n) else {
                return Verdict::Broken(format!("sample {n} of {count} is not given"));
            };
            let end = sample.offset.checked_add(u64::from(sample.size));
            if sample.size > 0
                && !payloads.iter().any(|&(from, to)| sample.offset >= from && end.is_some_and(|end| end <= to))
            {
                return Verdict::Broken(format!("sample {n} is not within the media"));
            }
            if before.is_some_and(|decode| sample.decode <= decode) {
                return Verdict::Broken(format!("decode times do not rise at sample {n}"));
            }
            before = Some(sample.decode);
            if sample.decode > 1 << 62 || sample.presentation.unsigned_abs() > 1 << 62 {
                return Verdict::Broken(format!("sample {n} is past 2^62"));
            }
            if sample.description == 0 || sample.description as usize > track.descriptions.len() {
                return Verdict::Broken(format!("sample {n} is of no description there is"));
            }
            let sync = match track.sync_before(n) {
                Some(m) => m <= n && track.sample(m).is_some_and(|it| it.sync) && (!sample.sync || m == n),
                None => !sample.sync && track.sample(0).is_some_and(|it| !it.sync),
            };
            if !sync {
                return Verdict::Broken(format!("the sync sample at or before {n} is not"));
            }
        }
        if track.sample(count).is_some() {
            return Verdict::Broken("a sample past the last is given".to_owned());
        }
    }
    Verdict::Read
}

fn sentence(error: &ReadError) -> Verdict {
    let said = error.to_string();
    if said.ends_with('.') && said.chars().next().is_some_and(char::is_uppercase) && !said.contains('\n') {
        Verdict::Refused
    } else {
        Verdict::Broken(format!("a refusal that is not a sentence: {said:?}"))
    }
}

/// The verdict, a panic caught as broken where the target can catch one.
fn tried(reader: &dyn Fn(&[u8]) -> Verdict, input: &[u8]) -> Verdict {
    #[cfg(not(target_arch = "wasm32"))]
    {
        // A run by hand may let a panic through, to see where it is (`RF_FUZZ_LOUD`).
        if std::env::var_os("RF_FUZZ_LOUD").is_some() {
            return reader(input);
        }
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader(input)));
        std::panic::set_hook(hook);
        caught.unwrap_or_else(|panic| {
            let said = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()));
            Verdict::Broken(format!("a panic: {}", said.unwrap_or_default()))
        })
    }
    #[cfg(target_arch = "wasm32")]
    reader(input)
}

/// What a run found: how many inputs were read, how many refused, and the first broken one.
#[derive(Debug, Default)]
struct Run {
    read: usize,
    refused: usize,
    broken: Option<(usize, Vec<u8>, String)>,
}

/// Every seed (which must be read) and kept crash (which must be read or refused), then `budget` mutations of the
/// seeds, stopping at the first broken input.
fn fuzz(
    seeds: &[&[u8]],
    crashes: &[&[u8]],
    budget: usize,
    seed: u64,
    mutate: fn(&mut Vec<u8>, &mut Random),
    reader: &dyn Fn(&[u8]) -> Verdict,
) -> Run {
    let mut run = Run::default();
    let note = |run: &mut Run, index: usize, input: &[u8], verdict: Verdict, must_read: bool| match verdict {
        Verdict::Read => run.read += 1,
        Verdict::Refused if !must_read => run.refused += 1,
        Verdict::Refused => run.broken = Some((index, input.to_vec(), "a seed was refused".to_owned())),
        Verdict::Broken(why) => run.broken = Some((index, input.to_vec(), why)),
    };
    for (i, input) in seeds.iter().enumerate() {
        note(&mut run, i, input, tried(reader, input), true);
    }
    for (i, input) in crashes.iter().enumerate() {
        note(&mut run, seeds.len() + i, input, tried(reader, input), false);
    }
    let mut random = Random::new(seed);
    for i in 0..budget {
        if run.broken.is_some() {
            break;
        }
        let mut input = seeds[i % seeds.len()].to_vec();
        for _ in 0..1 + random.below(4) {
            mutate(&mut input, &mut random);
        }
        let verdict = tried(reader, &input);
        note(&mut run, seeds.len() + crashes.len() + i, &input, verdict, false);
    }
    run
}

/// A run that found nothing broken, or the input it found kept where it can be made a test, and the run failed.
fn held(format: &str, run: &Run) {
    let Some((index, input, why)) = &run.broken else { return };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("fuzz-found");
        let path = folder.join(format!("{format}-{index}.bin"));
        let kept = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, input));
        panic!(
            "the {format} reader broke on input {index} ({why}); the input is kept at {} ({kept:?}): move it to \
             crates/readers/fuzz/crashes/{format}/ and list it in tests/fuzz/corpus.rs to keep it as a test",
            path.display()
        );
    }
    #[cfg(target_arch = "wasm32")]
    panic!("the {format} reader broke on input {index} ({why}), {} bytes", input.len());
}

#[test]
fn the_png_reader_reads_or_refuses_every_seed_crash_and_mutation_in_its_budget() {
    let (budget, seed) = budget(0x0050_4e47);
    let run = fuzz(corpus::PNG, corpus::PNG_CRASHES, budget, seed, mutate::png, &readers);
    held("png", &run);
    assert_eq!(run.read + run.refused, corpus::PNG.len() + corpus::PNG_CRASHES.len() + budget);
    eprintln!("png: {} read, {} refused", run.read, run.refused);
}

#[test]
fn the_tiff_reader_reads_or_refuses_every_seed_crash_and_mutation_in_its_budget() {
    let (budget, seed) = budget(0x5449_4646);
    let run = fuzz(corpus::TIFF, corpus::TIFF_CRASHES, budget, seed, mutate::tiff, &readers);
    held("tiff", &run);
    assert_eq!(run.read + run.refused, corpus::TIFF.len() + corpus::TIFF_CRASHES.len() + budget);
    eprintln!("tiff: {} read, {} refused", run.read, run.refused);
}

#[test]
fn the_layered_reader_reads_or_refuses_every_seed_crash_and_mutation_in_its_budget() {
    let (budget, seed) = budget(0x3842_5053);
    let run = fuzz(corpus::PSD, corpus::PSD_CRASHES, budget, seed, mutate::psd, &readers);
    held("psd", &run);
    assert_eq!(run.read + run.refused, corpus::PSD.len() + corpus::PSD_CRASHES.len() + budget);
    eprintln!("psd: {} read, {} refused", run.read, run.refused);
}

#[test]
fn the_timeline_reader_reads_or_refuses_every_seed_crash_and_mutation_in_its_budget() {
    let (budget, seed) = budget(0x7469_6d65);
    let run = fuzz(corpus::TIMELINE, corpus::TIMELINE_CRASHES, budget, seed, mutate::timeline, &timelines);
    held("timeline", &run);
    assert_eq!(run.read + run.refused, corpus::TIMELINE.len() + corpus::TIMELINE_CRASHES.len() + budget);
    assert!(run.read > budget / 20, "only {} were read, so what comes after reading was hardly tried", run.read);
    let [made, refused] = asked::MADE.with(std::cell::Cell::get);
    eprintln!("timeline: {} read, {} refused; of their edits {made} made and {refused} refused", run.read, run.refused);
    assert!(made > budget, "only {made} edits were made, so what an edit does with a file's numbers was hardly tried");
}

#[test]
fn the_svg_reader_reads_or_refuses_every_seed_crash_and_mutation_in_its_budget() {
    let (budget, seed) = budget(0x0053_5647);
    let run = fuzz(corpus::SVG, corpus::SVG_CRASHES, budget, seed, mutate::svg, &drawings);
    held("svg", &run);
    assert_eq!(run.read + run.refused, corpus::SVG.len() + corpus::SVG_CRASHES.len() + budget);
    eprintln!("svg: {} read, {} refused", run.read, run.refused);
}

#[test]
fn the_fuzzer_finds_a_fault_planted_in_an_svg_within_its_budget() {
    // Broken where a file uses one thing more than three times and is whole all the same.
    let planted = |bytes: &[u8]| match drawings(bytes) {
        Verdict::Read if bytes.windows(4).filter(|w| w == b"<use").count() > 12 => {
            Verdict::Broken("the planted fault".to_owned())
        }
        verdict => verdict,
    };
    let run = fuzz(corpus::SVG, &[], BUDGET, 0x0053_5647, mutate::svg, &planted);
    let (_, _, why) = run.broken.expect("the planted fault found within the budget");
    assert_eq!(why, "the planted fault");
}

#[test]
fn the_interchange_reader_reads_or_refuses_every_seed_crash_and_mutation_in_its_budget() {
    let (budget, seed) = budget(0x6f74_696f);
    let run = fuzz(corpus::OTIO, corpus::OTIO_CRASHES, budget, seed, mutate::timeline, &interchanges);
    held("otio", &run);
    assert_eq!(run.read + run.refused, corpus::OTIO.len() + corpus::OTIO_CRASHES.len() + budget);
    assert!(run.read > budget / 20, "only {} were read, so what comes after reading was hardly tried", run.read);
    let played = asked::PLAYED.with(std::cell::Cell::get);
    eprintln!("otio: {} read, {} refused; {played} written, read again and played the same", run.read, run.refused);
}

#[test]
fn the_mp4_reader_reads_or_refuses_every_seed_crash_and_mutation_in_its_budget() {
    let (budget, seed) = budget(0x6d70_3466);
    let run = fuzz(corpus::MP4, corpus::MP4_CRASHES, budget, seed, mutate::mp4, &movies);
    held("mp4", &run);
    assert_eq!(run.read + run.refused, corpus::MP4.len() + corpus::MP4_CRASHES.len() + budget);
    assert!(run.read > budget / 20, "only {} were read, so what comes after reading was hardly tried", run.read);
    eprintln!("mp4: {} read, {} refused", run.read, run.refused);
}

#[test]
fn the_fuzzer_finds_a_fault_planted_past_a_png_headers_checksum_within_its_budget() {
    // Broken where IHDR, its checksum whole, says grey: past the check a mutation of bytes alone would stop at.
    let planted = |bytes: &[u8]| {
        let crc_whole = bytes.len() >= 33
            && rocketfactory_formats::Crc32::new().update(&bytes[12..29]).value().to_be_bytes() == bytes[29..33];
        if crc_whole && bytes[25] == 0 { Verdict::Broken("the planted fault".to_owned()) } else { readers(bytes) }
    };
    let run = fuzz(corpus::PNG, &[], BUDGET, 0x0050_4e47, mutate::png, &planted);
    let (index, _, why) = run.broken.expect("the planted fault found within the budget");
    assert_eq!(why, "the planted fault");
    assert!(index < corpus::PNG.len() + BUDGET);
}

#[test]
fn every_kept_seed_is_a_file_its_reader_reads() {
    for (format, seeds) in [("png", corpus::PNG), ("tiff", corpus::TIFF), ("psd", corpus::PSD), ("svg", corpus::SVG)] {
        assert!(!seeds.is_empty(), "{format} has no seed");
        for (i, seed) in seeds.iter().enumerate() {
            assert_eq!(readers(seed), Verdict::Read, "{format} seed {i}");
        }
    }
    for (i, seed) in corpus::TIMELINE.iter().enumerate() {
        assert_eq!(timelines(seed), Verdict::Read, "timeline seed {i}");
    }
    for (i, seed) in corpus::OTIO.iter().enumerate() {
        assert_eq!(interchanges(seed), Verdict::Read, "otio seed {i}");
    }
    for (i, seed) in corpus::MP4.iter().enumerate() {
        assert_eq!(movies(seed), Verdict::Read, "mp4 seed {i}");
    }
}
