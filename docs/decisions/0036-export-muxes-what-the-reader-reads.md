# 0036: Export muxes what the reader reads: one table of boxes in a media crate, one decode-time rule, and a join that never encodes again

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
- Opus's description is an OpusHead, with a pre-skip of 312. At 44.1 kHz one second had
  exactly 48,000 samples before priming was removed, leaving the end 312 short.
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

**Sound. Amended by rocketfactory-122 after the review of rocketfactory-114.**

**One stream, one edit.** One worker renders and encodes the entire sound track once, even when several machines
make the pictures. Interleave it at the final mux. Never concatenate independently primed sound or restart the
clock at a picture boundary. A segment from another machine goes through the budgeted reader. Its sample times
come from the tables. The packet clock below takes only our own encoder's ordinary single-stream Opus packets.

Let the movie clock have `T` ticks per second and the pictures last `L = N × f` ticks (decision 0026). Let `R` be
the input sample rate. Decision 0026 sets `T` to the least common multiple of the reduced frame-rate
numerator and the sequence sample rate. The sound media timescale is 48,000. Let `S` be the encoder's actual
OpusHead pre-skip in 48 kHz samples per channel. Obtain it from the description, never from a timestamp, a fixed 312 or the value chosen for the output `dOps`. Refuse missing,
invalid or conflicting descriptions. Use checked wide integer arithmetic throughout.

- Sound begins at movie time zero. Its sole edit (`elst`, rate 1) has media time `S` and duration **exactly**
  `L` movie ticks. No empty edit. Packet zero starts at media time zero. Packet times advance by their own
  decoded lengths at 48,000 Hz (RFC 6716 §3), independent of channel count and browser timestamps.
- The edit alone removes priming. Our reader takes `S` from the edit's media time, never
  from `dOps`. It maps the start to media sample `S` once. Use untrimmed decode
  where possible. Measure the decoder's discard for that version and again after every reset. If a decoder
  already discards `D` leading samples, discard only `S − D` more. Refuse an unknown
  or excessive discard. Never feed a decoder instructions to trim the same samples twice. On seek, decode
  from the required earlier point and discard up to the mapped target. Do not apply startup priming anew.
- Feed `ceil(L × R / T)` source samples per channel, then append 120 ms of zero PCM once
  (`ceil(3 × R / 25)` samples) before flushing. That adds 5,292 samples at 44,100 Hz or 5,760 at 48,000 Hz.
  The other ceiling is the required audible coverage
  `ceil(L × 48000 / T)`. Both ceilings apply to the whole track. Never round each frame, segment or packet.
- Keep the shortest prefix of whole packets whose cumulative duration `P` reaches `S + ceil(L × 48000 / T)`.
  Keep the crossing packet's bytes intact. Count its full decoded length in `P` regardless
  of the final sample-table duration. Our reader cuts at the edit's exact end. Measure other players.
  Verify the written prefix every time, even after
  padding. Require `P ≥ S` and `(P − S) × T ≥ L × 48000`. Check the table span too. A short result fails.
  Never invent a packet, stretch a duration, pad the front or shorten the movie.
- Time each packet once. Resolve the encoder flush, drain and validate every packet, kept or surplus, and
  verify coverage before muxer `finish`. Publish under the final name only after all checks, writes and final
  flushes succeed. Any refusal or error ends the export. This includes a rejected description, broken framing,
  overflow, a failed push, short input, a failed prefix check or late flush failure. A framing refusal leaves
  `PacketClock` unchanged. A push may fail after it advanced. In either case stop without retiming or skipping.
  Framing alone cannot establish payload integrity, completeness or independent decodability.
- On failure abandon every active muxer, release all charges and delete **every** temporary file of this
  export, including pictures, sound and the join, regardless of its header. Report any failed deletion by
  filename. Leave already published picture segments intact. Inject failures during `write_whole` after the
  real size is written and during the last flush after patching `mdat`. In both cases require no new final
  file and no temporary left. Separately force deletion failure and require the named cleanup error.

**Choosing the Opus mapping.** The analysts read *Encapsulation of Opus in ISO Base Media File Format*
0.6.8, marked incomplete. Sections 4.3.2 and 4.4 assign trimming to the edit. The informative `dOps.PreSkip`
“shall be at least 80 milliseconds' worth of PCM samples” (§4.3.2), but the example carries 312.
Build the description field by field. Keep the edit at `S` and probe 0, `S` and 3,840 in the description.
At `S = 312` the first two miss the minimum and the third meets it. All are compatibility probes.
Neither conformance alone nor playback alone selects a value. None ships without review.

Section 4.3.4 shortens the final sample-table duration to exclude padding. The example in §4.7 keeps
durations whole and trims by the edit (§4.4). This decision takes the latter as its design. The shipping
mapping stays open until review resolves §4.3.4 against §4.4 and the example. Test both table forms with
each description. For one second at `S = 312`, packet 51 decodes to 960 samples in both forms. Its table
duration is 960 or, in the alternative probe only, 312. The latter reaches coverage exactly. Neither changes
the clock or packet bytes. Return any incompatibility for review. Never silently fall back to a double trim.

**Evidence required of the first export step.** These are acceptance cases for that step. The packet clock
in `efc5191` stands unchanged.

| Case | Expected result |
|---|---|
| One frame at 30000/1001, `T = 4,410,000`, `R = 44100`, `S = 312` | Edit 147,147 ticks, 1,472 source samples before padding, 1,602 audible samples of coverage, 1,914 including priming. Two 960-sample packets suffice. |
| Five such frames, also split 2 + 3 and 1 + 1 + 3 for pictures | Edit 735,735 ticks, 7,358 source samples, 8,008 audible, 8,320 including priming. One encoder, clock and tail. Identical audio bytes and times across all picture plans. |
| One second, `S = 312`, 960 samples per packet | 50 packets give 47,688 after trim. Refuse even if padding was requested. Of 57 padded packets keep 51, giving 48,960 media samples and 648 beyond the edit. Show exactly one second. |
| Same second with `S = 960`, then 961 | Keep 51 packets at equality, then require 52. Refuse 51 for 961. A zero skip needs only 50. |
| Code 3 packets in hex | `fb 00` has no frames and fails. `fb 06` has six zero-byte frames and counts 5,760 samples. This is a framing test only. |
| Valid packet, malformed packet, valid packet | Fail at the second. No third push and no file. Also inject a mux refusal after timing, overflow, a malformed surplus packet and a late flush failure. Each fails the entire export. |
| Reader with `S = 312`, decoder discards 0 or 312 | Discard 312 or 0 more respectively. Both yield the same first sample. Refuse 313. |

For five frames assert both ceilings **before** selecting packets. Rounding 2 + 3 separately gives 8,009
instead of 8,008 audible samples, yet either takes nine packets at `S = 312`. Rounding 1 + 1 + 3 separately
also feeds 7,359 source samples instead of 7,358. Repeat at `S = 632`. Require exactly 8,640 samples and
nine packets. The mistaken 8,641 would retain a tenth.

The four probe files supplied the same 57 packets. Analyst-2's independent libopus decode located the burst
at 24,347 before trimming. In the pinned browser's `decodeAudioData`, (edit, description) values (0, 0),
(312, 0), (0, 312), (312, 312) gave 24,347, 24,035, 24,035 and 23,723. The extra shift is 312 samples
(6.5 ms), distinct from the last position's error of −277 against the nominal 24,000. The probe supplied both
fields. The mux test uses `snd1` without `dOps`. Whole-file decoding does not establish played timing.

The single trim leaves an unexplained +35 samples against the source. Repeat the burst at 48,000 and
44,100 Hz input. Check the estimator against known source positions and separate its bias from actual delay.
Never add the discrepancy to `S`. If only 44,100 is late, return for review of resampling before encoding
versus accepting that delay. Record whole-file decode lengths separately. The (312, 0) result of 48,648
is consistent with a packet-boundary cut. It proves nothing about the element's end.

**Playback checks for every mapping candidate.**

- Exercise our reader with a decoder, actual `<video>` output in the pinned browser and an independent
  non-browser player. Capture from startup through the end. Seek forward and back across packet boundaries
  and play through the end again. At 0.5 s with `S = 312` the target is media sample 24,312. Compare the
  resumed interval with uninterrupted playback. Log player and decoder versions, fields, lengths and offsets.
- Before measuring, specify the marker tolerance in 48 kHz samples and calibrate fixed capture latency
  independently. Log uncertainty. The method must reject deliberately shifted controls at both −312 and
  +312 samples. Compare markers with their source positions, the picture clock and the independent raw
  decode trimmed once. A reported duration alone cannot qualify playback.
- At `S = 312` place the first marker wholly within the first 312 shown samples, a second at the middle
  and the last wholly within the final 312. In a diagnostic copy use a distinct tone past the edit in
  place of silent padding to expose any played remainder. Record the cut for each player. Require exactly
  [0, 48000) for one second. A second trim can lose the first marker and move the last early without
  shortening the output because 648 samples remain.
- Also play 31 frames at 30 fps. Require 49,600 audible samples, 49,912 with priming, 52 packets of 960
  and only 8 spare. A second trim leaves 304 short. A missing or displaced marker outside tolerance,
  drift, a played remainder, a short end or inadequate precision blocks release and returns to review.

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

**Mapping holds.** Read the relevant mapping before implementing each row. The Opus row also needs the playback
evidence above and review of the incomplete text before shipping.
- AV1's `av1C`, its sample rules, and the delimiters taken out;
- Opus in MP4. Verify `dOps` fields and byte order (including 44,100 input), the 48,000 track and sample-entry
  rate, `iso2` among compatible brands (§4.1), the `roll` group (§4.3.6.2) and no `stss` on an Opus-only track
  (§4.3.6.1). Check 80 ms of seek pre-roll (3,840 samples, bounded by stream start) against the text. Verify
  actual packet durations for recovery, including mixed sizes. A sync flag alone cannot establish recovery.
  Read the emitted boxes back and test missing or inconsistent signalling before accepting the mapping;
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
