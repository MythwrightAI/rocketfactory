# 0006: Raster tiles are 256-pixel squares of 16-bit words, and undo keeps the stack before each step, sharing what it did not change

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-33 begins raster M1 (docs/spec.md, Pieces and sizes) with its first slice, the `raster` crate.
That slice holds an image as tiles, a stack of pixel layers and undo. Two shapes chosen here are hard to change once
the GPU composite, the brush and the formats are built on them: the tile, and the undo step. This entry records both,
with what was measured. It was written as 0008 and took 0006 as it landed first; the browser tests (lane
rocketfactory-32) and the codec helper take the numbers after it.

**What the card and the spec ask.** The card asks for f16 RGBA in the working space, tiles of a measured size (256 to
start), and copy-on-write tiles, so that an undo step costs only what changed. The spec's Risks say something
else: "Half floats hold about 11 bits near white, less than 16-bit integers: a 16-bit document keeps u16 storage."
Both are right about different files. A working space is linear, and holds colours outside 0 to 1: a P3 colour in
linear sRGB has a channel below 0, and a highlight is above 1. Only a float keeps those. A 16-bit integer file must
come back to the word when it is written again, and only an integer does that.

**What Argo gives, as a contract** (`argo-raster`'s `tiles.rs`, `argo-editor`'s `painting/history.rs`, read only):
- tiles of 256 pixels over an unbounded canvas, a tile never written not stored, in a `BTreeMap` so order is the same
  everywhere;
- `Arc` tiles, so cloning a layer clones pointers and a stroke copies only the tiles it touches;
- a history of 100 steps, each with a label and the region it changed, where a new step drops the redo branch.

Argo's tiles are 32-bit floats, 1 GiB per 8k layer. Its steps are an edit and its inverse.

**Measured** with the crate's `memory` example (`cargo run --release --offline --locked -p rocketfactory-raster
--example memory`), on the development machine (Linux, WSL2), 2026-12-15. Each row is a fresh process. The document
is 8192 × 8192 in half floats with 20 layers:
- a photo of noise over the whole canvas;
- nine layers filled with one colour over the whole canvas;
- ten layers painted with noise over a 1024-pixel square each.

Then 100 steps follow, each a square dab of noise on the photo at its own place. That a step is one square dab is
an assumption: a brush stroke is many dabs in one step, and touches more tiles along its path, so the comparison
between tile sizes may move for strokes. "Counted" is what the document
counts (`Memory`); "resident" is the process's resident set, from `/proc/self/statm`.

| Tile | Document: counted | resident | Dab | 100 steps: counted | resident | Mean step |
|---|---|---|---|---|---|---|
| 64 | 606.1 MiB | 627.5 MiB | 32 px | 45.2 MiB | 71.0 MiB | 0.90 ms |
| 64 | | | 200 px | 91.4 MiB | 117.3 MiB | 2.55 ms |
| 64 | | | 500 px | 280.0 MiB | 309.2 MiB | 6.09 ms |
| 128 | 614.2 MiB | 647.6 MiB | 32 px | 28.6 MiB | 23.3 MiB | 0.20 ms |
| 128 | | | 200 px | 93.1 MiB | 88.2 MiB | 1.06 ms |
| 128 | | | 500 px | 307.9 MiB | 305.8 MiB | 4.87 ms |
| **256** | **637.2 MiB** | **657.7 MiB** | 32 px | 68.8 MiB | 55.8 MiB | 0.35 ms |
| **256** | | | **200 px** | **161.3 MiB** | **148.8 MiB** | **1.32 ms** |
| **256** | | | 500 px | 437.3 MiB | 427.9 MiB | 5.92 ms |
| 512 | 692.1 MiB | 709.2 MiB | 32 px | 234.6 MiB | 220.1 MiB | 1.13 ms |
| 512 | | | 200 px | 402.6 MiB | 388.1 MiB | 2.43 ms |
| 512 | | | 500 px | 792.6 MiB | 781.2 MiB | 6.46 ms |

- **Every layer full is the worst case.** Every layer its own pixels everywhere, at 256: one layer is 512.0 MiB
  counted and 516.2 MiB resident, two 1024.0 and 1032.3, four 2048.1 and 2064.5. So 20 layers come to 10,240 MiB.
- **The filled layers cost almost nothing.** The nine filled layers are 9,216 tiles at 256 that each hold one
  pixel's words, a few bytes apiece.
- **Counting agrees with the process.** What the document counts is within 6% of the resident set on every whole
  document. A step's figures differ more where the allocator keeps or reuses what was let go.
- **Small tiles copy a large map.** At 64, a step copies the photo's map of 16,384 tiles (384 KiB). That is why its
  32-pixel dabs cost more than 128's and take 0.9 ms. At 256 the map is 1,024 tiles (24 KiB a step, 2.3 MiB of the
  68.8).

## Decision

- **A tile is a square, 256 pixels a side.** That is the default, and a stack may ask for any power of two from 32
  to 1024. One size holds for a whole stack. 128 measured cheaper and faster for undo on the CPU. 256 stays the
  default until the GPU composite measures what a tile costs it: 128 has four times the tiles to upload and draw
  (4,096 per 8k layer, against 1,024). Changing it is one parameter.
- **A pixel is four 16-bit words, straight alpha.** Two formats read the same words. Storage, copies and undo cost
  the same in either; only reading and writing a pixel differ.
  - **F16 is the default:** IEEE half floats in the stack's linear working space. A colour channel keeps values
    below 0 and above 1, up to ±65504.
  - **U16 is for a 16-bit integer document's own words**, kept exactly, all four of every pixel, colour under no
    alpha included. A colour channel is held to 0 to 1.
  - **U16 words stay in the file's encoding.** A working space is linear light, and an encoding is applied once, at
    a boundary (colour M1's first rule). So a U16 stack's words are not working values; they are decoded before
    blending. The stack cannot yet name the file's encoding (a transfer function and primaries), so `composite`
    refuses a U16 stack in a sentence until it can. A later slice gives the stack its encoding and decodes on read.
  - **How values are stored.** In both formats not a number is stored as 0. In F16 a negative zero is stored as
    zero, and a pixel whose stored alpha is 0 is four zero words whatever its colour, so equal pixels have equal
    words. U16 keeps every word as given.
- **Storage is sparse, and a uniform tile is one pixel.**
  - A tile never written is not stored, and reads as transparent.
  - A tile whose pixels are all the same words is kept as those words alone. A fill covering tiles whole sets them
    so without writing each pixel, and a write that makes a tile uniform folds it back.
  - A tile is let go only when every word of it is zero.
  - A fill never sets whole a tile cut where the canvas ends, since that tile holds a pixel (at `i32::MAX`) no rect
    reaches.
  - The map of tiles is ordered by row, then column, as Argo's is.
- **Writes copy only what they touch.** Tiles, and each layer's map of tiles, are shared (`Arc`) until written. A
  stack is a plain value: cloning it copies pointers. A write copies the map of the layer it writes once, and then
  each tile it writes. The layer's other tiles, and every other layer, stay shared.
- **An undo step keeps the whole stack as it was before the change**, beside its label and the region it changed.
  - That stack shares everything the change did not copy. So a step costs the tiles the change wrote and one copy
    of the written layer's map. A change to a layer's opacity, fill, visibility, lock, name or place copies no tile
    and no map.
  - A change that fails puts the stack back as it was, however far it got, and adds no step.
  - A new step drops the redo branch.
  - At most 100 steps are kept (Argo's number; a document may ask for another), the oldest let go first.
- **A locked layer refuses** changes to its pixels, its opacity and fill, and being removed. It may still be shown,
  hidden, renamed, moved and unlocked.
- **Ids are per stack value.** The next id is part of the stack, so undoing an insert takes its id back, and the next
  insert may give it again. Within one stack value no id is given twice.
- **Limits bound every change, read and composite before anything is allocated.**
  - A change is held to the pixels in one change (2²⁸ by default) and to the tiles in one layer (2²⁰). It counts the
    tiles the layer holds and those the change may add, so a clear, which adds none, is never refused for tiles.
  - A change is also held to the bytes of tiles it may write pixel by pixel, within the decompressed bytes (1 GiB). A
    write counts every tile it reaches. A fill counts the tiles it covers only in part, since those it covers whole
    become one pixel's words. A clear counts the stored tiles it covers only in part. So a fill one pixel high across
    a 16k canvas, or a clear cutting through stored tiles, is refused before a tile is spread; at 256 a change spreads
    at most 2,048 tiles.
  - A read (`Stack::read`) and a composite are held to the pixels in one change and, at 16 bytes a pixel, to the
    decompressed bytes (1 GiB by default, an 8192 square). Past either they are refused in a sentence, and a larger
    document is read or composited a region at a time. `Pixels` has no public read of its own.
- **The composite's CPU oracle** blends the visible layers, bottom first, in f32 on the stored values: "source over",
  with the pixel's alpha times the layer's opacity times its fill. It blends each layer straight from its tiles, so
  the result is the one buffer it allocates, and it returns premultiplied values. The GPU composite is to be held to
  it within F16's tolerance, as the gpu crate's shaders are held to theirs.

## Alternatives that lost

- **f32 tiles, as Argo's are.** They are exact for every working value, but cost twice the memory: 1 GiB per 8k
  layer, 20 GiB for 20 full layers. They also cost twice the upload to a GPU.
- **u16 alone, as the spec's Risks line says.** It cannot hold a working value outside 0 to 1, so a P3 colour in
  linear sRGB would be clipped, and so would a highlight. In linear light it is also coarse in the shadows: at 0.001
  its step is about 1.5% of the value, against a half float's 0.1%, which the crate's tests hold. It stays, as the
  U16 format, for the files it is right for.
- **f16 alone.** A 16-bit integer file would not come back to its words, so opening and saving it would change it.
- **Undo as an edit and its inverse, as Argo's is.** Every operation then needs its inverse written and kept in
  step. A snapshot of a value that shares what it did not change costs the same memory, the touched tiles, with one
  path for every operation.
- **Copying a layer's pixels for each step.** An 8k layer is 512 MiB, and 100 steps would be 50 GiB.
- **A map of maps**, the tiles grouped in shared chunks, so that a step copies only the chunks it touches. At 256 the
  flat map's copy is 24 KiB a step (2.3 MiB in 100), too little to be worth a second level. It is the change to make
  if a smaller tile is chosen: at 64 the map is most of what a small dab costs.
- **512-pixel tiles.** They mean fewer tiles for a GPU, but the undo of 100 dabs of 200 pixels costs 2.5 times as
  much as at 256, and of 32 pixels 3.4 times.

## Consequences

- An 8k × 8k document whose 20 layers are all full is 10 GiB in memory, past the 4 GiB a wasm32 module can address.
  The spec's answer is tiles spilled to disk (OPFS in a browser), with the composite below the active layer cached.
  Neither is in raster 1: a document that size runs natively today and not in a browser.
- The history is bounded by steps, not by bytes, and the limits bound a change, not a document: 2²⁰ tiles a layer
  is 512 GiB at 256. 100 dabs of a 500-pixel brush hold 437 MiB, and 100 whole-layer filters on an 8k layer about
  50 GiB. A byte budget for a document and its history, and spilling the oldest steps' tiles, come with the spilling
  above, as a card of their own.
- The GPU composite card measures tile sizes on WebGPU and natively, against this entry's figures, and changes the
  default by a new entry if 128 (or another size) wins there.
- Blend modes, groups, masks, adjustment layers and selections are later slices of raster M1. Each adds to the
  stack as a plain value and to the oracle, under this tile and this undo.
- `Format` is chosen per stack. Mixing formats in one document, such as a U16 layer read from a file inside an F16
  document, would need a conversion on insert, which a later slice decides.
