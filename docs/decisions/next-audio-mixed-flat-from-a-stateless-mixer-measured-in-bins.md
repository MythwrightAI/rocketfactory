# next: Audio is two crates, a mixer that keeps no state between calls and mixes nested sequences flat under a budget, and loudness counted in bins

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
    of +100 LUFS is refused, so no sum can leave `f64`'s range. A meter's samples, held to 256, read at most about
    +69 LUFS (the council, on 732b780).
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
- A block holding a sample that is not finite, or past 256 in magnitude, is refused whole before any state takes it
  in. Filter states below 1e−30 are set to zero after every 4,096th sample of the whole, so silence runs into no
  subnormal number, and any cut into blocks gives the same bits.

**Resampling** is band-limited interpolation from one Kaiser-windowed sinc table for every ratio, stretched by the
read ratio r when r > 1.
- `Final` has 78 zero crossings a side, and `Interactive` 38. `Draft` is Argo's linear rule.
- At r > 1, each output is divided by its own tap sum, charged one unit per tap per frame (council condition).
- The steep line, `x[k] = (k − c)/16`, is held to 1/64 of a sample, at named ratios, 1.075 among them.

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

**Conditions recorded with the approval**, each on the commit that carries it, with its test:
- commit 1: whether BS.1770-4 counts blocks at the gate;
- commit 2: dividing by the tap sum at r > 1, charged; the line's tolerance kept; the ratios named;
- commit 3: the freeze side worked out once in `Ramp::new`, a long freeze tested both ways with its visits counted;
- commit 4: the 2³² product judged on the 32-sample grid; the oracle's tolerance as a sum over the path;
  `work + unspent = charge`; tracks in gaps built through nesting;
- commit 6: the scale figures counting 64 units a position, and the tap sum in the cost table.

**Built so far**: the `rocketfactory-audio` crate's blocks, `math`, loudness and meters (commit 1).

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
- each refusal by its origin.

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
