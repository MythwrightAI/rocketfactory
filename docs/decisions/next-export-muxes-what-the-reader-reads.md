# next: Export muxes what the reader reads: one table of boxes in a media crate, one decode-time rule, and a join that never encodes again

## Status

proposed

## Date

2026-12-16

## Context

Card rocketfactory-94 brings export M1 (docs/spec.md, Pieces and sizes): WebCodecs encode and an MP4 muxer, MF encode,
and a segmented render over linked devices. The muxer writes the files that card rocketfactory-76's reader, a parser
fuzzed by the gate (decision 0022), reads back, so the two must never hold two opinions of the format.

The council turned the design down twice and approved its third version, 3 of 3, on condition that the corrections
agreed in the room are written into the card and into this entry. Each is below, by whose point it was.

Two probes of WebCodecs, in the headless shell the gate pins (149.0.7827.55), settled what the browser gives:
- H.264, VP9 and AV1 encode, decode and play from MP4; HEVC does not.
- Opus encodes, and AAC does not, though it plays.
- Only H.264 comes with a description (`avcC`), and its units with 4-byte lengths.
- Every AV1 unit begins with a temporal delimiter. No encoder reordered frames.
- Opus's description is an OpusHead, with a pre-skip of 312. At 44.1 kHz one second came out 312 samples short.
- A dedicated worker can write, read back and rename a file in the origin's private file system.

## Decision

**A media crate, at layer 5, holds what the reader and the muxer share.**
- One table of boxes (`mp4::BOXES`): where each box stands, whether once, whether needed, the versions read, and
  whether it is read, passed over or refused by name. The reader takes from it, and the muxer is held to it.
- One box header (`mp4::Header`), read and written by the same code, and one set of limits (`mp4::MovieLimits`, the
  reader's).
- The values a track is told in, and `ByteSource` and `SourceError`, moved down from the reader, which offers them
  again under the same names.
- **`Budget`**, which gives charges back. `charge` is exact, and `block` adds the allocator's rounding (`BLOCK`).
  `release` gives back exactly what was charged. [claude, codex]
- **`BLOCK` is core's**, and the timeline offers it still, so a muxer charges by it without knowing the timeline. Card
  rocketfactory-92 moved it there first, for the font. [opus, claude]
- **A reader entry that charges the caller's budget** (`read_charged`). It keeps the smaller of `limits.kept` and what
  the budget has left. What it holds is the budget's difference across the read, `moov`'s temporary charge included.
  A failed read puts the budget back as it was. [claude, codex]

**The muxer.**
- One track a file while streaming. The budget is passed to every call, and `finish` and `abandon` give back all it
  charged. [claude]
- While its samples stream, `mdat`'s header is a 64-bit size of 0, which the reader refuses at that header. `finish`
  writes `moov`, flushes, patches the size and flushes. [opus]
- `finish` calls the destination's `flush`. The command line passes a wrapper whose `flush` is `sync_all`, and the
  worker's file handle does the same. [claude]
- Descriptions come with the encoder's first output. A differing second one for the same index is refused. Indices
  run from 1 with no gap. [claude]
- An empty unit is refused, an AV1 unit left empty once its delimiter is out among them, and so is `frames = 0`. [claude]
- `write_whole` writes `moov` first, interleaving tracks by time and reading each sample's bytes once.
- **Output chunks come from one function of the output's sample table alone**, which `write_whole` and the join share.
  A chunk is at most one second of one track. It also ends where the description changes, and holds at least one
  sample. [opus, claude]

**Decode times, one rule.** Pictures are at a constant rate in M1.
- The first unit pushed must be the first shown, so the origin is known at once. [claude, opus, codex]
- Decode time `i` is `i × f`. Shown times, less the origin, must be a permutation of the frame grid.
- `d` is the least delay that shows no frame before it is decoded, and every offset is held to `i32::MAX`. [codex]
- A unit whose duration is not `f` is refused. Every decode delta must be `f`, and that is checked before the track's
  duration, which then catches only a wrong sample count. [codex, claude]
- The pictures' timescale is the sequence's clock. [claude]

**Sound.**
- Its times are each Opus packet's own TOC length (RFC 6716, 3.1), not the browser's timestamps. Its timescale is
  48,000. [opus, claude]
- It has exactly one edit and no empty one, lasting exactly `N` frames in ticks of the clock (decision 0026).
- Only sample counts are rounded up: the samples handed to the encoder, after 120 ms of padding, and the 48 kHz total
  that must cover the pre-skip and the shown length. [claude, opus, codex]

**The join** takes segments through two calls, `read(k, left, budget)` and `source(k)`.
- `read` gives a `Segment`: `sample(track, n)`, `duration(track)`, `movie_timescale()`, `held()`, and a walk over its
  samples in order, so pass 1 does no searching. [claude, codex, opus]
- At most one segment's tables are live at once, under one budget.
- A segment for frames `a..b` must have:
  - every decode delta `f`, and its duration `(b − a) × f`;
  - its edits exactly those its place and length give;
  - its shown times a permutation of `a..b`;
  - one description, index 1;
  - its movie timescale the clock;
  - its first decoded sample its first shown.
  [claude, codex]
- A description that differs is refused with the fields that differ named, and the runner is told to use a device like
  the first segment's. [claude]
- A rerun of a finished segment, with the same arguments, is refused with its own exit status and sentence, told apart
  from a failure. [claude]
- It vouches for the container, never the payload, and never decodes or encodes again.

**Nothing is overwritten.** [codex, opus, claude]
- The command line publishes with `hard_link`, which fails if the name is taken, then removes its own temporary file.
  Where the file system has no hard links, the export is refused in a sentence, never falling back to `rename`.
- The worker holds a Web Lock on the name from its check until its final rename.

**The seam to a job runner is three commands**: `export plan`, `segment` and `join`. A segment's own edits say where it
stands, so there is no plan file. The stand-in encoder is offered only when asked for by name, never as a default, and
the join's report says so. rocketfactory knows nothing of Mythwright, which drives the commands as any runner would.

**What waits for a text not read here.** These are neither tested nor shipped until a copy of each mapping is read:
- AV1's `av1C`, its sample rules, and the delimiters taken out;
- Opus's `dOps` (a field-by-field conversion of OpusHead), its timescale rule and its `roll` group;
- VP9's `vpcC`.

## Alternatives that lost

- **The muxer in the formats crate.** The reader stands above it and must take the table from below. Formats and media
  are one layer, and neither may use the other.
- **Two copies of the format's knowledge**, one a side. A mistake made once on each side would not be seen.
- **Decode times as the browser gives them.** WebCodecs gives none, and its microseconds do not hold a 30000/1001
  frame exactly.
- **A plan file beside the segments.** It is a new format to fuzz, and a side channel. A segment's edits already say
  where it stands.
- **Sound cut into segments.** Each piece begins with its encoder's priming, and the seams would click.
- **The join copying the segments' own chunks.** Its chunks would then follow how each segment was written, and a
  joined movie could never equal a one-piece one byte for byte.
- **`rename` to publish.** It replaces a file of the same name, and a second check before it leaves a race.
- **A native encoder on Linux in this card**, through the operator's FFmpeg or VA-API. Decision 0017's helper allows
  no `execve`, and FFmpeg is card rocketfactory-30's.

## Consequences

- Until MF runs in the Windows helper, the command line makes only stand-in files, on every system. A segmented render
  of a real movie waits for that.
- A browser exports a real movie, one-piece, into the origin's file system. It uses twice the file's size on disk
  while it joins pictures and sound.
- The reader's own lists of boxes go. A row added to the table is read, refused or written on both sides at once.
- A segment from another machine is a file from outside: it is read only by the fuzzed reader, under one budget for
  the whole join.
