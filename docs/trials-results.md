# Language trials: results

What the trials in [trials](trials.md) measured, on this machine (AMD Ryzen 9 7950X, 16 cores and 32 threads, AVX-512,
Linux 6.6 under WSL2, glibc 2.43, g++ 15.2) and on the Windows host it runs in. The kernels' exact definitions are in
[the brief](../trials/BRIEF.md).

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
