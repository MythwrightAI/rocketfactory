# 0024: A document's session answers commands as data and draws frames, behind a worker, moon glass's surface and a native host

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-44 (host M1) asks for:
- rocketfactory in a WebAssembly worker, commands in as data and tiles out;
- a surface adapter that moon glass's image-editor template shows: one canvas, its own device ladder, the kit's marks
  drawn over it;
- the native host over loopback, for the desktop window;
- every handle in the palette and the `?` sheet;
- a first end to end: open an 8k picture, pan and zoom it at 60 frames a second, add a layer and undo it.

The readers (decision 0022) landed after this was built and are not wired into the session, so no file is read: the
engine opens a test picture it makes itself, gradients and rings over noise. docs/spec.md, The architecture, places the engine in a
dedicated worker with moon glass's surface on its own canvas and ladder (moon glass's decision 0008). AGENTS.md's
Security asked for the native host behind a socket only the person may open, every request carrying a secret; the
owner chose otherwise once it was built (below).

## Decision

- **A session** is what the worker and the native host both run. It was a module of the raster crate; card
  rocketfactory-49 made it a crate of its own, `rocketfactory-session`, to use paint (decision next-a-stroke-is-its-pointer-samples-and-the-tools-are-session-handles).
  - **Commands are data**: a handle's id and its parameters as `name=value` words, one line, each checked against the
    handle's manifest entry. The first four handles are the raster engine's: `raster.document.open-test-image`,
    `raster.layer.add`, `raster.history.undo` and `raster.history.redo`, registered in `rocketfactory handles` too.
  - **Frames are pixels**: a view drawn from tiles of the composite at mip levels, as raster 5's oracle draws it,
    8-bit sRGB with straight alpha. A tile not made is drawn from the nearest coarser tile kept, or left transparent;
    `make` makes a few more of what a view wants, nearest its middle first.
  - **Tiles are kept** up to a number (256 by default, 192 MiB: each tile's half floats and its pixels as shown),
    the least lately used let go first and children made into their parent before any (decision 0014). A change marks
    the tiles it reaches stale, not gone: a stale tile is drawn until its replacement is made, so an edit never shows
    a hole.
  - **No view is refused for its tile count.** A view whose own tiles would be more than are kept at once (a 4K
    canvas fitting the 8k picture is 260 at level 1) is made a level coarser, or as many as it takes, and drawn from
    there; its frames say how many levels coarser, and are never called sharp. How many tiles are kept is a choice of
    quality and memory, not of which views work.
  - A frame marks the tiles it draws as used, but none finer than the level its view is made at. Marked, the finer
    ones left from the view before outlast the coarser ones this view needs, which are then made and let go for good:
    with 16 tiles kept, 75 of 110 such views were never finished, and none is so now.
  - **A command's values are read strictly**: a parameter stepped by whole numbers takes whole numbers, and each is
    given once.
- **The worker** (`crates/wasm`, `web/src/worker.ts`) runs the session as WebAssembly behind wasm-bindgen's exports.
  - It makes tiles for 12 ms, then hands the page a frame if the page drew the last one. The frame's pixels are
    transferred, never copied twice. A view the engine refuses (past its limits) is said on the canvas's foot, and the
    page is never handed an empty frame.
  - A trap in the engine, in a command or between frames, is caught in the worker: the engine is let go, the page
    told, and every command waiting or after it refused with that sentence. A worker whose script does not load is
    said on the page the same way. The canvas closed tells the worker there is no view: it stops making tiles and
    waits for no frame, so the canvas opened again starts clean.
  - Commands, the view and "drawn" go in as plain messages. Nothing reaches outside: no clock in the module, no file,
    no network.
- **The surface** (`web/src/canvas.tsx`) is moon glass's `gpuSurface`: one canvas, acquired on its ladder (WebGPU,
  WebGL2, the 2D canvas), with the rung's badge.
  - The present shader, in the three forms moon glass asks, shows the worker's last frame where its view stands in the
    view now. A pan or a zoom moves at once, and the next frame only sharpens it.
  - A device made again (the last one lost) draws the last frame again at once and asks for the view again.
  - It marks each frame it draws and draws no more than two ahead of the GPU (moon glass's `fence` and `inFlight`). On
    a GPU that is behind, the page falls to the GPU's own pace instead of a queue that grows with every frame.
  - moon glass's gestures and keys pan and zoom it (`navigate`, Fit into the room no panel covers). The kit's marks
    (`CanvasMarks`) outline the document on a plane above the canvas that follows the view.
- **The editor** is moon glass's image-editor template's data with rocketfactory's parts: the canvas, Layers and
  History. Every handle of the manifest is a command, in the palette; those the page keys (all four now) are in the
  `?` sheet and a menu, and one it does not know is palette-only. New layer is Alt+Shift+N: a browser keeps
  Ctrl+Shift+N for its own new window.
- **The native host** (`crates/host`, the program `rocketfactory-host`) serves the same session to the process that
  started it, **over the host's own standard input and output, on every system**: the owner's word, 2026-12-15, on
  card rocketfactory-44. Nothing listens, no address is made and no secret is needed, since only the process that
  started it holds the pipes.
  - Messages are a four-byte length and that many bytes. A request is at most 16 KiB: one claiming more is refused
    in a sentence and passed over a piece at a time, never held, and the next is read where it begins. A reply is at
    most a frame of 8192 × 4096 pixels.
  - It ends when its input closes, crashed or not, with the document nobody else could reach; a request cut short by
    the input closing ends it the same way. Nothing but replies is written on its output.
  - It is a program of its own, not `rocketfactory host`: the command line stands beside it in the crates' layers.
    It builds for Windows as for Linux (`cargo check --target x86_64-pc-windows-gnu -p rocketfactory-host`, run by
    hand; the gate has no Windows build).
  - `./check`'s sockets step now refuses a socket in every crate, the host's included.
- **The TypeScript is rocketfactory's**, in `web/`, never in moon glass. `web/build` borrows esbuild, preact and
  TypeScript read only from the `node_modules` moon glass's own build borrows, type-checks, and bundles; it runs
  wasm-bindgen's command line, which must be the lock's version, and fetches nothing. `web/check.mjs` is the browser
  check, on moon glass's headless Chromium. Neither is a step of `./check`: both need moon glass beside the
  repository, and the gate's browser step (decision 0018) runs the GPU tests, not the page.

**Measured** on this machine (Ryzen 9 7950X, WSL2), 2026-12-15, the 8192 × 8192 test picture.

The worker's engine under node, as WebAssembly: the picture opened in 2.5 s; a level-0 tile made in 1.5 ms; a
1920 × 1080 frame drawn in 8 ms; the whole picture, every level, made in 2.4 s.

In headless Chromium (`web/check.mjs`, with moon glass at 65f09e8), a page of 1440 × 900, the canvas under the panels, on each rung's software
device. A frame's time is the gap between one animation frame and the next while the view moves each frame:

| Rung | Opened | Whole and sharp after | Pan at 100%, 120 animation frames: p95, worst; from the worker | Zoom out, 70: p95, worst; from the worker | Zoom in, 70: p95, worst; from the worker | Late (over 18.7 ms) | Draws by the canvas |
|---|---|---|---|---|---|---|---|
| WebGPU (SwiftShader) | 2.4 s | 4.1 s | 16.7, 16.8 ms; 111 | 16.7, 16.8 ms; 53 | 16.7, 16.8 ms; 51 | 0 of 260 | 250 |
| WebGL2 (SwiftShader) | 2.4 s | 5.0 s | 33.4, 50.0 ms; 118 | 16.8, 16.8 ms; 53 | 16.8, 16.8 ms; 48 | 15 of 260 | 261 |
| Canvas 2D | 2.5 s | 4.3 s | 16.7, 16.8 ms; 118 | 16.7, 16.8 ms; 57 | 16.8, 16.8 ms; 50 | 0 of 260 | 261 |

- **The figures are the page's cadence**: an animation frame each 16.7 ms, late if it comes more than 2 ms after.
  The canvas draws nothing in an animation frame while the GPU has two of its frames unfinished, and that frame is
  still on time, so its draws are counted too (a pan's can be one over its frames). The worker handed a fresh
  frame for nearly every one of the pan's and for about three of every four of the zooms', the present shader
  moving the last one meanwhile.
- **WebGPU fell behind until the canvas kept to the GPU's pace.** Without the limit 48 of the 260 frames were late;
  with it, 2 in one run, none in the next (the table's) and 11 in a third, whose zoom in failed the check. A bare page with none of this code, one pass a
  frame at the same size, took SwiftShader 8 to 9 ms a frame at the median, and 11 to 14 ms with the picture uploaded
  each frame (18 to 21 ms at p95 in the slowest rounds). So most of a frame's 16.7 ms is the software GPU's own.
- **WebGL2's late frames on a software GPU go with other work on its processors.** The table's run is one that failed
  the check: 15 late in the pan, p95 33.4 ms; five more straight after passed. So the pan was timed frame by frame, 36
  times with nothing added, counting what other work took of the run's eight processors:
  - with a tenth of a processor or less taken, 21 pans had no late frame at all;
  - with 0.6 to 4.3 processors taken, 4 of 15 pans failed (20 to 55 late of 120), 3 had 1 to 5 late and 8 had none.
- **WebGPU is late there too, and its cause is not known.** Other work makes it late: over 60 pans and zooms, none of 17
  failed with a tenth of a processor or less taken, 7 of 11 did with 0.6 or more, and 2 of 32 between. It is not the
  only cause: 3 of the 17 had 1 to 3 late frames, and card rocketfactory-49's page was seen late with nothing else on
  the processors. The canvas also skips draws while that GPU is behind: 17 of 120 in one pan with no late frame.
- **What the page check holds**: the animation frames on time at p95, and the canvas drawing in at least half of them. A
  pan that skips up to half its draws still passes, so a pass does not say the canvas showed 60 frames a second.
- **The time goes to the same work running slower, in every process.** In a trace of WebGL2, from a clean pan to one 29 late, the
  worker's frame went from 4.9 to 7.7 ms of processor time, the browser's compositing of the page from 5.1 to 8.1 ms at
  the median and 6.9 to 22.5 at p95, and the upload and draw in the GPU process from 5.9 to 17.5 ms at p95. The
  page's own script took 1 ms a frame at the median, and under 3 in the late ones.
- **On WebGL2 it is the software rung, not this drawing.** A page with none of this code, one upload and one triangle a
  frame, failed 18 of 24 pans run in turn with the editor's, which failed 3. Two loops copying memory on the same
  processors made all 6 of the editor's WebGL2 pans fail (7 to 101 late), and all 12 of WebGPU's pans and zooms; the 2D
  canvas passed beside two and failed beside four. The first failure's own processors were not recorded, so that it had
  this cause is inferred. No such page has been held against the editor's on WebGPU with the same processors.
- **A page of 4200 × 2400** at a pixel ratio of 1 (WebGL2, `--size 4200x2400`): the opening Fit is 16 × 16 level-1
  tiles, more than are kept, and was drawn whole a level coarser, never refused; the check passes. Its animation
  frames took 83 ms at the median there: the software rung presents a canvas of about 9 million pixels, and the
  worker draws each frame on the processor. A large canvas wants the GPU's tiles (decision 0013) or a smaller frame.
- **A layer added and undone** by their keys shows in Layers and History; every handle is in the palette and the `?`
  sheet; every command has keys or is palette-only; no error on the page. On all three rungs.

The native host (`cargo run --release -p rocketfactory-host --example through`), raster 5's path at 1920 × 1080,
tiles made for up to 8 ms and then the frame read back, over two pipes as its standard input and output are, at a
load average of 10 to 15:

| Phase | Frames | A frame read back: p50 | p95 | Sharp |
|---|---|---|---|---|
| pan at 100% | 120 | 12.2 ms | 15.0 ms | 114 |
| zoom out | 35 | 12.1 ms | 17.7 ms | 6 |
| zoom in | 35 | 12.7 ms | 14.8 ms | 8 |

- A frame of 1920 × 1080 is 8 MB, and a pipe carries 64 KiB at a time on Linux, so it takes twice the 5.9 ms the
  retired Unix socket took (its p50 on the pan). A larger pipe buffer, or frames the size of the window's preview,
  would close the gap; neither is built.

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
- **wgpu in the worker.** It would composite on the GPU in the browser, where its WebGPU backend is tested (decision
  0018), but the CPU's tiles already keep 60 frames a second on these pictures. It is the next step
  for heavy documents.
- **The native host on TCP over loopback.** Any process of any user on the machine can connect to a TCP port.
- **The native host on a Unix socket only the person may open, every request carrying a secret** (and a named pipe
  with its owner's access list on Windows), as AGENTS.md first asked. It was built, and the council's faults in it
  fixed: the secret out of the path, a connection's failure its own, a request capped before its secret was checked,
  a wait for the secret, the host ending with its starter. The owner chose the host's own standard input and output
  instead: nothing to reach, no secret to keep, and one way on every system, with no Windows pipe to build.
- **`rocketfactory host` as a command.** The command line and the host are both in the top layer, and neither may use
  the other, so the host is a program of its own.

## Consequences

- **wasm-bindgen is used directly** by `rocketfactory-wasm`, at the version wgpu brought in (admission 1). The lock
  is unchanged, but it is a new use of an admitted crate, which decision 0004 leaves to the owner. The owner gave it
  the go-ahead on 2026-12-15 (card rocketfactory-44), and `docs/dependencies.md` records it.
- **What is not built:**
  - the desktop window's bridge to the host (moon glass's window);
  - files read: the session does not use decision 0022's readers yet;
  - tiles composited on the GPU in the browser.
- **An edit's region is the stack's.** Adding an empty layer marks the whole picture stale (raster 3's rule counts the
  run below), and the tiles are made again while the old ones stand.
- **The browser figures are from software rungs.** The RTX's are the coordinator's to take, by opening the page with
  `?measure` in the host's browser.
