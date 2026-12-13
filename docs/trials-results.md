# Language trials: results

What the trials in [trials](trials.md) measured, on this machine (AMD Ryzen 9 7950X, 16 cores and 32 threads, AVX-512,
Linux 6.6 under WSL2, glibc 2.43, g++ 15.2) and on the Windows host it runs in. The kernels' exact definitions are in
[the brief](../trials/BRIEF.md).

## Preliminary (2026-12-13, afternoon)

Kernels 1 (composite) and 2 (blur) only. Each kernel was written once per language by an agent working to the brief.
The full trial (kernels 3 and 4, build times, joining, a second look at the gaps below) follows this section when it
is done.

**What a number means.** Each figure is the median of five timed runs in one process, in milliseconds; "2×" means the
whole measure was taken twice, and the cell gives the median of the two with their range. Linux runs are held to
processors 16–31 (eight cores with their second hardware threads) inside the memory cap all work here shares, so
"16 threads" is this machine's half, not its whole. Other work ran beside them (load 4–16), and repeats moved by up to
20% on one thread. Windows runs are on the same processor, on the Windows host, while the Linux side was busy.

**Correct.** All three pass both kernels at 8192 against the reference, every value within 1 step in 65,535 (the
tolerance is 8 and 2). The WebAssembly builds pass at 4096 and the Windows builds at 1024.

| kernel | where | size | threads | Rust | C++ | Mojo |
|---|---|---|---|---|---|---|
| composite | Linux | 8192 | 1 | 594 (581–608) | **403** (393–413) | 533 (487–579) |
| composite | Linux | 8192 | 16 | 162 (131–193) | **134** (132–136) | 149 (124–173) |
| blur | Linux | 8192 | 1 | **637** (636–639) | 665 (605–724) | 699 (663–735) |
| blur | Linux | 8192 | 16 | 77 (73–80) | 77 (73–81) | 76 (58–95) |
| composite | WebAssembly (node 24) | 4096 | 1 | 332 | **241** | cannot |
| composite | WebAssembly | 4096 | 8 | 48 | **40** | cannot |
| blur | WebAssembly | 4096 | 1 | 356 | **331** | cannot |
| blur | WebAssembly | 4096 | 8 | 59 | **45** | cannot |
| composite | Windows | 8192 | 1 | **638** | 764 | cannot |
| composite | Windows | 8192 | 32 | 242 | **130** | cannot |
| blur | Windows | 8192 | 1 | **739** | 796 | cannot |
| blur | Windows | 8192 | 32 | 76 | **71** | cannot |

Against native at the same size (4096, one thread), WebAssembly costs Rust 2.1× (composite) and 2.2× (blur), and
C++ 2.1× and 2.3×: SIMD128 is four lanes wide and has no fused multiply-add. Peak memory is the same in all three
(composite 4.3 GB at 8192, the layers by design; blur 1.0 GB).

| | Rust | C++ | Mojo |
|---|---|---|---|
| Linux, native | yes | yes | yes |
| Windows, native | yes (cross-built here, run on the host) | yes (zig's clang; no mingw here) | **no**: WSL only, by its makers' word |
| Browser (WebAssembly) | yes, SIMD; threads need `RUSTC_BOOTSTRAP` and std rebuilt | yes, SIMD and pthreads, link flags only | **no**: no WebAssembly target in its compiler |
| Faults found | 0 (debug build; 0 `unsafe`; no Miri: nightly is not here) | 0 (ASan, UBSan, TSan) | 0 (ASan; TSan cannot start a Mojo program) |
| Making composite + blur (min / tool calls / lines) | 6.3 / 15 / 342 | 5.5 / 22 / 229 | 7.7 / 53 / 335 |
| Binary | 669 KB; wasm 60 KB (148 KB threaded) | 76 KB; wasm 85 KB + 88 KB JS | 162 KB, plus 2 MB of Mojo's runtime libraries |

**What the speed says, and what it does not.** Blur is a tie within the noise. C++ leads the composite by 1.3–1.5×
on one thread, and in WebAssembly; Mojo sits between. Each kernel is one design by one agent, and the composite's
designs differ (C++ carries each row of a tile through every layer in a 4 KB buffer that stays in the first-level
cache; Rust keeps the whole tile's 1 MB of f32), so the gap is not yet shown to be the language's. On Windows the C++
composite on one thread is slower than on Linux (clang, not g++), and Rust's composite stops scaling past 16 threads.

**Still missing:** kernels 3 and 4 in Rust and C++ (Mojo's pass), build times, the joining demonstrations, porting each
composite's design to the others to separate design from language, the Windows anomalies above, and the GPU kernel's
run (it passes at 8192 in software Vulkan; the owner's GPU run waits for their word).

**Provisional lean: Rust, with low-to-moderate confidence.** Mojo fails two of the trial's hard requirements as its
makers ship it: it reaches neither the browser nor Windows. Between Rust and C++, both reach everything, and their
correctness is equal. C++ is faster on the composite and in WebAssembly by a margin that may be design. Rust has no
`unsafe` at all and joins the rest of the stack (the desktop window, Mythwright) with no boundary. Its threads in the
browser rest on an unstable switch. If the composite gap survives a port of C++'s design to Rust, the lean moves
towards C++, and this section will say so.

## Toolchains fetched

Every fetch the trials made, on the owner's word of 2026-12-13 ("yes you may fetch those toolchains"), and nothing else.

| What | Version | Fetched | Installed size | Where |
|---|---|---|---|---|
| Rust's WebAssembly target | `wasm32-unknown-unknown` for Rust 1.98.0 | nothing: it was already installed in the stable toolchain | (part of rustup) | `~/.rustup` |
| wasm-bindgen-cli | 0.2.126 | nothing: already in `~/.cargo/bin` | | `~/.cargo/bin` |
| Mojo | 1.2.0 (`mojo`, `mojo-compiler`, `mojo-compiler-mojo-libs`, `mojo-lldb-libs` 1.2.0, and `click`, `mblack`, `mypy-extensions`, `pathspec`, `platformdirs`) | from PyPI with `uv pip install mojo` (Modular's documented method beside pixi); the compiler wheel was 78.0 MiB, the others small | 672 MB | `target/toolchains/mojo-venv` (a Python 3.12 venv made with the uv already here) |
| Emscripten (emsdk) | emsdk at `5ae2b46` (shallow clone), SDK `latest` = 7.0.5: its LLVM (clang 24), binaryen and Node 24.19.0 | the clone, then 31.6 MB (Node) and 307.8 MB (`wasm-binaries.tar.xz`) from Google's storage, as `emsdk install latest` does | 1.6 GB | `target/toolchains/emsdk` |

Nothing went to the user's home but the uv cache directory, which was pointed at `target/toolchains/uv-cache`.

What the docs and the toolchain say of Mojo, checked on 2026-12-13:

- **Licence.** The compiler's source was opened under Apache 2.0 (with LLVM exceptions) on 2026-08-18. The wheels
  installed here carry `LicenseRef-MAX-Platform-Software-License` in their metadata: the binary distribution is still
  under Modular's own licence.
- **Windows.** "Mojo doesn't natively support Windows"; it runs on Windows only inside WSL (the requirements page).
- **WebAssembly.** None. The install and requirements pages do not mention it, and `mojo build
  --print-supported-targets` lists only aarch64, arm64, riscv32/64 and x86/x86-64. Asking for
  `--target-triple wasm32-unknown-unknown` fails with "No available targets are compatible".
- **GPU.** `--print-supported-accelerators` lists AMD (ROCm/HIP, CDNA and RDNA2 to RDNA4), Apple silicon (M1 to M5)
  and NVIDIA. GPU programming "requires MAX", a further package not fetched here (`libmax.so` is absent).
- **CPU.** x86-64-v3 (AVX2) at least on Linux; glibc 2.34 or later.
