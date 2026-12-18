//! The gate's fuzzer for fonts (decision 0022): every kept seed and crash, then a fixed budget of mutations of the
//! seeds, made with a font's structure in mind (`mutate`), each read under tight limits. A read may succeed or be refused
//! in a sentence; a font that is read is then asked every query on every face, and any query that does not answer, or
//! answers a glyph past the count, is a crash, as are a panic and a refusal that is not a sentence.
//!
//! It is seeded, so the same inputs are tried on every run and every target: ./check runs it natively and in
//! WebAssembly. Natively a crash is caught, its input kept under the build's scratch folder, and the test fails saying
//! where, so it can be kept as a test in `fuzz/crashes/font/`. In WebAssembly a panic stops the binary, which fails the
//! gate; the same input is found natively by the same seed. A planted fault shows the fuzzer can find one.

mod corpus;
mod mutate;

use std::sync::Arc;

use rocketfactory_font::{Axis, Font, FontError, FontLimits, MOST_UNITS, Pen, Point, Source};

use mutate::Random;

/// Mutated inputs tried of the written seeds, on every run of the gate.
const BUDGET: usize = 10_000;
/// Mutated inputs tried of the real seeds, which are larger.
const REAL_BUDGET: usize = 1_000;

/// The budget and the seed of mutations, which a longer run by hand may raise and move natively (`RF_FUZZ_BUDGET`,
/// `RF_FUZZ_SEED`); the gate gives neither, and WebAssembly reads no environment.
fn budget(budget: usize, seed: u64) -> (usize, u64) {
    let given = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    (given("RF_FUZZ_BUDGET").map_or(budget, |b| b as usize), given("RF_FUZZ_SEED").map_or(seed, |s| s ^ seed))
}

/// What a read under fuzzing is held to: small, so a mutated count is refused or read quickly.
const TIGHT: FontLimits = FontLimits { bytes: 1 << 20, kept: 1 << 20, faces: 16, tables: 64, ..FontLimits::DEFAULT };

/// How an input went.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Read,
    Refused,
    Broken(String),
}

fn sentence(error: &FontError) -> Verdict {
    let said = error.to_string();
    if said.ends_with('.') && said.chars().next().is_some_and(char::is_uppercase) && !said.contains('\n') {
        Verdict::Refused
    } else {
        Verdict::Broken(format!("a refusal that is not a sentence: {said:?}"))
    }
}

/// A pen that holds what it is given to the pen's rules: a contour begun before anything is drawn in it and closed
/// before the next, and every point within [`MOST_UNITS`].
#[derive(Default)]
struct Held {
    open: bool,
    broken: Option<String>,
}

impl Held {
    fn saw(&mut self, drawing: bool, points: &[Point]) {
        if drawing != self.open {
            self.broken.get_or_insert_with(|| {
                format!("a pen given a {} out of turn", if drawing { "segment" } else { "move" })
            });
        }
        let most = MOST_UNITS << 16;
        if points.iter().any(|point| point.x.0.abs() > most || point.y.0.abs() > most) {
            self.broken.get_or_insert_with(|| format!("a point past 2^24 units: {points:?}"));
        }
    }
}

impl Pen for Held {
    fn move_to(&mut self, to: Point) {
        self.saw(false, &[to]);
        self.open = true;
    }

    fn line_to(&mut self, to: Point) {
        self.saw(true, &[to]);
    }

    fn quad_to(&mut self, control: Point, to: Point) {
        self.saw(true, &[control, to]);
    }

    fn cubic_to(&mut self, first: Point, second: Point, to: Point) {
        self.saw(true, &[first, second, to]);
    }

    fn close(&mut self) {
        self.saw(true, &[]);
        self.open = false;
    }
}

/// What is wrong with what a read `font` answers, if anything: every query is asked, and each must answer.
fn asked(font: &Font, seed: u64) -> Option<String> {
    let glyphs = font.glyph_count();
    let mut random = Random::new(seed);
    let characters = (0..0x80).chain([0xA5, 0x2022, 0x3041, 0xF041, 0xFFFD, 0xFFFF, 0x1_F600, 0x10_FFFF]);
    let chosen = (0..64).map(|_| random.below(0x11_0000) as u32);
    for c in characters.chain(chosen).filter_map(char::from_u32) {
        match font.glyph(c) {
            Ok(Some(glyph)) if glyph >= glyphs => return Some(format!("{c:?} maps to glyph {glyph} of {glyphs}")),
            Ok(_) => {}
            Err(error) => return Some(format!("a read font did not answer for {c:?}: {error}")),
        }
        for selector in ['\u{FE00}', '\u{E0100}'] {
            match font.glyph_variant(c, selector) {
                Ok(Some(glyph)) if glyph >= glyphs => {
                    return Some(format!("{c:?} varies to glyph {glyph} of {glyphs}"));
                }
                Ok(_) => {}
                Err(error) => return Some(format!("a read font did not answer a variant of {c:?}: {error}")),
            }
        }
    }
    let settings: Vec<_> = font.axes().iter().map(|a| (a.tag, a.max.to_f64())).collect();
    let coords = font.coords(&settings).expect("the axes of a checked font");
    ask_layout(font, &coords, (seed as u16) % font.glyph_count());
    for glyph in 0..glyphs {
        let answers = [
            font.advance(glyph, Axis::Horizontal).map(|_| ()),
            font.advance(glyph, Axis::Vertical).map(|_| ()),
            font.vertical_origin(glyph).map(|_| ()),
        ];
        if let Some(Err(error)) = answers.into_iter().find(Result::is_err) {
            return Some(format!("a read font did not answer for glyph {glyph}: {error}"));
        }
        let mut pen = Held::default();
        if let Err(error) = font.outline(glyph, &mut pen) {
            return Some(format!("a read font did not draw glyph {glyph}: {error}"));
        }
        if !settings.is_empty() {
            font.outline_at(glyph, &coords, &mut pen).expect("varied outline");
            font.vertical_origin_at(glyph, &coords).expect("varied origin");
            for axis in [Axis::Horizontal, Axis::Vertical] {
                font.advance_at(glyph, axis, &coords).expect("varied advance");
            }
            font.metric_delta(rocketfactory_font::Tag(*b"hasc"), &coords).expect("metric");
        }
        if pen.open {
            pen.broken.get_or_insert_with(|| "a contour left open".to_owned());
        }
        if let Some(why) = pen.broken {
            return Some(format!("glyph {glyph}: {why}"));
        }
    }
    for said in font.unread().iter().map(ToString::to_string) {
        if !said.ends_with('.') {
            return Some(format!("what is not read is not a sentence: {said:?}"));
        }
    }
    let _ = (font.names().family(), font.metrics(), font.tables(), font.cmap_used());
    None
}

/// The verdict on `bytes`: every face read and asked, or refused in a sentence.
fn fonts(bytes: &[u8]) -> Verdict {
    let source = match Source::new(Arc::from(bytes), &TIGHT) {
        Ok(source) => source,
        Err(error) => return sentence(&error),
    };
    let seed = bytes.iter().fold(bytes.len() as u64, |seed, &b| seed.wrapping_mul(31).wrapping_add(b.into()));
    let mut read = false;
    for face in 0..source.faces() {
        match Font::read(&source, face, &TIGHT) {
            Ok(font) => {
                if let Some(why) = asked(&font, seed) {
                    return Verdict::Broken(why);
                }
                read = true;
            }
            Err(error) => {
                if let Verdict::Broken(why) = sentence(&error) {
                    return Verdict::Broken(why);
                }
            }
        }
    }
    if read { Verdict::Read } else { Verdict::Refused }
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
fn fuzz(seeds: &[&[u8]], crashes: &[&[u8]], budget: usize, seed: u64, reader: &dyn Fn(&[u8]) -> Verdict) -> Run {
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
            mutate::font(&mut input, &mut random);
        }
        let verdict = tried(reader, &input);
        note(&mut run, seeds.len() + crashes.len() + i, &input, verdict, false);
    }
    run
}

/// A run that found nothing broken, or the input it found kept where it can be made a test, and the run failed.
fn held(run: &Run) {
    let Some((index, input, why)) = &run.broken else { return };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("fuzz-found");
        let path = folder.join(format!("font-{index}.bin"));
        let kept = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, input));
        panic!(
            "the font reader broke on input {index} ({why}); the input is kept at {} ({kept:?}): move it to \
             crates/font/fuzz/crashes/font/ and list it in tests/fuzz/corpus.rs to keep it as a test",
            path.display()
        );
    }
    #[cfg(target_arch = "wasm32")]
    panic!("the font reader broke on input {index} ({why}), {} bytes", input.len());
}

#[test]
fn the_font_reader_reads_or_refuses_every_written_seed_crash_and_mutation_in_its_budget() {
    let (budget, seed) = budget(BUDGET, 0x666f_6e74);
    let run = fuzz(corpus::FONT, corpus::FONT_CRASHES, budget, seed, &fonts);
    held(&run);
    assert_eq!(run.read + run.refused, corpus::FONT.len() + corpus::FONT_CRASHES.len() + budget);
    assert!(run.read > budget / 20, "only {} were read, so what comes after reading was hardly tried", run.read);
    eprintln!("font: {} read, {} refused", run.read, run.refused);
}

#[test]
fn the_font_reader_reads_or_refuses_every_real_seed_and_mutation_in_its_budget() {
    let (budget, seed) = budget(REAL_BUDGET, 0x7265_616c);
    let run = fuzz(corpus::REAL, &[], budget, seed, &fonts);
    held(&run);
    assert_eq!(run.read + run.refused, corpus::REAL.len() + budget);
    eprintln!("real fonts: {} read, {} refused", run.read, run.refused);
}

#[test]
fn the_fuzzer_finds_a_fault_planted_past_heads_checks_within_its_budget() {
    // Broken where a read font's units per em are other than the seeds' 1,000: only a mutation of `head` that every
    // check lets through reaches it.
    let planted = |bytes: &[u8]| {
        let source = Source::new(Arc::from(bytes), &TIGHT);
        let read = source.ok().and_then(|source| Font::read(&source, 0, &TIGHT).ok());
        match read {
            Some(font) if font.metrics().units_per_em != 1000 => Verdict::Broken("the planted fault".to_owned()),
            _ => fonts(bytes),
        }
    };
    let run = fuzz(corpus::FONT, &[], BUDGET, 0x666f_6e74, &planted);
    let (index, _, why) = run.broken.expect("the planted fault found within the budget");
    assert_eq!(why, "the planted fault");
    assert!(index < corpus::FONT.len() + BUDGET);
}

#[test]
fn every_kept_seed_is_a_font_its_reader_reads() {
    for (i, seed) in corpus::FONT.iter().chain(corpus::REAL).enumerate() {
        assert_eq!(fonts(seed), Verdict::Read, "seed {i}");
    }
}

fn ask_layout(font: &Font, c: &rocketfactory_font::Coords, g: u16) {
    let l = font.layout();
    let _ = (
        l.glyph_class(g),
        l.mark_class(g),
        l.in_mark_set(0, g),
        l.attachment_points(g).next(),
        l.carets(g, c).unwrap().next(),
    );
    for table in [l.substitutions(c).unwrap(), l.positioning(c).unwrap()] {
        for script in table.scripts().take(2) {
            for f in table.features(script, None).take(3) {
                let _ = (f.lookups().next(), f.stylistic_name());
            }
        }
        for i in 0..table.lookup_count().min(8) {
            let lookup = table.lookup(i).unwrap();
            let _ = lookup.mark_set();
            for s in lookup.subtables().take(3) {
                let _ = (
                    s.replacement(g),
                    s.sequence(g).and_then(|mut a| a.next()),
                    s.ligatures(g).next(),
                    s.single(g),
                    s.pair(g, g),
                    s.mark(g, g, 0),
                    s.cursive(g),
                );
                if let Some(r) = s.rules(g).next() {
                    let _ = (r.actions().next(), r.matches(rocketfactory_font::layout::Part::Input, 0, g));
                }
            }
        }
    }
}
