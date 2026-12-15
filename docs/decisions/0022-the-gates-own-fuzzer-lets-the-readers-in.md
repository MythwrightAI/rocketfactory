# 0022: The gate's own fuzzer lets a parser in, and the readers of PNG, 16-bit TIFF and the layered format are the first

## Status

proposed

## Date

2026-12-15

## Context

**The rule this supersedes.** AGENTS.md (Security, and *What guards it*) has said since card rocketfactory-1 that a
parser not yet fuzzed never reads a file from outside. It also said the fuzzing tool is fetched only with the owner's
word. So `./check` refused every crate whose role is `parser`, "until the owner approves the fuzzing tool and
./check runs its fuzz targets". The writers'
decision (0020) wrote the readers' limits and left the readers to wait on that word.

**The owner's word, 2026-12-15**, on cards rocketfactory-45 and rocketfactory-3: "ill take your recommendations for
1". Fuzzing comes in two steps:

- **Now:** a fuzzer written in the repository is the gate's fuzzer. It is seeded and structure-aware (PSD, PNG and
  TIFF records, chunks and lengths), with a fixed budget for each format, run by `./check` natively and in
  WebAssembly, every crash kept as a test. A new decision supersedes the rule that waited on the tool, and the readers
  land on it.
- **Later:** cargo-fuzz on a pinned nightly toolchain, fetched with the owner's yes (given). It is kept outside the
  workspace's toolchain and run overnight as a Mythwright pipeline, each crash a card and then a test in the gate's
  fuzzer. The gate never depends on it.

The card asks for PSD with 16-bit layers into the stack, PNG, and 16-bit TIFF, bounded, their refusals sentences.

**What holds them.** The card also asked that the readers run under wasmtime. AGENTS.md asked that of a codec in C or
behind a foreign interface, and did not say what holds a parser in safe Rust. The question was decided on 2026-12-15,
after a review of the readers and of wasmtime's sources, and the answer is part of this decision.

## Decision

- **This supersedes the rule that refused every parser** until a fuzzing tool was approved (AGENTS.md, *What guards
  it*, from card rocketfactory-1). In its place, a parser is let in when the gate's own fuzzer runs it.
  `./check`'s `fuzz` step holds a crate of role `parser` to this:
  - it names the formats it reads (`[package.metadata.rocketfactory] reads`), each on the allowlist;
  - it keeps a seed of each in `fuzz/corpus/<format>/`, and every crash found in `fuzz/crashes/<format>/`;
  - it has a `fuzz` test binary (`tests/fuzz/main.rs`) with a fixed budget of at least 1,000 inputs a format
    (`const BUDGET: usize`), which names every kept file, so none is kept and left out of the run;
  - the test and wasm-test steps run that binary natively and in WebAssembly, held to its counts like any other.

  Eight canaries hold the rule, each a parser crate with one thing missing that must be kept out, beside a control
  that must be let in. "A parser not yet fuzzed never reads a file from outside" stands; what fuzzed means is now
  this.
- **The gate's fuzzer** (`crates/readers/tests/fuzz/`):
  - **Seeded.** Its mutations come from SplitMix64 from a fixed seed for each format, so the same inputs are tried on
    every run and every target. `RF_FUZZ_BUDGET` and `RF_FUZZ_SEED` let a run by hand go longer natively; the gate
    sets neither.
  - **Structure-aware.**
    - PNG: chunk lengths, the header's fields, bytes of the compressed stream, chunks dropped, given twice or new
      ones put in, and the checksums made whole again after most mutations, so a mutation gets past the check that
      would stop it.
    - TIFF: the directory's place and count, each entry's tag, type, count and value, and the strips' places and
      lengths it points at.
    - The layered format: the header, each section's length, and each layer record's edges, channel ids and lengths,
      blend key, flags, mask and extra-data lengths, a key of a kind nothing reads, and the channels' compression
      words. A layer's or a mask's four edges are also set at once, to the whole plane or to a sliver of it.
    - All three also get bytes flipped, put in, taken out, copied and cut.
  - **The verdict.** An input is read, or refused in a sentence; anything else is a crash. That means a panic, a
    refusal that is not a sentence, a stack of more tiles than was allowed, or a seed refused.
  - **What it does not measure** is memory taken and let go inside a read. Counting allocations needs an allocator of
    our own, which is `unsafe`. An allocation the machine refuses still stops the run, and in WebAssembly one past
    2 GiB always does.
  - **A crash is kept.** Natively a crash is caught, its input written to the build's scratch folder, and the test
    fails saying where, so the input can be moved to `fuzz/crashes/<format>/` and listed. In WebAssembly a panic
    stops the binary, which fails the gate, and the same seed finds the same input natively.
  - **A planted fault shows it can find one.** A test plants a fault behind a whole PNG header checksum, as a stand-in
    reader, and the fuzzer must find it within its budget. It does so in WebAssembly too, since it panics nowhere.
  - **Its seeds** are 12 small files. The writers made 10: PNG at 8 and 16 bits, with and without alpha; TIFF raw and
    deflated, sRGB and a working space's linear light; the layered format with layers at 8 and 16 bits. Two layered
    documents of no layers, raw and PackBits-coded, are built by hand, since no writer here makes one. A test holds
    each to being read.
  - **It does not judge time.** So the work a file can ask for is held by the readers' own rules, and by tests that
    count it (below).
  - **The budget is 10,000 inputs a format** under tight limits, a mebipixel and 64 MiB at most.
- **A parser in safe Rust is not run under wasmtime.** AGENTS.md's isolation rule is now two.
  - **C and foreign codecs** are isolated for good, as before: wasmtime for portable C, decision 0017's helper for the
    system's. A file can make such a codec run code of its own.
  - **Safe Rust parsers**, with no `unsafe` and no foreign interface, can only be made to take memory or time. Inside,
    they are held by limits checked before allocation, work bounded by the file's size, and the gate's fuzzer,
    natively and in WebAssembly.
  - **Outside**, a browser's worker or a command that runs once is boundary enough, since each can be ended alone. In
    the long-lived native host, a file from outside is read in a process of its own with memory and time capped; the
    host opens none until that process exists. That process is a card of its own.
  - **No reader has a clock.** Core's `Limits::cpu` (2 s a read) is checked by none, and its documentation says that
    the host must hold a read to it. Memory at a read's peak, and allocations that can fail without ending the program
    (`try_reserve`), are a card of their own.
- **A file's work is held to its own size.**
  - A TIFF's strip lengths, added up, may not pass the file's. Strips may lie anywhere, and many over the same stream
    were each inflated again: the council's 65 KB file of 4,096 strips over one stream of empty blocks took 87.9 s and
    was accepted. A file whose strips share bytes honestly is refused with it.
  - Inflate's fixed codes are made once, not for each block. A stream's work is then its bits, the bytes it makes and
    the code lengths its own blocks give, some 25 a byte where each block holds nothing else.
- **The readers** are a crate of their own, `rocketfactory-readers`, role `parser`, in layer 6, beside the gpu crate.
  They depend on the formats crate for its limits and checksums.
  - One entry, `read(bytes, options)`, tells the format by core's allowlist alone (`identify`) and makes a stack.
  - Every length a file declares is held to what remains before anything is taken, and a file that ends early is
    refused as such. Each number that decides a size goes through the format's limits first. The tiles the stack will
    take are held to a limit of their own (`ReadOptions::stack_bytes`, 4 GiB, or 1 GiB where memory is addressed in 32
    bits), since a picture a pixel wide takes hundreds of times its samples in tiles. Each refusal is a
    sentence: `Truncated`, `Corrupt`, a limit passed, a value its format does not allow, or one nothing here reads yet.
  - **PNG:** grey, grey and alpha, RGB and RGBA, 8 or 16 bits, not interlaced, in sRGB. An `iCCP`, a gamma or
    primaries other than sRGB's, colours by code points other than sRGB's (`cICP`), transparency apart from the samples
    (`tRNS`), a palette, interlacing and an unknown critical chunk are refused as not read yet. Other ancillary chunks
    are passed over, as PNG makes them to be.
    Each checksum must match, IHDR must come first, the image data must be one run of chunks, and the stream must
    inflate to exactly what the header says.
  - **TIFF:** the first image of either byte order: grey or RGB, with or without unassociated alpha, 8 or 16 bits,
    chunky, in strips, raw or deflated, with or without horizontal differencing. A directory that gives a field twice is
    refused. A profile is read only where it is
    one this repository's writers embed, sRGB's or a working space's linear light, since no profile is read from a
    file yet; tiles, sub-images, an orientation and a sample format other than whole numbers are not read yet. A white
    point (318) or primaries (319) must be sRGB's; a transfer function (301) and bits filled from the lowest (266) are
    refused.
  - **The layered format:** RGB of 8 or 16 bits. 16-bit layers come from its `Lr16` block. Each pixel layer is read
    with its blend mode, opacity, fill, visibility, clipping, name (`luni` before the Pascal name) and mask, raw or
    PackBits-coded. Groups, smart objects, type, adjustment and fill layers, effects, vector masks, zip-compressed
    channels, a mask turned off or with a density or a feather, a blending range other than every grey, `Lr32` and a
    profile other than sRGB's are refused as not read yet. The composite must be there even where layers are read, so
    a file cut within it is not whole.
  - **A layer's blocks are refused by name unless known harmless.** A list of blocks to refuse is short by the next
    version of the format; this list is of those to pass, and a block by any other key is refused.
    - Seven change nothing in the picture: `lnsr`, `lyid`, `lclr`, `lspf`, `fxrp`, `lyvr` and `shmd`. What they say
      (a layer's locks, its colour in a list) is not kept.
    - Eight pass only at the value that changes nothing: `knko`, `infx`, `lmgm` and `vmgm` at 0, `clbl` and `tsly` at 1,
      `brst` naming no channel, and `lsct` (or `lsdk`) dividing nothing.
    - **Where the list comes from.** The publisher's specification is not on this machine, and nothing was fetched. The
      keys and how each is laid out were read in the source of ag-psd 0.3, in the local cargo cache, but for `vmgm`,
      which is from memory. What each means for the picture, and so which values are neutral, is from memory of the
      specification, and waits to be checked against it. So are two bits of a layer's flags and what a mask's flags
      mean beyond ag-psd's names for them.
    - The document's own blocks, but for layers, are passed over: patterns, linked files and text that only a refused
      layer's block would use, and notes.
  - **No saved selection is taken for transparency, nor dropped.** The composite's fourth channel is transparency only
    where a negative layer count says so, or the document's `Mtrn` or `Mt16` block. Any channel past the colours and
    that one is refused. A document of no layers has no such count: it is read as its red, green and blue, opaque.
  - **A thing said twice is not read as either, nor a thing named and not there read as nothing.** Refused, each by its
    own sentence: a channel a layer lists twice, two of a layer's blocks with one key, a mask with no channel and a
    channel with no mask, a block cut short at the end of its section, and layers past the count given. A composite
    compressed as zip is refused beside layers too, where it was passed over unread: whether it is all there cannot be
    told without inflating it. A layer with no alpha channel is opaque, since that is how the format says so.
  - **Padding after a block** is skipped, to two bytes or to four, since files pad both ways.
  - **Inflate is this crate's own**, held to the bytes its header says, decoded a bit at a time against each code's
    counts, the checksum after it checked.
- **Tested** against the writers, natively and in WebAssembly:
  - **Round trips at 8 bits:** a PNG and a TIFF read and written again come out byte for byte, and a layered document
    likewise, all but its composite, which is blended again from the layers as read. A layered document written from a
    region off the origin is read back with each layer and mask where that region's canvas puts it, in 8 and 16 bits.
  - **Round trips at 16 bits:** samples come back within a half float's step, 32 of 65,535. Where the stack's space is
    not the file's, the bound is 620: sRGB's curve near black and the matrix between spaces steepen that step.
  - **Every layer as it was:** blend mode, opacity, fill, visibility, clipping, name and mask.
  - **Nothing dropped with no word:** small files built by hand, each whole and holding one thing not read, are refused
    for it by name; the same files with the neutral value are read and change nothing.
  - **Work, counted and not timed:** streams of 1 to 20,000 empty blocks lay out no fixed code and at most 32 code
    lengths a byte; the council's file at 16 KB is refused for its strips' length before any is inflated, and kept in
    `fuzz/crashes/`.
  - **24 faults put back** one at a time, each of the council's among them, and each refused by the test made for it.
  - **Untried on files from other programs.** Every layered file read here was written here or built by hand. None
    from another program is on this machine, and none was fetched. The first such file may well be refused for a
    block the list above does not know.
  - **Refusals:** every prefix of every kind of file is refused in a sentence, never read; each rule broken on purpose
    is refused for its own reason; the limits hold before the image data is inflated.

**Measured** on the development machine (Linux under WSL2), 2026-12-15, at a load of 11 to 13.
- **The gate's run:** 10,000 inputs a format, 30,000 in all, took 1.6 s natively in a debug build; the WebAssembly
  run is in the gate's log.
- **By hand:** three seeds of a million inputs a format each, 9 million in all, took 6 to 8 s a seed in release and
  found no crash. About 7% of the mutated PNGs, 9% of the TIFFs and 20% of the layered documents were read; the rest
  were refused.
- **What the first fuzzer missed.** Its own 9 million inputs had found nothing either, yet the readers had four faults.
  The gate's first run in WebAssembly stopped on an overflow in the fuzzer itself, where a `usize` is 32 bits, and
  reading the readers for the same found these:
  - a TIFF of 1.5 KB that asked for 17 GB, its count of samples used before it was held to anything;
  - a layered document of 2.7 KB that asked for 8.6 GB, by a layer of no width and the plane's height;
  - a mask's edges never held to the limits, whose size overflowed at 16 bits;
  - a PNG of 2 KB, a pixel wide, that made a stack of 2 GiB, with nothing to bound it.

  All four are fixed, and their inputs are the first files in `fuzz/crashes/`. The fuzzer was made to reach them: with
  each fault put back and those files left out, it now finds each within the gate's budget.
- **Planted faults**, each found within the gate's budget of 10,000:
  - inflate's check of a distance back past its start, loosened (PNG);
  - a strip read without its length checked (TIFF);
  - a mask's channel read over the layer's edges, not its own (the layered format).

  A fourth was the layered reader's check that a coded row makes no more bytes than its row holds. With it taken out,
  the fuzzer found nothing, and rightly: the check after it refuses the same row.
- **Speed**, reading a 2048-square picture into a stack in release, one thread:

| File | Size | Read |
|---|---|---|
| PNG, 8 bits, RGBA | 2.4 MB | 0.24 s |
| PNG, 16 bits, RGBA | 8.5 MB | 0.39 s |
| TIFF, 16 bits, raw | 33.6 MB | 0.20 s |
| TIFF, 16 bits, deflated | 11.1 MB | 0.38 s |
| Layered, 8 bits, one layer | 22.0 MB | 0.21 s |
| Layered, 16 bits, one layer | 67.1 MB | 0.22 s |

## Alternatives that lost

- **Waiting for cargo-fuzz.** It needs a nightly toolchain, a download, and a run that takes hours; the owner chose it
  as the later, overnight pass, never the gate's.
- **A fuzzer of bytes alone.** A PNG's every chunk carries a checksum, and a mutated byte almost always breaks it, so
  such a fuzzer tests the checksum and little else. The planted fault behind a whole checksum is found because most
  mutations make the checksums whole again.
- **The readers in the formats crate.** It would become a parser, and the writers with it, held to the parser's rule
  for code that reads nothing from outside.
- **The readers under wasmtime.**
  - Its build compiles a C file: its `runtime` feature takes `cc`, and its build script builds `helpers.c` with it
    (wasmtime 51.0.1, read in the local cargo cache). Decision 0004 refuses such a crate until a later one admits it.
  - It guards little with much. The readers are under 2,000 lines with no `unsafe`; wasmtime's own crate is 125,000 lines,
    some 1,700 of them with unsafe code, beside a compiler of as many lines again.
  - It would stop a file that asks for endless work only after its whole allowance was used. The readers' own bounds
    refuse it at once.
- **A list of layer blocks to refuse**, the readers' first rule. It passed over every key it did not know: the council
  found black and white, colour lookup, effects and vector masks all read as plain pictures.
- **A clock in the readers.** A test of it would fail on a busy machine and pass on a fast one, and a browser's
  WebAssembly here has none. Counting the work needs no clock.
- **Reading a profile from a file now.** The colour crate makes profiles and reads none; a profile reader is a parser
  of its own, to be fuzzed in its turn. Until then a file's profile is matched against the ones made here.

## Consequences

- Fuzzing is in the gate from the readers' first commit, and a parser to come keeps the same layout.
- The overnight cargo-fuzz pass is a later card; each crash it finds becomes a card, and then a file in
  `fuzz/crashes/`.
- What is not read yet is refused in a sentence, not guessed at:
  - an embedded profile other than the writers' own;
  - interlaced and palette PNGs;
  - tiled TIFFs;
  - layered documents with groups, adjustment, fill, type or smart-object layers, effects, vector masks, saved
    selections, or zip-compressed channels.

  Each is a step of its own, fuzzed as it comes.
- A native host that stays running reads no file from outside until the process above exists.
- The list of harmless blocks is to be checked against the publisher's specification, and the readers tried on files
  from other programs, before either is relied on. Both fail by refusing, not by reading wrongly, but where a meaning
  remembered here is wrong.
