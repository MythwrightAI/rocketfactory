# 0005: A `links` key whose build script links nothing may come in by the owner's word

## Status

proposed

## Date

2026-12-14

## Context

Decision 0004 refuses, whatever the owner's word, "a crate whose build compiles, links or finds native code: the
`links` key, or a build-dependency on `cc`, `cmake`, `pkg-config`, `bindgen` or the like", unless a later decision
admits it. The `links` key stands there as the sign of a build that links native code, because that is what it is for
in most crates: it names the native library a build script links, so that two crates never link the same one.

wgpu 31.0.1, admitted by the owner for `rocketfactory-gpu` (card rocketfactory-31, `docs/dependencies.md`), brings
wasm-bindgen 0.2.130 with its `webgpu` backend, the one the owner asked for in WebAssembly. Its crate
wasm-bindgen-shared declares `links = "wasm_bindgen"`. That key names no library. wasm-bindgen uses it so that cargo
refuses to build two versions of wasm-bindgen into one program, since their generated glue would not agree. The build
script (`build.rs`, 0.2.130) prints two `cargo:rustc-env` lines (a hash of its own `src/lib.rs` and `src/tys.rs`,
and the output of `git rev-parse HEAD` run in its own folder) and `cargo:rerun-if-changed` lines, and nothing that
links, searches for or compiles a library. Under decision 0004 as written, it is refused, and with it the
WebAssembly backend.

It is the only `links` key in the lock (cargo metadata, lane rocketfactory-31).

## Decision

- A crate with a `links` key may be admitted by the owner's word, under decision 0004's other rules, when its build
  script links nothing: it prints no `cargo:rustc-link-lib`, `cargo:rustc-link-search` or `cargo:rustc-link-arg`
  for a native library, compiles nothing, and depends on no native-build crate (`cc`, `cmake`, `pkg-config`, `bindgen`
  or the like). The ask names the crate, its version, the key, and what its build script prints, read in its source.
- Each such crate is named in `docs/dependencies.md` with its admission, and a new version of it is a new admission,
  its build script read again.
- The first is wasm-bindgen-shared 0.2.130, `links = "wasm_bindgen"`, which comes with wgpu's `webgpu` backend
  (WebAssembly only).
- A `links` key whose build script links, searches for or compiles native code stays refused, as decision 0004 says.

## Alternatives that lost

- **Leave the WebAssembly backend out until wasm-bindgen drops the key.** The engine runs in a browser's worker
  (docs/spec.md), and WebGPU is its rung there. Building `rocketfactory-gpu` for WebAssembly with no backend would
  keep the build gate green and prove nothing about the browser.
- **Treat every `links` key as native, always.** It is the simplest rule, and it is what decision 0004 says. It
  refuses a key whose only use is to keep one version of a crate in a program, which is the opposite of the risk the
  rule is there for.
- **Drop the `links` key from decision 0004 altogether, and watch for linking another way.** The key is still the
  clearest sign a build links native code; keeping it refused by default and admitting by name keeps that sign.

## Consequences

- With the owner's word on this entry, card rocketfactory-31's change keeps wgpu's `webgpu` backend for WebAssembly.
  Without it, the change takes `webgpu` out, and the WebAssembly build of `rocketfactory-gpu` has no backend.
- The check card rocketfactory-27 is to bring (every lock held to `docs/dependencies.md`) refuses a `links` key unless
  its package is admitted under this entry by name.
