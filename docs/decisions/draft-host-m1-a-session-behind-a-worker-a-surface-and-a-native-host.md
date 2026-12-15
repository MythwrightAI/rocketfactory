# draft: A document's session answers commands as data and draws frames, behind a worker, moon glass's surface and a native host

## Status

proposed

## Date

2026-12-15

A draft: it takes the next free number when its lane lands (card rocketfactory-48).

## Context

Card rocketfactory-44 (host M1) asks for:
- rocketfactory in a WebAssembly worker, commands in as data and tiles out;
- a surface adapter that moon glass's image-editor template shows: one canvas, its own device ladder, the kit's marks
  drawn over it;
- the native host over loopback, for the desktop window;
- every handle in the palette and the `?` sheet;
- a first end to end: open an 8k picture, pan and zoom it at 60 frames a second, add a layer and undo it.

Reading files waits for the owner's word on fuzzing (AGENTS.md, Security), so no PNG is read: the engine opens a
test picture it makes itself, gradients and rings over noise. docs/spec.md, The architecture, places the engine in a
dedicated worker with moon glass's surface on its own canvas and ladder (moon glass's decision 0008), and the native
host behind a socket only the person may open, every request carrying a secret (AGENTS.md, Security).

## Decision

- **A session in the raster crate** (`rocketfactory_raster::session`) is what the worker and the native host both run.
  - **Commands are data**: a handle's id and its parameters as `name=value` words, one line, each checked against the
    handle's manifest entry. The first four handles are the raster engine's: `raster.document.open-test-image`,
    `raster.layer.add`, `raster.history.undo` and `raster.history.redo`, registered in `rocketfactory handles` too.
  - **Frames are pixels**: a view drawn from tiles of the composite at mip levels, as raster 5's oracle draws it,
    8-bit sRGB with straight alpha. A tile not made is drawn from the nearest coarser tile kept, or left transparent;
    `make` makes a few more of what a view wants, nearest its middle first.
  - **Tiles are kept** up to a number (256 by default, 192 MiB: each tile's half floats and its pixels as shown),
    the least lately used let go first and children made into their parent before any (decision 0013). A change marks
    the tiles it reaches stale, not gone: a stale tile is drawn until its replacement is made, so an edit never shows
    a hole.
  - **No view is refused for its tile count.** A view whose own tiles would be more than are kept at once (a 4K
    canvas fitting the 8k picture is 260 at level 1) is made a level coarser, or as many as it takes, and drawn from
    there; its frames say how many levels coarser, and are never called sharp. How many tiles are kept is a choice of
    quality and memory, not of which views work.
  - **A command's values are read strictly**: a parameter stepped by whole numbers takes whole numbers, and each is
    given once.
- **The worker** (`crates/wasm`, `web/src/worker.ts`) runs the session as WebAssembly behind wasm-bindgen's exports.
  - It makes tiles for 12 ms, then hands the page a frame if the page drew the last one. The frame's pixels are
    transferred, never copied twice. A view the engine refuses (past its limits) is said on the canvas's foot, and the
    page is never handed an empty frame.
  - Commands, the view and "drawn" go in as plain messages. Nothing reaches outside: no clock in the module, no file,
    no network.
- **The surface** (`web/src/canvas.tsx`) is moon glass's `gpuSurface`: one canvas, acquired on its ladder (WebGPU,
  WebGL2, the 2D canvas), with the rung's badge.
  - The present shader, in the three forms moon glass asks, shows the worker's last frame where its view stands in the
    view now. A pan or a zoom moves at once, and the next frame only sharpens it.
  - moon glass's gestures and keys pan and zoom it (`navigate`, Fit into the room no panel covers). The kit's marks
    (`CanvasMarks`) outline the document on a plane above the canvas that follows the view.
- **The editor** is moon glass's image-editor template's data with rocketfactory's parts: the canvas, Layers and
  History. Every handle of the manifest is a command, in the palette; those the page keys (all four now) are in the
  `?` sheet and a menu, and one it does not know is palette-only.
- **The native host** (`crates/host`, the program `rocketfactory-host`) serves the same session to the process that
  started it.
  - It listens on a Unix socket, mode 0600, in a folder of its own, mode 0700. Its secret is 32 bytes from the
    system's random source, written on its standard output for its starter alone. The folder is named from other
    random bytes: no part of the secret is in the address.
  - Every request carries the secret, compared in time that does not depend on where it differs; a request without
    it is refused and its connection closed. Messages are a four-byte length and that many bytes. A request is at
    most 16 KiB, refused before it is read; a reply at most a frame of 8192 × 4096 pixels.
  - A connection's failure closes that connection alone: a peer gone mid-message, a request too long, or a peer
    that shows no secret within two seconds (once shown, the starter may pause as long as it likes). The host and its
    document go on.
  - It ends when its starter does: its starter holds its standard input open, and when that closes, crashed or not,
    the host takes its socket away and ends, with the document nobody else could reach.
  - It is a program of its own, not `rocketfactory host`: the command line stands beside it in the crates' layers.
    On Windows its pipe is not built: it refuses to start there, in a sentence.
- **The TypeScript is rocketfactory's**, in `web/`, never in moon glass. `web/build` borrows esbuild, preact and
  TypeScript read only from the `node_modules` moon glass's own build borrows, type-checks, and bundles; it runs
  wasm-bindgen's command line, which must be the lock's version, and fetches nothing. `web/check.mjs` is the browser
  check, on moon glass's headless Chromium. Neither is a step of `./check`, which has no browser yet (card
  rocketfactory-32).

**Measured** on this machine (Ryzen 9 7950X, WSL2), 2026-12-15, the 8192 × 8192 test picture.

The worker's engine under node, as WebAssembly: the picture opened in 2.5 s; a level-0 tile made in 1.5 ms; a
1920 × 1080 frame drawn in 8 ms; the whole picture, every level, made in 2.4 s.

In headless Chromium (`web/check.mjs`), a page of 1440 × 900, the canvas under the panels, on each rung's software
device. A frame's time is the gap between one animation frame and the next while the view moves each frame:

| Rung | Opened | Pan at 100%, 120 animation frames: p95, worst; from the worker | Zoom out, 70: p95, worst; from the worker | Zoom in, 70: p95, worst; from the worker | Late (over 18.7 ms) |
|---|---|---|---|---|---|
| WebGPU (SwiftShader) | 2.4 s | 16.8, 16.8 ms; 120 | 16.7, 16.8 ms; 54 | 16.8, 16.8 ms; 43 | 0 of 260 |
| WebGL2 (SwiftShader) | 2.4 s | 16.7, 16.8 ms; 120 | 16.7, 16.8 ms; 54 | 16.7, 16.8 ms; 45 | 0 of 260 |
| Canvas 2D | 2.3 s | 16.7, 16.8 ms; 119 | 16.8, 16.8 ms; 56 | 16.7, 16.8 ms; 44 | 0 of 260 |

- **The figures are the page's cadence**: an animation frame each 16.7 ms, late if it comes more than 2 ms after.
  The worker handed a fresh frame for each of the pan's (119 sharp) and for about two of every three of the zooms',
  the present shader moving the last one meanwhile; the zooms were sharp as they ended. Before these fixes the
  whole picture was sharp 3.7 to 4.4 s after it opened (a2502fa's run); the check now waits first for the opening
  view to be drawn whole.
- **A page of 4200 × 2400** at a pixel ratio of 1 (WebGL2, `--size 4200x2400`): the opening Fit is 16 × 16 level-1
  tiles, more than are kept, and was drawn whole a level coarser, never refused; the check passes. Its animation
  frames took 83 ms at the median there: the software rung presents a canvas of about 9 million pixels, and the
  worker draws each frame on the processor. A large canvas wants the GPU's tiles (decision 0013) or a smaller frame.
- **A layer added and undone** by their keys shows in Layers and History; every handle is in the palette and the `?`
  sheet; every command has keys or is palette-only; no error on the page. On all three rungs.

The native host over its socket (`cargo run --release -p rocketfactory-host --example through`), raster 5's path at
1920 × 1080, tiles made for up to 8 ms and then the frame read back:

| Phase | Frames | A frame read back: p50 | p95 | Sharp |
|---|---|---|---|---|
| pan at 100% | 120 | 5.9 ms | 7.9 ms | 114 |
| zoom out | 35 | 6.5 ms | 12.1 ms | 6 |
| zoom in | 35 | 6.4 ms | 10.4 ms | 8 |

## Alternatives that lost

- **Tiles out, the frame composed on the page.** Each tile a texture, drawn by a pass of its own or a few to a pass.
  moon glass's shared surface clears its target at each pass and offers no copy into part of a texture, so tiles
  would need several full-screen passes a frame, or each rung's own API. A frame drawn in the worker is one texture and
  one pass on every rung, and is the oracle's own nearest lookup.
- **The worker's exports written by hand.** A function exported from WebAssembly needs `#[unsafe(no_mangle)]`, which
  the workspace forbids outside `rocketfactory-simd`. wasm-bindgen's macro writes it in its own expansion, and the
  crate that uses it stays under `forbid(unsafe_code)`. Its command line then writes the JavaScript the module imports.
- **Tiles in a `SharedArrayBuffer`**, as the spec says. It needs cross-origin isolation (COOP and COEP) on every page
  that shows the editor, and ArgoFab's sandboxed frame has no origin to isolate. A frame transferred costs one copy,
  and 4 ms here.
- **wgpu in the worker.** It would composite on the GPU in the browser, but its WebGPU backend is untested until card
  rocketfactory-32 runs it, and the CPU's tiles already keep 60 frames a second on these pictures. It is the next step
  for heavy documents.
- **The native host on TCP over loopback.** Any process of any user on the machine can connect to a TCP port; a Unix
  socket in a folder only the person may open cannot be reached by another user at all. AGENTS.md asks for that.
- **`rocketfactory host` as a command.** The command line and the host are both in the top layer, and neither may use
  the other, so the host is a program of its own.

## Consequences

- **wasm-bindgen is now used directly** by `rocketfactory-wasm`, at the version wgpu brought in (admission 1). The lock
  is unchanged, but it is a new use of an admitted crate, which decision 0004 leaves to the owner: their word is
  asked, and `docs/dependencies.md` says so.
- **What is not built:**
  - the Windows pipe of the native host;
  - the desktop window's bridge to the host (moon glass's window);
  - files read (fuzzing);
  - tiles composited on the GPU in the browser.
- **An edit's region is the stack's.** Adding an empty layer marks the whole picture stale (raster 3's rule counts the
  run below), and the tiles are made again while the old ones stand.
- **The browser figures are from software rungs.** The RTX's are the coordinator's to take, by opening the page with
  `?measure` in the host's browser.
