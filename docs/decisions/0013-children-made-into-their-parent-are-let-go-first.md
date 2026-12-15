# 0013: Children made into their parent are let go first

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-46 (raster 7) comes from the council's review of rasters 5 and 6 (decisions 0010 and 0012). A
frame holds the cached tiles of the view's own level before it makes anything. The tiles below them, which it makes
missing tiles from, are held only once it reaches them. So making one tile may let go of a cached tile the frame
reads later, and the frame makes it again. With 256 slots, raster 6 made 2,062 tiles zooming out and 960 zooming in on
the `frames` path, 258 of them again within a frame.

Opus proposed two mechanisms together: mark everything a frame will read as lately used, and let a made tile's
children go first. Raster 7 was first built with both (at ada021a). The council then switched each off in turn:

| Switched off | Zoom out / zoom in, tiles made |
|---|---|
| nothing | 1,230 / 493 |
| the marking | 1,230 / 496 |
| children going first | the made-once test fails |

So nearly all the gain is children going first. The marking also cost what it did not earn, as the alternatives
below say. It builds on raster 6 (decision 0012), and is numbered after it.

## Decision

- **Children made into their parent are let go first.** Once a coarser tile is made from its four children, they are
  marked least lately used. Nothing reads them again until a view at their level does, and their parent stands for
  them meanwhile. So the cache keeps the coarser levels a zoom passes through over level-0 tiles their parents
  already stand for.
- **Within a budget, below the view's level, they are held no longer.** A budgeted frame holds what it makes until it
  is drawn. Children made into a parent below the view's level are let go of then, so their slots serve the rest of
  the frame, and a frame makes a zoomed-out view in the slots `View::held_at_once` counts. Children the frame draws
  from (a view's own tiles, made into the level above it ahead of a zoom out) stay held.
- Both apply to `Viewer::draw` and `Viewer::draw_within`. Nothing more is held than before, so `View::held_at_once`
  still bounds a frame and no view is refused that drew before. `Viewer::holds(key)` says whether a tile is cached,
  for a test to count what a frame must make.

**Measured** on llvmpipe (Mesa 26.0.3 through Vulkan, on this machine's Ryzen 9 7950X under WSL2, 2026-12-15), 256
slots, on raster 6's head with its strips held and let go in one order (decision 0012), with other work on the
machine at a load average of 9 to 10 on its 32 threads.

Frames that make every tile they reach (`frames`, raster 5's path); the tiles made do not depend on timing:

| Phase | Raster 6: tiles made | composites | worst frame | Raster 7: tiles made | composites | worst frame |
|---|---|---|---|---|---|---|
| zoom out | 2,062 | 1,584 | 2,592 ms | 1,230 | 910 | 874 ms |
| zoom in | 960 | 800 | 2,128 ms | 496 | 423 | 976 ms |

Frames within a budget (`frames --budget`), raster 7 then raster 6, one after the other on the same load:

| | Raster 7 | Raster 6 |
|---|---|---|
| frames past the cold one over 16.7 ms | 4 of 649 | 57 of 930 |
| the pan at actual size: sharp frames, longest wait | 79 of 120, 475 ms | 64 of 120, 320 ms |
| the whole document sharp after the zoom out | 5.2 s | 8.5 s |
| the last view sharp after the path | 52 ms | 0 ms |

- **Zooming out makes 40% fewer tiles and composites 43% fewer** with 256 slots. Its worst frame is about three times
  faster (raster 6's from its own run).
- **Zooming back in makes about half the tiles.** The coarser levels made on the way out are no longer let go for
  level-0 tiles their parents stand for.
- **Within a budget** the whole document was sharp 3.3 s sooner, and the pan sharp in more frames. One run each does
  not say more. The frames over 16.7 ms are drawing on the loaded processor; their count moves with the load from run
  to run (raster 6 had 1 of 586 at a load of 7).
- **The gain appears only when the cache is full.** With the 2,048 slots the RTX run used, nothing is let go, and
  raster 7 is close to raster 6 (`docs/trials-results.md`, taken at ada021a with the marking still in).
- **A frame makes no tile twice on what was measured:** the `frames` path, and a test drawing a zoom out to level 3
  and back through 24 slots that holds each frame to exactly the tiles it needs. It is not true of every cache: at
  12 to 16 slots the council found frames that made more than they needed.

## Alternatives that lost

- **Marking what a frame will read as lately used, before making anything.** It was built first. Before any work, a
  frame walked the view's tiles and, under each not cached, the tiles it is made from, and marked each cached one.
  - It saved 3 of the 1,299 tiles on the measured path, and the budgeted figures were no worse without it.
  - The walk visited every tile under the view within the stack's bounds, outside the budget: on a document of two
    specks a million pixels apart on the diagonal it took 461 to 471 ms a frame against an 8 ms budget (a test now
    holds such a frame to its budget).
  - In a budgeted frame its order was not the frame's (nearest the centre first), and it never marked the coarser
    tiles drawn as stand-ins, so "every tile the frame will read" did not hold there.
- **Holding everything a frame reads first.** It made 1,268 tiles zooming out on the council's simulation, a few more
  than letting children go first. It holds more slots than `View::held_at_once` counts, so a view that draws now would
  be refused, or the hold would need a fallback.
- **Letting go of children at once**, their slots freed when their parent is made. A pan back at their level would
  make them again even with slots to spare. Least lately used keeps them while nothing else wants the slot.

## Consequences

- A test draws a zoom out and back through 24 slots and holds every frame to making exactly the tiles it needs; it
  fails without children going first (frame 24 made 111). Another draws a level-2 view within a budget in the 9 slots
  it holds at once, in one frame; it fails without the budgeted release. A third holds a frame over the sparse
  document to its budget.
- A view back at actual size after a long zoom out may find its level-0 tiles gone first, and makes them again.
- The RTX figures in `docs/trials-results.md` were taken at ada021a, with the marking; they have not been taken again.
