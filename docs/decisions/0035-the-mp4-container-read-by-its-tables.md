# 0035: An MP4 is read as its container only, by its tables, through a source of bytes, known by a signature with bytes that may be any

## Status

proposed

## Date

2026-12-16

## Context

Card rocketfactory-76 begins media M1: a movie in the ISO base media file format (MP4) read from outside. Its samples
are decoded by a later card (77, through a decoder trait). This card reads only the container: the tracks, and the
tables that say where each sample is and when it is shown.

A movie may be far larger than memory, and every file is hostile. Its first box is `ftyp`, whose size is any four
bytes, so no fixed signature knows it.

## Decision

- **The allowlist takes bytes that may be any.** A signature is bytes each fixed or any. An MP4 is `\0\0..ftyp`: an
  `ftyp` box of under 64 KiB, the two low bytes of its size any. Two signatures overlap where, at every position both
  have, their bytes are equal or one is any. Every pair is checked so, both ways round, and a planted overlap is caught.
- **Its family is told apart by the reader, never guessed.** A file whose major brand is QuickTime's (`qt  `) or a still
  image's (`mif1`, `msf1`, `heic`, `heix`, `avif`, `avis`) is refused by that brand. A compatible brand alone lets
  nothing in. So many cameras' `.mov` files are turned away for now; QuickTime's movies are a card of their own.
- **It is read through a `ByteSource`** (`len`, `read_at`), a slice of bytes being one. Its length is asked once. Each
  top-level box's header is read as 8 bytes, and 8 more only for a 64-bit size. `ftyp` and `moov` are read whole, and
  nothing of an `mdat`'s payload is read. That is at most 2 × 4,096 + 2 reads.
- **Boxes**: a size of 2 to 7, or a 64-bit size under 16, is refused. Each size is held to what remains of its parent.
  Only a last `mdat` may run to the end of the file. A box that may be given once and is given twice is refused by its
  name, and so is one a track needs that is missing (`mvhd`, `tkhd`, `mdia`, `mdhd`, `hdlr`, `minf`, `dinf`, `dref`,
  `stbl`, `stsd`, `stts`, `stsc`, `stsz`, `stco` or `co64`).
- **Tables are kept as runs** and a sample is found by its number, in time logarithmic in the runs. A table of sizes is
  kept with a running sum every 256 samples, so a sample's place in its chunk is at most 510 additions.
- **The tables are held to each other and to the file.** Every chunk of a byte or more lies wholly within one `mdat`'s
  payload. The samples of all tracks come to no more bytes than the payloads hold. A sample is a byte or more, so its
  count asks for no more than the file has; tracks that share bytes are refused as not read yet.
- **Times**: decode times rise; only a last sample, alone in its run, may have no duration. Every time is held within
  2^62 of 0 at both ends of every stretch where its runs are the same. Presentation times may be below 0.
- **An edit's media time is in presentation time** (ISO/IEC 14496-12 §8.6.6): −1, or from 0 to the track's latest
  presentation end. The edits' durations are summed and the sum held to 2^62.
- **What is returned**: the movie's timescale and brand; each track's id (above 0 and its own), kind, handler,
  timescale, duration (its decode times' sum), stated duration, matrix, flags, size, descriptions, edits, and each
  sample by number.
  A video or sound entry's boxes are kept as bytes, at most 1 MiB each; an entry of another kind is kept whole, since its
  own fields come before anything that might be boxes. A picture is held to the format's pixels.
- **What is read and not carried is named.** Each box within `moov` that is passed over is listed by its name and the
  box it is in, the movie's and each track's apart; entries past their box's count are among them. The fields of the
  boxes read that are not carried are named in the module's documentation: the headers' times, the movie's rate,
  volume and matrix, a track's layer, group and volume, the media's language, the handler's name, a video entry's
  resolution, frame count, compressor name and depth, and a data reference's location. A top-level box other than
  `ftyp`, `moov` and `mdat` is passed over by its header and not listed: a file cut before one is a whole file of its
  own, and every prefix must read as the whole does.
- **Not read yet, refused by name**: a fragmented movie (`moof`, `mvex`, `mfra`), a compressed `moov`, an encrypted or
  protected entry, `stz2`, QuickTime's later sound entries, an edit at a rate other than 1, and samples in another file.
- **Memory**: everything kept is charged before it is kept, through the readers' one helper (`Kept`), against 256 MiB,
  `moov` (at most 64 MiB) included while it is held.

## Alternatives that lost

- **A whole-file read**: a movie may be gigabytes, and its media is the decoder's to read, sample by sample.
- **A table of every sample**: a movie of a byte a sample may have billions; the runs answer every question as fast.
- **Holding an edit's media time to the decode times' sum**: it refuses good files, as a one-frame clip shown at 1024
  after a reorder delay (claude's point in the council).
- **Size 0 on any last box**: a `moov` that ran to the end would read a file cut between two tracks as one track fewer.
- **A list of prefixes that may read the same**: the one property, that every prefix is refused or read as the whole,
  holds them all without a list (opus's point).

## Consequences

- Card 77 decodes a sample from what this gives: its bytes' place and its description's boxes.
- A movie of many cameras is refused until QuickTime's movies have their card, and a fragmented one until its card.
- The gate fuzzes the reader natively and in WebAssembly from its first commit, with a mutator that knows its boxes.
