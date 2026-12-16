# Engines for professional editors: a spec to decide from

The goal, set by the owner on 2026-12-13: professional image, video and vector editors are to be buildable on moonglass, Mythwright and ArgoFab, with heavy engines as building blocks, so
an agent can "see some of the tool handles and put them together in a way that makes sense". This page proposes how.
Nothing was built, fetched or installed to write it. **(uncertain)** marks what I know from memory and did not check.

## Decide

| # | Question | Recommendation | Owner's word |
|---|---|---|---|
| a | Where the engines live | **A separate repository**: one Rust workspace, a crate per engine, built native and to WASM, every engine usable headless. Not inside moonglass. Reasons below. | |
| b | Working name | **rocketfactory** (raw material fired into finished pieces; a short command, `rocketfactory render`), **lathe**, or **tessera** (a mosaic's tile; the engines are tiles all the way down). Each to be checked for collisions before going public. | |
| c | Crates that must be fetched | **Named per card.** A card lists each crate with version, licence, transitive count and why it is not written here; the owner's yes covers that list only, and anything else stops and asks. A licence gate (MIT, Apache-2.0, BSD, ISC, Zlib) fails on anything else. | |
| d | Codecs and patents | **System codecs only**: WebCodecs in a browser, Media Foundation on Windows, AVFoundation on macOS, VA-API on Linux, with Argo's operator-installed FFmpeg as a child process for the rest. No bundled H.264, HEVC or AAC encoder, ever. | |
| e | Order | **Raster and colour, then vector and text, then media.** The first demo is a focused photo editor on moonglass's image template. | |

**Why separate (a).**
- **0008 says moonglass is primitives, not an engine.** It holds the ladder, a small honest shared surface and the
  tiers, and names one engine hosted "behind the one surface interface; its backends are its own ladder, on its own
  canvas". carmack-canvas held that slot until 2026-12-12; the engines repository takes it.
- It does not reopen carmack-canvas. The engines hold no viewport, chrome, dock or scene: they compute pixels, curves,
  glyphs and frames, and hand textures to a moonglass surface. The visual layer stays moonglass's, as the owner said.
- **They must run with no page.** Mythwright pipelines, linked devices and agents run them as `rocketfactory render …` with no
  DOM. A Dear ImGui recipe from ArgoFab could use them too, with no moonglass at all.
- **Toolchain and gates.** moonglass is TypeScript checked by `tsc` and node; its one Rust crate (`desktop/`, 1,956
  lines) is a thin window. Engines are roughly 100,000 lines of Rust for the first milestones alone, needing cargo, a
  WASM target, fuzzing of PSD and PDF parsers, and their own build budget. Inside, they would outweigh moonglass's
  31,060 lines three times over.
- Mythwright's ceilings (25,000 lines a crate, 1,000 a file) fit a crate per engine. The repository keeps the same
  discipline: a decisions ledger, a layers gate, an offline gate, build times by `mw emit` into a pipeline.
- **The cost.** It is a third repository to keep in step: moonglass pins a version, as ArgoFab's `checked-with.toml`
  pins moonglass. moonglass gets one new decision, "engines are hosted as surfaces", citing 0008's clause.

## What Argo gives, measured

From `~/argo-src` at `5fdf594` (2026-10-13, MIT OR Apache-2.0). Lines are `wc -l` of `.rs` (src in brackets); tests
are `#[test]` counts. Argo has no correctness CI, and its suite has not been run here **(assumed green)**. Running it
once, from a copy under `target/`, never in `~/argo-src`, is the first task of M1.

| Crate | Lines (src) | Tests | What is there | Gaps to the professional bar | Ports as is | Redesigned |
|---|---|---|---|---|---|---|
| argo-raster | 17,119 (13,211) | 220 | Sparse copy-on-write 256² tiles; linear straight-alpha f32 RGBA; 17 blend modes; brush with pressure curves, taper, spacing carried across segments; ~14 adjustment fields (levels, curves, HSL, balance, vibrance, shadows and highlights, gradient map…); blur, motion, radial, sharpen, grain, denoise, lens, resample; a lazy field tree asked by region and scale | CPU per-pixel loops; f32 only (16 bytes a pixel, 1 GiB per 8k² layer); no mip levels, no swap; no tilt, rotation or smudge | Tile keys and copy-on-write, blend maths as the CPU oracle, brush spacing, pressure-curve validation, the named tolerances (`EXACT`, `F16`, `GPU`) | Storage per format (u8, u16, f16, f32), mip pyramid, GPU tile cache, every op as a WGSL pass plus its CPU oracle |
| argo-colour | 3,531 (1,466) | 15 | ICC over lcms2: validated profiles, typed transforms, intents, Lab, ΔE2000, gamut alarm, import policy, fail-closed error codes | lcms2 is C, awkward in WASM; no OCIO or ACES; no GPU display LUT | Its three rules (linear working space, alpha never a channel, stable error codes) and its fixtures | A pure-Rust CMM for WASM (moxcms 0.8.1 is in the cargo cache), the display transform as a 3D LUT on the GPU |
| argo-vector | 7,487 (6,882) | 76 | f32 cubic paths, scenes, a signed-area CPU filler (font-rs's method), fixed-width strokes, SVG in through usvg, an EPS reader, patterns, tracing | No booleans, joins, dashes or variable width; no GPU renderer; f32 curves | The filler as a reference, SVG import, EPS reader | Curves of our own in f64 (offsets, stroke expansion), booleans, a GPU renderer |
| argo-text | 9,258 (6,214) | 86 | Shaping through cosmic-text 0.19 (harfrust, bidi, UAX #14), cluster-atomic font fallback, vertical layout, text on a path, outlines to vector | No paragraph composer, hyphenation, area text threading or feature UI | Nearly all of it | Layout for area text and threads; Knuth-Plass |
| argo-media | 10,822 (9,705) | 161 | A decoder trait and registry, a WAV reader by hand, FFmpeg as a probed child process, frames addressed by instant (correct for variable rate), a timeline (1,066), encode (741), raw development (rawler, optional) | No in-process or hardware decode, no system codecs, no proxies, no frame cache | The boundary, the probe, instant addressing, the argv-asserting tests | Backends for WebCodecs, Media Foundation, AVFoundation, VA-API |
| argo-audio | 3,665 | 55 | Audio as fields asked by time range and rate; trims, ratios, nesting | No mixer, meters, DSP or output | The request shape and timing | Mixer, loudness, output |
| argo-gpu | 7,252 (6,170) | 41 | wgpu 30: presentation, an experimental compositor (field tree to passes in `Rgba32Float`, held to the CPU within F16), monitor colour (2,100) | No WASM (dropped), leaves re-sampled on every pan, "not fast" by its own word | The oracle harness and display colour | A GPU-first compositor |
| argo-core | 11,675 (8,382) | 134 | A DAG, values, a node registry, evaluation; `RationalTime` and spans (`time.rs` 2,153); keyframes (698); expressions | Nothing an engine needs that is missing | `RationalTime`, `ContentHash`, keyframes | The graph stays Argo's; engines take values, not the graph |
| argo-editor formats | psd 3,803; pdf 5,836 | (in 1,718) | PSD read via ag-psd 0.3.0 inside three walls (type boundary, memory limits, panic firewall); a PDF writer by hand (pixels, trim, bleed, crop marks) | No PSD write; PDF holds pixels, not vectors; no PDF read | The PSD facade and its walls; the PDF object writer | Vector PDF with subset fonts |

Engine-relevant Argo: **70,809 lines and 788 tests** in eight crates, plus 9,639 lines of PSD and PDF. argo-mesh
(37,357) waits for a 3D product. Already cached for offline builds: kurbo, harfrust, skrifa, read-fonts, swash,
cosmic-text, lcms2, moxcms, tiny-skia, usvg and resvg, wgpu and naga 30, ag-psd, rawler, png, tiff, image, half,
rayon, wasm-bindgen, web-sys. Not cached: vello, any boolean crate, symphonia, an MP4 demuxer, pdf-writer, cpal.

## The capability map

Sizes are new Rust lines beyond what is ported: S under 3k, M 3k to 10k, L 10k to 30k, XL over 30k. moonglass today
has the `image-editor` and `video-editor` templates (4,124 lines, 2D canvas, placeholder behaviour), the GPU ladder
(`src/gpu`, ~1,400), an effects example (exposure, blur, vignette), navigation, frames, registries and commands.

**Professional image editor**

| Capability | Argo has | moonglass has | Missing | Size | Crate |
|---|---|---|---|---|---|
| Tiled 16/32-bit GPU pipeline | f32 COW tiles, CPU; experimental GPU compositor | Ladder, 2D canvas compositing | Per-format tiles, mips, swap to disk or OPFS, a GPU tile cache, a cached composite below the active layer | L | raster |
| Colour management | ICC, intents, ΔE, gamut alarm | none | WASM CMM, display-p3 canvases, soft proof on the GPU, OCIO-style working spaces (ACEScg) | M | colour |
| Layers and masks | In the editor's graph | Layers panel over 2D canvases | An engine layer stack: groups, clipping, pixel and vector masks, smart objects | M | raster |
| Adjustment layers | ~14 CPU fields | 11 sliders as CSS filters | Each as a WGSL pass with its oracle; channel mixer, selective colour, .cube LUTs | M | raster |
| Brush engine with pressure | Pressure curves, taper, spacing | Dabs on a 2D canvas | Tilt and rotation from PointerEvent, dynamics, textures, smudge and mixing, stabiliser, GPU dabs | L | paint |
| Selections | Some in the editor | Marquee, lasso, wand on 2D | Selection as a mask channel: feather, grow, refine edge, quick mask, transform | M | raster |
| Filters | Blur, sharpen, denoise, lens, grain | Three GPU passes | GPU forms, liquify, patching, camera raw | L | raster |
| PSD | Read (ag-psd behind walls) | none | 16-bit layers, adjustment mapping, write | M | formats |

**Professional video editor**

| Capability | Argo has | moonglass has | Missing | Size | Crate |
|---|---|---|---|---|---|
| Decode | FFmpeg child process, WAV, probe | none | WebCodecs, MF, AVF, VA-API backends; an MP4 and MKV demuxer of our own | L | media |
| Playback | Frames by instant, keyframe seeking | Transport, `SimClock` | Frame cache, audio-driven clock, `importExternalTexture` upload, GOP-aware scrubbing | M | media |
| Proxies | none | none | Proxy jobs as a Mythwright pipeline, relinking | S | media |
| Timeline engine | `RationalTime`, timeline (1,066), retime (479) | A timeline UI of tracks | Ripple, roll, slip, slide, nesting, keyframes, OTIO-shaped interchange | M | timeline |
| Effects | Blend (975); raster effects per frame | Looks, transitions | A per-frame GPU effect graph, transitions, LUT-based grading | M | timeline, raster |
| Audio mix | Fields, trims | Meters (placeholder) | Mixer, pan, EQ, compressor, R128 loudness, AudioWorklet or native output | M | audio |
| Export | Encode through FFmpeg | none | WebCodecs encode and an MP4 muxer; MF and AVF encode; segmented render over devices | M | media |
| Captions | Text shaping | none | SRT and WebVTT in and out, styled burn-in | S | timeline, text |

**Professional vector editor**

| Capability | Argo has | moonglass has | Missing | Size | Crate |
|---|---|---|---|---|---|
| Béziers | f32 cubics, anchors | Selection handles | f64 curves of our own, arc length, nearest point, offsets | S | vector |
| Booleans | none | none | Robust union, intersect, subtract, exclude on thousands of segments | M | vector |
| Strokes | Fixed width | none | Joins, caps, dashes, variable width, outline stroke | M | vector |
| Rendering | CPU filler | none | A GPU renderer (Vello's approach) with a CPU fallback | L | vector |
| Text shaping and layout | Shaping, fallback, vertical, path | Text layer on 2D | Area text, threads, Knuth-Plass, hyphenation, variable axes, features | M | text |
| Symbols | Masters, variants, overrides (1,486) | none | Instances in the engine's scene | S | vector |
| PDF | Pixel PDF writer | none | Vector PDF with subset fonts, PDF/X; reading PDF is XL | L | formats |
| SVG | Import (usvg) | none | Export | S | formats |
| AI | none | none | An `.ai` is a PDF with private data: open its PDF part once PDF reads | M | formats |

## The architecture

**Crates** (layers gate, lower first): `rocketfactory-core` (rects, `RationalTime`, `ContentHash`, requests, the handle
registry) → `colour` → `raster`, `text`, `audio` → `vector` (it fills raster's tiles), `paint`, `timeline` → `media`,
`formats`, `session` (a document's session for a host: commands as data, frames from kept tiles) → `gpu` (wgpu passes,
one WGSL source for native and browser) → `wasm` (bindings, worker protocol), `host` (a native process over its own
pipes) and `cli` (`rocketfactory render`, `rocketfactory export`, `rocketfactory handles`). Every op has a CPU path and
a GPU path held to it within a named tolerance, as Argo's oracle does, so every rung works, slower.

**In moonglass, in a browser.** The engine runs as WASM in a dedicated worker with an `OffscreenCanvas`, so panels
never wait on it. It is a surface behind moonglass's one interface, on its own canvas with its own ladder, per 0008:
WebGPU (compute) for *full*, WebGL2 (fragment passes, vectors filled on the CPU) for *reduced*, the CPU blitted to a
2D canvas for *flat*. It reports its rung, and moonglass picks the tier with `tier(rung)`. Overlays (marching ants,
handles, guides) are moonglass's, on a canvas stacked above, as 0008 allows. Commands go to the worker as data; tiles
cross in `SharedArrayBuffer`, which needs cross-origin isolation (COOP and COEP headers on `serve` and `--dist`).

**In the desktop window.** `moonglass-window` is a web view (WebView2, WebKitGTK, WKWebView), so the same WASM runs
there first. Two more steps, each taken only when measured need says so:
1. **A native host**, `rocketfactory-host`, started beside the window and spoken to over its own standard input and output (the owner's word, 2026-12-15), for heavy work: system codec
   decode and encode, 32-bit filters at full size, export. It sends preview-sized results.
2. **A native viewport**: a wgpu surface in the window under a transparent web view. Fastest, and specific to each
   system. Needed where the web view lacks WebGPU: WebKitGTK may not have it **(uncertain)**; WebView2 has it.

**In Mythwright.**
- **Render and export jobs are pipelines.** A pipeline step runs `rocketfactory render doc --range a..b` behind the wall. A
  blueprint splits a timeline into closed-GOP segments, sends steps with `device:` to linked devices (the gateway's
  `run_action`; turns on linked devices are card 1364), gathers them and joins them by remuxing, with no re-encode.
  Proxies are the same, triggered by an import's event. Each job is events and is measured.
- **Large assets.** Mythwright has no store for them today. Proposed (a card): content-addressed chunks (tiles, media
  chunks) under a project, a document version as a manifest of hashes, git keeping only manifests, chunks carried
  between linked devices over the link. Argo's `.argo` already refers to resources by content hash.
- **Commands, through card 1382.** Each engine's handles become a workspace's commands, `mw <workspace>
  raster.adjust.curves …`, its MCP tools (schema from the parameters) and HTTP routes. Each is scoped as finely as
  possible, an event, measured.

**How agents see the handles.** Every engine registers its tools, adjustments, filters, commands and nodes as data
in core's handle registry, which writes them out as a manifest: TOML from `rocketfactory handles`, the same tree as
JSON from `rocketfactory handles --json` (`{"manifest": 1, "handle": [...]}`), and later from the WASM module at
load. This is what `crates/core/src/handle` writes for one handle, byte for byte:

```toml
# The handles rocketfactory's engines offer (docs/spec.md, How agents see the handles).
manifest = 1

[[handle]]
id = "raster.adjust.curves"
kind = "adjustment"
title = "Curves"
summary = "Remaps each channel's tones through a curve."
takes = [
  { name = "layer", type = "raster.layer" },
  { name = "selection", type = "raster.selection", optional = true },
]
gives = "raster.layer"
params = [
  { name = "points", label = "Points", type = "curve", default = [[0.0, 0.0], [1.0, 1.0]] },
  { name = "channel", label = "Channel", type = "choice", of = ["rgb", "r", "g", "b"], default = "rgb" },
]
rungs = ["webgpu", "webgl2", "cpu"]
cost = "per-pixel"
undo = "step"
cases = ["cases/curves-s.toml"]
```

- `manifest` is the version of this shape; a reader refuses one it does not know. Handles come in the order of their
  ids, so the same handles are the same bytes, and the JSON form's content hash says whether two builds offer the same.
- `id` is stable and namespaced, never a label: two or more words joined by dots, at most 96 bytes in all, each word
  of 1 to 64 bytes of `a` to `z`, `0` to `9` and hyphens, starting with a letter and not ending in a hyphen
  (`raster.adjust.curves`, `vector.boolean.union-2`). `kind` is one of `tool`, `adjustment`, `filter`, `command` or
  `node`. `title` is what a person reads in a palette, `summary` one sentence for the `?` sheet and for an agent.
- `takes` is the values it takes, in order, each a port with a `name`, the namespaced `type` it accepts, and
  `optional = true` when it may be left unjoined. `gives` is the kind of value it gives, and is left out when it gives
  none.
- `params` each have a `name`, a `label` and a `type`, with a `default` of that type: `scalar` (with `min`, `max` and
  `step`), `bool`, `text`, `choice` (with its words in `of`, its default one of them), `colour` (four linear,
  straight-alpha numbers), `curve` (its points as `[x, y]` pairs) or `time` (a rational, `"1001/24000"`).
- `rungs` is where it runs: `webgpu`, `webgl2`, `cpu`, and always `cpu`, the oracle the others are held to. `cost`
  is what its work grows with, for a scheduler and an agent to weigh: `constant`, `per-pixel`, `per-sample`,
  `per-frame`, `per-segment`, `per-glyph` or `per-byte`. `undo` is where its undo step falls: `none`, `step` or
  `gesture`. `cases` are golden inputs and outputs, the oracle's, as paths relative to the engine's crate.
- A handle is checked when it is registered, not when it is used, and refused in a sentence if any of this does not
  hold, so whatever is in a manifest is well formed.

moonglass registers each handle as a command (palette, keymap, `?` sheet), draws its parameters with `props.ts`, and
puts tools on the rail. ArgoFab's templates list handle ids where they now list names (`adjustments: [...]`), and its
agent reads the manifest to compose an editor. Handles with cases let an agent check what it put together.

## Research worth borrowing

Licence decides whether code can come or only ideas. Code is taken only under MIT, Apache-2.0, BSD, ISC or Zlib.

| Project or paper | What to learn | Licence | Use |
|---|---|---|---|
| GEGL and babl (GIMP) | Tiles with a cache and swap, mipmap levels, pixel formats converted at the edges, ops as a graph processed in chunks | LGPL-3 (GEGL), GPL-3 (GIMP) | Ideas |
| Krita | Brush engines and sensors (pressure, tilt, rotation, speed, fade) on curves; colour smudge; tiled storage with COW and mipmaps | GPL-3 | Ideas |
| libmypaint | Brush inputs and settings as a table, a well-tested dab model | ISC **(uncertain)** | Code possible |
| Skia | PathOps booleans, GPU path rendering, a strict pixel test suite | BSD-3 | Code possible, with notice |
| Vello (Linebender) | 2D rendering in GPU compute (prefix sums, binning, sparse strips); a CPU and hybrid version for weaker rungs **(uncertain maturity)** | Apache-2.0 or MIT | Code, per card |
| kurbo | Curves in f64, arc length, offsets, stroke expansion; Levien and Uguray, *GPU-friendly stroke expansion* (HPG 2024) | Apache-2.0 or MIT | Ideas: vector's curves are our own (its decision says why) |
| HarfBuzz, rustybuzz, harfrust, fontations, parley | Shaping, font reading, rich layout | MIT; Apache-2.0 or MIT | harfrust and skrifa cached; HarfBuzz as ideas |
| Knuth and Plass (1981), Liang's hyphenation | The paragraph composer professional layout tools offer | Papers; pattern files vary **(uncertain)** | Ideas, patterns per card |
| Little CMS; moxcms | ICC transforms, intents, black point compensation | MIT; Apache or BSD **(uncertain)** | Code |
| OpenColorIO v2, ACES | Working spaces as config; a processor compiled to shader text and LUT textures | BSD-3 | Ideas, config format |
| Blender VSE | Strips, proxies, prefetch and a frame cache | GPL | Ideas |
| Olive | A node graph per frame, a render cache keyed by hash | GPL-3 | Ideas |
| MLT (Kdenlive, Shotcut) | Producers, filters, transitions and consumers as a pipeline | LGPL-2.1 | Ideas |
| OpenTimelineIO | The timeline interchange schema | Apache-2.0 | Schema and code |
| WebCodecs, WebGPU (W3C) | `VideoDecoder` and `VideoEncoder`, `importExternalTexture`, `AudioDecoder` | Specifications | The browser's backend |
| mp4box.js | MP4 demux and mux in the browser | BSD-3 | Ideas or code |
| PatchMatch (Barnes et al., 2009) | Patching (filling or repairing an area from the image around it) | Paper; patents may apply **(uncertain)** | Ideas after a legal look |
| Local Laplacian filters (Paris et al., 2011; Aubry et al., 2014), bilateral grid (Chen et al., 2007), guided filter (He et al., 2010) | Clarity, local tone, refine edge | Papers | Ideas |
| Halide | Separating an algorithm from its schedule: tile, fuse, vectorise | MIT | Ideas |
| The published PSD specification, psd-tools, ag-psd | PSD layers, effects, adjustments | Published spec; MIT | Code behind Argo's walls |
| rawler (dnglab) | Camera raw decoding | LGPL-2.1 **(uncertain)** | Only behind a process boundary, or ideas |

## Pieces and sizes

Sizes are lines of Rust, against the Argo lines each ports. Time is not estimated.

| Milestone | What it proves | Ports from Argo | New | Total |
|---|---|---|---|---|
| core M1 | Values, `RationalTime`, the handle registry, the manifest, `rocketfactory handles` | ~3k | ~2k | ~5k |
| colour M1 | ICC transforms native and in WASM under Argo's rules; linear sRGB, P3, Rec.2020 and ACEScg working spaces; the display as a 45³ GPU LUT onto a display-p3 canvas, reaching its whole gamut (rocketfactory-16); soft proof with gamut alarm; ΔE2000 held to Argo's fixtures | ~2.5k of 3,531 | ~3k | ~5.5k |
| raster M1 | A tiled 16-bit layer stack with the 17 blend modes, groups, masks, and three adjustment layers (levels, curves, hue and saturation), GPU-composited, 60 fps pan and zoom at 8k×8k with 20 layers on WebGPU and native, the CPU oracle within F16 | ~5k of 17,119 | ~8k | ~13k |
| paint M1 | A brush with pressure and tilt from `PointerEvent`, spacing, dynamics curves, flow, eraser, smudge; GPU dabs within one frame of input | ~2.5k of 3,208 | ~5k | ~7.5k |
| selection M1 | A mask channel: marquee, lasso, wand, feather, grow, invert, transform | ~0.5k | ~3.5k | ~4k |
| host M1 | The WASM worker, the surface adapter for moonglass, the native host over its own standard input and output | 0 | ~5k (2k of it TypeScript) | ~5k |
| vector M1 | paths in f64, the curves our own; strokes with joins, caps and dashes; booleans on 10k-segment paths; Argo's filler into tiles; SVG in and out | ~3k of 7,487 | ~9k | ~12k |
| text M1 | Shaping, fallback, bidi, vertical, point and area text, features and variable axes, outlines to vector | ~6k of 9,258 | ~3k | ~9k |
| formats M1 | PSD read with 16-bit layers into the stack, PSD write of pixel layers, PNG and TIFF; vector PDF write follows as M2 | ~3.5k of 3,803 (PSD) | ~4.5k | ~8k |
| media M1 | Argo's boundary; WebCodecs and Media Foundation backends; our own MP4 demuxer; 4K H.264 at 30 fps with frame-exact seek | ~5k of 10,822 | ~8k | ~13k |
| timeline M1 | Tracks, ripple, roll, slip, slide, nesting, keyframes, OTIO-shaped JSON | ~3k | ~5k | ~8k |
| audio M1 | A mixer with gain, pan, mute, solo, meters and R128 loudness; resampling; AudioWorklet output | ~2.5k of 3,665 | ~5k | ~7.5k |
| export M1 | WebCodecs encode and an MP4 muxer; MF encode; a segmented render as a Mythwright pipeline over linked devices | ~1k | ~5k | ~6k |

All M1s come to **~104k lines, ~38k of them ported from Argo**. Depth past M1 (liquify, patching, camera
raw, more filters, vector PDF and PDF read, proxies, grading, captions) is another **~100k to 150k**.

**First end-to-end demo: a focused photo editor** on moonglass's `image-editor` template, with no Darkroom shader. It
needs core, colour, raster and host M1, PSD read and selection (~38k lines in all, ~2k of TypeScript in the template):
- open a 16-bit TIFF or PSD, or an 8k PNG, colour-managed onto a P3 canvas where the screen has one;
- layers with blend modes and masks, levels, curves and hue and saturation as adjustment layers, a pressure brush and
  a marquee selection, all undoable;
- export a 16-bit TIFF and an sRGB PNG;
- every handle in the palette and the `?` sheet, and the same document rendered headless by `rocketfactory render` as a
  Mythwright pipeline step.

## Risks

- **Licences.** The best references for paint and video (GIMP, Krita, Blender, Olive, MLT) are GPL or LGPL: ideas
  only, written fresh, never read beside the keyboard as a port. rawler is LGPL **(uncertain)** and stays out of
  product builds or behind a process. ag-psd is 33,000 lines its author calls "vibe-coded": it stays inside Argo's
  three walls, and is fuzzed.
- **Patents.** H.264, HEVC and AAC encoders stay with the system. AV1 and VP9 are offered royalty-free, though a pool
  claims patents on them **(uncertain)**. Fedora and some distributions ship VA-API without H.264 and HEVC, so Linux
  falls back to the operator's FFmpeg. Patching may touch existing patents **(uncertain)**:
  a legal look before shipping them. Other companies' product names stay out of anything public: "opens PSD", never a claim of compatibility with another company's product.
- **WASM against native.** Pixel loops in WASM SIMD run perhaps 1.5 to 3 times slower than native AVX2
  **(uncertain)**, and threads need cross-origin isolation, which ArgoFab's sandboxed frame may not allow. GPU work
  costs the same once on the GPU, so the plan is GPU-first in the browser.
- **Browser limits.** WebGL2 has no compute. WebGPU's default largest texture is 8,192 and its storage binding 128 MiB,
  so tiles are required, not optional. WebGPU says nothing of GPU memory, so eviction must be cautious. Its
  16-bit normalised formats are an optional feature **(uncertain)**, so 16-bit integer tiles are converted on upload.
  Half floats hold about 11 bits near white, less than 16-bit integers: a 16-bit document keeps u16 storage.
- **Memory.** wasm32 stops at 4 GiB; Memory64 is in Chrome and Firefox but not Safari **(uncertain)**. One 8k×8k
  layer is 512 MiB at 16 bits: tiles spill to OPFS, and the composite below the active layer is cached.
- **The desktop window on Linux.** WebKitGTK may lack WebGPU **(uncertain)**: there the window drops to WebGL2 until
  the native host or native viewport lands.
- **Argo's state.** Its tests have never run here, it has no correctness CI, and its last commit is two months old.
  Everything ported comes with its tests, run green before it lands.
- **The moat, honestly.** The incumbents' lead is decades of format fidelity (PSD and AI round trips with every feature),
  print (CMYK separations, spot colours, PDF/X), camera raw for thousands of cameras, generative fill, plugins, and
  playback tuned per GPU and codec. The M1s reach the core a professional expects of each product, the demo shows it
  in one, and the long tail is years of work. What we have that the incumbents do not: open source, the browser and native
  from one code, editors composed by agents from handles, and renders spread over a person's own devices. The
  professional core is reachable; the long tail should not be claimed.
- **Handles too fine to compose.** If agents assemble nonsense, handles need preconditions and cases, and templates
  need tested defaults. The first demo is the check.
