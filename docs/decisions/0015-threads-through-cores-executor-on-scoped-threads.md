# 0015: Threads go through core's one executor, on the standard library's scoped threads until rayon is admitted, and the same work gives the same answer on any number of them

## Status

proposed

## Date

2026-12-15

## Context

Selection M1 (decision 0012) left two operations slow on one thread: feather at 250 pixels took 2.5 s over an 8k
ellipse, and the wand nearly 2 s on an 8k layer. The coordinator asked for them to be made fast with threads, through
what the repository already allows, or with the GPU, measured on an 8k layer and held to the one-thread results as the
oracle. Its number follows main's 0012 and the raster lanes' 0013 and 0014.

**What decision 0003 says.** Threads go through one executor over rayon, and a build with no threads for WebAssembly
ships beside the threaded one. rayon is not admitted (decision 0004): it is held only in the trials' locks
(`docs/dependencies.md`), and the owner's word on them is awaited. The standard library's scoped threads need no
admission, and are what is allowed today.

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

- **One executor, in core** (`rocketfactory_core::parallel`). It has `map` (each item in, its result out, in the
  items' order) and `each_mut` (each item changed by one thread). Every other crate spreads work through it alone, so
  rayon, once admitted, replaces it in one place.
- **On the standard library's scoped threads** (`std::thread::scope`), started for each call, up to `workers()`: the
  machine's count as the system gives it, within the process's limits, and at most 64.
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
- When rayon is admitted, `parallel` is rewritten over it and nothing else changes.
- In a browser, threads need cross-origin isolation and the threaded build (decision 0003); until then the code runs
  on one thread there, the same answer, slower.
