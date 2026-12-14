# 0003: rocketfactory is written in Rust, with explicit vectors for its hot loops

## Status

accepted

## Date

2026-12-13

## Context

Accepted 2026-12-13 on the owner's word: "yeah thats fine lets go with rust, I want to keep this experiment in mind though as we move forward". So the trial stays the reference: its harness and figures are kept, and the reversal point below is re-measured as the engines grow.

0002 asked for data before choosing between Rust, Mojo and C++. The same five kernels were written in each language
by agents under one brief, checked value by value against one reference, and measured on this machine and its
Windows host. [The trial's results](../trials-results.md) has every figure and how it was taken; the points that
decide are these.

- **Mojo fails two hard requirements.** It has no WebAssembly target and no native Windows build, by its makers'
  word and by its compiler. Its desktop library also needs 2 MB of runtime under the MAX licence beside it.
- **Rust and C++ both reach everything**: Linux, Windows, the browser with threads and SIMD, and macOS by a cross
  check. Both are correct on every kernel and target, and no faults were found in either.
- **C++ is faster where one thread works alone**: from a tie (blur) to 2.7 times (path), and 1.1 to 3.0 times in
  WebAssembly. With all threads the composite, blur and path fill are held by memory and within about 1.1 times of
  each other; the two colour transforms stay about 1.5 times apart.
- **Much of the gap is not the language's.** A faulty use of the thread pool kept Rust's composite and path fill
  from scaling on Windows; it is fixed. C++'s composite design, ported to Rust, is worth nothing on one thread by
  itself. Two more changes bring Rust from 1.4 times C++'s time to 1.2: the row buffer aligned as C++ aligns it,
  and the RGBA deinterleave written with shuffles. Stable, safe Rust cannot ask for shuffles; C++ writes them with
  vector extensions. `std::simd`, not yet stable, gives them. The rest of the composite's gap, and the larger gaps on
  colour and path, were not traced: those kernels' designs differ too.
- **Rust costs less to join.** moonglass's desktop window is Rust: it calls Rust kernels directly, with no boundary
  and no `unsafe`. C++ needs a C ABI and `unsafe` in every host. The ideas ported from Argo are Rust too.
- **Making them cost about the same** in agent time, around ten minutes a language for the five kernels. Rust's
  threads in the browser took the most work: an unstable switch, std rebuilt and a vendoring script.

## Decision

- rocketfactory is written in Rust (stable, edition 2024), with `unsafe_code` forbidden outside one crate.
- That crate is a small explicit-vector layer (`simd`), with one safe API over x86-64 (AVX2 and FMA) and WebAssembly
  SIMD128. It wraps loads, stores, shuffles, the RGBA16 deinterleave and the rounding to 16 bits. Each use of
  `unsafe` in it carries a `SAFETY` comment, and every operation has a test against the scalar form. It is replaced
  by `std::simd` once that is stable. Mythwright keeps its one `unsafe` the same way, in one crate with a gate.
- A kernel's hot loop is written on that layer where the compiler's own vectorisation is measured to fall short;
  elsewhere, plain loops over fixed-size arrays, as the trial's Rust kernels are written.
- Threads go through one executor over rayon, whose scratch is made a few times a thread, never once a piece of work.
- WebAssembly threads keep the trial's way (`RUSTC_BOOTSTRAP` and std rebuilt) until Rust's own way is stable. A
  build with no threads ships beside it, so a browser without cross-origin isolation still runs every engine.

## Alternatives that lost

- **C++.** Faster today on one thread and in the browser, with the smallest binaries and mature WebAssembly threads.
  It lost on joining (a C ABI and `unsafe` in every Rust host), on memory safety (correctness rests on sanitizers
  and review), on a second toolchain (Emscripten, 1.6 GB), and because the speed it shows is largely reachable from
  Rust with an explicit-vector layer.
- **Mojo.** No WebAssembly and no native Windows: it fails the trial's hard requirements. Its GPU programming needs
  a further package that was not fetched, and its runtime ships under its makers' licence.
- **Rust with no explicit vectors.** The trial's Rust as written: no `unsafe` at all, but 1.4 to 2.7 times slower
  on one thread in four of the five kernels. The composite's measures trace part of that to vectorisation the
  compiler could not be asked for.
- **Rust on nightly std::simd.** It closes most of the gap with no `unsafe`, but rocketfactory would rest on an
  unstable switch for all of its code, not only for browser threads.

## Consequences

- One language from kernels to the desktop window to Mythwright's daemon; ported Argo code needs no translation.
- An explicit-vector crate to keep, small and tested against scalar code; the `unsafe` gate allows it there only.
- The browser's threads rest on an unstable switch until Rust stabilises them, so the build without threads is
  always kept working.
- Speed is held to the trial's C++ figures, kernel by kernel, as rocketfactory's first build budget: a kernel more
  than 1.25 times slower than the C++ trial on one thread is a fault to be looked at.
- **What would reverse it.** If colour and path, rewritten on the explicit-vector layer, stay more than 1.25 times
  slower than C++'s on one thread, the gap is the language's. C++ for the hottest kernels, behind a C ABI, is then
  the next decision to weigh.
