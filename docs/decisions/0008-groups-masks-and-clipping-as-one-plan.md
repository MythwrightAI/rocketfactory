# 0008: Groups, masks and clipping composite as one plan of six operations, run alike on the CPU and the GPU

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-35 (raster 3) brings groups (pass-through and isolated, nested), a mask on a layer or a group
(8- or 16-bit, a channel of tiles), and clipping to the layer below. It asks for a CPU oracle, the GPU held to it
within F16, and undo for every change. It builds on raster 1 (decision 0006, as corrected after the council) and
raster 2 (decision 0007), and is numbered after them.

**What the open specifications give.** W3C's Compositing and Blending Level 1 defines isolated groups: a group
composited on its own and then blended as one. It defines `source-atop`, which draws a source only where the
backdrop is. The pass-through group, layer and group masks with a value per pixel, and clipping sets are not in any
open specification. Professional image editors share their behaviour, and it is written here from that behaviour,
in our own words. Argo composited groups inside its editor's graph, so no contract was taken from it for these.

**What raster 1's council asked of anything that composites** (decision 0006, corrected): every buffer held to the
stack's pixel and byte limits before it is allocated, and each layer read straight from its tiles, never copied
whole first. A composite that nests groups needs more than one buffer, so the bound is on the buffers it needs at
once.

**Measured.** On the software device (llvmpipe, Mesa 26.0.3, through Vulkan), 2026-12-15:
- **The documents.** Six were made from seeds. Each has groups two deep, pass-through and isolated, and every group
  has a mask, 8-bit or 16-bit. A third of the layers have masks of their own, and half are clipped. The 17 modes
  are dealt out in turn to layers, clipped layers and groups. Colours run past 1.
- **The result.** The plans came to 88 operations, every one of the six kinds among them. Each document was
  composited over 7,680 pixels on the device and on the CPU, and every channel was equal (a difference of 0).
- **The test catches faults.** Each of two faults planted in the WGSL was refused, with the pixel and both values.
  A pass-through's mix scaled by 0.99 differed by 2.8e-3, and a clipped layer drawn over rather than atop by 6.1e-3.

## Decision

- **A stack is a tree of entries.** An entry is a pixel layer or a group of entries, bottom first, nested to the
  stack's depth limit (32). Every entry has an id, a name, an opacity, a blend mode, visibility, a lock and at most
  one mask. A layer also has its fill and pixels and may be clipped. A group has its entries, and is pass-through
  (a new group's way) or isolated. The entries' total is held to the stack's limit of layers, those in groups
  counted.
- **A pass-through group** composites its entries straight onto what is below it, each in its own mode.
  - At opacity 1 with no mask it is exactly its entries in its place. The tests hold this to the bit against the
    same layers with no group.
  - Otherwise, what was below is copied, the entries are composited onto the copy, and the result moves from before
    to after by the group's opacity times its mask's value: `before + (after − before) × t`, every channel.
- **An isolated group** composites its entries onto a transparent buffer. The buffer, unpremultiplied, is then
  blended over what is below in the group's mode and at its opacity, its alpha times the group mask's value.
- **A mask** is one channel of tiles, 8 or 16 bits a pixel, stored as pixels are (decision 0006): sparse, shared
  until written, a uniform tile kept as one value. A mask starts revealing everything or hiding everything, and
  costs nothing until written. A tile written back to that start is let go. A change to a mask is held, as one to
  pixels is (decision 0006), to the bytes of tiles it may write pixel by pixel, before anything is allocated: a
  write every tile it reaches, a fill the tiles it covers in part, and a fill with the mask's own empty value the
  stored tiles it cuts through, each spread to full size (tests for the thin fill and for that clear).
  - A layer's mask scales each pixel's alpha, held to 0 to 1, before opacity and fill.
  - A group's mask scales what the group composites, as above.
- **Clipping.** A layer marked clipped is drawn only where the nearest unclipped layer below it in the same group
  (its base) is.
  - The base and the clipped layers above it in a row are a set. The base is composited alone at its fill, in
    normal mode, onto a transparent buffer.
  - Each clipped layer is then blended onto that buffer by `BlendMode::atop`: W3C's `source-atop` with the
    general formula, `co = Cs' × αs × αb + cb × (1 − αs)`, the alpha staying the base's. Its strength is its own
    opacity times fill, in its own mode.
  - The set is then blended over what is below, in the base's mode, at the base's opacity.
  - A hidden base hides its set.
  - A clipped layer with no layer under it to clip to is drawn unclipped, and is the base of the clipped layers
    right above it. That is the lowest entry of a group, or a layer right above a group, since in raster 3 a group is
    never a base and never clipped. So with two clipped layers right above a group, the first draws as it is and the
    second only where the first is (a test).
  - **An entry inserted into a clipping set changes it.** An empty layer put between a base and its clipped layers
    becomes their base, and they no longer show until it has pixels. An empty group put there leaves them with no
    base, so the first of them draws unclipped and is the others' base. Both are what the rules above give, and
    each insert reports the region it changes (below).
  - Which way a base composites is decided by the tree alone. A base with clipped layers composites through its
    set's buffer whether or not any of them shows, has pixels or has opacity. A base with none composites as an
    ordinary layer, so a stack of layers alone composites as raster 2's did, to the bit (a test).
  - So showing, hiding, painting or fading a clipped layer changes only its own pixels. The two ways round
    differently, by up to 1.2e-7, and a base that switched between them as its set came to show or stopped
    showing changed by that much everywhere it is, outside the region its change returned. The council found it.
- **Every change returns the region it changes**, all of it.
  - The composite reads a list of entries in runs: a group alone, or a layer and the clipped entries right above
    it. One function finds them, for the plan and for the regions alike, so the two cannot drift apart.
  - A change's region is then the entry's stored tiles (a group's: every layer's in it), joined with those of:
    - every entry in the run it is read in;
    - every entry in the run just below its place, whose set it may join, leave or end;
    - the clipped entries directly above it, which draw unclipped above a group.
  - A structural change takes this before and after itself: a move at both places, `set_clipped` before and after,
    and an insert by `Stack::affected` of the new entry.
  - A seeded random test holds it exactly. It makes 200 random trees of layers and groups, clipping, masks, modes,
    opacities and fills, and makes 12 random changes of every kind to each. Each change is composited before and
    after, and every pixel outside the region it returned must be equal to the bit. The rule before this one
    failed it.
- **A locked group holds everything in it.** Nothing in it is changed, inserted, reordered, moved in or out, or
  removed. Neither is the group's own opacity, mode, mask or kind. It, and anything in it, may still be shown,
  hidden or renamed, and the group itself moved and unlocked. A group with a locked entry inside is not removed
  whole.
- **The composite is a plan.** `raster::plan` reads the stack once into a list of operations on a few buffers:
  `Clear`, `Copy`, `Over` (a layer), `Atop` (a clipped layer), `OverBuffer` (an isolated group or a finished set)
  and `Mix` (a pass-through group's opacity and mask).
  - The plan borrows the layers and masks and copies none of them.
  - A buffer is used again once it has been consumed, so a plan needs one buffer more than the deepest nesting of
    groups and sets.
  - The plan is held to the stack's pixel limit and to its decompressed bytes for the buffers it needs at once, 16
    bytes a pixel each, before anything is allocated. A stack in U16 is refused, as decision 0006 says.
- **The CPU and the GPU run the same plan.**
  - The CPU (`Plan::run`, which `composite` is) reads each layer straight from its tiles, and each mask for the one
    operation that uses it. The plan's bound counts that mask (4 bytes a pixel) beside the buffers.
  - The GPU (`rocketfactory-gpu`'s `CompositePass`, shader `gpu.composite`) does one dispatch an operation. Each
    dispatch is the same arithmetic in WGSL, using `raster.blend`'s functions and its new `rocketfactory_blend_atop`
    and `rocketfactory_unpremultiply`.
  - Before the GPU creates anything, it sums what a run holds at once (`bytes_held`), and refuses `too_large` past
    `MOST_BYTES` (1 GiB). On the device that is the buffers, the readback, and every source (16 bytes a pixel) and
    mask (4) the plan reads, which stay until the work is done. On the host it is one source being made ready (48)
    and one mask (12). An out-of-memory error scope beside the validation one is a second line, as
    `out_of_memory`.
  - The two can then differ only in arithmetic, never in how the tree was read. The gpu crate's test holds them
    within `F16_TOLERANCE`, and within 1e-6 on the software device, which rounds as the CPU does.

## Alternatives that lost

- **Isolated groups only**, as W3C defines them. It is simpler, with one buffer and one blend for every group, but
  a blend mode inside a group would then never reach what is below the group. Editors default to pass-through, so
  that grouping layers to organise them changes nothing on screen.
- **Pass-through with its opacity applied to each entry in it.** It needs no buffer. But overlapping entries then
  show through each other, and a mask on the group could only be pushed down to every layer in it. Mixing before
  and after gives the group's opacity one meaning, whatever is inside.
- **Clipping as the base's alpha multiplied into each clipped layer**, each then composited onto what is below.
  Each clipped layer would blend against what is below the base, not against the base. A multiply clipped to a
  photo would then not multiply the photo. The set's buffer makes the clipped layers act on the base, as editors
  do.
- **A group as a clipping base, or clipped.** That is left for a later slice. It needs a group's result as a base
  and a decision on how pass-through behaves there, and the card asks for clipping to the layer below.
- **The tree walked per pixel in one shader.** WGSL has no recursion, and a stack-machine shader would hold every
  layer bound at once. A plan of dispatches is plain to compare with the CPU operation by operation.
- **A plan holding copies of its layers' pixels.** That was the first version on this lane. It doubled memory,
  which is what raster 1's council refused, so the plan borrows and reads from the tiles.

## Consequences

- `composite`, `plan` and `Stack::read`/`read_mask` are fallible and bounded. A document past the limits is
  composited a region at a time, and the tests hold both the bound and the reuse of buffers.
- The GPU pass reads each layer and mask from the stack as it records the step that uses it, and they stay on the
  device until the work is done. A device then holds every source of one plan at once, within `MOST_BYTES`, and a
  plan past it is composited a region at a time (a test refuses 300 layers over a 512 square and runs them over a
  64 square). A tile cache on the device, the spec's, is the step after this, and comes with the GPU composite
  measuring tile sizes (decision 0006).
- The browser step, which runs the shaders in a browser's WebGPU (card rocketfactory-32), is not on this lane. The
  composite joins it once both are on main. The figures above are llvmpipe's, and a hardware GPU's are a trial's to
  measure.
- Adjustment layers, vector masks, a mask's density and feather, and groups as clipping bases come in later slices.
  Each adds an operation to the plan or an entry to the tree, under this shape.
