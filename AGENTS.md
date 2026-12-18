# rocketfactory: a guide for agents

How to work on this repository. [README.md](README.md) says what rocketfactory is, [docs/spec.md](docs/spec.md) what
it is to become, and [docs/decisions/](docs/decisions/README.md) what has been decided and why. Read the entries that
touch an area before you propose new structure there. Measured trials chose the language (decision 0003); they live
in a repository of their own now, and `docs/trials-results.md` says what they measured. The workspace and its gate
stand, and the first engine, `rocketfactory-colour`, has colour M1 in two slices. Raster M1 has begun with
`rocketfactory-gpu`, on wgpu, the workspace's first outside dependency (`docs/dependencies.md`), and
`rocketfactory-raster`, its tiles, layer stack and undo (decision 0006). Paint M1 has begun with
`rocketfactory-paint`, a brush engine writing its dabs into raster's layers (decision 0011). Formats M1's writers are
in `rocketfactory-formats` (decision 0020), and its readers in `rocketfactory-readers`, the first parser, let in by
the gate's own fuzzer (decision 0022). Timeline M1 has begun with `rocketfactory-timeline`, an edit list of lengths on
one whole clock (decision 0026).
Vector M1 has begun with `rocketfactory-vector`, its paths in f64; its whole design, booleans and all, is in
docs/decisions/0027-vector-paths-in-f64-and-booleans-by-snap-rounding.md.
Text M1 has begun with `rocketfactory-font`, a parser of our own that reads a font whole before any query, its
TrueType and CFF outlines drawn at read, fuzzed by the gate; the design of text M1, its three crates and the council's
conditions, is decision 0030.
Audio M1 has begun with `rocketfactory-audio`, its blocks, its own arithmetic, loudness after BS.1770-4, its sources
and its resampler, `rocketfactory-mix`, the mixer of a timeline's sequence, its desk and the meters a call is
lent, and `rocketfactory-player`, the native and browser audio boundary. Their whole design is in
docs/decisions/0031-audio-mixed-flat-from-a-stateless-mixer-measured-in-bins.md.

## The workspace and its gate

- A Cargo workspace on stable Rust, edition 2024 (`rust-toolchain.toml`), its crates in `crates/`. Every dependency
  is declared once in the root `Cargo.toml`; a member names it as `{ workspace = true }`. Each crate says what it is
  in `[package.metadata.rocketfactory] role` (`boundary`, `engine`, `parser`, `simd`, `host`, `wasm` or `cli`) and
  stands in a layer (docs/spec.md, The architecture); a crate depends only on lower layers.
- `./check` is the gate: run it before handing work back. `./check --fast` runs the source gates alone. Every cargo
  run is `--offline --locked`: nothing is downloaded.
- What it needs installed: the Rust toolchain `rust-toolchain.toml` names (with its `wasm32-unknown-unknown` target),
  `jq`, Python 3.11 or later (its standard library alone: `tomllib`, which reads every `Cargo.toml` as TOML, and
  `tools/number-decisions`, which the ledger step runs; nothing is installed for it), and Node.js 22 or later
  (checked with 24.15.0). Node 22 is the oldest line still maintained, and the gate refuses an older one or none. Node
  runs three things, and nothing is fetched for it (no npm, no package, no `node_modules`). It runs the WebAssembly test
  binaries, each given an empty import object, so a binary reaches nothing. It runs the audio processor tests in
  `tools/audio-tests.mjs`. And it runs the browser step's runner,
  `tools/browser-tests.mjs`, which does use the network on the machine itself: it serves the tests on 127.0.0.1,
  starts a browser and speaks to it over a local WebSocket.
- And a software GPU adapter, which the GPU tests run every shader on: on Linux, Mesa's llvmpipe through Vulkan
  (lavapipe, in Debian's, Ubuntu's and Fedora's `mesa-vulkan-drivers`); on Windows, WARP, through Direct3D 12, which
  comes with the system. A machine with none fails those tests, each saying so and what to install; none is skipped.
  macOS has no software adapter for Metal, so the gate cannot pass there: the owner accepted that (2026-12-14), and
  `./check` says so in a sentence when it runs on macOS.
- And, for the GPU tests in a browser (decision 0018), two tools the gate never
  fetches. A machine without either fails the `browser` step, saying so in a sentence.
  - **wasm-bindgen's command line**, at the version of the `wasm-bindgen` package in `Cargo.lock` (0.2.130). The
    gate refuses any other. It was installed on the owner's word (2026-12-14), as a tool the gate uses, like node.
  - **Chrome's headless shell, 149.0.7827.55 and no other**, by the owner's word (2026-12-15): `BROWSER_VERSION` in
    `./check`. The runner takes the one `RF_BROWSER` names, else the one in `~/.cache/ms-playwright/rocketfactory/`,
    else Playwright's cache (`RF_BROWSER_LIBS` names folders of libraries it needs), and refuses any other version
    before a test runs, saying the one command that fetches the right one:
    `npx @puppeteer/browsers install chrome-headless-shell@149.0.7827.55 --path ~/.cache/ms-playwright/rocketfactory`.
    A canary asks for another version and must see it refused. `./check --fast` skips the browser step.
  - **A walled lane can see both**: the owner widened what the factory's workers may read (2026-12-15), the cargo
    home's `bin` and `~/.cache/ms-playwright` among it. `./check` passed whole inside the wall
    the same day, the browser step with it, with Chromium's own sandbox not turned off.
- **wgpu's WebGPU backend runs in the browser step** (card rocketfactory-32, decision
  0018). A test binary of `rocketfactory-gpu` links the backend, which imports from the
  browser, so in WebAssembly its binaries run in headless Chromium's software WebGPU (SwiftShader), never under node:
  each built, made a page's module by wasm-bindgen, and each test run in a page of its own by
  `tools/browser-tests.mjs`, which speaks the DevTools protocol over node's own WebSocket. Every shader is held to its
  CPU oracle there at the same bounds as natively. libtest cannot await the browser's loop, so each test of the crate
  is written once in `tests!` (`crates/gpu/tests/browser/mod.rs`): natively a libtest test, and in WebAssembly an
  async function exported to the page. Time is held twice: by a timer in the page, and by one in node around
  everything a page does, which also fails a page that crashes and stops the browser by the PID the runner started it
  with. The step has two canaries, in `crates/gpu/tests/browser_canary.rs`, each failing after one wait on the page's
  loop. One panics, and its words must be read back. The other never yields, and must be ended by node's limit. Both
  must come out failed, counted as two.
- **The browser is kept off the network, as far as flags can.** Its background services are off (component updates,
  sync, metrics, crash reports, pings), and a resolver rule maps every host name to "not found". It uses no proxy
  (`--proxy-server=direct://`; `--no-proxy-server` was tried and did not hold in the headless shell), and is given
  none of the runner's proxy variables. Before any test the runner checks both: `localhost` must not resolve, and a
  name nothing resolves (`rf-proxy-canary.invalid`), asked for while every proxy variable names a trap the runner
  listens on, must not reach the trap and must fail as not resolved (`NAME_NOT_RESOLVED`); any connection to the trap
  in the run fails the step. Every browser the runner launches is checked so, one started again after a page was
  ended among them. The trap proves something only where the browser reads the proxy variables (Linux, outside a
  GNOME or KDE session); where it does not (Windows, or a desktop's own proxy settings), the strict
  `NAME_NOT_RESOLVED` is what shows no proxy took the name. That stops every connection by name. It does not stop a
  connection to a numeric address, which only a page could ask for; the pages served ask for none but 127.0.0.1.
- The WebAssembly tests have a canary, `crates/core/tests/wasm_canary.rs`: a test that always fails, left out of
  `cargo test` (`test = false`) and run by the gate exactly as it runs the others. It must come out failed; if it
  passes, the runner runs nothing (or a failure does not reach its exit status), and the gate fails.
- Each test binary's count of tests is kept in `test-counts`, native (doc tests as the target `doc`), WebAssembly
  under node and WebAssembly in the browser (`browser`, counted by the browser runner as the tests it ran) apart, and
  a binary that runs any other number fails the gate: one that stops running its tests (cfg'd out, ignored, lost) is
  seen, even when everything left passes. A native binary that runs and says no sum of its tests
  (a test target with `harness = false`) cannot be counted, and fails. A WebAssembly test prints nothing, so the runner counts
  for it: it puts an exported counter in the binary, added to on entry to libtest's
  `test::__rust_begin_short_backtrace`, once for each test run, and the canary must be counted as one. The gate
  never writes the file: change a count by hand, in the change that adds or removes the tests, and the gate's
  message gives the line to write.
- A browser package's binary must run in the browser every test it runs natively, but for those a `native-only` line
  of `test-counts` counts and gives a reason for (`native-only <package> <target> <count> <why>`): a test left out of
  `tests!` would be skipped in the browser with no word, so the gate holds the two counts to each other. Today that is
  the viewer's 15 budgeted tests, which need a clock and a device wait a browser lacks here (card rocketfactory-51).
- Decision 0031 adds two counted JavaScript suites, five Node processor cases and one browser-only audio output test.
  Each runner must first catch a wrong sample. Rust parity remains unchanged.
- Its last line but one is the build-times line, `build-times: fmt=0.1s ... total=0.8s`: each step's time and the
  whole, the same shape every run, for a pipeline step to read. Hand it back with the check's output.

## Security

Mythwright is the only authority (its decision 0043): it alone decides who may do what. rocketfactory is a compute
layer, and holds nothing: no credential, no session, no key, and no rule of its own about who may do what.

- **What it exposes.** Its engines read files from anywhere: pictures, documents, media and fonts. They run as a
  library, a command line, WebAssembly in a browser's worker, and a native host spoken to over its own pipes.
- **Every file is hostile.** A parser is where an attack lands, so every read is bounded by what remains, and each
  format declares its limits of memory, depth and time. A file past a limit is refused in a sentence, never half read.
- **C and foreign codecs: isolated, for good.** A codec written in C, or reached through a foreign interface, can be
  made to run what a file says, so it is isolated permanently, not only until it is fuzzed. Portable C is compiled to
  WebAssembly and run under wasmtime, capped by default in memory, fuel and time; the system's own codecs run in the
  helper below.
- **Safe Rust parsers: no wasmtime.** A parser of ours with no `unsafe` and no foreign interface can be made to take
  memory or time, not to run a file's code (decision 0022).
  - Inside, it is held by limits checked before anything is allocated, by work bounded by the file's own size, and by
    the gate's fuzzer, natively and in WebAssembly. It has no clock: `Limits::cpu` is the host's to hold.
  - A browser's worker, or a command that runs once, is boundary enough: each can be ended and loses nothing else.
  - In the long-lived native host, a file from outside is read in a process of its own, its memory and time capped,
    which can be ended without the host. Until that process exists, the host opens none.
- **The system's codecs in a sandboxed helper.** The system's own media codecs and hardware decoding cannot become
  WebAssembly. They run only in a separate helper process the system sandboxes: seccomp and rlimits on Linux, a Job
  Object or AppContainer on Windows, Seatbelt on macOS. Input is handed to it as file descriptors.
- **Limits before allocation.** What a file decodes to is limited before anything is allocated: pixel count, layers,
  frames, tiles, decompressed bytes and the complexity of a colour profile. Time on the processor is declared beside
  them, for the host that runs the read to hold.
- **An allowlist of formats.** Only formats on an explicit allowlist are read, each known by its magic bytes, never
  by its extension or media type, and none is guessed at by probing. SVG and metadata are stripped of anything
  active before they go further: scripts, external entities and addresses.
- **Fuzzing from the start.** Each parser of our own gets the gate's fuzzer and a kept corpus with its first commit,
  and every crash found becomes a test. A parser not yet fuzzed never reads a file from outside. The gate's fuzzer is
  written in the repository, seeded and structure-aware, and runs a fixed budget a format natively and in WebAssembly
  (decision 0022). A fuzzing tool from outside (cargo-fuzz, overnight) is
  fetched only with the owner's word, and the gate never depends on it.
- **The cost, measured.** What WebAssembly costs in speed is measured for each codec and written beside it. It is
  weighed, never a reason to run a codec unwalled.
- **The graphics driver, in the process.** The GPU rung runs the system's graphics driver inside the engine's
  process: the Vulkan loader and its driver on Linux, Direct3D 12 (and Vulkan) on Windows, Metal on macOS, the
  browser's WebGPU in a worker, unlike the system's codecs, which run in a sandboxed helper. The owner's word,
  2026-12-14: yes.
- **Outside crates from the cargo cache.** Admitted crates are built from the cargo cache, held by the lock's
  checksums, and not vendored into the repository, even those that ship in an engine (wgpu); the owner's word,
  2026-12-14 (`docs/dependencies.md`).
- **No network.** No engine opens a connection or fetches anything. Mythwright runs its work as walled pipeline
  steps, and moonglass shows what it computes; whatever needs a factory goes through them.
- **The native host.** `rocketfactory-host`, a program of its own, is spoken to over its own standard input and
  output alone, on every system (the owner's word, 2026-12-15): nothing listens and no secret is needed, since only
  the process that started it holds the pipes. A request is 16 KiB at most, refused before it is read; it ends when
  its input closes. It holds no authority: it computes what its starter asks.
- **What guards it.** `./check`, which fails on each of these:
  - `unsafe_code` is forbidden by the workspace's lints, which every crate must inherit, and `unsafe` is refused in
    source, everywhere but the explicit-vector crate `rocketfactory-simd` (none yet), whose every unsafe block must
    carry a `SAFETY` comment (clippy's `undocumented_unsafe_blocks`, denied). No lint is silenced in source: any
    `#[allow]` or `#[expect]` fails.
  - A crate whose role is `parser` that the gate's fuzzer does not run (decision
    0022, which superseded the rule that let none in). It names the formats it
    reads (`[package.metadata.rocketfactory] reads`), keeps a seed of each in `fuzz/corpus/<format>/` and every crash
    found in `fuzz/crashes/<format>/`, and has a `fuzz` test binary with a fixed budget of at least 1,000 inputs a
    format (`const BUDGET: usize`) that names every kept file. The test and wasm-test steps run it. Eight canaries,
    each a parser crate with one thing missing, must each be kept out.
  - The allowlist is `rocketfactory-core`'s `format` module, where `identify` is given a file's first bytes and
    nothing else; its tests hold that every format has a signature and that no two signatures overlap. A format there
    is only recognised there; `rocketfactory-readers` joins each to its reader (`read`), told by `identify` alone. The
    gate refuses
    a format told by its extension or media type anywhere, a table of signatures outside that module, and a
    dependency on a crate that guesses formats.
  - A socket anywhere, the native host's included, in source or through a networking crate among the dependencies.
    This holds the crates' Rust sources and their dependencies, what ships. The gate's own tools are not engines: the
    browser step's runner listens on 127.0.0.1 and starts a browser (above), and is held by review.
    tokio counts as one when its `net` feature is on anywhere in the tree, or when cargo cannot say: its sockets are
    all behind `net` (with mio and socket2, refused by name). wgpu brings it without, for one target nothing builds.
  - A `Cargo.lock` that holds what the owner has not admitted (decision 0004). Every lock in the repository is held to
    `docs/dependencies.md`, the workspace's and a tool's own project's (a folder named `target`, and `.git/` and
    `.lanes/`, aside): each outside package must be a row of an admission there, at its name, version and
    checksum, and a lock that has any other fails with the row to write. Its source must be crates.io with a checksum:
    a git source, another registry, a path out of the repository, a `[patch]` and a `[replace]` are refused, in the
    lock and in every `Cargo.toml`. A `Cargo.toml` is read as TOML (Python's `tomllib`), not by patterns, so a key is
    seen as cargo sees it, bare, quoted, dotted or escaped, and a file that is not TOML is refused. Every `path` in
    it, every workspace member, `package.workspace` and `package.build` must stay inside the repository (and out of
    `target`, `.git/` and `.lanes/`). Where cargo is asked, every package with no source must be built from a manifest
    inside the repository, and the lock's project must be its own workspace, whatever brought them in. A crate that
    builds native code (`cc`, `cmake`, `pkg-config`, `bindgen` and the like) is refused, admitted or not, and a
    `links` key unless decision 0005 admits the package by name in that file (asked of cargo for every lock). A Cargo
    project outside the workspace with no lock is refused, and so is a lock in a form the gate does not know line by
    line. A source replacement is not seen here: it lives in cargo's configuration, which the `.cargo` refusal holds
    inside the repository. Its canaries, each a small tree with one thing wrong, must each be refused.
  - A shader left off `rocketfactory-gpu`'s list. Every shader the crates ship is WGSL whose first line names it,
    `// rocketfactory shader: <crate>.<shader>`, and is on `SHADERS` in `crates/gpu/src/shaders.rs`, which that
    crate's tests load on the software device (`create_shader_module`) and run against its CPU oracle, within a named
    tolerance, so a shader that does not compile, or computes other than its oracle, fails. Every name a shader gives
    must be on the list, and every name there a shader's; WGSL in a crate's sources outside a named shader is refused;
    and a set of bad sources, kept in `./check`, must each be refused.
  - The build with no threads for WebAssembly (decision 0003) must build, and its tests must pass there too: each test
    binary for wasm32-unknown-unknown is run under node (22 or later, above), and the canary must fail there first;
    the gpu crate's in headless Chromium instead (above), where its own canary must fail first. Every test binary,
    native and WebAssembly, must run the number of tests `test-counts` keeps for it.
    No entry named `.cargo` (a folder, a file or a link, in any case: on macOS and Windows a `.CARGO` or `.Cargo` is
    the same folder cargo opens) is let in anywhere outside `target/`, `.git/` and `.lanes/` until a
    decision admits one: its configuration could change how every build is made (compiler flags that cap lints or
    turn on atomics, a rustc wrapper that undoes `forbid(unsafe_code)`, a runner that lets the tests pass running
    nothing). `.lanes/` holds the factory's lane worktrees, each a checkout of its own that its own `./check` gates;
    the folder itself is not left out: a `.cargo`, `rust-toolchain` or `rust-toolchain.toml` directly in it, which
    cargo or rustup would take for every lane's build, is refused, whether `./check` runs in the main checkout or in a
    lane (where `.lanes/` is the folder above). In a lane, a `.cargo` in the main checkout's root (`../..`), which
    cargo walks up to from every lane, is refused too; the root's `rust-toolchain.toml` is the main checkout's own.
    Folders above the repository, a home's `~/.cargo` among them, are outside what the repository can hold, and the
    gate does not look there: what cargo reads from them is the machine's, not the repository's.
  - `rust-toolchain.toml` held to stable with no path (decision 0003), checked first, before anything runs cargo
    (rustup would build with, and fetch, whatever compiler the file names), and when it is refused nothing else runs.
    It is a file at the root, not a link, in a form the gate knows line by line: `[toolchain]` alone, holding
    `channel = "stable"` once and at most `components`, `targets` (each on one line) and `profile`. A `path`, another
    channel or a pinned version, a quoted or dotted key, another table, and any other toolchain file (a
    `rust-toolchain` beside it, or either in a folder below, in any case) outside `target/`, `.git/` and `.lanes/` are
    refused. A set of bad files, kept in `./check`, must each be refused, as the WebAssembly canary must fail.
  - An absolute path into a home folder (Linux's, root's, macOS's, or a Windows user's, by drive letter or through
    WSL's drive mounts) or a scratch folder, in any file of the repository (tracked, or untracked and not ignored):
    rocketfactory is written as if public, and names no folder of one machine. A script or a written command finds the
    repository from its own place and takes what is outside it from an environment variable (the decisions' commands:
    `RF_CAPPED`, `RF_ZIGBUILD`, `RF_WINDOWS_SCRATCH`), with no machine's default, failing in a sentence where it is
    needed and unset. The browser step's `RF_BROWSER` falls back to Playwright's cache, found from the home folder the
    system names, never a path written down.
  - Also: rustfmt, clippy with `-D warnings`, the tests, 1,000 lines a file and 25,000 a crate, the layers, and the
    decisions ledger (entries numbered with no gap, each with its sections, and its status and date as the index has
    them). In a lane, a new entry is a draft, `next-<words>.md`, checked whole but for its number and named by its
    token alone, wherever it stands in any file git carries, code included (a link may not name it, nor a binary file
    the lane's own draft);
    an entry may be superseded by a draft there. Landing runs
    `tools/number-decisions`, which gives each draft the next free number and rewrites its every name. Main holds no
    draft and names none in text or in a link (a binary file, which may hold one by chance, is spared), and the
    ledger's canaries hold all of this (decision 0016).
  The dependency checks look at every target and every kind of edge, so a dependency built only for WebAssembly or one
  system is seen, and so is a dev-dependency (decision 0004); and they fail when `cargo tree` itself fails. The
  formats and sockets steps each keep a canary for it: a dev-dependency named `mime`, and one named `mio`, planted in
  a scratch workspace, which the step's own check must refuse. The source gates match patterns, not meaning: they
  catch the plain forms and are no proof. The locks step is the exception for what it reads: a lock in the one form
  cargo writes, line by line, and a manifest as TOML. Each limit a format declares (`Limits`) is checked by its
  parser, which the review of each parser holds.
