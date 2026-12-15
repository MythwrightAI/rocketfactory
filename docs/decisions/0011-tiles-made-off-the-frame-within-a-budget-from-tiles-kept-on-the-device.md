# 0011: Tiles are made off the frame within a budget, coarser tiles standing in, from layers' tiles kept on the device

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-40 (raster 6) builds on the viewer of raster 5 (decision 0010). It asks for:
- tiles made off the frame, on a budget a frame;
- the nearest coarser cached level drawn meanwhile, swapped as finer tiles arrive;
- tiles made ahead of a pan, along its direction;
- more slots where the device allows, its binding limit asked, not assumed;
- no frame over 16.7 ms panning and zooming the 8k × 8k, 20-layer document, and how long until the view is sharp.

Raster 5 measured the cost to bring down. On llvmpipe a level-0 tile took about 22 ms. On the RTX 4070 Ti it took
48 ms through Vulkan and 25 ms through Direct3D 12, slower than on the processor. The whole document's composite took
9.8 ms on that card in the trials, about 0.01 ms a tile, so the time went around the dispatch, not in it.

**Where a tile's time went**, measured with `frames --tile-cost 48` on llvmpipe before this change (48 level-0 tiles of
the document, 23 operations and 20 sources a tile on average):

| A tile | ms |
|---|---|
| planning | 0.01 |
| reading its layers and masks into the bytes a device is given | 2.40 |
| recording and submitting: a buffer made and filled for every source, a dispatch an operation | 10.02 |
| the device finishing its 23 dispatches | 9.65 |

## Decision

- **A composite is one dispatch, the stack's tiles kept on the device** (`CompositePass`, shader `gpu.composite`).
  - Each invocation takes one pixel through every operation of the plan. The plan's buffers are one buffer of the
    pass's own, kept from run to run.
  - A layer's or a mask's stored tiles are sent a chunk at a time and kept on the device: tiles as half floats (8
    bytes a pixel), masks as the values they decode to (4). A chunk is the tile, or 256 pixels square if the tile is
    larger. 128 MiB of tiles and 64 MiB of masks are kept unless the pass is given another figure, held to the device's
    largest binding.
  - A chunk is found again by its tile's place (`rocketfactory_raster::Held`). While a `Held` is kept, the place is
    never another tile's and its pixels are never written: a write copies the tile first. So a tile written since has
    a new place and is sent again, and nothing else is. A solid tile, or one not stored, is sent in the program.
  - A run is cut into parts of at most as many chunks as are kept, and a part's operations into dispatches where they
    read more chunks than are free. Each part and dispatch is submitted before its slots are used again.
  - What a run holds is still bounded before anything is made (`bytes_held`, `MOST_BYTES`), and so are its buffers,
    held to the device's largest binding.
- **Up to eight level-0 tiles side by side in one run.** At a view's own level they are tiles of its row. Zoomed out,
  a tile and its sibling are made together, the pair its parent is made from next. So a run holds no slot more than
  making the frame depth first does (`View::held_at_once`).
- **Frames within a budget** (`Viewer::draw_within`). A frame makes what its budget allows, waiting for each piece and
  timing it, then draws.
  - A piece is a strip of a level-0 tile, as many rows as fit (4 to 256), or a coarser tile from its four children. A
    whole tile that fits takes with it the tiles to its right that fit. What each kind cost lately says how much fits.
  - With any budget, a frame makes at least its first piece, the fewest rows, so that it always makes some way.
  - The order: the view's own tiles nearest its centre first, then the tiles just past its edge in the direction it
    last moved, then the level above it, which a zoom out wants next.
  - A tile not yet made is drawn from the nearest coarser level made, its pixels scaled up. Where none is made it is
    blank. A tile being made a strip at a time is started again if a change reaches it.
- **As many slots as the device binds.** `Viewer::slots_for` asks the device's largest storage binding and buffer,
  within a figure given, at most 4,096 slots (2 GiB). The device asks the adapter for its own limits on those two,
  where it used to take WebGPU's defaults.
- **The passes are warmed when the viewer is made.** llvmpipe compiles a pipeline when it is first dispatched, which
  took 270 ms for the composite's and fell in the first frame.

**Measured** on llvmpipe (Mesa 26.0.3 through Vulkan, on this machine's Ryzen 9 7950X under WSL2, 2026-12-15). Other
work shared the machine, at a load average of 9 to 14 on its 32 threads. 256 slots, llvmpipe's binding.

Where a tile's time goes now (`--tile-cost 48`; the document's tiles are mostly solid fills, so 91 chunks were sent):

| A tile, ms | planning | recording and submitting | the device finishing | all |
|---|---|---|---|---|
| a tile a run, its chunks sent | 0.02 | 0.31 to 0.73 | 6.99 to 14.06 | 7.4 to 14.8 |
| the same again, every chunk kept | 0.02 | 0.13 to 0.42 | 3.60 to 8.94 | 3.7 to 9.4 |
| eight tiles a run | 0.00 | 0.17 to 0.27 | 3.56 to 5.27 | 3.7 to 5.5 |

Frames that make every tile they reach (`Viewer::draw`), the raster 5 path, worst frame making tiles:

| Phase | Tiles made | Raster 5 | Now |
|---|---|---|---|
| cold | 48 | 1,282 ms | 368 ms |
| pan at 100% | 66 | 163 ms | 32 ms |
| zoom out | 2,062 | 14,325 ms | 2,838 ms |
| zoom in | 960 | 14,820 ms | 2,770 ms |

Frames within a budget (`frames --budget`): 16.7 ms, less the most drawing cost in the last eight frames, less 2 ms.

| Phase | Frames | Over 16.7 ms | p50 | p95 | Worst | Sharp | Longest wait for sharp | Tiles made |
|---|---|---|---|---|---|---|---|---|
| cold | 1 | 1 | 32.6 ms | | | 0 | | 1 |
| pan at 100% | 120 | 1 | 12.1 ms | 15.1 ms | 18.4 ms | 86 | 369 ms | 165 |
| zoom out | 35 | 2 | 13.4 ms | 15.7 ms | 17.2 ms | 0 | not sharp in the zoom | 77 |
| pan zoomed out | 60 | 2 | 12.6 ms | 15.2 ms | 19.0 ms | 0 | not sharp in the pan | 86 |
| the whole document until sharp | 510 | 3 | 13.5 ms | 15.5 ms | 17.4 ms | 1 | 6.9 s | 1,103 |
| zoom in | 35 | 0 | 12.3 ms | 15.4 ms | 16.3 ms | 10 | 331 ms | 58 |
| the last view until sharp | 2 | 0 | 14.0 ms | | | 1 | 27 ms | 3 |

- **A tile costs a quarter of raster 5's 22 ms** on llvmpipe eight a run, and a third to two thirds alone with its
  chunks sent, nearly all of it on the device now. Recording and sending fell from about 12 ms to under 1.
- **Within a budget**, 8 of 762 frames past the cold one were over 16.7 ms, the worst 19.0 ms. They overran by their
  drawing: their work was at most 0.36 ms past its budget, and drawing a 1920 × 1080 frame takes 5 to 10 ms on the
  processor, varying with the load.
- **The pan at actual size** was sharp in 86 of 120 frames. It waited at most 369 ms for a sharp frame.
- **The whole document** (level 2) was sharp 6.9 s after the zoom out ended, at about 2 tiles a frame. That is the
  processor's pace. With a budget of 8 to 10 ms a frame left after drawing, llvmpipe composites one or two level-0
  tiles.

**Measured on the RTX 4070 Ti** (driver 610.88), through Vulkan and Direct3D 12, at 615f83c (before the rebase onto raster 5's
scale bound, which changes no frame of the path), one run each; `docs/trials-results.md` has the tables.
- **Within a budget, no frame passed 16.7 ms**, of 253 on each backend; the worst was 15.1 ms (Vulkan) and 15.2 ms
  (Direct3D 12). The pan at actual size was sharp in 119 of 120 frames, and the whole document was sharp 44 ms
  (Vulkan) and 49 ms (Direct3D 12) into the pan after the zoom out.
- **A composited tile costs about 0.45 ms** through Vulkan and 0.30 ms through Direct3D 12, against raster 5's 43 and
  25 ms on the same card. Frames that make every tile they reach, with raster 5's 256 slots, are 56 to 102 times
  faster at their worst, and the whole path takes 1.1 s and 0.9 s against 109 s and 64 s.
- **The card's binding gives 2,048 slots.** With them every level-0 tile is composited once, and zooming back in
  makes none.

## Alternatives that lost

- **Keeping 0008's dispatch an operation.** Decision 0008 chose a dispatch an operation over walking the tree per
  pixel in one shader. It held that a shader walking the tree would have every layer bound at once and be harder to
  compare with the CPU. This reverses that part of 0008 in the open. The shader runs the plan, not the tree: the
  same operations in the same order, so the comparison with the CPU is unchanged, within 5e-7 on llvmpipe. Every
  layer's tiles are one buffer of kept chunks, bound once. A dispatch an operation cost 23 dispatches and 20 new
  buffers a tile, which was most of the RTX's 25 to 48 ms. 0008's plan, its operations and its bounds stand.
- **Uploading a layer's region for each run**, a buffer pool without keeping tiles. It saves making buffers but sends
  every source's pixels every run, 20 a tile here, again after any change. Kept chunks send only what changed.
- **Keying kept chunks by a counter the stack bumps on every write.** It would need every write path to bump it, and a
  stack clone or an undo to carry it. A tile's place, held, needs nothing of the writes: copy on write already gives a
  written tile a new place.
- **A fixed number of rows a frame.** A budget in time adapts to the device and to how many layers a tile has. A count
  that suits llvmpipe would leave the RTX idle, and one that suits the RTX would miss every frame here.
- **Making the coarse levels first**, so that something is always drawn. A coarser tile is made from its children, so
  a coarse level first costs every level-0 tile under it before anything is shown. Nearest the centre first shows the
  middle of the view at full detail soonest.

## Consequences

- `CompositePass::run` and `run_on_device` take the pass mutably, since it keeps chunks and buffers between runs. The
  buffer `run_on_device` returns is the pass's own, good until its next run.
- The raster crate gains `Pixels::stored`, `Mask::stored`, `Plan::source`, `Plan::mask` and `Plan::tile_size`, and
  `Held`, the place a kept tile is found again by.
- The hold is decision 0010's: a frame holds the cached tiles of the view's own level, and those below them only
  once reached. A fuller hold, which 0010 gives this card, is not in this lane. The council simulated one on the
  `frames` path with 256 slots (bookkeeping only, no device): marking what a frame will read as lately used, and
  letting a made tile's children go first, made 1,230 tiles zooming out and 493 zooming in, where this makes 2,062
  and 960, pinning no more. It is to be measured against those figures.
- Panning on llvmpipe is within 16.7 ms but for frames whose drawing alone ran long. A frame drawn in a smaller
  region, or presented without the copy of a whole frame, is the host's to measure.
- The browser floor, SwiftShader in the browser step, still waits for card rocketfactory-32.
