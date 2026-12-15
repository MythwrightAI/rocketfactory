# 0013: A selection is a mask channel kept beside the stack in raster, its background selecting nothing or everything, changed by exact operations on its words

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-42 brings selection M1 (docs/spec.md, Pieces and sizes). A selection is a mask channel of raster's
mask tiles, sparse, copy-on-write and undoable. It covers the rectangle and ellipse marquees with add, subtract and
intersect, the polygon and free lassos, and the wand (tolerance, contiguous or not, sampling the merged image or the
layer). It also covers feather (a Gaussian, its radius in pixels), grow and shrink, invert, select all and none, and
transform (move, scale and rotate) with resampling. Every change is bounded in bytes before it allocates, as raster's
are, every refusal is a sentence, and each operation has a CPU oracle with tests. It builds on raster 3's masks
(decision 0008) and on raster 1's tiles and undo (decision 0006). It was written as 0010; raster 5 took that number,
and 0011 and 0012 are held by raster's lanes, so it is 0013.

**What Argo gives, as a contract** (`argo-editor`'s `painting/selection.rs`, read only):
- a fresh shape met with the standing selection: replace, add as a per-pixel maximum, subtract as `a × (1 − b)`;
- soft selections kept soft through every combination;
- a lasso rasterised by the same filler as shapes, its edge as soft as a drawn one;
- the wand on the composite, a squared colour distance, four-connected, and its non-contiguous twin with a soft edge;
- feather as two box passes a side, and expand as a square window;
- invert within the artboard, and a selection of nothing stored as none.

**What is not settled by the card.** Where the selection lives, and so how undo keeps it. What "all" means on an
unbounded canvas. How soft values combine, and what a feather's radius and a wand's tolerance measure.

**Measured.** The crate's `selection` example (`cargo run --release --offline --locked -p rocketfactory-raster
--example selection`), on the development machine (Linux under WSL2, one thread), 2026-12-15. One 8192 × 8192 layer
in half floats, 256-pixel tiles: a sky with a gentle gradient above a wavy horizon, noise below it. "Kept" is the
selection's tiles held pixel by pixel afterwards, and their bytes. The ellipse is inscribed in the canvas less 512 a
side; the wand's sky is the merged wand at tolerance 0.15.

| Operation | From | Time | Kept tiles | Kept MiB |
|---|---|---|---|---|
| Rectangle marquee | none | 0.009 s | 116 | 14.5 |
| Ellipse marquee, anti-aliased | none | 0.063 s | 108 | 13.5 |
| Free lasso of 10,000 points | none | 0.054 s | 127 | 15.9 |
| Wand, layer, not contiguous | none | 1.25 s | 46 | 5.8 |
| Wand, merged, contiguous | none | 1.74 s | 46 | 5.8 |
| Feather 4 / 32 / 250 | ellipse | 0.023 / 0.10 / 2.5 s | 116 / 144 / 304 | 14.5 / 18.0 / 38.0 |
| Feather 4 / 32 | the wand's sky | 0.026 / 0.12 s | 176 / 187 | 22.0 / 23.4 |
| Grow 16 / 100 | ellipse | 0.045 / 0.23 s | 116 | 14.5 |
| Shrink 16 | ellipse | 0.045 s | 108 | 13.5 |
| Grow 16 | the wand's sky | 0.053 s | 114 | 14.2 |
| Invert | ellipse | 0.001 s | 108 | 13.5 |
| Move by (100, 37) | ellipse | 0.32 s | 112 | 14.0 |
| Rotate 10° / scale 0.5 / scale 1.5 | ellipse | 0.42 / 0.61 / 0.77 s | 116 / 52 / 172 | 14.5 / 6.5 / 21.5 |

- **Only edges cost.** A selection of an 8k ellipse keeps 108 of its 1,024 tiles pixel by pixel. The rest are one
  word each, or not stored.
- **Grow was 14 to 25 times slower** before its inner loops ran along slices with the pick inlined (0.65 s at 16,
  5.8 s at 100). Picking within a disc is two lookups a row of the disc in a table of runs, and the table, built
  from slices, is what the compiler can do many words of at once.
- **The wand's time is mostly the composite**, read a tile at a time, and the flood over a byte a pixel.

## Decision

- **A selection lives in raster**, as its module `selection`, not in a crate of its own. The spec's capability map
  puts selections in raster. A selection is made of raster's mask tiles, whose storage is the crate's own, and the
  wand reads the stack and its composite.
- **A document keeps it beside the stack**, not inside it.
  - The stack is what composites, and a selection changes nothing on screen.
  - Each undo step keeps the stack and the selection as they were, each one shared pointer until it is changed
    (decision 0006). A change to one shares the other whole.
  - `Document::select(label, change)` makes a selection change one step, the change given the stack to read. A
    refused change adds no step and changes nothing. The document counts the selection's tiles in its memory.
  - A document's selection keeps 16 bits a pixel, as its stack does, in the stack's tiles and held to its limits.
    `Document::with_selection_depth` asks for 8.
- **A selection is a `Mask`** (decision 0008): one channel of tiles, 8 or 16 bits, sparse, shared until written, a
  tile all of whose pixels are one word kept as that word.
- **Its background selects nothing or everything.** Every tile not stored holds the mask's empty word, 0 or the
  most.
  - Selecting all and selecting none store nothing.
  - Inverting makes each word `w` into `most − w`, the background too. It copies only the tiles kept pixel by pixel,
    and inverting twice is the selection again, to the word.
  - So "all" is the whole unbounded canvas, as a layer's canvas is, not a document's rectangle. An editor that wants
    the canvas selected selects its rectangle.
- **Combining acts on the words**, so each way is exact.
  - Replace takes the shape alone. Add takes the larger word, as Argo does. Intersect takes the smaller.
  - Subtract takes the smaller of the standing word and the shape's inverse, `min(s, most − f)`. It is intersecting
    with the inverse, to the word, which a test holds.
  - Adding or intersecting a selection with itself changes nothing. A pixel subtracted from itself keeps
    `min(a, 1 − a)`: nothing where it was whole, at most half where it was soft.
  - Only the tiles the shape holds are visited. A shape tile that selects all of its tile leaves a standing tile
    shared, made one word, or let go, never copied.
- **The shapes.**
  - A rectangle selects its pixels whole.
  - Without anti-aliasing, a polygon (which both lassos make) selects a pixel whole when the path winds around its
    centre, either way, any number of times: the nonzero rule, exactly.
  - Anti-aliased, it covers each pixel by the signed area it encloses there, its windings summed and the sum's size
    held to 1. Signed areas are accumulated along each row, in 64-bit floats, a band of tile rows at a time.
  - For a path that does not cross itself, that is the area it encloses, exactly. A test holds every pixel of six
    random polygons to its area clipped exactly, within one word.
  - **What a lasso that crosses itself selects.** By centres, every region it winds around. Anti-aliased, a pixel
    wholly inside or outside such a region is the same, and a pixel its edges pass through may not be.
    - Where the two lobes of a crossing share a pixel, their areas, of opposite windings, cancel. A bow tie crossing
      at a pixel's centre leaves that pixel at 0, where the area it encloses is a half.
    - Where an edge is gone over twice, its area counts twice before the hold. A square wound twice with edges at
      half pixels has its edge pixels at 1, where once round gives a half.
    - A test pins both. An exact nonzero area at crossings is left for a later card: a drag rarely crosses itself
      inside a pixel, and the cost would be sorting each row's edges.
  - A tile no edge passes through is one word, read from the band, so a large shape keeps only its edges. Level
    edges, which enclose no area, mark the tiles they pass through as the others do. Leaving them out filled tiles a
    level edge cuts as one value: the council found it (a square of 10 to 300 drawn as a polygon was 7,680 pixels
    wrong), and two tests now hold it.
  - Time grows with the rows each edge spans, and without anti-aliasing with the rows times the edges. The limit on
    points bounds memory, not time: 4,096 edges each 8k rows tall take about a second.
  - An ellipse is that polygon, its points close enough that no edge strays more than 1/1024 of a pixel.
  - A polygon has 3 to 2²⁰ points, finite and within 2³⁰ of the origin (`MOST_COORDINATE`), which every selected
    pixel stays within.
- **The wand** takes a point, a region to search, a tolerance, contiguity and where to sample.
  - It needs a region, since transparent canvas goes on for ever.
  - A pixel matches when each channel is within the tolerance (0 to 1) of the seed's. Red, green and blue are put
    through the sRGB curve first where the words are linear light, so a tolerance is a step of what is seen.
  - Contiguous is four-connected, as Argo's is. The merged image is the composite, unpremultiplied, and a layer is
    its own pixels. Its edge is hard.
- **Feather** is a Gaussian of standard deviation `radius / 3`. It reaches `radius` pixels each way, rounded up, its
  weights summing to 1, run across and then down. A hard edge then rises over about `radius` pixels each side. The
  radius runs from 0 to 250, and below half a pixel nothing changes. A test holds it within one word of the
  Gaussian summed in two dimensions.
- **Grow and shrink** take the most and the least word within a disc, every pixel whose centre is within the
  radius. They are exact on the words. Shrinking is growing the inverse, to the word, and a grown square's corners
  are round. The radius runs from 0 to 500.
- **A transform** is an affine map (`Affine`: move, scale, turn, composed).
  - Each result pixel reads the selection where the inverse takes its centre, bilinear between the four nearest
    words.
  - Where it shrinks, a result pixel is the mean of `n × n` such reads spread over it. `n` is the inverse's larger
    singular value, rounded up, so a turn reads once. Shrinking past 1/64 is refused.
  - A move by whole pixels moves the words exactly, and four quarter turns are the selection again.
  - The background stays: everything but a hole, moved, is everything but the moved hole.
- **A tile at a time.** Feather, grow, shrink and transform each remake a tile from a window of what it reads.
  - A tile whose window is one word throughout, by its tiles or by its words, stays that word.
  - So the background is never computed, and only tiles near an edge cost anything.
- **Bounded before allocating**, at the selection's limits (the stack's in a document): pixels in one change, tiles
  kept, and bytes. A change counts every tile it may make pixel by pixel, at `side² × (2 + depth)` bytes. It adds
  what it holds while making them:
  - a shape: its band of 64-bit cover (`(width + 2) × side × 8`), and the tiles an edge passes through;
  - the wand: a byte a pixel of its region, four more for its queue when contiguous, one tile's colours, and every
    tile the region reaches;
  - feather, grow and shrink: the one window they read at a time, with its table or blur;
  - a transform: the tiles its result may hold pixel by pixel;
  - combining: the tiles it makes beyond those it shares.

  The tiles visited are held to the tile limit as they are gathered. Each refusal is a sentence that says what to do
  instead, and the selection is as it was.
- **Every change returns the region that changed**: the tiles whose words changed, whole. It is `EVERYWHERE` when the
  background changes, as select all, select none and invert make it.

## Alternatives that lost

- **A crate of its own.** Raster would have to open its tile storage to another crate, and the wand reaches into the
  stack. The spec places selections in raster.
- **The selection inside the stack.** Undo would keep it with no new code. But the stack would hold something the
  composite never reads, and the stack's own changes would carry it.
- **Argo's product forms**, `a × (1 − b)` to subtract and `a × b` to intersect. They round, so the laws of sets hold
  only within a word. With the minimum, subtracting is exactly intersecting with the inverse.
- **"All" as a document's rectangle**, as Argo's artboard is. Raster has no document size, and its layers have an
  unbounded canvas. A background word makes all, none and invert free and exact.
- **8 bits by default.** It is half the memory, but a feathered edge in a 16-bit document would band in 256 steps.
- **Feather as box passes** (Argo's), or a recursive approximation of a Gaussian. Both are faster at large radii,
  but the card asks for a Gaussian, and the oracle should be the thing itself.
- **A square window to grow** (Argo's). It is cheaper, but it keeps a grown shape's corners square and reaches
  further along the diagonals than along the sides.
- **A squared distance over linear values** for the wand. Equal steps of linear light are not equal steps to the eye,
  so a tolerance would take far more of the shadows than of the highlights.
- **Bicubic resampling for a transform.** It overshoots 0 to 1 near an edge, which a mask would have to clamp.
  Bilinear stays within its four words.

## Consequences

- Nothing reads the selection yet. A brush dab, a fill or a filter limited by it, and a layer mask made from it,
  come with the cards that need them (paint M1 first). They multiply by `Selection::mask`.
- The GPU has no selection pass yet. Feather and transform are the natural first ones, held to these oracles within
  a word, as the composite is held to its own.
- Feather at 250 pixels takes 2.5 s over an 8k ellipse in one thread, and the wand nearly 2 s on an 8k layer. Threads
  or the GPU are the step after, measured against these figures.
- An editor binds "select all" to the canvas's rectangle when it wants a bounded selection, as the decision says.
- Refine edge, quick mask, a soft-edged colour range and an anti-aliased wand are later cards. Each makes a fresh
  mask and meets it with the selection as these do.
