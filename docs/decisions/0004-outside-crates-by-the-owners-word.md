# 0004: An outside crate comes in only by the owner's word, dev-only and build-time included

## Status

accepted

## Date

2026-12-14

## Context

Until now the workspace has had no outside dependency: `Cargo.lock` on main lists only rocketfactory's three crates.
Card rocketfactory-23 brings in the first one. It adds naga 31.0.1 (its WGSL front end alone, `wgsl-in`) as a
dev-dependency of `rocketfactory-colour`, so that every shader the crates ship is parsed and validated by `./check`
rather than only searched for words. The lock grows by 33 outside packages. The council (claude, codex and opus)
approved the code and held the merge until two things happen: the owner gives their word, and this entry records
the policy. Their reasons:

- **Dev-only is not out of reach.** A dev-dependency never ships, but it is built on the machine that builds the
  workspace. A build script is compiled and run there by every `cargo build`, `cargo test` and `./check`. So is a
  procedural macro, during compilation. Both run with the full rights of whoever runs the build. Nothing walls them,
  and the workspace's `forbid(unsafe_code)` does not reach them or any other outside crate.
- **The cache is not consent.** Every cargo run is `--offline --locked`, so nothing was downloaded when the change
  was built. But the crates were fetched into the cargo cache earlier, and nothing on record says the owner agreed.
  The project's standing rule is that nothing is fetched or installed without the owner's word.
- **A precedent.** If the first outside crate comes in without a rule, the second will follow it by default.

The council asked for an exact list of the crates that run code at build time, not names recalled from memory. It is
taken from cargo twice over, for the branch's lock (lane rocketfactory-23b, 634587c). `cargo metadata --offline
--locked` gives every package with a `custom-build` or `proc-macro` target. The build-script and proc-macro artefacts
in the branch's `target/` show which of those its build actually compiled and ran. The two agree, but for one
package (crunchy, below), and both match the lock one for one.

What each of the 33 packages does in that build:

| How it runs | Packages |
|---|---|
| A build script, run on the machine at build time (7) | naga 31.0.1, num-traits 0.2.19, libm 0.2.16, proc-macro2 1.0.107, quote 1.0.47, thiserror 2.0.21, zerocopy 0.8.66 |
| A procedural macro, run in the compiler at build time (3) | bytemuck_derive 1.12.1, thiserror-impl 2.0.21, zerocopy-derive 0.8.66 |
| Used by those, so also run on the machine at build time (5) | autocfg 1.5.1 (num-traits' build script), cfg_aliases 0.2.2 (naga's), syn 2.0.119 (zerocopy-derive), syn 3.0.10 (bytemuck_derive, thiserror-impl), unicode-ident 1.0.27 (proc-macro2, both syns) |
| Compiled into the colour crate's test binaries, native and wasm32 (23) | naga, naga-types 31.0.1, arrayvec 0.7.9, bit-set 0.11.1, bit-vec 0.10.2, bitflags 2.13.2, bytemuck 1.25.2, cfg-if 1.0.5, codespan-reporting 0.13.1, equivalent 1.0.3, foldhash 0.2.0, half 2.7.1, hashbrown 0.17.2, indexmap 2.15.0, libm, log 0.4.35, num-traits, once_cell 1.21.4, rustc-hash 1.1.0, thiserror, unicode-ident (naga uses it directly), unicode-width 0.2.3, zerocopy |
| In the lock, but built for no target the gate builds (1) | crunchy 0.2.4, which has a build script that no build of ours runs: half takes it only for `target_arch = "spirv"` |

The table names naga, libm, num-traits, thiserror and zerocopy twice, since each has a build script and is also
compiled into the tests, and unicode-ident twice, since it serves the procedural macros and naga alike. All 33 come
from crates.io and have a checksum in the lock, and none has a `links` key. crunchy's build script is dormant:
`cargo metadata` lists it as a `custom-build` target, so an audit of build scripts will find eight, but it runs only
if something builds half for a spirv target, which nothing here does. It is not a host build script today. It still
counts, and its admission covers its build script, since a change elsewhere could wake it. No package in the lock is
a tool for building C (`cc`, `cmake`, `pkg-config`, `bindgen`). bytemuck, zerocopy and hashbrown use `unsafe` freely,
which is allowed for code that never ships.

The features each was built with, from the same build's fingerprints, native and wasm32 alike (packages not named
here were built with none): naga `default` and `wgsl-in`, so its default set turns on none of naga's other features
today; bytemuck
`derive`, `extern_crate_alloc`, `min_const_generics`; half `num-traits`; hashbrown `default-hasher`, `inline-more`;
libm `arch`, `default`; num-traits `libm`; once_cell `alloc`, `race`; unicode-width `cjk`, `default`; zerocopy
`derive`, `simd`; proc-macro2 and quote `default`, `proc-macro`; syn `clone-impls`, `default`, `derive`, `parsing`,
`printing`, `proc-macro`, and `full` for syn 2. naga 31.0.1's own manifest, read in the cargo cache, has `default =
[]`. naga is declared with `features = ["wgsl-in"]` but without `default-features = false`, so "`wgsl-in` alone"
rests on a later naga keeping its default set empty.

One more finding, made while writing this entry. The council took naga's tree to have passed the formats and sockets
gates. It did not. `./check`'s `dependencies` asked `cargo tree -e normal,build`, which leaves dev-dependencies out,
so no gate had looked at a dev-only crate's tree. The change that brings this entry adds dev edges (`-e
normal,build,dev`). With a path dev-dependency named `mio` and one named `mime` planted in `rocketfactory-colour`,
the old line passes both and the new line refuses both (FAIL sockets, FAIL formats).

**The owner's word, 2026-12-14:** "yeah lets do that, accept recommendations". The policy is accepted. naga is not
admitted after all: the owner chose to bring in wgpu, as the start of raster M1's `gpu` crate, which brings naga with
it and lets `./check` run every shader on a software device instead of only parsing it. wgpu 31 (minimal features,
a backend per platform) is admitted under this policy as the first outside dependency, on its own card. Until it
lands, the shader's reserved name is fixed alone (card rocketfactory-23).

## Decision

- **Who.** The owner admits each outside crate, by their word, given on the change or the card that brings it in.
  An agent or the council may propose a crate and argue for it, but cannot admit it. Removing a crate needs no word,
  unless it changes the version or features of a crate that stays.
- **Where.** Every `Cargo.lock` in the repository is held to this entry, not only the workspace's: a tool kept in
  its own Cargo project (under `tools/`, or anywhere else outside the workspace) is held exactly as a crate of the
  workspace is, so that a project outside it is no way around the owner's word. Only `target/` and `.lanes/` (each
  lane is a checkout its own gate holds) are left out. The trials are held too. Their locks came in with the trials
  (decisions 0002 and 0003), before this entry, and hold outside packages of their own: 98 in `trials/gpu-rust`, 18
  in `trials/rust`, 3 in `trials/cpp/join/desktop`, none in `trials/mojo/join/desktop`. They are put to the owner as
  a named set of their own, apart from this entry and from naga. A trial's lock added since, on a lane not yet
  merged, comes in under this entry like any other.
- **What counts.** Every package in a `Cargo.lock` that is not one of the workspace's own crates counts, whatever its
  source and whatever brings it in: a normal, build or dev dependency, and any crate those bring in, on any target,
  including a target the gate does not build. A change of version is a new admission, because it is new code. So is
  a change of an admitted crate's features, `default-features` included, even when the lock stays the same: the same
  packages then compile different code. The owner may admit a set of crates, or an update of a set, in one word, as
  long as the set is named.
- **What the ask carries.** The ask for the owner's word names:
  - what the crate is for, and why nothing already admitted or small enough to write ourselves does the job;
  - its features, held to the fewest that work and written out: `default-features = false` wherever the crate has
    a default set, so that the set is declared rather than inferred (naga: `default-features = false` and
    `wgsl-in`), and the features every package is then built with, from cargo's own output (`cargo tree -e
    features`, or the build's fingerprints);
  - every package it adds to the lock, each with its version and how it runs, in a table like the one above;
  - which packages run code on the machine at build time: build scripts, procedural macros, and the crates those
    use. This list is taken from cargo's own output (the build's artefacts, or `cargo metadata`'s
    `custom-build` and `proc-macro` targets), never from memory.
- **Refused whatever the word.** These are refused unless a later decision admits them:
  - a crate whose build compiles, links or finds native code: the `links` key, or a build-dependency on `cc`,
    `cmake`, `pkg-config`, `bindgen` or the like. AGENTS.md walls code in C or behind a foreign interface under
    wasmtime, and a build script is no wall;
  - a crate the gate refuses in any dependency, dev-dependencies included: one that opens a connection, or one that
    guesses a format;
  - any source but crates.io with a checksum in the lock: a git source, a path outside the workspace, another
    registry, or a `[patch]` or `[replace]` entry. Such a package has no checksum to hold it;
  - a source replacement, which reads crates.io's packages from somewhere else. It lives in cargo's configuration,
    not in the lock, which goes on naming crates.io with the same checksums, so no check of the lock can show it.
    Inside the repository, the gate's refusal of any `.cargo` entry holds it, and `./check` names its own flags.
    Outside it, in a home's cargo configuration, the owner and the factory hold it, as they hold the cache.
- **Held by the lock.** Every outside package is pinned in `Cargo.lock` by version and checksum. The lock is
  committed. Every cargo run is `--offline --locked`, so a build never resolves anew and never fetches. A change to
  the lock's outside packages is a dependency change, and goes to the owner like any other.
- **Fetched only with the word, and the cache left alone.** No agent fetches a crate. The crates are put in the cargo
  cache by the owner, or on their word, after they have been admitted. Cargo checks each archive against the lock's
  checksum when it fetches it, and never again: whoever can write to the unpacked sources can change what the build
  scripts and procedural macros run on the owner's machine. So no agent writes to the cargo home that the owner's
  builds read. This rule is held by the owner and the factory, through what each agent's wall lets it write, not by
  `./check`, which cannot see outside the repository.
- **The WebAssembly tests.** An admitted dev-only crate may be compiled into the wasm32 test binaries. The runner
  already refuses a binary with an import section, since it runs each one with an empty import object. So a crate
  that needs the host (wasm-bindgen, js-sys, web-sys, getrandom's `js` feature and the like) cannot run there, by
  construction.
  The binaries are counted exactly as before. A test-only crate must not change how the runner runs or counts:
  libtest stays the harness, and a crate that replaces it needs a decision of its own.
- **Two words, kept apart.** Accepting this entry admits nothing. Each admission is a word of its own, naming its
  packages, and is written in `docs/dependencies.md` with the owner's words and date, the table for what it adds and
  the features each is built with. The change that brings in the first admitted crate creates that file.
- **The first case.** naga 31.0.1, declared with `default-features = false` and `wgsl-in`, as a dev-dependency of
  `rocketfactory-colour`, with the 33 packages in the table above, is put to the owner as an ask of its own, apart
  from accepting this entry.

## Alternatives that lost

- **Dev-only crates need no word.** This is the simplest rule, and a dev-only crate never ships. It lost because
  build scripts and procedural macros run on the machine at every build. That is where an attack on the build would
  land, and the cache only means somebody else agreed to the download.
- **Vendoring the sources into the repository** (`cargo vendor`). Every line of outside code would be reviewable,
  and the build would need no cache. It lost for now because it would commit all 33 packages' sources (naga, two
  versions of syn, hashbrown and the rest) for one test. The vendored sources would also have to be reached through a
  source replacement, either in a `.cargo` folder, which the gate refuses until a decision admits one, or on every
  cargo command. It is the next step if outside crates ever ship in an engine.
- **No outside crates at all, and our own WGSL validator.** It lost on cost and on quality. A validator that matches
  what WebGPU implementations accept is a large project, and naga is the one wgpu and Firefox use.
- **Walling build scripts and procedural macros** (building in a sandbox, or only allowing crates without build-time
  code). It lost because nothing in stable cargo walls them. Every non-trivial crate graph has a procedural macro or a
  build script somewhere. The factory's own walls around agents are the nearest thing to it today.
- **An exact `=` version in `Cargo.toml` as the pin.** It pins only the crate named, not what that crate brings in.
  The lock with `--locked` pins all of them, so the lock is the pin.

## Consequences

- rocketfactory-23 merges only when all of these hold:
  - the owner has admitted naga and its 33 named packages in so many words;
  - naga is declared with `default-features = false`, and the build then shows the features listed above, less
    naga's `default`;
  - it stands on the gate that sees dev-dependencies (this entry's change), and the gate passes there;
  - it creates `docs/dependencies.md` with that admission recorded.
- The gate's sockets and formats checks see dev-dependencies from this entry's change on. The rest is not yet gated.
  Card rocketfactory-27 is a step that holds every `Cargo.lock` in the repository against `docs/dependencies.md`:
  every package not the workspace's own admitted at its version and checksum; every source crates.io with a
  checksum; no `[patch]` or `[replace]`; no `links` key and no native-build crate in the tree. It also keeps a
  canary for a planted dev-dependency, which this change showed only by hand. Until it lands, review holds those
  rules. The cache rule and the source-replacement rule outside the repository are never the gate's: the owner and
  the factory hold them.
- Each new outside crate costs an ask and a table. That is slower than adding a line, on purpose.
- A crate may come in to be compiled into an engine only by this same word. The engine's own rules still apply to it:
  no network, no format guessing, and C only behind wasmtime.
