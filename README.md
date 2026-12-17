# rocketfactory

The compute layer: everything heavy that is not drawing and not orchestration. Image engines (tiled, colour-managed
raster, brushes, filters), vector and text, media (decode, encode, playback, audio), 3D, and file formats, built so
that professional image, video and vector editors can be put together from them.

It sits beside two other projects and knows neither:

- **moonglass** is the visual layer: everything seen and touched. It shows what rocketfactory computes, through thin
  adapters (viewports, workers, GPU presentation).
- **Mythwright** is the orchestration: projects, agents, pipelines and devices. It runs rocketfactory's work as jobs,
  for example renders spread over linked devices, and offers its commands to people and agents.

Every engine runs headless as well as in an app: natively (the desktop window, servers, command lines) and in the
browser (WebAssembly), from one source.

The name is a working name (the owner, 2026-12-13: "name may change in the future").

## Status

The language was chosen by trials, not taste (decisions 0002 and 0003: Rust, with explicit
vectors; [results](docs/trials-results.md)). `rocketfactory-core` holds what every engine shares: the allowlist of
formats and their limits; values, `RationalTime`, `ContentHash` and requests; and the handle registry and its
manifest, which `rocketfactory handles` (the `cli` crate) writes out as TOML or, with `--json`, as JSON.
`rocketfactory-colour` is the first engine, with colour M1 in two slices. The first: the linear sRGB, Display P3,
Rec.2020 and ACEScg working spaces, the sRGB, PQ and HLG transfer functions, premultiplied alpha, and Lab with ΔE2000.
The second: ICC transforms in pure Rust between profiles made in code (matrix-shaper RGB, and Argo's synthetic CMYK
press), soft proofing with a gamut alarm, the import policy for untagged images, and the display as a 45³ lookup table
onto a display-p3 canvas for a GPU to sample, which reaches every colour the canvas can show, a working value
below 0 or above 1 among them; a value beyond what the canvas can show is held to that box and then clipped. Both are held to Argo's fixtures, natively and in WebAssembly: the
profiles are Argo's byte for byte, and the transforms give Little CMS 2.19's numbers to the receipt's last decimal.
Reading a profile from a file is a parser, and waits for the fuzzing tool. No engine offers a handle yet, so the
manifest has none.
Raster M1 has begun: `rocketfactory-gpu` acquires a wgpu device (wgpu 31, the first outside dependency, by the owner's
word: [docs/dependencies.md](docs/dependencies.md)), lists every shader the crates ship, and runs each on a software
device against its CPU oracle; the first is the display table, within 1e-5 of `DisplayLut::sample`.
`rocketfactory-raster` holds raster 1: a layer's pixels as copy-on-write tiles of 16-bit words over an unbounded
canvas (half floats in the working space, or a 16-bit document's own integers), a stack of pixel layers with opacity,
fill, visibility and lock as a plain value, undo that keeps only what each step changed, and a CPU oracle of the
composite (decision 0006 gives its shape and what it was measured to cost). Raster 2 adds the 17 blend modes, W3C's
sixteen and add, in the linear working space on premultiplied values, each a CPU oracle and a WGSL function that the
gpu crate's tests hold to it on the software device (decision 0007). Raster 3 adds groups, pass-through and isolated,
nested; 8- and 16-bit masks on layers and groups; and clipping to the layer below, the composite a plan of operations
the CPU and the GPU both run (decision 0008). Raster 4 adds adjustment layers (levels, curves as monotone splines,
and hue and saturation) as entries in the tree, masked and clipped like any layer (decision 0009).
Raster 5 draws the stack for a view on the GPU from a cache of composited tiles at mip levels, invalidated by what
changed, only the tiles in view made and drawn; its frame times are in [the trials' results](docs/trials-results.md)
(decision 0010). Raster 6 makes tiles off the frame, within a budget a frame, the nearest coarser level standing in
until they arrive and the tiles ahead of a pan made first; the composite runs every operation in one dispatch, keeps
the stack's tiles on the device, and composites up to eight tiles a run (decision 0013). Raster 7 lets children made
into their parent go first, so that with the cache full a zoom out and back makes about half the tiles (decision
0014).
`rocketfactory-paint` holds paint M1: a brush fed by pointer samples (pressure, tilt and time), its dabs spaced along
the stroke and shaped by dynamics curves, hardness, opacity and flow; paint, erase and smudge written into a layer as
one undo step, a mask honoured; a CPU oracle for each pixel's arithmetic, and the gpu crate laying a frame's dabs on
the device within a frame of input (decision 0011).

Selection M1 adds a selection beside the stack: a mask channel of the same tiles whose background selects nothing or
everything, the marquees and lassos, the wand, feather, grow, shrink, invert and transform, each with a CPU oracle
and each change an undo step of the document (decision 0012).

`rocketfactory-formats` holds formats M1's writers: PNG in sRGB, 8 or 16 bits; 16-bit TIFF, sRGB or the working
space's linear light, its profile embedded; and the layered document format of pixel layers with their modes, masks
and clipping. Its deflate and checksums are its own, and each writer streams to its destination (decision
0020). `rocketfactory-readers` reads them back, and the
same formats from outside: PNG, 16-bit TIFF and the layered format with 16-bit layers into a stack, every read bounded
and every refusal a sentence, fuzzed in the gate by a fuzzer of its own (decision
0022). It reads a timeline's own document too (decision 0026); SVG, by an allowlist, into a vector drawing or its
picture, naming what it leaves out ([its decision](docs/decisions/0034-svg-read-by-an-allowlist.md)); and an MP4's
container: its tracks and the tables that find each sample, through a source of bytes, no byte of its media read
(decision next-the-mp4-container-read-by-its-tables).

Host M1 puts the engines where people use them. A document's session (`rocketfactory-session`) answers
commands as data, each a handle of the manifest, and draws frames from kept tiles. In a browser it runs as WebAssembly
in a worker (`crates/wasm`), shown by moon glass's image-editor template through a surface on its own device ladder
(`web/`). Beside the desktop window, `rocketfactory-host` serves it to the process that started it, over its own
standard input and output (`crates/host`). In headless Chromium at 1440 × 900 the page's
animation frames keep 60 a second as it pans and zooms the 8k test picture on the 2D canvas, and on WebGL2 while no
other work shares the software GPU's processors. On software WebGPU some are late and some draws skipped, for a cause
not yet known. The worker hands it a fresh frame for most of them; a view whose own tiles are
more than are kept is drawn a level coarser, never refused (decision 0024).
The photo editor's tools are handles of the session: paint's brush, eraser and smudge, a stroke sent as its pointer
samples with their pressure and tilt, and selection's marquee, lasso, wand, feather and invert, each an undo step.
In the page they are moon glass's tools, keyed and in the `?` sheet, the selection's bounds drawn as its marks; a
pen's sample shows about a frame after it came on WebGL2 and the 2D canvas, and later on software WebGPU (decision 0028).
The selection is drawn from a picture the session finds as it changes: marching ants along its edge, or a tinted mask
by Q. Grow, shrink and transform are handles too, the transform set by its box and moon glass's handles; the
polygonal lasso closes on a click on its first point, and a lasso past what a command holds is refused in a sentence
(decision 0029).

`rocketfactory-timeline` begins timeline M1: an edit list as plain values. A track holds clips and gaps with lengths
and no places, on a clock where the sequence's frames and samples are both whole, so nothing overlaps and nothing
drifts. Which frame of which source is on screen is worked out exactly, at mixed rates, backwards, frozen, ramped and
through nested sequences. Every edit is a plain value, made whole or refused in a sentence that says the way out, and
undo keeps the timeline as it was. It is written as a document of its own, exact, one spelling for one timeline, and read
back through the readers; and in the shape of OpenTimelineIO's schema for other tools, what that shape cannot hold
said as it is written and what was not read said as it is read (decision 0026).

`rocketfactory-vector` begins vector M1: paths of lines, quadratics and cubics in f64, checked as they are built, with
their bounds, area, windings, nearest point, length and lines within a tolerance, the same numbers on every machine;
shapes filled into a layer's tiles or a mask, each pixel by the exact area covered, crossings and shared edges too; and
booleans of two paths (union, intersect, subtract, exclude) solved exactly on a grid and answered in the paths' own
curves; strokes as outlines (joins, caps, dashes) and paths grown or shrunk by a distance;
and drawings of shapes and groups, rendered into a layer and written as SVG by `rocketfactory-formats` ([its decision](docs/decisions/0027-vector-paths-in-f64-and-booleans-by-snap-rounding.md)).

Ideas are taken from the owner's earlier project Argo (read only, as contracts, without its history).

## Building and checking

`./check` is the gate (AGENTS.md says what it holds). It needs the Rust toolchain `rust-toolchain.toml` names, with
its `wasm32-unknown-unknown` target; `jq`; Node.js 22 or later (checked with 24.15.0), which runs the WebAssembly
tests; and a software GPU adapter for the GPU tests (Mesa's lavapipe on Linux, WARP on Windows). Nothing is
fetched: every cargo run is `--offline --locked`, and node needs no npm and no package; it only runs the test binaries cargo built, each given nothing to import. A canary test, made to fail, shows the WebAssembly
runner reports a failure; the gate fails if it does not. Each test binary's count of tests is kept in `test-counts`,
and a binary that runs any other number fails the gate, so one that silently stops running its tests is seen. Before
anything runs cargo, `rust-toolchain.toml` is held to stable with no path, as decision 0003 says.

The editor's page is built and checked apart from `./check`, whose browser step runs the GPU tests, not the page.
`web/build` builds it into `web/dist/`: the worker's WebAssembly, wasm-bindgen's JavaScript (its command line at the
lock's version), and the page bundled by esbuild after a type check. It needs moon glass beside this repository, and
borrows esbuild, preact and TypeScript read only from the `node_modules` moon glass's build borrows; nothing is
fetched. `web/check.mjs` runs the end to end in headless Chromium (`--webgpu`, or `--gpu webgl2` or `canvas2d`), and
`web/serve` serves the page on `127.0.0.1:7795`, where `?measure` measures it in any browser. `web/check-files.mjs` checks
opening and exporting alone, with files it makes from the readers' seeds; given `--cost DIR`, it times each file in DIR
opened and the largest exports, with the memory each took.
