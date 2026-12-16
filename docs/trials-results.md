# Language trials: results

What the trials in [trials](trials.md) measured, on this machine (AMD Ryzen 9 7950X, 16 cores and 32 threads, AVX-512,
Linux 6.6 under WSL2, glibc 2.43, g++ 15.2) and on the Windows host it runs in. The kernels' exact definitions are in
[the brief](https://github.com/MythwrightAI/rocketfactory/blob/867ea3a/trials/BRIEF.md).

The trials now live in a repository of their own, rocketfactory-trials, split out of this one with their history;
rocketfactory no longer builds or checks them. The paths below name them as they stood here, under `trials/`. Each
reads at 867ea3a, the last commit of rocketfactory that holds them: the kernels in
[rust](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/rust),
[cpp](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/cpp) and
[mojo](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/mojo); the measuring in
[bench](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/bench), and what it wrote in
[results](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/results); the libm probe in
[libm](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/libm); the GPU composite in
[gpu-rust](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/gpu-rust); and the display table's trials,
[display-gpu](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/display-gpu) and
[display-range](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/display-range). Decision 0017's codec helper is
[codec-helper](https://github.com/MythwrightAI/rocketfactory/tree/867ea3a/trials/codec-helper).

## The selection drawn: marching ants, a tint, a transform (2026-12-15)

Decision 0029 (card rocketfactory-50) draws the selection from a picture the session finds as it changes.
Measured on this machine (Ryzen 9 7950X, WSL2), 2026-12-15, the 8192 × 8192 test picture at 100% in headless
Chromium (`web/check.mjs`), a page of 1440 × 900, with other work on the machine (load average 12 to 15 of 32).
From a command to the selection's picture on the page (the selection made, its picture found and handed over):

| Rung | An ellipse the size of the view (393,216 cells of 2 px, 1,178 runs) | The whole picture's (1,048,576 cells of 8 px, 2,398 runs) | Feather 20 px of that | Late of 120: nothing selected | ants | tint | nothing selected, after |
|---|---|---|---|---|---|---|---|
| WebGPU (SwiftShader) | not taken: the rung fell behind and the run stopped |  |  |  |  |  |  |
| WebGL2 (SwiftShader) | 26 ms | 118 ms | 288 ms | 0 | 0 | 0 | 0 |
| Canvas 2D | 25 ms | 123 ms | 294 ms | 0 | 0 | 0 | 0 |

- Handing the picture over took under 1 ms. The feather's time is mostly the feather's own.
- **A pan of 120 frames** over the view's ellipse, 6 pixels a frame, is read beside the same pan with nothing selected
  just before and after. On WebGL2 and the 2D canvas neither the ants nor the tint makes a frame late.
- **WebGPU's row waits.** On SwiftShader's WebGPU, held to 8 processors, the same pan with nothing selected had 59 and
  87 frames late of 120, the ants' 73 and the tint's 87, and the run stopped at a screenshot. So the lateness is not
  the overlays': the canvas asked for frames faster than that GPU finished them. It now keeps to the GPU's pace (host
  M1's fence), and the three rungs are to be taken again with it.
- The ants are on the marks' plane, so a pan moves only the plane's transform, and their dashes step four times a cycle
  rather than moving each frame.

## The photo editor's tools: a stroke's latency in the browser (2026-12-15)

Decision 0028 (card rocketfactory-49) makes paint's brushes and selection's tools handles of the session. In
headless Chromium (`web/check.mjs`), the 8192 × 8192 test picture on this machine, with other work on it:
a pen's stroke of each brush at 100%, and the brush again at Fit, 90 pointer events, one each animation frame, 6 pixels apart, pressure and tilt
changing. A stroke's latency is from a pointer event's time to the animation frame that put the first frame showing
it on the canvas.

| Rung | Brush: p50, p95, worst | Eraser: p50, p95, worst | Smudge: p50, p95, worst | Brush at Fit: p50, p95, worst | Laid and made again, p95 | Frames late (over 18.7 ms) | Frames showing new samples, of 90 events: brush; eraser; smudge; at Fit |
|---|---|---|---|---|---|---|---|
| WebGPU (SwiftShader) | 22.1, 41.2, 50.0 ms | 22.5, 45.8, 75.1 ms | 25.2, 44.0, 49.0 ms | 21.4, 38.7, 62.7 ms | 1.2 to 3.4 ms | 43 of 356 | 83; 78; 79; 82 |
| WebGL2 (SwiftShader) | 17.4, 20.3, 22.1 ms | 17.4, 19.0, 24.2 ms | 17.5, 19.5, 34.0 ms | 17.4, 18.5, 40.1 ms | 1.0 to 2.7 ms | 0 of 356 | 90; 90; 89; 90 |
| Canvas 2D | 17.3, 17.8, 18.0 ms | 17.3, 17.7, 18.1 ms | 17.3, 17.8, 18.1 ms | 17.3, 18.3, 33.8 ms | 1.2 to 3.2 ms | 0 of 356 | 90; 90; 90; 90 |

- On WebGL2 and the 2D canvas a sample shows in the next animation frame after the one it came in, at 100% and at Fit
  alike, read from the oldest sample a frame is the first to show. The worker laid a frame's samples and made their
  tiles again in under 1 ms at the median at 100%, and 2 ms at Fit.
- **On software WebGPU the strokes are late, for a cause not yet known** (card rocketfactory-79). In the table's run
  they stayed within the check's 50 ms at p95, with 43 of 356 animation frames late. In three others they did not: 44
  to 84 ms, 45 to 51, and 54 to 67. In the first of those and in the table's no other work was on the processors in
  the pans just before. The worker laid and made again in 3.4 ms at p95 in the table's run and the canvas held no draw,
  so neither the engine nor the canvas was behind there; in the last run it held 5 to 10 draws a stroke.
  - In three runs of the check a screenshot asked for after the strokes did not come in 30 s. With all of the page
    hidden but the canvas, one came in 0.3 s.
  - The check now goes on past a picture that does not come, and every step that is not a frame time passes on
    WebGPU as on the others: the selection's, the pointers', the canvas closed and opened, the engine's traps.

**On the RTX's machine**: still to run, in the host's own browser with `?measure`.

## Host M1: the 8k test picture in the browser's worker and through the native host (2026-12-15)

Decision 0024 (card rocketfactory-44) runs a document's session in a browser's worker as WebAssembly,
shown by moon glass's image-editor template, and behind a native host over its own pipes. The figures are of the
8192 × 8192 test picture on this machine, with other work on it.

**The engine as WebAssembly, under node:** the picture opened in 2.5 s; a level-0 tile made in 1.5 ms; a
1920 × 1080 frame drawn in 8 ms; the whole picture, every level, made in 2.4 s.

**In headless Chromium** (`web/check.mjs`), a page of 1440 × 900, the canvas under the panels, on each rung's software
device. A frame's time is the gap between one animation frame and the next while the view moves each frame: a pan
of 120 frames at 100%, a zoom out of 70 frames 6% each, and back in.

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
- A layer added and undone by its keys shows in Layers and History, and every handle is in the palette and the `?`
  sheet, on every rung.

**The native host** (`cargo run --release -p rocketfactory-host --example through`), raster 5's path at 1920 × 1080,
tiles made for up to 8 ms and then the frame read back, over pipes as its standard input and output are (the owner's
word, 2026-12-15): the pan's frames 12.2 ms at the median and 15.0 ms at p95, the zooms' 12.1 to 12.7 ms and 14.8 to
17.7 ms, at a load average of 10 to 15. Over the Unix socket it first had, the same path took 5.9 ms and 7.9 ms: an
8 MB frame through a 64 KiB pipe takes longer.

**On the RTX's machine**: still to run, in the host's own browser with `?measure`.

## Raster 7: children made into their parent let go first (2026-12-15)

Decision 0014 (card rocketfactory-46) lets go first of children made into their parent. The same `frames` example
measures it, on raster 6's document, view and path, with 256 slots on llvmpipe, at this lane's head on raster 6's
own, with other work on the machine at a load average of 9 to 10 on its 32 threads.

Frames that make every tile they reach: the zoom out makes 1,230 tiles (910 composites) where raster 6 made 2,062
(1,584), and the zoom in 496 (423) where it made 960 (800). The worst frames making tiles were 874 ms and 976 ms,
against raster 6's 2,592 ms and 2,128 ms in its own run. Raster 7 as first built also marked what a frame would read before making any; with
it the zoom in made 493, and nothing else changed.

Frames within a budget, raster 7 then raster 6, one after the other on the same load:

| | Raster 7 | Raster 6 |
|---|---|---|
| frames past the cold one over 16.7 ms | 4 of 649 | 57 of 930 |
| the pan at actual size: sharp frames, longest wait | 79 of 120, 475 ms | 64 of 120, 320 ms |
| the whole document sharp after the zoom out | 5.2 s | 8.5 s |
| the longest run of frames not sharp | 6.5 s | 9.6 s |
| the last view sharp after the path | 52 ms | 0 ms |

The frames over 16.7 ms are drawing on a loaded processor; their count moves with the load (raster 6 had 1 of 586 at
a load of 7).

**On the RTX 4070 Ti** (driver 610.88), through Vulkan and through Direct3D 12, built and run as raster 6's below:
the harness at ada021a, cross-built for `x86_64-pc-windows-gnu`, with `--adapter fastest` in every run. Each figure
is from one run; raster 6's are from its own runs at 615f83c. Both were taken before the fixes of their reviews: at
ada021a raster 7 still marked what a frame would read, and raster 6 had not yet had its four faults fixed. They have
not been taken again since.

Frames that make every tile they reach, the worst frame making tiles, Vulkan / Direct3D 12:

| Phase | Raster 7, 256 slots | Raster 6, 256 slots | Raster 7, 2,048 slots | Raster 6, 2,048 slots |
|---|---|---|---|---|
| cold | 60.7 / 18.3 ms | 34.5 / 16.4 ms | 38.6 / 16.4 ms | 36.0 / 16.2 ms |
| pan at 100% | 4.1 / 3.8 ms | 3.5 / 3.4 ms | 3.8 / 3.8 ms | 3.7 / 3.3 ms |
| zoom out | 102 / 81.9 ms | 323 / 253 ms | 104 / 80.6 ms | 97.8 / 72.5 ms |
| zoom in | 132 / 104 ms | 293 / 212 ms | no tile made | no tile made |

- **With 256 slots** the RTX made the same tiles as llvmpipe: 1,230 zooming out and 493 zooming in, on both
  backends. Its worst frames zooming are 2.0 to 3.2 times shorter than raster 6's, and the whole path took 0.78 s
  (Vulkan) and 0.66 s (Direct3D 12), against 1.1 s and 0.9 s.
- **With 2,048 slots** nothing is let go, and raster 7 is close to raster 6: 1,024 tiles composited, the path 0.54 s
  and 0.46 s against 0.5 s and 0.4 s.
- **Cached frames**: 0.2 to 0.5 ms at the median, 0.3 to 0.7 ms at p95 and at most 1.0 ms, on both backends and both
  slot counts. A composited tile, over the frames that made them, was 0.36 to 0.49 ms.

Frames within a budget (`--budget`, 2,048 slots), raster 7 then raster 6, Vulkan / Direct3D 12:

| Phase | Over 16.7 ms | Worst | Sharp frames | Longest wait for sharp | Tiles made |
|---|---|---|---|---|---|
| pan at 100% (120) | 0 / 0, raster 6 0 / 0 | 14.7 / 14.6 ms, 15.0 / 14.8 | 119 / 119, 119 / 119 | 15 / 14 ms, 15 / 15 | 196 / 192, 190 / 194 |
| zoom out (35) | 0 / 0, 0 / 0 | 15.2 / 15.8 ms, 15.1 / 15.2 | 17 / 19, 21 / 20 | not sharp at its end | 893 / 923, 1,006 / 995 |
| pan zoomed out (60) | 0 / 0, 0 / 0 | 15.2 / 14.7 ms, 14.7 / 15.0 | 55 / 55, 58 / 57 | 74 / 73 ms, 29 / 44 | 267 / 237, 154 / 165 |
| zoom in (35) | 0 / 0, 0 / 0 | 0.4 / 0.8 ms, 0.4 / 0.6 | 35 / 35, 35 / 35 | 0 ms | 0, 0 |

- **No frame passed 16.7 ms** in either run, of 253 each; raster 7's worst was 15.2 ms (Vulkan) and 15.8 ms
  (Direct3D 12).
- **Sharp after the zoom out.** As in raster 6, the zoom's last 13 frames (192 ms and 190 ms) were not yet sharp.
  The view was sharp 6 frames and 89 ms (Vulkan), and 6 frames and 81 ms (Direct3D 12), into the pan that follows;
  raster 6 took 3 frames and 44 ms, and 4 frames and 49 ms. The whole document then needed 1 frame, 0 ms, in both.
  With 2,048 slots nothing is let go, so this difference should not be raster 7's change; one run each does not
  say more.


## Raster 6: tiles made within a budget a frame (2026-12-15)

Decision 0013 (card rocketfactory-40) makes a composite one dispatch, keeps the stack's tiles on the device, and
draws frames within a budget, coarser tiles standing in. The same `frames` example measures it, on the same document,
view and path as raster 5's below. `--budget` draws each frame within 16.7 ms, less the most drawing cost in the last
eight frames, less 2 ms. It also draws the whole document until it is sharp before the zoom back in, and the last view
after the path. `--tile-cost 48` says where a tile's time goes.

**On llvmpipe** (as raster 5's), at this lane's head after the council's four fixes, with other work on the machine at
a load average of 7 on its 32 threads. 256 slots, llvmpipe's binding. A blank tile is one drawn as nothing, neither it
nor a coarser one made yet; a stand-in is one drawn from a coarser level.

Frames within a budget:

| Phase | Frames | Over 16.7 ms | p50 | p95 | Worst | Sharp | With blank tiles (most) | With stand-ins | Longest wait for sharp | Tiles made |
|---|---|---|---|---|---|---|---|---|---|---|
| cold | 1 | 1 | 32.2 ms | | | 0 | 1 (47) | 0 | | 1 |
| pan at 100% | 120 | 0 | 12.1 ms | 15.0 ms | 16.2 ms | 92 | 28 (53) | 0 | 304 ms | 179 |
| zoom out | 35 | 0 | 13.8 ms | 15.1 ms | 16.0 ms | 0 | 35 (115) | 0 | not sharp in the zoom | 78 |
| pan zoomed out | 60 | 0 | 14.3 ms | 15.3 ms | 15.8 ms | 0 | 60 (58) | 0 | not sharp in the pan | 142 |
| the whole document until sharp | 334 | 1 | 14.2 ms | 15.2 ms | 16.9 ms | 1 | 333 (50) | 0 | 4.7 s | 1,029 |
| zoom in | 35 | 0 | 14.1 ms | 15.1 ms | 15.5 ms | 12 | 0 (0) | 23 | 333 ms | 67 |
| the last view until sharp | 1 | 0 | 14.6 ms | | | 1 | 0 (0) | 0 | 0 ms | 1 |

Frames that make every tile they reach, raster 5's path, the worst frame making tiles: cold 194 ms (raster 5:
1,282), the pan 27 ms (163), the zoom out 2,592 ms (14,325), the zoom in 2,128 ms (14,820).

A level-0 tile, measured before the fixes, which do not touch it: planning 0.02 ms; recording and submitting 0.3 to
0.7 ms (raster 5: about 12); the device 7 to 14 ms with its chunks sent, 3.6 to 9 ms with them kept, and 3.6 to 5.3 ms
a tile eight a run (raster 5: 9.7). The ranges are three runs under the machine's load. The document is mostly solid
fills (91 chunks sent for 48 tiles), so this says little of what keeping costs on a painted one.

- **Within the budget**, 1 of 586 frames after the cold one passed 16.7 ms, at 16.9 ms. Drawing the 1920 × 1080 frame
  on the processor takes 5 to 10 ms and varies with the load: at 615f83c, under a load of 9 to 14, 8 of 762 passed.
  These figures are of c7b7450. Taken again after the strip fix, at a load of 9 to 10: 57 of 930 passed, the worst
  29.0 ms; the pan sharp in 64 of 120 frames; the whole document sharp 8.5 s after the zoom out.
- **Sharp**: the pan at actual size in 92 of 120 frames, waiting at most 304 ms; the whole document 4.7 s after the
  zoom out. The longest unbroken run of frames not sharp was 6.1 s over 428 frames, from the zoom out to the whole
  document sharp.
- **Holes, not blur.** Every frame not sharp before the zoom in drew blank tiles, up to 115; stand-ins were drawn only
  zooming in, where the coarser levels exist. Card rocketfactory-47 is to keep the old tile until its replacement is
  made and to make a coarse copy in idle frames.
- **No edit was measured.** `Viewer::invalidate` lets go of a changed region's tiles at every level, so an edited
  area draws blank until it is made again (card rocketfactory-47).

**On the RTX 4070 Ti** (driver 610.88), through Vulkan and through Direct3D 12. The harness at 615f83c was
cross-built in WSL for `x86_64-pc-windows-gnu` with cargo-zigbuild, offline and locked. It was started on the Windows
host from WSL, headless, with `--adapter fastest` in every run, once with `WGPU_BACKEND=vulkan` and once with `dx12`.
The scratch folder was removed afterwards. These figures were taken at 615f83c, before the four fixes of the council's
review (a repeated run's slots counted, strips left behind given back, a view filling the cache finished, a run cut
to fit the binding), and have not been taken again since; one run each. Unless `--slots` is given, the harness asks
for as many slots as the card binds within 1 GiB: 2,048, the harness's own cap. The card's own limit was not
recorded; llvmpipe binds 128 MiB, 256 slots.

Frames within a budget (`--budget`), Vulkan / Direct3D 12:

| Phase | Frames | Over 16.7 ms | p50 | p95 | Worst | Sharp | Longest wait for sharp | Tiles made |
|---|---|---|---|---|---|---|---|---|
| cold | 1 | 0 / 0 | 10.1 / 10.5 ms | | | 0 / 0 | not sharp in the frame | 10 / 6 |
| pan at 100% | 120 | 0 / 0 | 0.2 / 0.3 ms | 4.6 / 6.7 ms | 15.0 / 14.8 ms | 119 / 119 | 15 / 15 ms | 190 / 194 |
| zoom out | 35 | 0 / 0 | 14.8 / 14.5 ms | 15.0 / 15.2 ms | 15.1 / 15.2 ms | 21 / 20 | not sharp at its end | 1,006 / 995 |
| pan zoomed out | 60 | 0 / 0 | 0.3 / 0.3 ms | 0.5 / 4.6 ms | 14.7 / 15.0 ms | 58 / 57 | 29 / 44 ms | 154 / 165 |
| the whole document until sharp | 1 | 0 / 0 | 0.3 / 0.3 ms | | | 1 / 1 | 0 ms | 0 / 0 |
| zoom in | 35 | 0 / 0 | 0.3 / 0.4 ms | 0.3 / 0.5 ms | 0.4 / 0.6 ms | 35 / 35 | 0 ms | 0 / 0 |
| the last view until sharp | 1 | 0 / 0 | 0.3 / 0.3 ms | | | 1 / 1 | 0 ms | 0 / 0 |

- **No frame passed 16.7 ms** on either backend, of 253 each; the worst was 15.1 ms (Vulkan) and 15.2 ms (Direct3D
  12), 1.5 ms to spare in one run. About 30 frames sat at their budget, and work overran its budget by up to 0.49 ms
  (Vulkan) and 0.96 ms (Direct3D 12). The frames are drawn headless, nothing presented.
- **Sharp after the zoom out.** The longest unbroken run of frames not sharp was 222 ms over 15 frames (Vulkan) and
  234 ms over 16 (Direct3D 12), through the zoom out's last frames into the pan after it; the view was sharp 44 ms
  and 49 ms into that pan. The whole document needed no more frames by the time it was asked for.
- **Holes, not blur.** Every frame not sharp drew blank tiles: 18 frames (Vulkan) and 20 (Direct3D 12), at most 38
  and 42 tiles (the cold frame), 24 and 26 in the zoom out. No frame drew a stand-in. Card rocketfactory-47 is to
  fill them.
- **No edit was measured** here either.

Frames that make every tile they reach (without `--budget`), the worst frame making tiles, Vulkan / Direct3D 12:

| Phase | Raster 5 (e670566), 256 slots | Raster 6, 256 slots | Raster 6, 2,048 slots |
|---|---|---|---|
| cold | 2,210 / 1,268 ms | 34.5 / 16.4 ms | 36.0 / 16.2 ms |
| pan at 100% | 287 / 189 ms | 3.5 / 3.4 ms | 3.7 / 3.3 ms |
| zoom out | 32,968 / 18,940 ms | 323 / 253 ms | 97.8 / 72.5 ms |
| zoom in | 27,677 / 15,941 ms | 293 / 212 ms | no tile made |

- **Like for like, with 256 slots**, both made the same tiles: 48, 66, 2,062 and 960. Raster 6's worst frames are 55
  to 102 times faster than raster 5's, and its whole path took 1.1 s (Vulkan) and 0.9 s (Direct3D 12), against raster
  5's 109 s and 64 s. With 2,048 slots it composites each of the 1,024 level-0 tiles once, makes no tile on the way
  back in, and takes 0.5 s and 0.4 s.
- **Cached frames**, those making no tile: 0.2 to 0.4 ms at the median, 0.3 to 0.7 ms at p95 and at most 0.9 ms, on
  both backends and both slot counts.

A level-0 tile (`--tile-cost 48`: 48 tiles, 23 operations and 20 sources each on average), in ms, Vulkan / Direct3D 12:

| A tile | Planning | Recording and submitting | The device finishing | All |
|---|---|---|---|---|
| one a run, its chunks sent | 0.00 / 0.00 | 0.48 / 0.27 | 0.39 / 0.39 | 0.87 / 0.67 |
| the same again, its chunks kept | 0.00 / 0.00 | 0.06 / 0.12 | 0.10 / 0.09 | 0.17 / 0.22 |
| eight a run | 0.00 / 0.00 | 0.34 / 0.10 | 0.03 / 0.26 | 0.37 / 0.37 |

Fitted over the frames that made tiles, a composited tile costs about 0.45 ms through Vulkan and 0.30 ms through
Direct3D 12. Raster 5 at e670566 is about 43 ms and 25 ms on the same card, so that is about 95 and 80 times less.
Each is one run on a quiet card; they are not repeated.

## Paint M1: dabs a frame and a stroke's latency (2026-12-15)

Decision 0011 (card rocketfactory-43) lays a stroke's dabs on the device, a frame at a time: paint and
erase binned into one dispatch, a smudge's small dabs in runs of one workgroup and its large ones two dispatches each.
`rocketfactory-gpu`'s `strokes` example measures it on a 3840 × 2160 canvas holding one layer of opaque noise, the brush
half hard, at the paint crate's spacing (an eighth of the diameter), with pressure on:
`cargo run --release --offline --locked -p rocketfactory-gpu --example strokes`.

**On llvmpipe** (Mesa 26.0.3, LLVM 21, through Vulkan, on this machine under WSL2), with other work on the machine
at a load average of 5 to 7. A canvas took 260 to 370 ms to make (the layer's 66 MB sent, the pipelines warmed).

Dabs a frame: `N` consecutive dabs of one stroke in one apply, timed from handing them over to the device having done
them, the median of three. The table gives the most within 16.7 ms, and the CPU oracle for paint beside it:

| Radius | Paint | Its time | The CPU oracle, 1,024 dabs | Smudge | Its time |
|---|---|---|---|---|---|
| 4 | 32,768 | 13.4 ms | 0.5 ms | 2,048 | 9.9 ms |
| 16 | 8,192 | 15.6 ms | 3.5 ms | 512 | 7.2 ms |
| 64 | 1,024 | 12.4 ms | 60.1 ms | 32 | 9.5 ms |
| 256 | 128 | 15.7 ms | | 16 | 15.9 ms |

Latency: a pen sampled at 240 Hz drawing a circle at 2,000 pixels a second for 3 s, in real time, with a frame every
16.7 ms. A frame lays the dabs of the samples that have come and waits for the device. A sample's latency runs from
when it came to the device having done its frame:

| Tool | Radius | Dabs a frame: median, most | Frame's work: p50 | p95 | worst | Latency: p50 | p95 | worst | Written back |
|---|---|---|---|---|---|---|---|---|---|
| Paint | 16 | 11, 21 | 0.45 ms | 0.56 ms | 0.63 ms | 8.7 ms | 13.1 ms | 17.2 ms | 56 ms |
| Paint | 64 | 3, 6 | 0.52 ms | 0.62 ms | 0.77 ms | 8.8 ms | 13.2 ms | 17.3 ms | 60 ms |
| Smudge | 16 | 11, 21 | 0.68 ms | 0.93 ms | 1.95 ms | 8.9 ms | 13.4 ms | 17.3 ms | 54 ms |
| Smudge | 64 | 3, 6 | 1.23 ms | 1.63 ms | 2.05 ms | 9.3 ms | 14.0 ms | 17.9 ms | 59 ms |

- **Within a frame of input.** Every sample's dabs were done on the device by the end of the frame after it came. The
  worst latency is the wait for that frame, up to 16.7 ms, and its work, at most 2.05 ms.
- **Written back** is the stroke read back from the device and written into the document as one undo step.
- **Before the pipelines were warmed** as a canvas is made, a stroke's first frame took 13.5 ms (llvmpipe readies a
  pipeline at its first dispatch). Before a smudge's small dabs ran in one workgroup, two dispatches each, a smudge
  did 64 dabs a frame at radii 4 and 16.

**On the RTX 4070 Ti**: still to run. Build the example for Windows in WSL from the lane, inside the memory cap, with
cargo-zigbuild on `PATH` or its folder in `RF_ZIGBUILD`:

```sh
[ -n "${RF_ZIGBUILD:-}" ] && PATH=$RF_ZIGBUILD:$PATH
"$RF_CAPPED" cargo zigbuild --release --offline --locked --target x86_64-pc-windows-gnu -p rocketfactory-gpu --example strokes
mkdir -p "$RF_WINDOWS_SCRATCH/rf-strokes"
cp target/x86_64-pc-windows-gnu/release/examples/strokes.exe "$RF_WINDOWS_SCRATCH/rf-strokes/"
cd "$RF_WINDOWS_SCRATCH/rf-strokes"
WGPU_BACKEND=vulkan WSLENV=WGPU_BACKEND ./strokes.exe --adapter fastest > vulkan.md 2>&1
WGPU_BACKEND=dx12 WSLENV=WGPU_BACKEND ./strokes.exe --adapter fastest > dx12.md 2>&1
```

Each file's first line names the adapter, which should be the RTX 4070 Ti and the backend asked for. A run takes
about two minutes and needs under 1 GB of video memory. Afterwards `rm -r "$RF_WINDOWS_SCRATCH/rf-strokes"` takes it away.
## Raster 5: pan and zoom frame times (2026-12-15)

The viewer of decision 0010 (card rocketfactory-37) draws a stack for a view through a cache of composited tiles at
mip levels. `rocketfactory-gpu`'s `frames` example measures it:
- **The document.** 8192 × 8192, 20 layers and three adjustments: a photo of noise everywhere, fills over the whole
  canvas in their modes, painted squares, masked layers in a group, then levels, curves, and hue and saturation.
- **The view.** 1920 × 1080, with 256 tile slots.
- **The path.** A cold frame, a pan of 120 frames at actual size, a zoom out 6% a frame to the whole document, a pan
  of 60 frames there, and the zoom back in.

A frame runs from asking for it until the device has finished it (no presenting). Each frame's own line is written
with `--tsv`.

**On llvmpipe** (Mesa 26.0.3, LLVM 21, through Vulkan, on this machine under WSL2), with the viewer holding the
cached tiles of the view's own level before it makes any:

| Phase | Frames | Frames making no tile: p50 | p95 | worst | Frames making tiles | Their worst | Tiles made |
|---|---|---|---|---|---|---|---|
| cold | 1 | | | | 1 | 1,282 ms | 48 |
| pan at 100% | 120 | 5.8 ms | 9.1 ms | 11.3 ms | 11 | 163 ms | 66 |
| zoom out | 35 | 4.0 ms | 5.8 ms | 6.3 ms | 13 | 14,325 ms | 2,062 |
| pan zoomed out | 60 | 4.4 ms | 6.9 ms | 7.7 ms | 0 | | 0 |
| zoom in | 35 | 4.4 ms | 6.3 ms | 6.8 ms | 2 | 14,820 ms | 960 |

The first run, at f762f61, before frames held those tiles, made 2,202 tiles zooming out; its cached frames were 4.6
to 6.3 ms at the median and 13.1 ms at worst. Zooming out composites 1,584 level-0 tiles of the document's 1,024.
Tiles below the view's level are held only once reached, and the zoom out still makes 258 tiles again within a frame;
with everything a frame reads held first, the same 256 slots would make 1,268. Both figures are the council's
simulation of the cache's bookkeeping on this path, with no device, not measured.

- **Cached frames.** Frames drawn from cached tiles are within 16.7 ms even on the processor.
- **Tile cost.** A level-0 tile costs about 22 ms to composite here.
- **The frames that make tiles** are the cost to bring down. The decision names the next steps: tiles made off the
  frame, more slots, and prefetching along a pan.

**On the RTX 4070 Ti** (driver 610.88), the target of 60 frames a second, through Vulkan and through Direct3D 12.
The harness at e670566 was cross-built in WSL for `x86_64-pc-windows-gnu` with cargo-zigbuild, offline and locked.
It was started on the Windows host from WSL, headless, with `--adapter fastest`, once with `WGPU_BACKEND=vulkan` and
once with `dx12`. The scratch folder was removed afterwards. It made the same tiles in every phase as llvmpipe above.

Frames making no tile:

| Phase | Frames | p50: llvmpipe / Vulkan / D3D12 | p95 | worst |
|---|---|---|---|---|
| pan at 100% | 109 | 5.8 / 1.2 / 0.4 ms | 9.1 / 3.0 / 1.0 ms | 11.3 / 6.6 / 2.9 ms |
| zoom out | 22 | 4.0 / 4.7 / 1.9 ms | 5.8 / 9.7 / 3.2 ms | 6.3 / 10.7 / 4.0 ms |
| pan zoomed out | 60 | 4.4 / 3.2 / 1.6 ms | 6.9 / 7.5 / 1.8 ms | 7.7 / 8.1 / 3.0 ms |
| zoom in | 33 | 4.4 / 4.5 / 1.9 ms | 6.3 / 10.1 / 3.5 ms | 6.8 / 10.8 / 3.5 ms |

Frames making tiles:

| Phase | Frames | Tiles made | Their worst: llvmpipe / Vulkan / D3D12 |
|---|---|---|---|
| cold | 1 | 48 | 1,282 / 2,210 / 1,268 ms |
| pan at 100% | 11 | 66 | 163 / 287 / 189 ms |
| zoom out | 13 | 2,062 | 14,325 / 32,968 / 18,940 ms |
| pan zoomed out | 0 | 0 | |
| zoom in | 2 | 960 | 14,820 / 27,677 / 15,941 ms |

- **Cached frames.** On the RTX they are within 10.8 ms through Vulkan and 4.0 ms through Direct3D 12, under the
  16.7 ms of 60 frames a second.
- **Frames making tiles are slower on the RTX than on llvmpipe.** Fitted over those frames, a composited tile costs
  about 43 ms through Vulkan and 25 ms through Direct3D 12; llvmpipe takes about 22 ms. The whole path took 109 s
  through Vulkan and 64 s through Direct3D 12, nearly all of it in frames that made tiles.
- **The first run**, at f762f61, before frames held the view's cached tiles, made 2,202 tiles zooming out; its
  worst frames there were 35,743 ms (Vulkan) and 20,657 ms (Direct3D 12), and a tile cost about 48 and 25 ms.
- **Where a tile's time goes** is raster 6's to find (card rocketfactory-40). Each tile's sources, masks and steps
  are made as new buffers on the device, which on a discrete card crosses the bus.

**Still to run, with the same harness:** SwiftShader in the browser step, the floor. This comes with card
rocketfactory-32.

## The gpu crate in a browser, 2026-12-14

Card rocketfactory-32 runs `rocketfactory-gpu`'s tests through wgpu's WebGPU backend, built for WebAssembly
([decision 0018](decisions/0018-the-gpu-tests-run-in-a-browser.md)). They ran in two browsers, each test in a page
of its own, by `tools/browser-tests.mjs`. Every result is kept in `trials/results/browser-gpu-2026-12-14/`, three
runs of each build in each browser.

- **Headless Chromium on SwiftShader**, in WSL: Playwright's headless shell 149.0.7827.55, WebGPU on SwiftShader's
  Vulkan, the adapter `google swiftshader`, a fallback adapter (wgpu: `Cpu`). This is `./check`'s `browser` step.
- **Chrome on the RTX**, on the Windows host: Chrome 158.0.8127.108 with a throwaway profile in a scratch folder of
  its own on the Windows side, removed afterwards. It was started from WSL, driven through its DevTools port by a relay,
  and opened the pages served in WSL as `localhost`. WebGPU there is Dawn's **D3D12 backend on the NVIDIA GeForce RTX
  4070 Ti** (a discrete GPU, `nvidia lovelace`, driver 32.0.16.1088, D3D12 feature level 12.2), asked for with
  `powerPreference: high-performance`. The kept JSON names only what WebGPU's adapter info gives (`nvidia lovelace`);
  the backend, driver and feature level were read from the same Chrome's `chrome://gpu` page (its Dawn Info and
  driver sections), during the trial. It runs with `--trial`: the fastest adapter, each bound measured, none held.

The tests' first run in a browser found a fault. `Gpu::read` asked the device to wait before awaiting a readback.
Natively that is how a map is made, but a browser's WebGPU cannot be waited on, and wgpu says so as an error. So every
readback in a browser failed ("The backend doesn't support synchronously waiting"). It is fixed: in WebAssembly the map
is only awaited.

### Each shader against its oracle

Both shaders on the list (`colour.display-lut` and `gpu.display-lut-sample`) compiled on both adapters. The oracle
run puts 330,400 colours through two tables, each with its texels as floats and as halves. It holds the canvas's
colour to `DisplayLut::sample` (1e-5) and the soft proof's gamut flag (1e-4). The largest difference, the same in all
six runs on each adapter:

| adapter | table | texels | colour | gamut flag |
|---|---|---|---|---|
| llvmpipe, native (for comparison) | display-p3 | rgba32float | 1.63e-6 | 0 |
| llvmpipe, native | display-p3 | rgba16float | 1.63e-6 | 0 |
| llvmpipe, native | soft proof | rgba32float | 4.77e-7 | 1.14e-5 |
| llvmpipe, native | soft proof | rgba16float | 5.36e-7 | 1.14e-5 |
| SwiftShader, Chromium | display-p3 | rgba32float | 1.78e-6 | 0 |
| SwiftShader, Chromium | display-p3 | rgba16float | 1.79e-6 | 0 |
| SwiftShader, Chromium | soft proof | rgba32float | 5.36e-7 | 1.23e-5 |
| SwiftShader, Chromium | soft proof | rgba16float | 5.36e-7 | 1.23e-5 |
| RTX 4070 Ti, Chrome (D3D12) | display-p3 | rgba32float | 2.00e-3 | 0 |
| RTX 4070 Ti, Chrome (D3D12) | display-p3 | rgba16float | 1.99e-3 | 0 |
| RTX 4070 Ti, Chrome (D3D12) | soft proof | rgba32float | 2.20e-4 | 5.86e-3 |
| RTX 4070 Ti, Chrome (D3D12) | soft proof | rgba16float | 4.32e-4 | 5.86e-3 |

What it says:

- **SwiftShader holds the same bounds as llvmpipe**: within 1.8e-6 of the oracle, a sixth of the 1e-5 bound, so the
  gate holds the browser to the bounds it holds natively, with nothing loosened.
- **The RTX through D3D12 agrees with the RTX through Vulkan.** The display table's 2.00e-3 sits beside the 2.17e-3
  `trials/display-gpu` measured natively on Vulkan (below), over a different set of colours. No hardware meets 1e-5, as
  `Adapter::Fastest` says. The soft proof's colour stays within 4.3e-4. Its gamut flag is 5.9e-3 from the oracle, well
  short of the half that would flip which side of the gamut a colour falls on.
- **WebGPU offers `float32-filterable` on both**, so both texel formats ran on both adapters.

### Timings

The median of three runs, in milliseconds, each test in a fresh page (so each makes its own device). Debug is how
`./check` builds the tests; release is the same tests optimised. The oracle test spends nearly all its time on the CPU
in WebAssembly, building the colours and the tables and running the oracle, so the two adapters take about the same
time.

| test | SwiftShader, debug | RTX, debug | SwiftShader, release | RTX, release |
|---|---|---|---|---|
| the adapter gives a device | 11.2 | 116.2 | 5.9 | 112.3 |
| every shader compiles | 18.6 | 118.0 | 11.7 | 104.7 |
| every shader runs against its oracle | 3,302 | 3,307 | 643 | 660 |
| the 3 list tests, each | 1.8 to 2.0 | 1.9 to 2.1 | 0.5 to 0.6 | 0.6 |

The pass alone (`rf_time_prepare` and `rf_time_pass`, trial only) runs the oracle test's four lookups of 330,400
colours with the device, the pipeline, the tables and the colours made beforehand. Each lookup uploads its table and the
colours, dispatches, and reads back. Each run timed it six times; the first is kept apart, since it builds what the
device keeps. The figures are the median of the other 15, with their range:

| build | SwiftShader | RTX 4070 Ti | the first, SwiftShader | the first, RTX |
|---|---|---|---|---|
| debug | 603 (579 to 1,002) | 546 (533 to 560) | 651 | 582 |
| release | 100 (92 to 109) | 61 (57 to 67) | 134 | 78 |

- **A device costs the RTX about 110 ms** in Chrome, against 6 to 11 ms on SwiftShader. Most of what a GPU test spends
  there is getting the device, not computing.
- **The pass is held by the WebAssembly around it, not the GPU.** In release, four lookups of 330,400 colours take 61 ms
  on the RTX and 100 ms on SwiftShader. In debug both take more than half a second, nearly all in packing the colours
  into bytes and reading the result back in unoptimised WebAssembly. The GPU's own share is not separated here: the
  page's clock times the whole round trip.

## On the RTX, 2026-12-14

The first runs on a real GPU (card rocketfactory-22): the Windows host's **NVIDIA GeForce RTX 4070 Ti** (12 GB,
driver 610.88), through **Vulkan** (wgpu 30, the only backend the trials build). Both programs were built in WSL for
`x86_64-pc-windows-gnu` with cargo-zigbuild, offline, copied into `$RF_WINDOWS_SCRATCH` and started from WSL
through its interop: headless, compute only, no window or surface. The scratch folder was removed afterwards. Every
output is kept in `trials/results/gpu-2026-12-14/`.

### The composite at 8192

`trials/gpu-rust` exactly as its `WINDOWS.md` says: `rf-gpu.exe composite --size 8192 --reps 5`, then
`compare.exe` against `target/golden/composite-8192.raw` at tolerance 8.

- **Correct**: `{"ok":true,"values":268435456,"max_diff":1,"mean_diff":0.001538,"over":0}`. The trials'
  checker in WSL gives the same on the same file.
- **Median 9.8 ms** (13.3, 9.81, 9.79, 9.80, 9.78): the dispatch of all four chunks to completion. 3,805 MiB of
  layers and masks were held in 4 chunks of at most 1,024 MiB; 3 GB of the card's memory was in use beforehand.
- **Upload 4,629 ms**, once, after which the layers stay on the card; readback 205 to 356 ms. The whole run, with
  the layers made on the processor, took 8.9 s.
- Beside the Windows processor runs above: 13 times C++'s best (128 ms on 32 threads) and 17 times Rust's (166 ms
  on 32 threads, after the executor's fix). It is only the dispatch; uploading costs 470 times the composite.

### The display table on the GPU

`trials/display-gpu` builds `DisplayLut::display_p3` as rocketfactory-16 makes it (45³ over the canvas's reach),
uploads its texels as a 3D texture and runs the crate's own `DisplayLut::WGSL` in a compute shader. It covers
630,400 colours: `trials/display-range`'s 200,000 of the working cube, 200,000 of the canvas's gamut, and its two
images (`sweep` and `exposure`). Each colour read back is compared with `DisplayLut::sample` and with three models of
how hardware filters. It was built from a checkout of rocketfactory-16 with the folder copied into its `trials/`.

**The crate's WGSL does not compile as it stands.** It names its sampler parameter `filter`, a word WGSL reserves:
naga refuses it with "name `filter` is a reserved keyword", and main's 33³ shader has the same parameter. The
crate's test looks for substrings and compiles nothing, so it could not see this. Every run below used the crate's
shader with that one word renamed (`trilinear`), and nothing else changed.

Run on the RTX, on the host's other adapter (the processor's AMD Radeon graphics, Vulkan, driver 25.10.30.02), and
in WSL on Mesa's llvmpipe (Vulkan on the processor) for the software reading. Encoding differences are in the canvas's
0-to-1 values, with 16-bit words in brackets. "8-bit canvas" counts colours a canvas of 8 bits a channel would
show differently. The trial's tolerance between two tables is 1e-5.

| adapter | texels | largest difference | largest ΔE2000 | beyond 1e-5 | 8-bit canvas | closest model, beyond 1e-5 of it |
|---|---|---|---|---|---|---|
| RTX 4070 Ti | rgba16float | 2.18e-3 (143) | 0.174 | 97.5% | 7.1% | none closer than 96.5% |
| RTX 4070 Ti | rgba32float | 2.17e-3 (142) | 0.061 | 96.4% | 2.8% | 8-bit weights to nearest: 33.8%, at most 1.72e-3 |
| Radeon graphics | rgba16float | 8.45e-4 (55) | 0.084 | 97.3% | 4.3% | half texels, 8-bit weights: 970 colours (0.15%) |
| Radeon graphics | rgba32float | 8.43e-4 (55) | 0.029 | 96.1% | 2.0% | the crate's 8-bit oracle: 970 colours (0.15%) |
| llvmpipe | rgba16float | 4.66e-4 (31) | 0.078 | 94.0% | 3.6% | half texels, exact weights: none, at most 1.65e-6 |
| llvmpipe | rgba32float | 1.64e-6 (1) | 0.0001 | none | 20 colours | the oracle itself |

The largest difference from the oracle by set, in the canvas's encoding (16-bit words in brackets). The working
cube's colours are inside it; the canvas's gamut is colours beyond it, with a channel below 0 or above 1, and both
images reach beyond it too:

| adapter | texels | working cube | canvas's gamut | sweep | exposure |
|---|---|---|---|---|---|
| RTX 4070 Ti | rgba16float | 6.06e-4 (40) | 2.19e-3 (143) | 1.99e-3 (131) | 5.22e-4 (34) |
| RTX 4070 Ti | rgba32float | 2.22e-4 (14) | 2.17e-3 (142) | 2.00e-3 (131) | 4.83e-4 (32) |
| Radeon graphics | rgba16float | 4.10e-4 (27) | 8.45e-4 (55) | 7.77e-4 (51) | 2.75e-4 (18) |
| Radeon graphics | rgba32float | 7.73e-5 (5) | 8.43e-4 (55) | 7.66e-4 (51) | 1.46e-4 (9) |
| llvmpipe | rgba16float | 3.56e-4 (23) | 4.66e-4 (31) | 3.67e-4 (24) | 2.32e-4 (15) |
| llvmpipe | rgba32float | 4.8e-7 (1) | 1.64e-6 (1) | 1.56e-6 (1) | 4.2e-7 (1) |

Against the transform the table samples, in ΔE2000, under the crate's tests' bounds (0.25 in the working cube, 0.5
beyond it), every colour on every adapter passes:

| adapter | texels | cube worst (mean) | canvas's gamut worst (mean) |
|---|---|---|---|
| the CPU oracle | | 0.093 (0.0065) | 0.353 (0.0285) |
| RTX 4070 Ti | rgba16float | 0.177 (0.0205) | 0.354 (0.0349) |
| RTX 4070 Ti | rgba32float | 0.105 (0.0095) | 0.359 (0.0303) |
| Radeon graphics | rgba16float | 0.109 (0.0130) | 0.357 (0.0313) |
| Radeon graphics | rgba32float | 0.103 (0.0079) | 0.358 (0.0294) |
| llvmpipe | rgba16float | 0.096 (0.0124) | 0.353 (0.0307) |
| llvmpipe | rgba32float | 0.093 (0.0065) | 0.353 (0.0285) |

What it says:

- **The shader is the oracle.** llvmpipe filters with exact weights, and there the GPU's values are the oracle's to
  1.7e-6, none beyond 1e-5. So the shaper, the hold to the box, the texel mapping and the clip match the CPU's.
- **No hardware meets 1e-5** against the exact oracle: 94 to 98% of colours differ beyond it. The Radeon's filter is
  the crate's 8-bit oracle (`sample_with_weight_bits(_, 8)`) on all but 0.15% of colours, so its differences are its
  8-bit filter weights. The RTX's matches none of the trial's models.
- **The RTX, by set.** In the working cube, with `rgba32float` texels, the RTX is at most 2.2e-4 (14 words) from the
  oracle. The 2.17e-3 of the first table (142 words, 0.55 of an 8-bit step) comes from out of the cube: the canvas's
  gamut, colours only the P3 canvas shows, and its worst has a negative channel. The sweep's worst (2.0e-3) and the
  exposure image's (4.8e-4, at working `[0.718, -0.025, -0.012]`) have negative channels as well. The worst colour is
  one P3-only green, working `[-0.197, 0.937, -0.069]`, for both texel formats: its first canvas channel comes out
  0.03261, and the oracle gives 0.03044. In the sweep the worst colour is `[-0.194, 0.929, 0.835]`.
- **Half textures add to it.** With `rgba16float` texels, the RTX's six values at the two worst colours
  (`0.03262329, 0.95410156, 0.01580811` and `0.05828857, 0.95068359, 0.91845703`) are each exactly a half-precision
  value, and so are the six at the cube's and the exposure image's worst colours. With `rgba32float` texels the RTX's
  values at its worst colours are not, apart from a channel clamped to 0, and neither are the Radeon's and llvmpipe's
  on half texels. A value chosen at random would be one about once in 8,192. So on a half texture the RTX's filtered
  result looks rounded to half precision, not only its nodes. That is where the cube's worst rises from 2.2e-4 to
  6.1e-4, and in ΔE2000 from 0.105 to 0.177 (still within 0.25, with 29% to spare). Out of the cube it barely changes
  the largest (2.17e-3 to 2.19e-3).
- **What causes the 2.17e-3 is unproven.** Filter weights explain it poorly. The trial has five weight models: exact
  and 8-bit, on the `f32` nodes and on the nodes as the texture holds them, and 8-bit rounded down. Under every one,
  the worst colour in the canvas's gamut and in the sweep stays the same colour. The closest model (8-bit weights to
  nearest) still leaves 1.72e-3 there. Two hypotheses remain, neither tested. One is the sampler's coordinates: how
  precisely the hardware turns `uvw` into a texel and the fraction between texels. The other is the shader's
  arithmetic before sampling: `pow`, `sign` and the clamp to the reach, run at reduced precision. Either would be
  magnified where neighbouring nodes are steepest, at a canvas channel near zero, and that is where the worst colours
  are. Card rocketfactory-24 is to tell them apart: it reads the eight nodes at the recorded worst colours with
  `textureLoad` and blends them in the shader in `f32`. It found the sampler's weights (below).

### The RTX's difference traced (2026-12-15)

Card rocketfactory-24 ran `display-gpu trace` (`trials/display-gpu/src/trace.rs`) on the same three adapters, on the
same drivers, through Vulkan, headless, built and started as above. It used the same table and the trial's four
sets, and added a fifth set: the 37 colours rocketfactory-22 recorded as a worst on any adapter, format, set or model.
For each colour, one invocation ran the crate's `DisplayLut::WGSL` as it stands. It also blended the eight nodes by
hand in `f32`, from `textureLoad`, at the position the shader computes as the oracle does. A second hand blend
started from the `uvw` the sampler is given, taken back to texels as `uvw * 45 - 0.5`. Three probe textures were
then sampled with the same sampler at the same `uvw`:

- **A ramp.** Each texel holds its own indices, so the filtered value is the coordinate the sampler used.
- **The weights by corner.** Two textures read the weight the sampler gave each of the cell's eight corners, by
  the parity of the corner's indices.

Every comparison is on the nodes as the texture holds them (halves for `rgba16float`). Every output is in
`trials/results/gpu-2026-12-15/`, one JSON line for each texel format and set, and one for each worst colour. The
outputs were recorded a second time after the per-axis field below was added, and every other figure came out the
same, byte for byte.

A second RTX run sent the colours in a shuffled order (`--shuffle`): a fixed permutation, undone before anything is
compared. Its output, `display-lut-trace-rtx-4070-ti-shuffled.jsonl`, is the first run's byte for byte. That file
holds largest differences, counts and worst colours, not every colour's values. Each of those, over all 630,437
colours, is unchanged when every colour has other neighbours in its workgroup.

**What was not traced.** Only Vulkan was run, on one driver (610.88). Direct3D 12 and a browser were not traced. A
browser on Windows reaches the card through Direct3D 12, as WebGPU does in Chrome. Whether its filter weights are
the same there is assumed, not measured.

**The hand blend is the oracle's; the sampler is not.** On every adapter, the hand blend matches the CPU oracle as
llvmpipe's sampler does. The shader's position is the CPU's to 1.9e-5 of a texel. The sampler on the same table, at
the same coordinate, differs from both. Largest differences in the canvas's encoding, with `rgba32float` texels, over
the five sets (`rgba16float` is within 1e-6 of these, except the RTX's sampler, at 2.18e-3):

| adapter | sampler vs oracle | hand blend vs oracle | hand blend from `uvw` | sampler vs hand blend |
|---|---|---|---|---|
| RTX 4070 Ti | 2.17e-3 | 1.62e-6 | 1.62e-6 | 2.17e-3 |
| Radeon graphics | 8.43e-4 | 1.70e-6 | 1.70e-6 | 8.42e-4 |
| llvmpipe | 1.64e-6 | 1.65e-6 | 1.65e-6 | 2.4e-7 |

**At the recorded worst colours**, the RTX's sampler differs from the oracle by up to 2.17e-3 (`rgba32float`) and
2.18e-3 (`rgba16float`). The hand blend there is within 1.1e-6 of the oracle, and none of the 37 is beyond 1e-5. The
worst colour is working `[-0.197, 0.937, -0.069]`, the P3-only green rocketfactory-22 named. Its first canvas channel:

| what | value | its coordinate in texels (x, y, z) |
|---|---|---|
| the oracle | 0.030439 | 0.834592, 42.351400, 1.749148 (the CPU's) |
| the hand blend, from `textureLoad` | 0.030438 | 0.834592, 42.351395, 1.749148 (the shader's) |
| the RTX's sampler | 0.032611 | 0.839844, 42.355469, 1.750000 (read through the ramp) |
| the nodes blended with the RTX's eight weights, on the CPU | 0.032611 | |

The sampler used x at 215/256 of a texel where the exact fraction is 213.66/256. Here the red channel's nodes change
by about 0.4 a texel, so that 0.0052 of a texel is 2.2e-3. The sweep's worst, `[-0.194, 0.929, 0.835]`, is the same:
its x was read at 0.949219 for 0.944643.

**So the cause is the hardware sampler: its filter weights, not the coordinate mapping or the shader's arithmetic.**
Blending the nodes on the CPU with the eight weights the RTX's sampler gave reproduces its output to 3.0e-8 on every
colour of every set (`rgba32float`). Neither its coordinates nor its weights are what the trial's models assumed:

- **Rounded per corner.** Each of its eight corner weights is a multiple of 1/256 (`corner_weight_bits`), as if the
  products of the three axes' weights were rounded again, corner by corner. The weight of the corners with odd x and
  odd y differs from the product of the x and y weights by up to 1/256 (`odd_pair_vs_separable`), on 195,888 of the
  working cube's 200,000 colours. So no model with one weight per axis can match it.
- **Its coordinate.** The coordinate its weights add up to is off from the exact coordinate by up to 5.88e-3 of a
  texel, 1.5 of its 1/256 steps (`probe_vs_uvw_texels`). Rounding to the nearest step would leave at most 0.5.
  `probe_is_8bit_nearest_by_axis` gives the share of colours where it is that rounding, axis by axis:
  - z: 99.8% in each of the four sets;
  - x: 98.2% to 98.9%;
  - y: 66.7% to 78.0%.
  The Radeon is at 100% on every axis. This may be the per-corner rounding seen again rather than a second effect:
  the ramp reads the weighted mean of the corners' indices, and the trace does not tell the two apart.
- **Its weights against exact trilinear ones.** Each is at most 7.97e-3 off. Blending with one weight an axis, the
  ramp's, as rocketfactory-22's models did, leaves 1.2e-5 in the working cube but 3.9e-4 beyond it
  (`probe_weights_vs_sampler`). The eight weights, which hold the part that is not separable, rebuild it there too.
- **The Radeon is separable 8-bit, as found before.** Its per-axis weights are the exact fraction rounded to nearest
  1/256 on every axis of every colour (at most 1.95e-3 of a texel off), and its eight weights are their products. Its
  weights rebuild its output to 4.8e-8, each weight at most 5.04e-3 off exact.
- **On half textures.** There the RTX's output is its eight-weight blend held to a half: always within one half step
  (2.44e-4, `corner_weights_vs_sampler`). On 99.4% of colours it is within 1e-5 of the blend rounded to the nearest
  half (`corner_weights_halved_vs_sampler`: 3,944 of 630,437 beyond). The Radeon's and llvmpipe's are not rounded.

The cause is not ours, so nothing in the colour or gpu crate changes. The shader's arithmetic and its mapping to the
sampler's coordinates are the oracle's to 1.7e-6 on all three adapters. Where a GPU's output must be the oracle's,
the hand blend gets there on every adapter tried, and it costs eight `textureLoad`s for one sample. Whether the crate
should offer it as a second lookup is a question for its own card. ΔE2000 stays within the tests' bounds on every
adapter (above).

## Colour M1's 16-bit image path (2026-12-14, later)

The first of the three things the re-run below named: a 16-bit image path in `rocketfactory-colour`, the curves as
tables as the trial's `colour` does it (card rocketfactory-18). `Convert16` takes encoded RGBA16 between working
spaces; `Transform::apply_rgba16` takes it through an ICC transform, tabled where the transform is curves, matrices and
inverse curves (two matrix-shaper profiles, with or without black point compensation) and per pixel otherwise.

**How it keeps the crate's numbers.** The table going in holds, for each of the 65,536 words, exactly what the curve
gives, so the linear values and the matrix after them (the same function as the values path, `f32` for working spaces
and Little CMS's `f64`-in-`f32`-out stage for ICC) are the values path's to the bit. Only the table coming out
approximates: 4,096 intervals of linear light, interpolated. An interval whose interpolation strays more than a
quarter of a step from the curve at any of seven points inside it is not tabled; colours landing there are computed by
the curve. That is sRGB's 22 intervals around its knee (linear 0.003 to 0.008), HLG's 37 and PQ's 56 at their steep
feet. ICC values outside 0 to 1 are computed by the curve as well. So every channel is the values path's word or the
next one. The crate's tests hold this for all 16 pairs of transfer functions and eight ICC transforms, on about
56,000 colours each, natively and in WebAssembly. About 1% of channels move a word, 1.25% at worst.

**Checked first, all passing** (`trials/results/checks.jsonl`): `crate-colour16` is within 1 step of the reference
(held to 4) and `crate-icc16` within 18 (held to 24), as their values-path kernels are. Against those kernels' own
outputs, every value of the 8192 image natively and the 4096 image in WebAssembly is within one word.

**Speed.** `trials/bench/rerun-colour.sh`, two passes with the same setup as below (processors 16–31, load 1.7 to
2.9), median of the two; all 72 runs are in `trials/results/runs.jsonl`, noted `rocketfactory-18 16-bit path`. Every
cell's passes agree within 5%, except Rust's `colour` and `crate-colour16` on 16 threads (12% and 9%).

| kernel | native 8192, 1 thread | Rust ÷ C++ | 16 threads | Rust ÷ C++ | WebAssembly 4096 | Rust ÷ C++ |
|---|---|---|---|---|---|---|
| C++ `colour` | 252 | | 38.8 | | 105 | |
| the trial's Rust `colour` | 385 | 1.53× | 43.7 | 1.13× | 182 | 1.73× |
| `crate-colour` (values) | 2,410 | 9.58× | 198 | 5.10× | 3,394 | 32.3× |
| **`crate-colour16`** | **519** | **2.06×** | **48.7** | **1.26×** | **247** | **2.35×** |
| `crate-icc` (values) | 6,018 | 23.9× | 502 | 12.9× | 5,184 | 49.3× |
| **`crate-icc16`** | **700** | **2.78×** | **63.0** | **1.62×** | **338** | **3.21×** |

The tables make the crate's colour 4.6 times faster natively and 13.7 times in WebAssembly, and its ICC transform 8.6
and 15.4 times. WebAssembly gains most because the tables take `powf` out of the hot loop, and Rust's WebAssembly
`powf` is the slow one (below). The path is still scalar, as the trial's Rust `colour` is. It is 1.35× that
kernel's time natively, for three reasons: it keeps the crate's `f32` sum where the trial fuses multiply and add, it
holds each value to 0 to 1 with NaN in mind, and it checks each interval's mark. `crate-icc16` adds the stage's `f64`
matrix. What is left between Rust and C++ is for the explicit-vector layer, the second thing the re-run below asks
for: C++ works eight pixels at a time with gathers.

## Re-run on colour M1 (2026-12-14)

The first production kernels, `rocketfactory-colour` (colour M1), put through the trial's harness against the C++
trial, as decision [0003](decisions/0003-rust-with-explicit-vectors.md) asks as the engines grow (card
rocketfactory-2). Path has no production kernel yet and was not re-run.

**What ran.** Four kernels in the Rust trial call the crate's public API and nothing of the trial's own colour code
(`trials/rust/kernels/src/production.rs`):

- `crate-colour`: the brief's kernel 3, made of the crate's sRGB `TransferFunction` and its `WorkingSpace`
  conversion (linear sRGB to Display P3), clamped and rounded as the brief says. It is held to the reference, so it
  stands beside the C++ trial's `colour`.
- `crate-icc`: the same colours through the crate's ICC `Transform`, from the assumed sRGB profile onto the
  display-p3 canvas: the path a tagged import takes.
- `hdr`: the PQ and HLG transfer functions (each channel a PQ signal, decoded, 1,000 cd/m² scaled to 1.0, encoded as
  HLG). The C++ trial has its twin, the crate's f64 arithmetic written out line for line (`trials/cpp/src/twins.cpp`).
- `delta-e`: the crate's ΔE2000 on a pair of Lab colours a pixel, made from the brief's hash; its C++ twin likewise.

The trial's own Rust and C++ `colour` and `colour-lut` were timed again beside them, in the same passes.
`trials/bench/rerun-colour.sh` runs the whole thing: the checks, then two passes, each timing Rust native, C++ native,
Rust WebAssembly and C++ WebAssembly in turn. Every figure is the median of five runs, and a cell gives the median of
the two passes (all 60 runs are in `trials/results/runs.jsonl`, noted `rocketfactory-2 re-run`). The runs were held
to processors 16–31 with `taskset`; `half.sh`'s locks and memory cap were not reachable from the lane that ran them.
**The machine was quiet this time**: load 1.9 to 6.3, against the full trial's 15 to 39. Most cells agree between the
two passes within 5%. Six do not: Rust's `hdr` on 16 threads differs by 20% (409 and 340 ms) and on one thread by
10%; Rust's `colour-lut` on 16 threads by 10%, `crate-icc` on 16 threads by 7%, C++'s `delta-e` in WebAssembly by 7%,
and Rust's `crate-colour` on 16 threads by just over 5% (196 and 206 ms). WebAssembly is the build with no threads, the one every browser runs.

**Checked first, all passing.** At 8192 natively (16 threads) and at 4096 in WebAssembly (`trials/results/checks.jsonl`):

- `crate-colour` is within 1 step in 65,535 of the reference, where 4 are allowed.
- `hdr` and `delta-e` match their C++ twins exactly, natively and in WebAssembly.
- `crate-icc` is within 18 steps of the brief's reference, held to 24. Those 18 steps are not a fault. The profiles
  store their colorants in s15.16, as Little CMS does and as the crate copies on purpose to match Argo's fixtures. That
  rounding leaks about 1.5 × 10⁻⁵ of blue into P3's red and green. Only dark reds and greens show it, where the sRGB
  curve's slope magnifies it; blue is never more than 4 steps off.

### Speed: one thread, against C++

| kernel | native 8192: Rust | C++ | Rust ÷ C++ | WebAssembly 4096: Rust | C++ | Rust ÷ C++ |
|---|---|---|---|---|---|---|
| the trial's `colour` (tables) | 380 | 252 | 1.51× | 181 | 104 | 1.74× |
| the trial's `colour-lut` | 545 | 250 | 2.18× | 234 | 93 | 2.52× |
| **`crate-colour`** (against C++ `colour`) | **2,407** | 252 | **9.55×** | **3,448** | 104 | **33.2×** |
| **`crate-icc`** (against C++ `colour`) | **6,084** | 252 | **24.1×** | **5,111** | 104 | **49.1×** |
| `hdr` (against its C++ twin) | 4,132 | 6,559 | **0.63×** | 5,006 | 1,796 | 2.79× |
| `delta-e` (against its C++ twin) | 8,089 | 7,898 | **1.02×** | 3,965 | 2,219 | 1.79× |

### Speed: 16 threads, native 8192

| kernel | Rust | C++ | Rust ÷ C++ |
|---|---|---|---|
| the trial's `colour` | 42 | 40 | 1.05× |
| the trial's `colour-lut` | 49 | 39 | 1.26× |
| `crate-colour` (against C++ `colour`) | 201 | 40 | 5.0× |
| `crate-icc` (against C++ `colour`) | 513 | 40 | 12.8× |
| `hdr` | 374 | 480 | 0.78× |
| `delta-e` | 640 | 599 | 1.07× |

Every kernel scales: from one thread to sixteen, `crate-colour` gains 12.0×, `crate-icc` 11.9×, `hdr` 11.0×
(C++ 13.7×) and `delta-e` 12.6× (C++ 13.2×). The production kernels spend their time computing, not waiting on memory,
so they scale further than the table kernels (the trial's own `colour` gains 9.0×, C++'s 6.3×).

### Where the WebAssembly gap on the same code comes from

`hdr` and `delta-e` are the same arithmetic in both languages. Natively, Rust is level with C++ on `delta-e` (1.02×) and
not slower on `hdr`. In WebAssembly it is 1.8 to 2.8 times slower. wasm32-unknown-unknown has no C library, so Rust uses its own math library there
(compiler-builtins' `libm`), while Emscripten links musl's. A probe of each function both kernels call
(`libm_probe` in `trials/rust/wasm/src/lib.rs`, `trials/libm/probe.c` and `trials/libm/run.mjs`) times 4 million calls
in each. The two sums agree, so both did the same work.

| function | Rust ns a call | Emscripten ns a call | Rust ÷ Emscripten |
|---|---|---|---|
| `pow` (f64) | 28.0 | 10.4 | 2.70× |
| `powf` (f32) | 25.8 | 4.9 | 5.31× |
| `exp` | 6.6 | 3.2 | 2.04× |
| `ln` | 6.2 | 3.6 | 1.73× |
| `cbrt` | 28.9 | 5.4 | 5.39× |
| `hypot` | 27.7 | 4.8 | 5.82× |
| `sqrt` | 2.4 | 2.4 | 1.01× |
| `atan2` | 8.2 | 8.1 | 1.02× |
| `cos` | 6.4 | 6.4 | 1.00× |
| `sin` | 6.1 | 6.2 | 0.99× |

The gap is in six functions: `pow`, `powf`, `cbrt`, `hypot`, `exp` and `ln`. The compiler and the language are level
with C on the rest. These six are a library, and a faster one (or tables, which avoid the calls) can be written in
safe Rust; no `unsafe` or other language is needed.

**This is a real gap in the product as it ships, not an artefact of the trial.** Rust's WebAssembly is what runs in a
browser's worker, and its `libm` is what Rust ships for that target. Four functions show it worst: `powf` (5.3×),
`pow` (2.7×), `cbrt` (5.4×) and `hypot` (5.8×). colour M1 calls each of them. The sRGB curve is `powf`, PQ is `pow`,
Lab is `cbrt` and ΔE2000 is `hypot`. In the browser every one of those runs at that cost until the library is
replaced or the call leaves the hot loop. `crate-colour` makes six `powf` calls a pixel, which is why it is 33 times
C++'s time in WebAssembly against 9.6 natively.

### What it says about decision 0003's reversal point

**Colour does not stay within 1.25× of C++ on one thread, on any measure.** The production kernels are 9.6× (native)
and 33× (WebAssembly) behind; the trial's own tabled kernels 1.5× to 2.5×. But the reversal point is not reached,
because its condition is not met: it asks whether colour *rewritten on the explicit-vector layer* stays past 1.25×.
That layer (`rocketfactory-simd`) does not exist yet. Colour M1 was written as an API of values, not as an image
kernel. Two things show the gap is design, not language:

- **The production gap is design.** `crate-colour` computes `powf` twice a channel where the C++ kernel looks up a
  table of 65,536 entries going in and 4,096 coming out, eight pixels at a time with gathers. `crate-icc` evaluates
  Little CMS's float pipeline stage by stage for every pixel, which C++'s `colour` does not attempt. Neither is
  written for 16-bit images in bulk; the trial's tabled Rust kernel, also scalar, is already 6.3 times faster than
  `crate-colour`.
- **The language, held to one design, is level natively.** Parity rests on `delta-e`: 1.02× on the same code, its
  passes within 3%. `hdr` is not slower in Rust (0.63×), but that is no win for Rust. The two builds differ: C++ is
  g++ with `-ffp-contract=fast` and Rust is rustc with fat LTO, both calling glibc's `pow` and `log`. That
  asymmetry was not traced, and Rust's `hdr` moved 10% between passes. The WebAssembly gap on the same code is the
  math library above, not the compiler.

The gap that remains on the trial's own kernels (1.5× and 2.2× natively) is the one 0003 already named: C++ works
eight pixels at a time with gathers, and Rust works one. It is for the explicit-vector layer to close. On this quiet
machine the colour gap is narrower than the full trial measured (1.94× and 2.32×), and at 16 threads `colour` is level
(1.05×).

What would let the reversal point be read:

1. A 16-bit image path in colour M1: the transfer and conversion through tables, as the trial's kernel does, and the
   ICC transform's matrix-shaper case through the same tables, keeping the crate's numbers. Done since (above):
   2.06× and 2.78× natively, 2.35× and 3.21× in WebAssembly.
2. The explicit-vector layer, and colour's hot loop on it (gathers for its tables).
3. In WebAssembly, `powf`, `pow`, `cbrt` and `hypot` as fast as musl's, or out of the hot loop altogether.

The figures are drawn in `trials/results/rerun-colour-m1.html`.

## The full trial (2026-12-13, evening)

All five kernels in all three languages on every target each reaches; build times; both ways of joining each to
moonglass; the composite's design set apart from its language. Decision [0003](decisions/0003-rust-with-explicit-vectors.md)
proposes the choice from it.

**What a number means.** Each figure is the median of five timed runs in one process, in milliseconds. A cell
gives the median over passes 2 and 3 and the design sets run straight after each (all after the executor's fix
below), with their range in brackets. Pass 1, before the fix, and every other run are in
`trials/results/runs.jsonl`. Linux runs are held to processors 16–31 (eight cores with their second hardware
threads) inside the memory cap all work here shares, so "16 threads" is this machine's half. Windows runs are on
the same processor, on the Windows host, with all 32.

**The machine was never quiet.** Other agents' builds, gates and browsers kept the one-minute load between 17 and
60 all afternoon (`trials/bench/pass.sh` waited up to 40 minutes each time for a moment under 8, and none came). The
timed runs saw loads of 15 to 39. Repeats of one measure moved by up to 25% on one thread and 40% on sixteen, so a
difference under about 1.2× is not a difference here. The interleaved A/B in the design section is the way round it
where it mattered.

**Every measure was checked first.** Each pass ran the reference check before it timed anything: every kernel in
every language at 8192 natively and at 4096 in WebAssembly, and at 1024 on Windows in pass 1 and after the fix,
all within tolerance (the largest
difference was 4 steps in 65,535, on the path fill, against an allowed 64).

### Speed: Linux, native, 8192

| kernel | size | threads | Rust | C++ | Mojo | fastest |
|---|---|---|---|---|---|---|
| composite | 8192 | 1 | 745 (659–1010) | **535 (492–641)** | 719 (617–820) | C++ (Rust 1.39×, Mojo 1.34×) |
| composite | 8192 | 16 | 219 (159–299) | **194 (160–229)** | 201 (197–206) | C++ (Rust 1.12×, Mojo 1.04×) |
| blur | 8192 | 1 | 783 (722–843) | **774 (691–857)** | 871 (715–1027) | C++ (Rust 1.01×, Mojo 1.13×) |
| blur | 8192 | 16 | 109 (106–111) | 107 (100–113) | **97 (94–100)** | Mojo (Rust 1.12×, C++ 1.10×) |
| colour | 8192 | 1 | 573 (479–668) | **296 (267–325)** | 307 (280–334) | C++ (Rust 1.94×, Mojo 1.04×) |
| colour | 8192 | 16 | 74 (68–81) | **49 (43–56)** | 73 (69–77) | C++ (Rust 1.51×, Mojo 1.48×) |
| colour-lut | 8192 | 1 | 646 (642–650) | **278 (271–286)** | 318 (287–349) | C++ (Rust 2.32×, Mojo 1.14×) |
| colour-lut | 8192 | 16 | 94 (93–94) | 62 (50–73) | **56 (51–61)** | Mojo (Rust 1.68×, C++ 1.10×) |
| path | 8192 | 1 | 938 (909–967) | 627 (589–664) | **352 (346–358)** | Mojo (Rust 2.66×, C++ 1.78×) |
| path | 8192 | 16 | 110 (107–113) | 101 (98–104) | **61 (46–75)** | Mojo (Rust 1.81×, C++ 1.66×) |

Load (one-minute average) when these ran: 14.8 to 39.0.

### Speed: WebAssembly (Node 24), 4096

Mojo cannot be measured here: it has no WebAssembly target.

| kernel | size | threads | Rust | C++ | fastest |
|---|---|---|---|---|---|
| composite | 4096 | 1 | 391 (365–418) | **251 (248–254)** | C++ (Rust 1.56×) |
| composite | 4096 | 8 | 69 (66–72) | **49 (48–51)** | C++ (Rust 1.40×) |
| blur | 4096 | 1 | 376 (346–406) | **342 (337–347)** | C++ (Rust 1.10×) |
| blur | 4096 | 8 | 69 (68–69) | **56 (51–60)** | C++ (Rust 1.23×) |
| colour | 4096 | 1 | 218 (203–234) | **118 (116–120)** | C++ (Rust 1.85×) |
| colour | 4096 | 8 | 37 (31–43) | **16 (15–18)** | C++ (Rust 2.26×) |
| colour-lut | 4096 | 1 | 298 (258–337) | **98 (96–99)** | C++ (Rust 3.04×) |
| colour-lut | 4096 | 8 | 43 (41–45) | **17 (16–18)** | C++ (Rust 2.49×) |
| path | 4096 | 1 | 368 (352–384) | **216 (212–220)** | C++ (Rust 1.70×) |
| path | 4096 | 8 | 63 (58–69) | **43 (41–45)** | C++ (Rust 1.48×) |

Load (one-minute average) when these ran: 15.9 to 24.0.

### Speed: Windows, native, 8192

Mojo cannot be measured here: it has no native Windows build.

| kernel | size | threads | Rust | C++ | fastest |
|---|---|---|---|---|---|
| composite | 8192 | 1 | 659 (636–683) | **433** | C++ (Rust 1.52×) |
| composite | 8192 | 8 | 225 | **195** | C++ (Rust 1.15×) |
| composite | 8192 | 16 | 211 (211–211) | **145** | C++ (Rust 1.45×) |
| composite | 8192 | 24 | 215 | **138** | C++ (Rust 1.56×) |
| composite | 8192 | 32 | 235 (234–236) | **128** | C++ (Rust 1.84×) |
| blur | 8192 | 1 | **650** | 705 | Rust (C++ 1.08×) |
| blur | 8192 | 16 | 85 | **72** | C++ (Rust 1.18×) |
| blur | 8192 | 32 | 70 | **60** | C++ (Rust 1.18×) |
| colour | 8192 | 1 | 382 | **224** | C++ (Rust 1.70×) |
| colour | 8192 | 16 | 51 | **44** | C++ (Rust 1.17×) |
| colour | 8192 | 32 | 43 | **39** | C++ (Rust 1.12×) |
| colour-lut | 8192 | 1 | 515 | **248** | C++ (Rust 2.07×) |
| colour-lut | 8192 | 16 | 55 | **41** | C++ (Rust 1.33×) |
| colour-lut | 8192 | 32 | 43 | **39** | C++ (Rust 1.10×) |
| path | 8192 | 1 | 1144 | **505** | C++ (Rust 2.27×) |
| path | 8192 | 16 | 152 | **64** | C++ (Rust 2.38×) |
| path | 8192 | 32 | 159 | **58** | C++ (Rust 2.75×) |

Load (one-minute average) when these ran: 11.6 to 27.0.

These are pass 1 and the first design set (load 12 to 27 on the Linux side), before the executor's fix: Rust's
figures on more than one thread are the old executor's. Checked after the fix, once each: Rust's composite 188 ms on
16 threads and 166 on 32, its path fill 142 and 92. Every Windows build passed the reference at 1024 after the fix.
No further Windows run was made: the owner is using that machine, and more waits for their word. C++'s composite on
one thread is no longer slower on Windows than on Linux, as the preliminary found: the phase C rebuild with zig's
Clang closed it.

### Peak memory (MB)

| kernel | target | size | Rust | C++ | Mojo |
|---|---|---|---|---|---|
| blur | linux | 8192 | 1028 | 1036 | 1038 |
| blur | wasm | 4096 | 407 | 513 | — |
| colour | linux | 8192 | 1027 | 1028 | 1037 |
| colour | wasm | 4096 | 406 | 511 | — |
| colour-lut | linux | 8192 | 1027 | 1028 | 1037 |
| colour-lut | wasm | 4096 | 406 | 511 | — |
| composite | linux | 8192 | 4337 | 4320 | 4336 |
| composite | wasm | 4096 | 1194 | 1288 | — |
| composite-rows | linux | 8192 | 4320 | — | — |
| composite-rows | wasm | 4096 | 1184 | — | — |
| path | linux | 8192 | 535 | 536 | 528 |
| path | wasm | 4096 | 288 | 394 | — |

The composite's layers are 4.3 GB at 8192 by design, in every language. WebAssembly's figures are Node's whole
process.

### Design against language

The preliminary found C++'s composite 1.3–1.5× faster than Rust's on one thread, with different designs: C++ carries
one row of a tile (4 KB of f32) through every layer, and Rust kept the whole tile (1 MB). Rust's composite also
stopped scaling past 16 threads on Windows. Both were taken apart.

**The Windows scaling was a use of the thread pool, not the language.** rayon's `for_each_init` makes the scratch for
every piece of work it splits off, and over 1,024 tiles that was nearly every tile: about 900 allocations of the 1 MB
tile a run, counted. Windows hands large blocks back to the system, so each one cost fresh pages. Fixed in the trial's
executor (chunks worked in groups, a few a thread), Rust's composite at 32 threads on Windows went from 234 ms to 166
and its path fill from 159 to 92. C++'s design ported to Rust scaled on Windows before the fix too (134 ms at 32
threads, C++ 128): its scratch is 4 KB. Every Rust measure in this section's tables is after the fix.

**The design alone does not close the one-thread gap.** The port (`composite-rows`) is the C++ kernel's loop, blend
for blend. Three differences remained, all found in the disassembly:

- **The RGBA deinterleave.** C++ writes it with vector extensions: two loads and two shuffles for eight pixels.
  Written three ways in safe, stable Rust, the compiler made 16 to 28 element inserts instead. Stable Rust cannot ask
  for a shuffle without `unsafe` `std::arch`. `std::simd` gives the shuffles, but it is unstable: the
  `portable-simd` build is made with `RUSTC_BOOTSTRAP=1`.
- **The row buffer's alignment.** C++ aligns its row to 32 bytes; Rust's boxed row was aligned to 16, so half its
  vector loads straddled two cache lines. One attribute fixes it, now in the port.
- **The rounding to 16 bits.** Rust's `as u16` saturates, and x86 before AVX-512 has no vector instruction for that,
  so every Rust kernel's last step is scalar, one value at a time. The `vector-round` build rounds with `floor` and
  the 2^23 trick: the same bits, vectorised.

The design set in the passes (the same builds, one after another, at the passes' load; the rows builds had the row unaligned in pass 2 and aligned in pass 3). At this load it cannot tell the builds apart:

| build | design | 1 thread | 16 threads |
|---|---|---|---|
| Rust x86-64-v3 | whole tile | 745 (659–1010, 6×) | 219 (159–299, 6×) |
| Rust x86-64-v3 | rows | 740 (675–1123, 4×) | 237 (209–261, 4×) |
| Rust x86-64-v3-round | whole tile | 674 (631–807, 4×) | 209 (179–268, 4×) |
| Rust x86-64-v3-round | rows | 767 (651–826, 4×) | 200 (161–288, 4×) |
| Rust x86-64-v3-simd | whole tile | 656 (590–807, 4×) | 220 (203–231, 4×) |
| Rust x86-64-v3-simd | rows | 610 (578–867, 4×) | 256 (199–291, 4×) |
| C++ x86-64-v3 | rows | 535 (492–641, 6×) | 194 (160–229, 6×) |

The interleaved A/B (`trials/results/design-ab.txt`: each build in turn, three rounds, at load about 21) settles what
the passes' noise cannot:

| one thread, ms | round 1 | round 2 | round 3 |
|---|---|---|---|
| Rust, its own design | 750 | 735 | 770 |
| Rust, C++'s design as first ported | 808 | 779 | 752 |
| the same, row aligned | 813 | 709 | 641 |
| the same, std::simd deinterleave (unaligned) | 770 | 673 | 580 |
| the same, aligned and std::simd | 634 | 615 | 682 |
| C++ | 529 | 545 | 503 |

On one thread the row design by itself is worth nothing to Rust. The shuffles and the alignment together bring it
from about 750 to about 630, against C++'s 530: of the 1.4× gap, about half is what stable, safe Rust could not ask
its compiler for, and a buffer's alignment. The last 1.2× was not traced at this load. On 16 threads every build
is 200 to 250 ms, the same within the noise: there the composite is held by memory, not by its loop. In
WebAssembly, where the vectors are four lanes, C++'s design is worth more to Rust: 304 ms against its own 365 on
one thread (C++ 248), and 53 against 66 on eight (C++ 51).

The vectorised rounding in every Rust kernel, from the same passes:

| kernel | threads | as written | vector-round | change |
|---|---|---|---|---|
| composite | 1 | 745 (6×) | 674 (4×) | -10% |
| composite | 16 | 219 (6×) | 209 (4×) | -5% |
| blur | 1 | 783 (2×) | 762 (2×) | -3% |
| blur | 16 | 109 (2×) | 132 (2×) | +22% |
| colour | 1 | 573 (2×) | 443 (2×) | -23% |
| colour | 16 | 74 (2×) | 78 (2×) | +5% |
| colour-lut | 1 | 646 (2×) | 605 (2×) | -6% |
| colour-lut | 16 | 94 (2×) | 92 (2×) | -2% |
| path | 1 | 938 (2×) | 791 (2×) | -16% |
| path | 16 | 110 (2×) | 103 (2×) | -7% |

A gain on one thread in every kernel (3% to 23%), none on sixteen, all inside this load's noise: the scalar rounding
is real but small beside each kernel's memory traffic. It is not where most of the gaps on kernels 3 and 4 come
from. Those gaps, 1.5 to 2.3 times C++'s on one thread (2.7 times Mojo's path fill), come with design
differences this trial did not take apart. C++'s colour kernels work eight pixels a step with gathers for their
tables. Rust's work a pixel at a time: its agent tried gathers through `std::arch`, found them slower and took the
`unsafe` back out. Mojo's path fill is a different rasteriser from both, and the fastest. These are the first
thing to measure again once Rust has an explicit-vector layer (0003).

### Where each runs

| | Rust | C++ | Mojo |
|---|---|---|---|
| Linux, native | yes | yes | yes |
| **Windows, native** (hard requirement) | **yes**: cross-built here with cargo-zigbuild, run on the host | **yes**: zig's Clang with MinGW-w64, static | **no**: WSL only, by its makers' word |
| **Browser** (hard requirement) | **yes**: SIMD128; threads need `RUSTC_BOOTSTRAP` and std rebuilt from a vendored source | **yes**: SIMD128 and pthreads, link flags only | **no**: no WebAssembly target |
| macOS | compiles for aarch64 (`cargo check`), not run | compiles for aarch64 (zig), not run | not tried |
| Headless | yes | yes | yes |
| GPU (kernel 5) | wgpu 30: passes in software Vulkan here; the owner's GPU run waits for their word | not written | needs the MAX package, not fetched |

### Correctness and faults

| | Rust | C++ | Mojo |
|---|---|---|---|
| Kernels passing the reference | 5 of 5 everywhere it runs, and `composite-rows` | 5 of 5 everywhere | 5 of 5 natively |
| Largest difference found (of tolerance) | composite 1/8, blur 1/2, colour 2/4, colour-lut 1/4, path 4/64 | the same | the same |
| Fault finding | debug build (overflow, bounds and debug checks) on all six at 1024, 1 and 4 threads: 0 panics, all within tolerance | ASan with UBSan, and TSan, on all five at 1024, 1 and 4 threads: 0 findings | ASan on all five: 0 findings; TSan cannot start a Mojo program; `ASSERT=all` only at `-O1` (a compiler fault at `-O0`) |
| `unsafe` in the kernels | 0 (`unsafe_code` forbidden) | all of it, as C++ is | raw pointers throughout (`unsafe_alloc`, gathers), unchecked by any assert level |
| Faults found | 0 | 0 | 0 in the kernels; one use-after-free in its first thread pool, found by a crash while writing it |

### The cost of making each

The agent's own record (`trials/<lang>/making.json`): wall minutes from starting a kernel to its first passing check,
tool calls, lines of the kernel, and whether the first check of the first build passed.

| | Rust | C++ | Mojo |
|---|---|---|---|
| composite | 5.2 min, 12 calls, 232 lines, yes | 4.9, 19, 116, yes | 6.6, 48, 240, yes |
| blur | 1.1, 3, 110, yes | 0.6, 3, 113, yes | 1.1, 5, 95, yes |
| colour and colour-lut | 2.9, 5, 153, yes | 4.3, 11, 134, yes (with path) | 1.4, 9, 165, yes |
| path | 0.7, 1, 173, yes | (with colour), 183, yes; 23 of 64 at first, fixed | 1.5, 3, 316, yes |
| **five kernels** | **9.9 min, 21 calls, 668 lines** | **9.8 min, 33 calls, 546 lines** | **10.6 min, 65 calls, 816 lines** |
| shared code (pool, vectors, CLI, build) | 268 | about 400 | 329 |
| failures on the way to a first pass | 0 | 0 (path's first pass was loose) | 10: 8 compile errors (a standard library that had moved since its docs), a build folder named as its script, 1 crash (a pool's job freed before its threads joined) |
| WebAssembly and Windows (phase B) | about 6 min; threads took 3 failures (std rebuilt offline, shared memory linked by hand, wasm-bindgen's exports) | 4.9 min, 28 calls; link flags only, first check passed | cannot |

Every first build of every kernel passed its first check in all three languages. Rust and C++ cost the same time;
C++ wrote the fewest lines, and Mojo spent the most calls, mostly on a standard library that no longer matched what
was documented.

### Joining

Blur at 1024 from a moonglass-shaped host: a page with a Web Worker in a headless Chromium (cross-origin isolated),
and a Rust desktop program, the window's language. Median of five runs; all outputs pass the reference.

| | Rust | C++ | Mojo |
|---|---|---|---|
| Browser: how | WebAssembly in the worker (wasm-bindgen); threads are rayon on shared memory, a helper worker each | WebAssembly in the worker (Emscripten ES module); pthreads | **a native loopback host** (HTTP over libc sockets, 203 lines of Mojo): no WebAssembly |
| Browser: kernel, 1 / 8 threads | 21–28 / 6.5–6.9 ms (two runs of the check) | 27.8 / 4.7 ms | 57.7 / 47.4 ms (round trip) |
| Browser: call overhead | 0.07 ms: an 8 MB image to a worker and back, transferred (measured, any language) | the same | 44–45 ms a call: 8 MB each way over loopback HTTP |
| Browser: first result after opening the page | 1.4 / 1.4 s | 1.5 / 1.4 s | 1.4 / 1.5 s (the host already running) |
| Browser: glue | 61 lines (page, worker, helper; 11 of them the five runs and median added for this table) | 73 (build script, worker, page) | 262 (host, build, page, worker), and a process to ship and start |
| Desktop: how | a workspace member calling the kernel: no FFI, no copies, no `unsafe` | a C ABI, `extern "C"` by hand, `unsafe` in the host, C++ built by `cc` and libstdc++ linked | a shared library over a C ABI, `unsafe` in the host, and 2 MB of Mojo runtime shipped beside it (MAX licence) |
| Desktop: kernel, 1 / 8 threads | 11.7 / 3.7 ms (25.1 / 6.8 when first built for plain x86-64, not x86-64-v3 as the others) | 11.6 / 5.3 ms | 18.5 / 4.0 ms |
| Desktop: glue | 38 lines (12 of them the five runs and median) | 128 | 73 (with the shipping script) |
| Making it (min, calls, first check) | browser 1 call, passed; desktop 2 calls, failed once (a lock file line) | browser 0.8, 3, passed; desktop 0.5, 3, passed | browser 3.5 with fixes, 15, passed; desktop 1.0, 7, passed |

### Build

Cold is the build's output folder removed, every crate or object compiled again from what is on the machine; warm is
one kernel's source touched. Sizes are the artefact shipped (WebAssembly: the module and its JavaScript glue).

| build | cold (s) | warm (s) | artefact |
|---|---|---|---|
| Rust Linux, native | 7.8 | 4.5 | 695 KB |
| C++ Linux, native | 3.3 | 1.3 | 105 KB |
| Mojo Linux, native (its compiler's cache kept) | 1.5 | 1.4 | 158 KB |
| Rust WebAssembly | 6.6 | 1.6 | 119 KB |
| Rust WebAssembly with threads | 22.5 | 2.5 | 231 KB |
| Rust Windows | 7.8 | 4.8 | 556 KB |
| C++ WebAssembly | 4.4 | 2.3 | 204 KB |
| C++ Windows (zig's cache kept) | 0.2 | 0.2 | 501 KB |
| C++ Windows, zig's cache empty | 22.2 | — | 501 KB |
| C++ Windows, our objects only | 3.1 | — | 501 KB |
| Mojo Linux, the compiler's cache empty | 4.4 | — | 157 KB |
| Mojo Linux, nothing changed | 1.4 | — | 157 KB |

All at load 26 to 39 on sixteen processors. C++ for Windows from an empty zig cache compiles the C++ library and MinGW-w64 once; with them cached and our objects not, it takes 3.1 s, and 0.2 s with everything cached, which is what removing its folder alone gives. Rust's WebAssembly with threads rebuilds the standard library each cold build. Mojo's warm build takes as long as its cold one with the cache kept; from an empty cache it is 4.4 s.

| Toolchain on disk | Rust | C++ | Mojo |
|---|---|---|---|
| Compiler and libraries | Rust 1.98: 0.7 GB (with the WebAssembly and Windows targets) | the system's g++ | 0.67 GB (a Python venv) |
| For the browser | wasm-bindgen (in `~/.cargo/bin`) and Emscripten's wasm-opt | Emscripten: 1.6 GB | cannot |
| For Windows | zig 0.4 GB and cargo-zigbuild 0.14 GB (as a linker) | zig 0.4 GB | cannot |
| Fetched for the trial | nothing | Emscripten, 340 MB | Mojo, 78 MB |

### The recommendation

**Rust, with an explicit-vector layer for hot loops. Confidence: moderate.** [0003](decisions/0003-rust-with-explicit-vectors.md)
proposes it for the owner's word.

- **Mojo is out on the hard requirements**: no browser, no native Windows. Its speed was between the others' and its
  path fill the fastest, but it cannot be rocketfactory's language as its makers ship it today.
- **C++ is the faster language as these agents wrote it**: from a tie (blur) to 2.7 times (path) on one thread, 1.1
  to 3.0 in WebAssembly, and on Windows. With all threads the composite, the blur and the path fill come within
  about 1.1 times; the two colour transforms stay about 1.5 times apart. It also reached the
  browser with link flags alone and has the smallest binaries.
- **Rust is chosen anyway**, because:
  - the gap that was taken apart turned out half design and use, half missing explicit vectors. The design and use
    part is the pool and the alignment, now fixed. The vector part is reachable from Rust with an explicit-vector
    layer;
  - it joins the window and Mythwright with no boundary and no `unsafe`;
  - its kernels have no `unsafe` at all, where C++'s safety rests on sanitizers;
  - the Argo code to be ported is Rust;
  - making the kernels cost the same agent time.
- **What would change it.** If the explicit-vector layer, once written, leaves the colour and path kernels more than
  1.25 times slower than C++'s on one thread, the speed gap is the language's after all. Then C++ for the hottest
  kernels, behind a C ABI, becomes the better trade. The moderate confidence is for that open question, and for the
  measures' noise: the machine was never quiet, and repeats moved by up to 25%.
- **Still waiting**: the GPU kernel on a real GPU, and any further Windows run. Both wait for the owner's word: the
  owner is using that machine.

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

**Provisional lean, superseded by the full trial above: Rust, with low-to-moderate confidence.** Mojo fails two of the trial's hard requirements as its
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
