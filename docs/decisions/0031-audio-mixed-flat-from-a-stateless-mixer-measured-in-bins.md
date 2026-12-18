# 0031: Audio is two crates, a mixer that keeps no state between calls and mixes nested sequences flat under a budget, and loudness counted in bins

## Status

proposed

## Date

2026-12-16

## Context

Card rocketfactory-93 is audio M1 (docs/spec.md, *Pieces and sizes*). It asks for a mixer with gain, pan, mute, solo,
meters and R128 loudness, plus resampling and output to an AudioWorklet.
- The layers put `audio` at 3, below `timeline` at 4. Decision 0026 says the audio crate reads the same lookup as
  pictures do, so a mixer of a timeline must stand above it.
- Argo's `argo-audio` (3,665 lines) asks for sound by a time range and a rate, with trims, ratios and nesting. The
  timeline already holds trims, speeds and nesting exactly, so about 1,000 lines come as contracts.
- The council turned down two versions of the design and approved the third with conditions (card rocketfactory-93,
  2026-12-16). This entry is that design.

## Decision

**Two crates.**
- `rocketfactory-audio` stays at layer 3 and knows no timeline. It holds blocks, the `Sound` trait for sources, the
  resampler, the gain and pan laws, meters and loudness. Media, at layer 5, can then hand it decoded samples.
- `rocketfactory-mix` is new, at layer 5, beside media, formats and session. It mixes a timeline's sequence.
- Session at 5 cannot use `mix`, so in M1 the audio player stands beside the session, in a worker of its own.

**The same bits on every target.**
- The crate's own `math` makes `sin(πx)`, `cos(πx)`, `2^x`, `10^x`, `log2`, `log10` and Bessel's `I0` from `+ − × ÷`
  and exact steps on bits. Each is held to the standard library's within two units in the last place.
- The standard library's versions may differ in the last bit between native code and WebAssembly; these do not.
- No fused multiply-add and no reordered sums are used. Tests hold output hashes to one constant on both targets.

**Loudness after ITU-R BS.1770-4 and EBU R 128.**
- K-weighting is two biquads in `f64`. At 48,000 they are the recommendation's table as written. At other rates they
  are derived from the same analog shelf and high-pass, prewarped, and held to the table's response.
- Samples are summed over sub-blocks of 10 ms. Sub-block `k` is `[⌊k·r/100⌋, ⌊(k+1)·r/100⌋)`, whole at any rate.
- At each sub-block's end, the last 40 sub-blocks give the momentary loudness and the last 300 the short-term. Each
  window is summed afresh in one order, so nothing drifts.
- Every tenth sub-block ends a gating block of 400 ms and a short-term value. These are counted in bins of 0.01 LU
  from −70 to +10 LUFS, with one open bin above, each keeping its count and the sum of its powers.
  - So memory stays the same over any length. The absolute gate falls on the bins' floor, so it is exact.
  - The bins are public. A value is given as its power alone, its loudness worked out from it, and a power past that
    of +820 LUFS is refused, so no sum can leave `f64`'s range: `u64::MAX` values at the cap sum to about 2 × 10¹⁰¹.
    A meter takes any finite sample (amended for commit 4, A): eight channels at `f32::MAX` read at most +791.2 LUFS,
    and samples held to 256, a source's limit, +68.7 (the council, on 732b780, at a cap of +100).
  - The relative gate falls inside one bin. The integrated loudness is given twice: `lufs` counts every block of that
    bin, and `without` counts none.
  - BS.1770-4 counts the blocks strictly above each gate, as the council's seats and this lane recall it. Its text
    was not to hand, and the council's condition is to check it there. Either way its figure lies between the two,
    and the tests hold that against a measure that keeps every block.
  - The two may be far apart. They are the mean with that bin's blocks and without them, and those blocks lie about
    10 LU under the mean, so the gap grows with how many there are. Only where the gate stands is a bin wide.
  - Past a mean of +20 LUFS the gate falls in the open bin above +10, and `without` is `None`: nothing is known to
    stand above it.
  - The loudness range of EBU Tech 3342 is read from the short-term bins, and is given as a bracket too. A percentile
    never rises as more of the lowest values are taken in, so each is bounded at none and at all of the gate bin's
    values. The range lies from `max(0, p95(all) − p10(none))` to `p95(none) − p10(all)`, each bound good to 0.02 LU,
    since each percentile is read as its bin's mean.
  - It is flagged `open` where a percentile is read in the open bin, and is `None` where the gate itself is there: a
    mean past +30 LUFS, which a meter reaches with a square wave at the samples' limit.
    Counting the gate's bin, or leaving it out, gives no bracket: on one case those give 19.1 and 10.0 LU where the
    range is 0 (the council, on 445b9e4).
- Weights are 1.0, 1.41 for the surrounds, and none for the low-frequency channel.
- The true peak looks between every two samples from the first, the silence before the programme among them, and
  is finished as if silence followed once the programme has ended.
- The true peak oversamples four times below 96,000 and twice below 192,000. It uses our own Kaiser-windowed sinc
  of 32 taps a phase, each phase summing to one.
- A block holding a sample that is not a finite number is refused whole before any state takes it in; any finite
  sample is measured, since a mix passes the 256 a source is held to (amended for commit 4, A). Filter states below
  1e−30 are set to zero after every 4,096th sample of the whole, so silence runs into no
  subnormal number, and any cut into blocks gives the same bits.

**Sources.** A source is read a channel and a window at a time, silent where it has no sample, and keeps no place of
its own. Samples handed in are charged before they are kept, with the allocator's rounding, to a holder that may keep
1 GiB. Tones, noise and silence are made from the position alone.
- A source gives its bytes back to its own holder, once, as it is dropped. Neither a source nor a holder can be
  cloned, so no bytes are kept uncharged and no budget is doubled (the council, on eef314c).
- A tone's phase is held to −1 to 1 turns, and its turns are worked out from the position's whole seconds and what is
  left, so it keeps its fraction to 2⁵³.

**Resampling** is band-limited interpolation from one Kaiser-windowed sinc table for every ratio, stretched by the
read ratio r when r > 1.
- `Final` has 78 zero crossings a side, and `Interactive` 38. `Draft` is Argo's linear rule, and above r = 1 a
  triangle r samples wide either side.
- The first guesses for β and the cut-off missed the stopband: 115.5 dB at `Final` and 85.5 dB at `Interactive`.
  So `Final` takes β for 124 dB and a cut-off of 0.945, and `Interactive` β for 94 dB and 0.92. The taps are as
  approved.
- At r > 1, each output is divided by its own tap sum, charged one unit per tap per frame (council condition).
- The steep line, `x[k] = (k − c)/16`, is held to 1/64 of a sample, at named ratios, 1.075 among them.
- Each output sample is a function of its position and ratio alone, so any split of a range gives the same bits.
- A window of the source is read only where it is no wider than the taps of the outputs it serves. So the samples
  read never pass the work counted, however positions jump.
- A source sample that is not finite, or past 256, is heard as silence. What is counted is the output samples whose
  taps read one, not the source samples: windows overlap, and only the first count is the same however a range is
  split.
- Output samples standing before a bounded source, or past its end, are counted (`before`, `short`).

**Measured** (commit 2, release build, the figures probe on the card):

| | `Final` | `Interactive` | `Draft` |
|---|---|---|---|
| Passband, worst | 0.0018 dB to 0.9 | 0.0074 dB to 0.85 | 1.83 dB to 0.5 |
| Stopband from the lower Nyquist, worst | −124.4 dB | −93.7 dB | −3.7 dB |
| Residual of 1 kHz, 44,100 to 48,000 and back | −144.0, −145.0 dB | −125.2, −122.0 dB | −62.4, −46.7 dB |
| The steep line, worst, at the named ratios | 5.0 × 10⁻⁵ of a sample | 7.3 × 10⁻⁵ | 0.061 at r = 1.25 |
| The tap sum's leak above r = 1, before division | 1.7 × 10⁻⁷ | 5.0 × 10⁻⁶ | 0.12 |
| The taps' magnitudes summed, at most | 2.66 | 2.34 | 1 |

**The gain and pan laws** are functions: gain `10^(dB/20)` from −144 to +24 dB, the constant-power pan, the stereo
balance, and the fold to mono. The desk's ramp runs `⌊rate/100⌋` samples, its ends exact and held to 16 either way.

**The mixer keeps no state between calls.**
- Each output sample is a function of the timeline revision, a desk snapshot, the sources and its sample index. So
  any split of a range gives the same bits.
- **Nested sequences are mixed flat.** Every leaf clip is one voice, resampled once at its end-to-end ratio. The
  gains, pans and crossfades above it are multipliers.
  - A nested sequence's own rate does not limit its bandwidth.
  - Its position is carried down as a whole sample and a fraction, turned into ticks exactly, then stepped from the
    whole tick `t` by `v·g + a·g²/2`, the timeline giving the exact motion at `t`.
  - `heard` picks the clip; positions outside it are asked of that same clip.
- **Ratios.** The end-to-end read ratio is held to 16, and the product of the ratios below any level to 2³². Both are
  judged on an absolute grid of 32 samples, the voice silent in that interval and named (condition).
- **Values.** Gains add in dB down a path, held to −144..+24 dB and said. A key out of range makes the clip unheard;
  keys are checked once as a timeline revision is handed over.
  - Every factor is bounded, so the bus cannot leave `f32`'s range. It is still checked finite before meters and
    output.
- **A budget** of 2^27 units a call is charged before mixing. It counts taps, tracks visited, positions asked,
  effects and settings read, meters' taps and report entries.
  - Entries known only from samples are reserved at their most, and `work + unspent = charge` (condition).
  - Past the budget a call is refused, saying how many frames fit; where none fits, by a refusal of its own.
  - The budget bounds a call and promises no real time.
- **Nothing dropped without a word.** Every call reports what was not heard and why, unknown effects and settings,
  held values, short and out-of-range sources, blocks above the bins, and its work. An unknown transition is a plain
  cut, and is named.
- **The desk** (gain, pan, mute, solo) is the player's. A change ramps over 10 ms from the first block mixed after it
  in the playing generation. Renders and measurements name the snapshot and the timeline revision they used.

**Output.**
- In a browser, the audio worker sends blocks to an AudioWorklet over a `MessagePort`. The worklet only copies, and
  says which sequence sample is playing. Its queue holds 100 to 200 ms, and the device and sequence rates may be at
  most 16 times apart.
- Natively, the host mixes a range and measures loudness in bounded steps. No native device output is built: it would
  need `unsafe` or an outside crate, and so the owner's word.

**Amended for commit 4** (2026-12-16): six choices this entry left open, and a split, settled by the council 3 of 3 on
a design note before any code. Each is held by a test, and its condition by a planted fault.
- **Commit 4 is two.** 4a is the `mix` crate: the revision's check, flattening, the voices and their laws, the report,
  the budget, and the two questions below in the timeline. 4b is the desk, strips and meters, and the handles.
- **A, the meters** (4b). A meter takes any finite `f32`: the mix may pass 256 (a filter's overshoot of a source at
  256 reaches 681 at `Final` and 600 at `Interactive`; 300 voices at full scale sum to 300). `Bins`' cap rises to
  about +820 LUFS, which `f64` holds, and the loudest reading is tested at `f32::MAX`. `limits::SAMPLE` stays 256 for
  sources.
- **B, `heard_until` paid a step at a time.** It takes a meter and pays each step before taking it: a track stepped
  over, in both of its walks, heard or not (16 units); a place asked, the heard walk's and a nested clip's entry among
  them (64); a search of a ramp's speeds for a range, at its worst of ten probes whatever it finds, an empty range
  among them (160); each speed read in the range (16). It stops at the step that would pass its budget. A ramp's turns
  are walked from the segment that holds the range's start. The outermost sequence's walk back is not taken.
- **C, the ratio's bound over an interval.** Each level hands down the lowest and highest place the interval reaches,
  its turns included (a turn's furthest place from the motion at its tick, `v²/(2|a|)` on), as places are handed down:
  a whole sample and a fraction. Only a copy, rounded out to whole ticks, is searched for the level's fastest speed and
  its turns. The product of each level's fastest is a bound, never less than the read ratio; the products below each
  level are bounds too. A bound within 2⁻⁴⁰ of a limit is within it, so a ratio of exactly 16 is heard. The whole
  absolute interval is judged on the same path of clips, even before a call's first frame or a voice's start.
- **D, strips first.** Each strip, a track of the outermost sequence, is summed alone, its voices in order, then added
  to the mix in the order of the tracks, over each steady stretch, in one strip-sized buffer. A meter is lent by the
  caller, after the fader, and checked before any sample is pushed (4b).
- **E, factors between grid points.** At each end of a 32-sample interval the voice's whole left and right factors,
  gains and pans together, are worked out, and interpolated a sample at a time. A crossfade's law is taken at every
  sample, from where the sample's middle stands in it, the fraction carried down counted: `(2·into + unit) / (2·length)`.
- **F, two passes, both charged by the first.** The first pass asks every question and opens every piece, paying for
  them twice, once for the second pass, and for every frame's work. No charge depends on where a call ends: an interval
  cut by its edge is charged whole as it is opened, a voice's reservations as it first appears, and `heard_until` is
  never told the call's end. So what the first pass has charged after `k` frames is what a call of `k` frames is
  charged, and a refusal's frames that fit are the most whose charge fits. The rest of a call refused is assessed on
  its own.
- **Every step paid, the second round** (the council on 4f57e31). Each time a piece opens a voice, silent or not, it
  pays 64 units a level before anything of it is looked up. The settings a known effect does not have are found once,
  as the revision is handed over; a call reads a known effect's one setting by its name, and says the unknown ones once,
  each entry paid. A place's magnitude is taken unsigned, so `i64::MIN` is past every limit.
- **The desk, the meters and the handles, as built** (commit 4b):
  - **A meter takes any finite `f32`** (A). `Loudness::push` refuses a block for a sample that is not a finite
    number and for nothing else; `limits::SAMPLE` stays 256 for sources, and `Block::check_samples` still holds it.
    `Bins`' cap is +820 LUFS. A square wave between the largest finite samples, turning every sample, on eight
    channels at 48,000, reads +783.4 LUFS, under the bound of +791.0 there.
  - **The desk is a value** (`Desk`): a strip by its track (gain, pan, mute, solo), at most 1,000, and the master's
    gain. Each value is checked as it is set, and one past its range refused. A track with no strip is the default
    strip, and is silenced while another strip is soloed. A muted strip is not heard, soloed or not. Its content
    hash names it: the master's gain and every strip that is not the default one.
  - **A generation** (`Playing`) is the desk from a seek to the next. A change starts at the first frame mixed after
    it and runs `⌊rate/100⌋` samples from the value there, one in the middle of a ramp among them. What runs is a
    strip's whole left and right factors, its gain and its balance together, and nothing where it is not heard, as E
    interpolates a voice's. A seek begins a generation with the desk as it is and no ramp. A render or a measurement
    begins one of its own and changes nothing in it.
  - **A call is lent the desk and meters** (`Lent`, `Mixer::mix_with`), and reads the desk at the frames of its
    generation from those already mixed on; the player says what it mixed. So a sample is still a function of what
    the call is given and its index. `Mixer::mix` is the call lent nothing: the bits and the charge of commit 4a.
  - **The order.** A strip is summed alone, goes through its fader, is read by its meter, and is added to the mix. The
    mix goes through the master's gain, is checked finite, and is read by its meter. A strip's meter is of left and
    right; the mix's of left and right, or mono where the call asks one channel. A metered strip nothing is heard on
    is read as silence, every frame.
  - **Checked before any sample is pushed**: the desk's rate, at most 64 strips metered, a track metered once, each
    meter's rate and channels in their order. Whether each metered track is the sequence's is found by the first
    pass, which pays 16 units a track of the sequence before it looks. A call refused, for a meter or its budget, has
    pushed nothing. A fault of the mixer's own (a value not finite) may come after some frames were pushed.
  - **What it charges**, each paid before it is taken and counted as it is done:

    | Work | Units |
    |---|---|
    | A strip heard, each time a piece opens it, in both passes, before its fader and its meter are looked up | 64 |
    | A frame of a strip through its fader, and of the mix through the master's | 2 |
    | A frame of a meter, a channel: the K-weighting's two biquads | 10 |
    | A frame of a meter, a channel: the true peak, 32 taps a phase, three phases below 96,000 and one below 192,000 | 96, 32 or none |
    | A track of the sequence stepped over to find the metered strips' own, once a call | 16 |

    The first two rows are paid only where a desk or a strip's meter is lent. A meter of two channels with the true
    peak at 48,000 is 212 units a frame. So 64 strips metered so, and the mix, are 13,780 units a frame, and the
    budget holds 9,740 such frames before any voice is counted (worked out, not run).
  - **The report names the desk**: its content hash, its generation, the frame of it the call began at, and whether no
    fader moved in the call.
  - **The handles** are registered in core's registry and listed by `rocketfactory handles`: `audio.clip.gain`,
    `audio.clip.pan`, `audio.transition.crossfade`, `audio.desk.gain`, `.pan`, `.mute`, `.solo`, and
    `audio.master.gain`, each on the CPU and by the sample. `Desk::command` runs the desk's, written as a session's
    commands are, and `Playing::command` on a desk that is playing.
  - **Where it departs from the approved text**, and why:
    - A strip taken off the desk is the default strip at once, with no ramp. Keeping every fader that ever moved
      would let a desk grow without bound; a strip is taken off for a track that is gone.
    - A solo on a strip of no track of the sequence still silences the rest. The desk is the player's, to keep to its
      tracks; the mixer does not look each strip up in the sequence, which no step would pay for.
    - The check of the mix for values not finite moved from the call's end into each chunk, before the mix's meter.
    - The mix's meter is lent as a strip's is, so its taps are charged. The third design metered what is sent to the
      worklet, after the player's conversion to the device's rate; that meter is commit 5's.
    - `audio.loudness.measure` is commit 5's, with the host's requests. No handle names a golden case under `cases/`:
      nothing in the repository reads one yet, and the session's handles name none.
- **The oracle's tolerance**, summed over the path: each level's rounding, `2⁻⁵⁰ · (|p_k| + 2)`, `p_k` the place it
  gives, times the product of the read ratios below it. The steep line is held within 1/64 of a sample beside it.

**Conditions recorded with the approval**, each on the commit that carries it, with its test:
- commit 1: whether BS.1770-4 counts blocks at the gate;
- commit 2: dividing by the tap sum at r > 1, charged; the line's tolerance kept; the ratios named;
- commit 3: the freeze side worked out once in `Ramp::new`, a long freeze tested both ways with its visits counted;
- commit 4: the 2³² product judged on the 32-sample grid; the oracle's tolerance as a sum over the path;
  `work + unspent = charge`; tracks in gaps built through nesting;
- commit 4a: `heard_until`'s place in `shown.rs` and the tracks it steps over paid; a search paid at its worst, an
  empty range too; codex's turning case (+2 to −2 over 32 samples), with the ends alone planted; the fifteen-level
  case, a range far under a tick handed down unrounded; codex's sum of 1, −1 and 2⁻²⁵, strips first; the charge after
  `k` frames that of a call of `k`, at every `k` of a call, and a refused call's prefix retried; each opening of a voice
  paid a level at a time, a silent one beside a track that changes every sample among them; unknown settings costing a
  call their entries alone; `i64::MIN` refused at a call's first frame and at a leaf's place;
- commit 4b: the meters at `f32::MAX`; a meter's figures the same whichever strips are metered; `work + unspent =
  charge` again with meters on;
- commit 6: the scale figures counting 64 units a position, and the tap sum in the cost table.

**Built so far**: the `rocketfactory-audio` crate's blocks, `math`, loudness and meters (commit 1); its sources, the
resampler, the gain and pan laws and the desk's ramp (commit 2); and in `rocketfactory-timeline`, a clip's exact
place for sound, its motion at a tick, what is heard until when through every nested sequence, and the freeze side
worked out once (commit 3); `rocketfactory-mix`, with the timeline's questions paid a step at a time (commit 4a);
and its desk, the meters a call is lent, and its handles, with meters taking any finite sample (commit 4b).

**Tested** natively and in WebAssembly, every signal made by the tests:
- the arithmetic against the standard library, exact at whole and half arguments, and one hash on both targets;
- the K-weighting against the recommendation's table, and its derived forms against that response;
- EBU Tech 3341 cases 1 to 6 and Tech 3342 cases 1 to 4, at 48,000 and 44,100;
- steady sines at nine rates against the loudness worked out from the filter's response;
- the bins against a measure that keeps every block, on random programmes;
- the gates at their edges, sub-blocks at rates that do not divide, and any cut into blocks;
- the true peak of sines against the most oversampling can miss, a burst at the first sample against the same burst
  later, and a burst ending on the last sample reached only by the tail;
- the loudness range's bracket on values given directly, the cases that showed one figure wrong among them;
- each refusal by its origin;
- a source's charge to the byte, refused before anything is kept; each source silent where it has none, and the same
  however a window is asked for;
- the copy bit for bit, and `Draft` as Argo's linear rule with its edges;
- any split into calls, and a source read backwards, giving the same bits;
- the work as its units to the unit at pinned ratios, and the samples read never past it;
- passband, stopband and the residual of a sine at both qualities, at named conversions;
- each phase's taps summing to one within their count times 2⁻²⁴, and a constant level passed unchanged at every
  ratio;
- the steep line at 17 named ratios and through a ramp of ratios;
- the laws at their values and edges, and the ramp's first and last sample;
- a clip's exact place held to a walk from its start, a tick at a time by its motion, and to `place` at every tick;
- what is heard held the same at every sample `heard_until` says nothing changes over, on random sequences of every
  kind of speed, with transitions and nesting three deep; and each cut and transition's edge given exactly;
- a freeze of 998 speeds read in one visit, entered forwards and backwards (council condition);
- each step of `heard_until` paid, both walks' tracks, heard or not, and every place among them, and the question
  stopped at exactly its budget, at a thousand tracks and sixteen levels of thousand-speed ramps; a ramp's turns from
  the segment that holds a range's start, held to the walk over every speed;
- the mix through three levels of every kind of speed held to the exact oracle by the steep line, codex's chord case,
  a key and a jump inside a nested sample, and one-sample clips either way among them; a path of speeds of one copied
  bit for bit;
- the bound through a level that turns, and through fifteen levels; a thousand speeds in one sample costing a voice's
  places nothing more;
- the charge after every `k` frames that of a call of `k`; refused calls retried to the whole call's bits; tracks in
  gaps paid; nothing fitting refused on its own;
- strips first, at every cut of a call; a call cut away from the grid, a ramp and a keyed gain in it, the whole's bits;
  the laws, crossfades nested and not, and every entry of the report, each to its
  clip; every factor at its bound at once;
- a meter at `f32::MAX` on eight channels reading a finite loudness under its bound and the cap, and the bound at nine
  rates (council condition);
- the desk's values at their edges; solo with mute; a mute to the sample, its first frame the value there and its
  last nothing; a change in the middle of a ramp; a seek's generation with no ramp; the master, a track with no
  strip, and a strip's two sides; any cut into calls the same bits;
- the mix's bits and each meter's figures the same with no strip metered, either, both, and the mix, on codex's case
  and on noise (council condition); a strip's meter held to the mix with that strip soloed; any cut the same figures;
- each refusal of what is lent leaving every meter as it was, a call past its budget among them;
- the meters' taps, the strips opened and the tracks stepped over to the unit, `work + unspent = charge` with meters
  on (council condition), and the charge after every `k` frames that of a call of `k` with a desk and meters lent;
- a strip at 64,000 and a mix at a million, every gain of the desk at its bound, measured and not refused;
- the handles in the registry, each range what the mixer holds a value to, and each of the desk's commands.

**Amended for commit 5** (2026-12-18). The council approved the consolidated
design on card rocketfactory-93, three votes of three. Add a third crate,
`rocketfactory-player`, engine layer 6 above mix, below host, wasm and CLI at 7.
The session stays at 5. The worker loads the wasm-bindgen build of
`rocketfactory_wasm.js`. The page owns the worker and node and can end both.

**One player per endpoint.** The host reads typed commands on its pipes and constructs a
Timeline from Parts. It takes no document, filename or codec input. The disposable
worker can also use readers at 6 to check a timeline document before binding PCM.
Only the worker reads that file. The browser document limits are 16 MiB input
and 128 MiB kept by the reader. See [the wire format](../audio-player.md).

- An open stages one replacement. Finish requires the exact edit and source counts,
  verified PCM, valid timeline and root rate, all bindings, revision hash and mixer
  check. An early play interrupts with OpenIncomplete. Abort, truncation or refusal
  drops the stage. On a refused replacement the old cursor and measurement survive.
  Stop releases both revisions. The host itself lasts until text stop or EOF.
- One Held of 1,073,741,824 bytes covers active, staged and measured PCM together.
  Each immutable allocation owns its charge. Reuse by verified core ContentHash
  and matching dimensions shares one allocation. Two metadata allowances of
  268,435,456 bytes put the combined source and revision ceiling at 1,610,612,736
  bytes, excluding bounded player scratch, kernels, meters and output queues.
  The native object limits reserve 3,072 bytes per edit and 1,024 per binding,
  including construction and indexing. Control records together take at most
  16 MiB. Every 16 KiB part fits even counting reads, hashing and copies separately.
  Finish reserves 8,388,608 units plus 1,280 per edit and 512 per binding for
  construction, canonical spelling, hashing and revision checks. At 65,536 of each
  that is 125,829,120 of 134,217,728 units. Document finish reserves the whole
  allowance. PCM is hashed incrementally and finish never scans it again.
- Each accepted play continues the last acknowledged block. A seek begins a
  generation. Mix sequence frames once in order through Playing, including seek
  pre-roll, retaining only the kernel window (Final reaches at most 1,248 on each
  side). Outside the sequence use silence. For output index n use quotient and
  remainder of n times sequence rate divided by output rate, from scratch. Keep
  finite mixed samples above 256. The source check stays at 256. Splits preserve
  every output bit. A command changes the desk from the next unmixed frame with
  4b's ramp in sequence frames. Return the contributing desk hashes.
- Each call has 2^27 units. Reserve kernel and meter taps, storage and copies
  before mixing the newly needed frames with the remainder. Return charge, work
  and unspent. Native PastBudget commits nothing and says how many complete
  output frames can be retried. The browser stops producing on this refusal.
- The output meter sees committed converted frames once. The separate
  `audio.loudness.measure` job pins the active revision and freezes its own desk,
  cursor, tail and meter. Each step advances up to 65,536 output frames within
  budget. Resume by job and step. A stale step cannot advance it. Play, commands
  and seek leave it intact. Successful replacement retires it as MeasurementReplaced.
- In output frames, request refill at floor(rate/10) and cap at floor(rate/5).
  Reserve before production and count in-flight buffers until consumed or their
  discard acknowledged. Flush on replacement, seek and stop. The processor
  answers on its port even while suspended. In pinned Chrome 149.0.7827.55 all
  12 suspended trials acknowledged within a 250 ms observation and all 24 renders
  matched 512 samples exactly. Keep the five-second watchdog during suspension.
  A missing flush, worker failure and processor failure each have their own
  refusal and end the endpoint. Only consumed frames move the audible position,
  excluding pre-roll and lookahead. Underflow gives silence and one report per
  run. During staging suspend refill, count posted frames until consumed, and
  report deliberate silence as held. Abort or failure resumes the surviving cursor.
  Gapless replacement is later work.
- The gate counts five Node cases and one browser-only JavaScript test.
  Only `rocketfactory-player test:audio_output` is exempt from native parity.
  Each runner must first catch an intentionally wrong sample. The browser uses
  the actual worker, wasm, MessagePort and AudioWorklet in OfflineAudioContext.
  No shared memory, network input, native device, latency or real-time promise.

## Alternatives that lost

- **One crate moved to layer 5.** Media could not hand it samples, and loudness would stand above everything below 5.
- **Each nested sequence mixed whole and resampled as a voice.** Its window had no bound: eight levels at 1/16 and
  eight at 16 need about 5.8 × 10¹¹ samples for 1,024 frames.
- **A chord between two nested samples.** On a ramp it put a leaf four samples off.
- **The standard library's transcendental functions.** Their last bit may differ between targets.
- **Every gating block kept.** Exact, but its memory grows with the programme: a hundred days would be a gigabyte.
- **The mix in the session's worker.** Opening a large picture holds that worker for seconds, and the sound would
  starve.
- **A `SharedArrayBuffer` between worker and worklet.** It needs cross-origin isolation, which a sandboxed frame lacks.

## Consequences

- Integrated loudness and the loudness range are each a pair of figures where values sit in the relative gate's bin,
  and may then be far apart.
- A nested sequence's sample rate does not band-limit what is heard through it.
- Clips faster than 16 times, or deeper than a product of 2³², are silent and named, not heard.
- No sound plays natively until a device output is decided.
