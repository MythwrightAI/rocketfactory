# 0020: The format writers come before the readers, in a formats crate that reads nothing, streaming to their destination with a deflate of their own

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-45 brings formats M1: reading the layered document format (files that begin `8BPS`) with groups,
masks, blend modes and 8 and 16 bits into raster's stack; writing it with pixel layers; and reading and writing PNG
and 16-bit TIFF. Untrusted input must be bounded, fuzzed under card rocketfactory-3's parser rules, and refused in
sentences. It was written as 0010, then 0014, as other lanes took numbers first; it is a draft, numbered as it lands.

**Why the writers come alone.** The gate refuses every crate whose role is `parser` until `./check` runs its fuzz
targets (AGENTS.md, Security), and the fuzzing tool that was waited for is a download. The owner's word came on
2026-12-15: the gate's fuzzer is written in this repository. That fuzzer and the readers are the change after this
one. This one is what no rule blocked: the writers, and the limits a reader will be held to.

**What Argo gives, as a contract.** Argo read the layered format through ag-psd, behind three walls (a type boundary,
memory limits and a panic firewall), and wrote PDF by hand. That is a contract for the readers when they come. Argo had
no PNG, TIFF or layered writer of its own.

**Measured.** On the development machine (Linux under WSL2, one thread), 2026-12-15. The crate's `write` example
(`cargo run --release --offline --locked -p rocketfactory-formats --example write`) writes one 8192-square stack of
four layers: a smooth gradient, a layer of noise multiplied over it through a mask, a clipped layer and a hidden one.
"Of raw" is the file against its samples uncompressed.

Single runs, the machine shared with other work for part of them:

| File | Time | Size | Of raw |
|---|---|---|---|
| PNG, 8 bits, RGBA, level 6 | 18.6 s | 172.7 MiB | 67% |
| PNG, 8 bits, RGBA, level 1 | 11.8 s | 177.0 MiB | 69% |
| PNG, 8 bits, RGB, level 6 | 11.2 s | 148.0 MiB | 77% |
| PNG, 16 bits, RGBA, level 6 | 58.0 s | 410.8 MiB | 80% |
| TIFF, 16 bits, sRGB, deflated | 40.3 s | 414.9 MiB | 81% |
| TIFF, 16 bits, linear, deflated | 44.0 s | 421.7 MiB | 82% |
| TIFF, 16 bits, sRGB, raw | 4.8 s | 512.0 MiB | 100% |
| TIFF, 8 bits, RGB, deflated | 9.7 s | 152.4 MiB | 79% |
| Layered, 8 bits, four layers | 24.4 s | 524.1 MiB | 41% |
| Layered, 16 bits, four layers | 23.4 s | 1,824.0 MiB | 71% |

- **The composite and its encoding** take about 4.8 s of each, the raw TIFF's time. The rest is deflate and, for
  PNG, its five filters tried on each row. Half the picture is noise, which compresses little and slowly.

- **Deflate's own speed**, measured in a scratch program on 64 MiB inputs: 48 MB/s on random bytes at every level,
  and 150 to 178 MB/s on smooth data. On 16-bit noise, filtered, it is 13 MB/s at level 6. There its hash chains are
  long runs of short matches: a constant alpha channel filters to zeros. zlib's own parameters for each level, which
  this deflate uses, walk the same chains.
- **The first version held each file in memory.** It refused the 16-bit layered file above, whose raw size is 1.9 GB,
  at the stack's 1 GiB. Streaming holds a band.

**Checked apart from the crate**, outside the repository and in nothing tracked, from the machine's own tools:
- **Python's zlib** (1.3.1, the standard library) checked every PNG's chunk CRCs and inflated its image data to the
  size its header implies.
- **The png 0.18, tiff 0.11 and ag-psd 0.3 crates**, built offline from the cargo cache in a scratch project, decoded
  the files of a 600-square run. The 16-bit PNG's samples equal the 16-bit TIFF's, raw and deflated. The 8-bit PNG
  without alpha equals the 8-bit TIFF. ag-psd read both layered files with every layer's name (one not in ASCII),
  blend mode, opacity, fill, visibility, clipping and mask.
- **The 8-bit layered composite, laid over white**, was read back by ag-psd, which takes the white out again: 16 greys
  at every alpha. From alpha 128 up each came back within 1 of 255, and from 32 up within 4. Below that the 8 bits
  left under so much white hold little of the colour, and each was within half a step of what the file holds. Written
  straight, as the first version did, the council found such pixels read back in the wrong colours.
- None of the three is admitted (decision 0004): they were a reader to check against, and none comes into the
  repository or its locks.

## Decision

- **A crate of its own, `rocketfactory-formats`**, in layer 5, where the gate's table already places it. Its role is
  `engine`: it writes files and reads none.
  - The readers come in the change after this one, as code of role `parser` with its fuzz targets and kept corpus.
  - What they will be held to is in this crate already (`limits`, below).
- **Its deflate, CRC-32 and Adler-32 are its own**, so no outside crate is needed (decision 0004).
  - Input is matched a mebibyte at a time against the 32 KiB before it, along hash chains, with zlib's published
    parameters for each level (good, lazy, nice and chain lengths). Level 6 is the default.
  - Each block of up to 16,384 tokens is sent whichever way is fewest bits: stored, with the fixed codes, or with codes
    made for it. Those codes' lengths are limited to 15 bits (7 for the code lengths' own code) by package-merge, which
    is optimal within the limit.
  - A stream is never larger than `raw + 5 × (⌈raw / 16,384⌉ + ⌈raw / 2²⁰⌉ + 2) + 6` bytes, and a writer counts that
    before it starts.
- **Each writer streams to its destination** and returns the bytes it wrote.
  - PNG needs only `Write`. TIFF and the layered format need `Write + Seek` too, since lengths and the TIFF directory's
    place come before what they measure and are filled in once known. A file, or a `Cursor` over memory, is either.
  - What a writer holds at once is a band of the composite or of a layer, as tall as a tile, and what it makes of it,
    a mebibyte or so. It counts that against the stack's limits before allocating.
  - A format's own maximum is refused before anything is written: 2³¹ − 1 pixels a side for PNG, a classic TIFF's
    4 GiB, and the layered format's 30,000 a side and 4 GiB a section. Its large-document variant and BigTIFF are not
    written.
  - **Every refusal comes before the first byte**, and every one is a sentence. A writer asks raster for the plan of
    the first band it will composite (`plan`, which allocates no pixels). That makes every refusal a later band's plan
    would, since no band is larger and each needs the same buffers: a stack of 16-bit integers, a region too wide, a
    clipping set that needs a buffer more than the limit allows. Then it counts what it holds itself.
  - **A destination that fails stops the work** at the row it failed in: `WriteError::Io`, the rest of the composite
    not made, and the file incomplete. The tests count the tiles read back from a spilled stack to show it.
- **Colours leave the working space here, once** (colour M1's first rule).
  - They are moved to the file's primaries, put through its transfer function, held to 0 to 1 and rounded.
  - Alpha stays straight, and a colour is kept even where its alpha rounds to nothing. Without alpha, the composite is
    laid over white.
- **PNG** is the sRGB export: 8 or 16 bits, RGBA or RGB.
  - Its chunks are IHDR, then sRGB (perceptual) with the gAMA and cHRM the specification asks its writers to add,
    then IDAT chunks of a mebibyte, then IEND.
  - Each row takes the filter whose bytes, read as signed, sum smallest, the specification's suggestion.
- **TIFF** is 16 bits by default (8 on request), little-endian, chunky RGB or RGBA in strips of about a mebibyte.
  - Strips are uncompressed, or deflated (compression 8) after horizontal differencing (predictor 2).
  - Its alpha is unassociated.
  - Its samples are sRGB or the working space's own linear light, and the ICC profile that says which is embedded
    (tag 34675), made by the colour crate.
- **The layered format** writes pixel layers in 8 or 16 bits.
  - Each layer has its blend mode (W3C's sixteen by their keys, and add as linear dodge), opacity and visibility.
    Clipping, fill (`iOpa`) and its mask (with the colour outside it) are written too, and its name in ASCII with a
    `luni` block for the whole name.
  - A layer's rectangle is its stored tiles within the region, and it and its mask's are counted from the region's
    corner, which is the canvas's.
  - Eight-bit layer channels are PackBits-coded. Sixteen-bit ones are raw, their records in an `Lr16` block, where
    readers of 16-bit files look.
  - The composite is raw at both depths, so each band of one composite pass is put in place in its four channels.
  - **The 8-bit composite is laid over white** by its own alpha, in the file's encoded values: `c × a + 255 × (1 − a)`.
    The format's readers take that white out again, so a file without it shows partly transparent pixels in the wrong
    colours. So it equals the 8-bit PNG only where alpha is full. Layers' own channels stay straight.
  - **The 16-bit composite is straight, which is unconfirmed.** ag-psd takes white out of 8-bit files alone. What the
    format's own program writes or expects in 16 bits has not been checked against a file of its making, since none is
    on the machine.
  - A stack with no layers is refused. The negative layer count is what says the composite's fourth channel is its
    transparency, and a count of nothing cannot be negative: a reader would take the channel for a saved selection.
  - The sRGB profile is image resource 1039.
  - Groups and adjustment layers are refused in a sentence. A stack of 16-bit integers is refused, as its composite
    is (decision 0006).
- **The reading limits are plain values**: `PngLimits`, `TiffLimits` and `PsdLimits`. Each starts from the format's
  `Limits` on core's allowlist, with pure checks on the numbers a file declares.
  - For PNG: the header's sides, colour type and depth pairs, methods and the bytes it inflates to, exactly; the
    chunks and ancillary bytes.
  - For TIFF: directories and entries; each entry's values within the file; depths, photometric interpretation,
    compression, predictor and planar configuration; strips and the bytes of samples.
  - For the layered format: version, channels, sides, depth and mode; layers, each layer's edges and channels; a
    coded row's most bytes; nesting and resources.
  - Each refusal is a sentence, and says whether the format does not allow the value or nothing here reads it yet.
- **Tested without reading a file from outside.**
  - Bytes worked by hand: zlib's smallest streams, a one-pixel PNG (its checksums worked apart from the crate), and a
    PackBits row.
  - Each writer's files read back by readers written for the tests alone. They live in the test binary, never in the
    library, and are given only bytes a writer made in the same test.
  - Every file the writers make is within the limits its reader will hold.
  - **Each fault the council found was put back**, and a test refused it: a layer's rectangle in the stack's
    coordinates, no plan before the first byte, a failed row that goes on, an 8-bit composite left straight, a TIFF's
    size multiplied unchecked (both compressions), and a document of no layers.

## Alternatives that lost

- **An outside deflate** (flate2 or miniz_oxide, both in the cargo cache). Each needs the owner's admission, and the
  writer needs about 800 lines of its own.
- **Holding the file in memory**, the first version on this lane. It refused an 8k, five-layer, 16-bit layered file
  at 1 GiB, which a professional document commonly passes.
- **A PackBits-coded composite.** Its rows' lengths come first for all four channels, so it needs every channel's rows
  before any are written, or four composite passes. Raw lets one pass put each band in place.
- **Deflated 16-bit layer channels** (the format's zip with prediction). They are smaller, but this writer has no
  reader to check them against. Raw is checked.
- **Groups and adjustment layers flattened into pixels.** A file would then say something other than the document, so
  they are refused until a later card writes them.
- **A linear PNG.** PNG readers take sRGB, and the spec's export is an sRGB PNG; the working space's light goes in TIFF
  with its profile.
- **Zeroing colour where alpha rounds to nothing.** Straight alpha keeps the colour, and nothing is lost by writing it.

## Consequences

- The readers, the card's other half, come next, on the gate's own fuzzer. The limits they will use are written and
  tested.
- The layered file's composite is the stack's own, blended in linear light. A reader that blends the layers itself, in
  the file's encoded values, may make a slightly different one.
- Deflating noisy 16-bit images is slow on one thread. Level 1 is offered; threads, or a writer per strip at once,
  are the step after, measured against these figures.
- A layer's rectangle is whole tiles, not its tightest bounds, so a small layer carries some transparent margin.
