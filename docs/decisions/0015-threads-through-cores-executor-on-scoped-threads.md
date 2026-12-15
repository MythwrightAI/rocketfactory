# 0015: Threads go through core's one executor, on the standard library's scoped threads until rayon is admitted, and the same work gives the same answer on any number of them

## Status

proposed

## Date

2026-12-15

## Context

Selection M1 (decision 0012) left two operations slow on one thread: feather at 250 pixels took 2.5 s over an 8k
ellipse, and the wand nearly 2 s on an 8k layer. The coordinator asked for them to be made fast with threads, through
what the repository already allows, or with the GPU, measured on an 8k layer and held to the one-thread results as the
oracle. Its number follows selection's 0012 and rasters 6 and 7's 0013 and 0014.

**What decision 0003 says.** Threads go through one executor over rayon, and a build with no threads for WebAssembly
ships beside the threaded one. rayon is not admitted (decision 0004): it is held only in the trials' locks
(`docs/dependencies.md`), and the owner's word on them is awaited. The standard library's scoped threads need no
admission, and are what is allowed today.

**The owner's word, 2026-12-15**, on this entry's executor and rayon: "i think this is ok, rayon seems
like one of those crates that most people use though ... wouldn't be shocked if we ended up needing it". So
rocketfactory keeps its own executor for now, and rayon is the likely successor, not ruled out.

**Why threads, not the GPU, first.** Each operation is already split into independent pieces: feather, grow and
shrink remake each tile from a window of its own, and the wand reads each band of tile rows apart. Threads speed up the
CPU code that is the oracle, on every machine with more than one processor. A GPU pass is the step after: feather as a
compute shader is natural, but the wand's flood is not.

**Measured** with the `selection` example (`cargo run --release --offline --locked -p rocketfactory-raster --example
selection [threads]`), on the development machine (Linux under WSL2), 2026-12-15, eight processors given to the run.
The layer is 8192 square; the ellipse and the wand's sky are as decision 0012 has them.

| Operation | From | 1 thread | 8 threads | Faster |
|---|---|---|---|---|
| Feather 4 / 32 / 250 | ellipse | 0.022 / 0.10 / 2.68 s | 0.007 / 0.017 / 0.38 s | 3.1 / 6.0 / 7.1 times |
| Feather 4 / 32 | the wand's sky | 0.025 / 0.12 s | 0.005 / 0.018 s | 5.0 / 6.8 times |
| Grow 16 / 100 | ellipse | 0.040 / 0.23 s | 0.007 / 0.036 s | 5.7 / 6.3 times |
| Shrink 16 | ellipse | 0.042 s | 0.008 s | 5.3 times |
| Grow 16 | the wand's sky | 0.051 s | 0.009 s | 5.7 times |
| Wand, layer, not contiguous | none | 1.16 s | 0.18 s | 6.3 times |
| Wand, merged, contiguous | none | 1.59 s | 0.40 s | 4.0 times |

- **Today's results are the oracle.** On the 8k layer, feather 250, grow 100 and both wands on eight threads equal one
  thread's to the word (the example checks it each run). A test does the same on 1, 3 and 8 threads, natively and in
  WebAssembly, where no thread starts and the work falls back to the calling thread.
- **The contiguous wand is held by its flood**, which stays on one thread: about 0.2 s of its 0.4.
- **A first version composited each band whole,** a thread holding 8192 × 256 colours. One thread was slower than
  before (1.65 s against 1.25), and eight passed the 1 GiB limit on the merged wand. Each thread now composites its
  band a tile at a time.

## Decision

- **rocketfactory's own executor, by the owner's word.** It is kept, on the standard library's scoped threads, and
  rayon is not asked for now. This supersedes the part of decision 0003 that names rayon ("Threads go through one
  executor over rayon"): the one executor stands, rayon beneath it does not. The rest of 0003 holds. The ledger has
  no rule for an entry superseded in part (a status is proposed, accepted, rejected or superseded by a later entry,
  whole), so 0003 is left as it is, accepted, and this entry is where its rayon is taken back.
  - **rayon is the likely successor**, once a need for it is measured: work stealing over work too uneven for a
    shared queue, or parallelism nested inside a piece. It comes in then by a decision of its own, which admits it
    under decision 0004 and names its `links` key as decision 0005 asks (rayon-core's `links = "rayon-core"`, held
    today in the trials' locks, `docs/dependencies.md`).
  - **The swap is one file**, `core::parallel` (`crates/core/src/parallel.rs`): nothing else in the crates starts a
    thread to spread work, so rayon replaces what that file does and no caller changes.
- **One executor, in core** (`rocketfactory_core::parallel`). It has `map` (each item in, its result out, in the
  items' order) and `each_mut` (each item changed by one thread). Every other crate spreads work through it alone, so
  rayon, once admitted, replaces it in one place.
- **On the standard library's scoped threads** (`std::thread::scope`), started for each call, up to `workers()`: the
  machine's count as the system gives it, within the process's limits, and at most 64 (`MOST_WORKERS`). A call that
  asks for more is held to 64 all the same: a test counts the threads that work when 1,000 are asked.
  - A piece goes to whichever thread is free, so pieces of uneven cost even out.
  - The calling thread works too.
  - A thread that cannot be started leaves its share to those that did, the calling thread at least. That is how the
    build with no threads (decision 0003) runs the same code.
- **The same answer on any number of threads.** Each piece is computed alone from what it reads, and results are put
  in place in the pieces' order. A selection's slow changes are the same, to the word, on one thread or many.
- **A selection says how many threads it uses** (`Selection::with_workers`, the machine's count by default). The
  count is not part of what a selection is, so two that differ only in it are equal.
- **Threads never refuse what one thread would do.** Each thread holds its own window (feather, grow, shrink) or a
  tile's colours (the wand), and the bound counts them all. Where that passes the bytes, fewer threads are used, down to
  one, and only a change one thread could not make within the limits is refused.
  - **A merged wand counts each thread's composite by its plan**: 16 bytes a pixel for each of the plan's buffers (one,
    and one for each group or clipping set not folded away), 4 for the mask an operation reads, and 16 for the colours
    unpremultiplied. A fixed 32 bytes a pixel undercounted a nested stack. Threads multiplied that, and the council
    measured 1,524 MiB held under a 1 GiB limit with 64 threads asked. One thread now counts more too, so a deep stack
    under a tight limit may be refused where it passed before: rightly, since one thread held more than it counted.
  - **Tested at the edge**: for feather, grow and shrink at 40 pixels over a 700-pixel ellipse, and the merged wand
    over a stack flat and eight groups deep, the fewest bytes one thread succeeds with are found. At them, 2, 8 and 64
    threads succeed with the same words; one byte under, all refuse alike. The wand's fewest bytes differ between the
    two stacks by exactly a tile's 16 bytes a pixel for each buffer the nested plan adds.
  - `Selection::with_limits` gives a selection other limits, keeping what it holds; the tests use it.
- **What is spread:**
  - feather, grow and shrink: the tiles they remake, each from its own window;
  - the wand: the colour map a band of tile rows at a time, each band's rows a slice of its own, and the fresh mask's
    tiles;
  - the flood, the shapes and the transform stay on one thread for now.

## Alternatives that lost

- **Waiting for rayon's admission.** It is the executor decision 0003 names, with a pool kept between calls. But it is
  not admitted, and the standard library's threads give the same speed here: a call's pieces cost far more than
  starting eight threads.
- **The GPU first.** Feather on the GPU would leave the wand as it was, and every machine has threads. A feather pass,
  held to this oracle, is the step after.
- **Pieces split evenly before starting.** Tiles whose window is one word cost nothing, and those along an edge cost
  much, so an even split leaves threads idle. Taking the next piece when free evens them out.
- **A thread pool kept for the process.** It saves starting threads, tens of microseconds each, against tens of
  milliseconds a call here, and it would hold threads in a library that may be used from anywhere.

## Consequences

- The flood, the shapes and the transform are on one thread. The transform and the shapes split by tiles as feather
  does, and can be spread the same way when measured to need it; a flood over threads needs a different algorithm.
- Memory held grows with the threads, within the limits, as the bound says.
- When rayon is admitted, by its own decision, `parallel` is rewritten over it and nothing else changes.
- In a browser it runs on one thread, the same answer, slower. The standard library starts no thread on
  `wasm32-unknown-unknown`, even with atomics, so the threaded build of decision 0003 needs `parallel` backed by
  threads the host starts, as the trials' rayon was (`spawn_handler`), besides cross-origin isolation. That backing is
  a follow-up; until then nothing in a browser says it is on one thread.
- Nested calls to `map` would multiply the threads; nothing nests today. A piece that panics reaches the caller once
  the other threads have finished the queue.
