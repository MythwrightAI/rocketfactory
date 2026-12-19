# rocketfactory

rocketfactory is a Rust compute layer for image, vector, text, media, and audio engines. It runs headless natively and
as WebAssembly, while host applications provide presentation and orchestration. It is not an editor, a device driver,
a network service, or a published compatibility package.

## Status

The workspace is version `0.1.0`, unpublished, and currently delivers first milestones rather than a release artifact.
Core values, limits, format identification, requests, handles, and refusal sentences work on native Rust and
`wasm32-unknown-unknown` without threads or shared memory. Colour, raster, paint, selection, timeline, vector, font
reading and audio mixing are implemented to their current planned scopes. Font variations are landed; OpenType layout and
shaping remain in progress. Audio playback, browser output, and broader media export remain unfinished.

The readers accept bounded PNG, TIFF, layered-document, timeline, SVG, OTIO, font, and MP4-container inputs according
to their format lists. The MP4 reader reads its container tables, not compressed media payloads. The GPU crate runs WGSL
against matching CPU reference calculations on software adapters. The session, native host, WebAssembly worker, and image-editor page are
available for the existing image path. No native audio device, arbitrary codec, network access, shared memory, or
binary compatibility promise is provided.

## Requirements and relationships

Builds require Git, Python 3.11 or later, stable Rust with the `wasm32-unknown-unknown` target, `jq`, Node.js 22 or later,
cached crates, and a software GPU adapter for GPU tests. Cargo runs offline and locked; no package is fetched by the
repository. Exact gate tool versions, GPU requirements, and the macOS limitation are in [AGENTS.md](AGENTS.md#the-workspace-and-its-gate).
The browser page also uses moon glass sources and a local copy of the tools pinned in `package-lock.json`. rocketfactory is used by host applications
and visual adapters; it does not own their UI, project orchestration, credentials, or devices.

Outside dependencies and their exact admissions are recorded in [docs/dependencies.md](docs/dependencies.md). The
architecture and layer rules are in [docs/spec.md](docs/spec.md), and the design record is indexed in
[docs/decisions/README.md](docs/decisions/README.md).

## Build, check, and first use

Warning: run these commands from a clean checkout. The full test suite includes GPU tests and may exceed a small
machine's memory. The repository never installs or downloads dependencies.

```text
cargo test --offline --locked -p rocketfactory-core
```

A successful first run ends with `test result: ok`. Cargo exits when the tests finish; it starts no persistent service.

To inspect the handle manifest after building the CLI, run:

```text
cargo run --offline --locked -p rocketfactory-cli -- handles
```

Success begins with a comment and `manifest = 1`, followed by 36 `[[handle]]` entries. This command also exits on
completion.

For the source gate and the complete gate, run:

```text
./check --fast
./check
```

`./check --fast` ends with `check passed`; `./check` ends with `check passed` when native, WebAssembly, and browser
steps all pass. Both commands exit without leaving a service. The complete gate needs a
lot of memory: on a machine short of it, it has not been run to its end.

For the page, put moon glass beside this checkout or set `ROCKETFACTORY_MOONGLASS` to its absolute path.
From a moon glass checkout with matching packages and its offline copy script, fill this checkout once.
The script resolves its destination relative to its own location, so run a copy here.

```sh
moon=${ROCKETFACTORY_MOONGLASS:-../moonglass}
mkdir -p target
cp "$moon/scripts/fill-node-modules.mjs" target/
node target/fill-node-modules.mjs "$moon/node_modules"
web/build
web/check-build
```

The default is this checkout’s `node_modules`. Set `MOONGLASS_NODE_MODULES` to use another prepared directory
for `web/build`. The regression check clears that override and verifies the local build. To test the page,
run `node web/check.mjs --gpu canvas2d`. Stop the page server with its documented `web/serve --stop` command if you start
`web/serve`; the build and check commands themselves are finite.

## Where to change it next

Start with [docs/spec.md](docs/spec.md), then read the decision that owns the component. Code lives under `crates/`;
the page adapter lives under `web/`; the gate is `./check`. Font contracts and remaining layout work are in
[decision 0030](docs/decisions/0030-fonts-are-read-and-shaped-by-our-own-code.md). Audio and mixer boundaries are in
[decision 0031](docs/decisions/0031-audio-mixed-flat-from-a-stateless-mixer-measured-in-bins.md). Dependency changes
must update [docs/dependencies.md](docs/dependencies.md). The repository's contributor and security rules are in
`AGENTS.md`; its long security and contributor guidance explains the repository's rules.

## Licence

The workspace declares `MIT OR Apache-2.0` in its package metadata. Test fonts and other test data retain the licence
files and notices committed beside them.
