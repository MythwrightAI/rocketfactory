# 0010: A view is drawn from a cache of composited tiles at mip levels, invalidated by what changed, each pixel looked up nearest

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-37 (raster 5) puts the stack on the GPU for a view. It asks for:
- a tile cache of composited results, invalidated by what changed;
- mip levels for views zoomed out;
- only the tiles in view drawn;
- frame times measured panning and zooming an 8k × 8k document with 20 layers and three adjustments.

The target is 60 frames a second on the RTX through Direct3D 12 and Vulkan; SwiftShader in the browser step is a
floor. It builds on raster 4 (decision 0009), and is numbered after it. A worker on card rocketfactory-24 may also
propose a decision tonight; whichever lands second takes the next number.

What raster 1 to 4 give: a composite that is a plan of operations both sides run, bounded before allocating
(decision 0008), and every change returning the region it changes, clipping runs and adjustment layers included. A
change's region is what a cache needs to know to let go of tiles.

**Measured** with `rocketfactory-gpu`'s `frames` example on llvmpipe (Mesa 26.0.3 through Vulkan, on this machine's
Ryzen 9 7950X under WSL2), 2026-12-15.
- **The document.** 8192 × 8192 with 20 layers and three adjustments: a photo of noise everywhere, fills over the
  whole canvas in their modes, painted squares, masked layers in a group, then levels, curves, and hue and
  saturation over everything.
- **The view.** 1920 × 1080, with a cache of 256 slots.
- **The path.** A cold frame; a pan of 120 frames at actual size; a zoom out, 6% a frame, to the whole document; a
  pan of 60 frames there; and the zoom back in. A frame runs from asking for it until the device has finished it.

| Phase | Frames | Frames making no tile: p50 | p95 | worst | Frames making tiles | Their worst | Tiles made |
|---|---|---|---|---|---|---|---|
| cold | 1 | | | | 1 | 1,282 ms | 48 |
| pan at 100% | 120 | 5.8 ms | 9.1 ms | 11.3 ms | 11 | 163 ms | 66 |
| zoom out | 35 | 4.0 ms | 5.8 ms | 6.3 ms | 13 | 14,325 ms | 2,062 |
| pan zoomed out | 60 | 4.4 ms | 6.9 ms | 7.7 ms | 0 | | 0 |
| zoom in | 35 | 4.4 ms | 6.3 ms | 6.8 ms | 2 | 14,820 ms | 960 |

These are the viewer as it is now, which holds the cached tiles of the view's own level before it makes any. The
first run, before it did, made 2,202 tiles zooming out where this makes 2,062. The tiles below the view's level are
held only once reached, and the zoom out still makes 258 tiles again within a frame. With everything a frame reads
held first, the same 256 slots would make 1,268 there. Both figures are the council's simulation of the cache's
bookkeeping on this path, with no device, not measured.

- **A frame whose tiles are cached** draws in 4.0 to 5.8 ms at the median on llvmpipe, and within 11.3 ms at
  worst: inside 16.7 ms, even on the processor.
- **A level-0 tile costs about 22 ms** to composite on llvmpipe, at 20 layers and three adjustments. A coarser tile,
  made from its four children, costs little beside it.
- **The pan's misses.** A pan at actual size makes a column of tiles every 10 or 11 frames, and those frames take
  up to 163 ms.
- **The zoom out to the whole document** composites 1,584 level-0 tiles, though the document has 1,024: some are
  made again, within a frame as above and across frames. The worst frame composited 760 and took 14.3 s.
- **The zoom back in.** The cache holds 256 tiles, so the levels it passes through were let go, and one frame made
  960 tiles again, in 14.6 s.

## Decision

- **Tiles of the composite at mip levels.** The composite is cut into tiles of 256 pixels a side at each level
  (`rocketfactory_raster::view`).
  - A level-0 tile is the plan for its 256-pixel document rect, run on the device.
  - A tile at level `L` covers `256 × 2^L` document pixels a side. Each of its pixels is the mean of a 2 × 2 block of
    the level below, `((a + b) + (c + d)) × ¼`, made from its four children.
  - A tile is kept as packed half floats, premultiplied: 8 bytes a pixel, 512 KiB a tile. A tile with nothing in it
    (outside every entry's stored tiles) takes no slot and draws as transparent.
- **A view draws from one level.** That is the coarsest whose pixels are no larger than the view's
  (`floor(log2(scale))`, 0 zoomed in, at most 12).
  - Each of the view's columns and rows is mapped, once on the CPU, to the pixel of that level under its centre.
    The device is given those maps as they are, so the CPU oracle and the GPU draw the same pixels, with no float
    arithmetic on the device to round otherwise.
  - Each view pixel is that level pixel: nearest, no filtering.
  - Only the tiles the view's columns and rows fall in are made or drawn.
- **The cache** (`rocketfactory_gpu::Viewer`) is one storage buffer of at most 256 slots, 128 MiB: WebGPU's default
  largest storage binding.
  - A frame makes the tiles it reaches that are not cached, depth first. A coarser tile is made once its children
    are, and its children may then be let go.
  - Before anything is made, a frame holds the cached tiles of the view's own level, so that making the others
    never lets go of one it is about to draw. The cached tiles below them that it makes missing ones from are held
    only once reached, so making one may let go of another, which the frame then makes again.
  - The slot let go is the one least lately used that no tile of the frame holds.
  - A frame is bounded before anything is made or the cache is touched. A view is at most 8,192 pixels a side and
    2²⁵ in all, its place a number and its scale a number below 2¹³ (`View::check`), and its frame within what the
    device binds. A level's pixels then stay under two to a view pixel, and the largest view reaches at most 65 × 33
    tiles. A 1920-wide view shows at most about 15.7 million document pixels across. A view at
    level `L` reaching `n` tiles with something in them holds `n + 3L + 1` slots at once (`n` at level 0:
    `View::held_at_once`). A view needing more than the cache has is refused (`too_large`) in a sentence, the cache
    as it was. The CPU oracle counts the same tiles against the stack's bytes.
  - A tile with nothing in it is never cached: the stack's bounds say so each frame, so panning over blank canvas
    keeps nothing.
  - A tile cut where the canvas ends (the last, at `i32::MAX`) is still 256 pixels a side, each pixel at its place
    and transparent past the canvas, on the CPU and the device alike.
- **Invalidated by what changed.** `Viewer::invalidate(region)` lets go of every cached tile, at every level, that
  covers any of the region a change returned (and undo or redo returns). The next frame makes those it reaches
  again, from the stack as it is then. Nothing else is let go, and a test holds that painting inside one tile makes
  that tile and its ancestors again, and nothing else.
- **The oracle.** `rocketfactory_raster::view::render` is the CPU's: the same level-0 tiles from `composite`, the
  same means, and the same nearest lookups. The device is held to it within `F16_TOLERANCE` over views zoomed in,
  at actual size, between levels and zoomed out to level 3. On llvmpipe it came within 4.9e-4: the half floats' own
  rounding.
- **What a frame's time is.** The time from asking for the frame until the device has finished it. The frame is a
  buffer the size of the view, not presented: presenting is the host's (a canvas in a browser, a surface natively),
  and comes with the surface adapter.

## Alternatives that lost

- **Composing every frame from the layers.** With nothing cached, a 1080p frame at actual size makes 48 level-0
  tiles: about 1 s on llvmpipe (the cold frame above). Even a GPU twenty times faster would miss 60 frames a
  second.
- **A mip pyramid of each layer, composited at the view's level.** It would let a zoomed-out view composite few
  pixels. But blend modes, masks, clipping and adjustments do not commute with averaging, so the result would not
  be the mean of the composite. It would also hold a pyramid of every layer, and it lost on both counts. Means of
  the composite are what a zoomed-out view of the composite is.
- **Bilinear or trilinear filtering of the view.** It is smoother between levels. But it needs the neighbouring
  tiles at each edge, and float coordinates on the device, which would make the oracle and the device disagree at
  edges by rounding. It is a later choice, with its own oracle.
- **Textures for the cache.** A texture array would allow filtering and is how a renderer would present. But
  `rgba16float` storage textures are an optional feature in places, and a storage buffer of packed halves works on
  every adapter and in a browser alike.
- **Full-precision tiles.** At 16 bytes a pixel the cache would hold half as many tiles in its 128 MiB. The tiles
  are a cache of a display, and half floats are what a display needs.

## Consequences

- **The 60-frames target.** Frames whose tiles are cached are well within it even on llvmpipe. The frames that make
  tiles are not:
  - a pan's new column of tiles costs a few frames;
  - zooming out to the whole document composites its level-0 tiles, some more than once (1,584 for 1,024);
  - with 256 slots, zooming back in makes the levels it passes again.

  A fuller hold, of the tiles a frame makes its tiles from as well, is card rocketfactory-40's, measured against the
  1,268 tiles simulated above.

  The next steps follow from those figures: making tiles off the frame (drawing what is cached, coarser tiles
  standing in, and refining as tiles arrive); more than one buffer of slots; and prefetching along a pan. Each is
  measured against these figures.
- **The RTX figures** were taken through Direct3D 12 and Vulkan (`WGPU_BACKEND=dx12` or `vulkan`,
  `--adapter fastest`) with the harness before frames held their cached tiles. `docs/trials-results.md` keeps them
  beside these. Their cached frames stand; their worst frames include tiles made again in the same frame. The rerun
  on the RTX with this viewer is card rocketfactory-40's.
- **The browser floor waits.** SwiftShader in the browser step comes with card rocketfactory-32, which is not on
  this lane.
- **Presenting a frame** (a surface, a canvas) comes with the host and the surface adapter (host M1). The viewer
  gives it a buffer, or, later, a texture.
