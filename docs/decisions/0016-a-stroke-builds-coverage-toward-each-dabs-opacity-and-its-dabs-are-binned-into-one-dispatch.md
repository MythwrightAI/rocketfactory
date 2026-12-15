# 0016: A stroke builds coverage toward each dab's opacity over the layer as it was, a smudge drags the layer as it is, and a frame's dabs are binned into one dispatch

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-43 begins paint M1 (docs/spec.md, Pieces and sizes). It asks for a brush engine fed by pointer
samples (pressure, tilt and time), with spacing, dynamics curves (size, opacity and flow by pressure), hardness,
flow, an eraser and smudge. Dabs are to be written into raster's layers through its bounded changes, one undo step a
stroke, honouring a mask where one is given. It asks for a CPU oracle for every operation, and GPU dabs within one
frame of input, held to the oracle within F16. It builds on raster 1 to 4 (decisions 0006 to 0009). Its number is
0016, above the numbers lanes ahead of it hold (0011 to 0015), so the ledger's gate fails on the gap on this lane
alone, and on nothing else, until those land.

**What Argo gives, as a contract** (`argo-raster`'s `brush.rs`, read only):
- dabs at even steps along the segments between samples, the step carried across segments, and the step a share of
  each dab's own radius (a quarter of it), so a thinned stroke is not dotted;
- pressure ramped along a segment, not applied a sample at a time;
- a pressure response that leaves a dab as set at full pressure, a floor under a dab's radius, and at least a pixel
  of soft edge on a hard dab, by an inverted smoothstep;
- the stroke's dabs folded into one coverage of their own, composited over the layer as it was before the stroke,
  so that overlapping soft edges do not pile up.

Argo folds dabs by their maximum, so its flow acts as an opacity, and it has no tilt, no smudge and no GPU path.

**What was measured.** The software device is llvmpipe (Mesa 26.0.3, LLVM 21, through Vulkan), on the development
machine under WSL2, 2026-12-15, with other work on the machine at a load average of 5 to 7. The measurements are
`rocketfactory-gpu`'s `strokes` example (`docs/trials-results.md`, *Paint M1*). The canvas is 3840 × 2160 with one
layer of opaque noise, the brush half hard with pressure on.
- **Against the oracle.** Paint, erase and smudge, each with and without a mask, ran a frame of four samples at a
  time. A 160 × 120 canvas across the origin was used, its layer transparent in places and past 1 in others. Every
  stored word was equal to the CPU's: 237 dabs a tool, and 87 more for a smudge of radius 30.
- **Faults planted in the WGSL** were each refused, as follows:

| Fault | Seen as |
|---|---|
| the build-up's flow × 0.99 | 2.9e-3 at one pixel |
| the smoothstep's 2 as 2.01 | 1.2e-2 |
| the bilinear's last weight `fy` for `fx` | 4.0e-2 |
| a smudge's amount × 0.999 | 2,653 pixels differing, at most 19 allowed |
| the eraser's amount × 0.999 | 1,736 pixels differing |
| the mask × 1.01 | 2.4e-3 |

- **Dabs a frame** (one apply and the device having done it, median of three, within 16.7 ms):

| Radius | Paint | Smudge |
|---|---|---|
| 4 | 32,768 (13.4 ms) | 2,048 (9.9 ms) |
| 16 | 8,192 (15.6 ms) | 512 (7.2 ms) |
| 64 | 1,024 (12.4 ms) | 32 (9.5 ms) |
| 256 | 128 (15.7 ms) | 16 (15.9 ms) |

- **Latency.** A pen sampled at 240 Hz drew a circle at 2,000 pixels a second for 3 s, a frame each 16.7 ms in real
  time. That is 11 dabs a frame at radius 16 and 3 at radius 64, 21 and 6 at most.
  - A frame's work was at most 0.77 ms for paint and 2.05 ms for smudge.
  - A sample was on the device at most 17.9 ms after it came, 8.7 to 9.3 at the median. That is the wait for the
    next frame and that frame's work.
  - Writing the stroke back as one undo step took 54 to 60 ms.
- **Before the pipelines were warmed** as a canvas is made, the first frame of a stroke took 13.5 ms. Before a
  smudge's small dabs ran in one workgroup, a smudge did 64 dabs a frame at radius 4 and 16, two dispatches each.

## Decision

- **Samples in, dabs out.** A `Sample` is a `PointerEvent`'s position, pressure, tilt and time. A device with no
  pressure is given 1, not Pointer Events' 0.5.
  - A `Stroke` lays a dab at its first sample. It then lays one at each step along the segment from the sample
    before, the step `spacing × diameter` of the dab just laid, at least half a pixel, carried across samples.
  - Pressure, tilt and time ramp along a segment.
  - A sample out of range, earlier than the last, or laying more than 65,536 dabs is refused, changing nothing.
- **Dynamics.** A dab's radius, opacity and flow are the brush's times a `Response` to pressure. A response is off (a
  factor of 1) or a monotone curve of 2 to 16 points: raster's `Spline`, the curves adjustment's, checked as its
  points are.
  - Tilt, converted to azimuth and altitude as Pointer Events Level 3 does, flattens the dab along the lean. Its
    roundness is `1 − tilt × (1 − sin altitude)`, at least 0.1.
  - Speed, from the samples' times, may thin it: at `speed` 1 a pen moving 5 pixels a millisecond is at the floor.
  - The radius is at least 0.5.
- **A dab's coverage** at a pixel's centre is Argo's: 1 within its core, falling by an inverted smoothstep to 0 at
  its edge, over an ellipse. The core is `hardness` of the way out, but a pixel short of the edge across its narrow
  side at least.
- **Paint and erase build coverage toward each dab's opacity.** For each pixel the stroke keeps a cover, 0 to 1. A dab
  takes it to `cover + (opacity − cover) × flow × coverage` where its opacity is above the cover, and leaves it
  otherwise.
  - Overlapping dabs build up to the stroke's opacity and never past it.
  - A flow under 1 builds up where dabs overlap and where the stroke passes again.
  - A light dab over a firm one changes nothing, and opacity may follow pressure dab by dab.
- **Over the layer as it was before the stroke.** The layer under a stroke is its colour laid in normal mode
  (raster's `BlendMode::over`) over the layer before the stroke, at the cover times the mask. The eraser scales the
  layer's alpha by `1 − cover × mask`. A pixel no dab reached is the layer as it was, to the word.
- **A smudge drags the layer as it stands.** Each dab after the first moves a pixel toward what lay its shift back
  (the step from the dab before), read bilinearly from the layer the dabs before it left. It moves it by the brush's
  strength times the dab's flow times its coverage times the mask, premultiplied.
  - Every pixel of a dab reads before any is written.
  - A read beyond the stroke's region takes the nearest pixel in it, on the CPU and on the device alike. The pixels a
    dab reads (`Dab::smudge_source`, what the device gathers) are its own shifted back and widened by two, each edge
    then clamped into the region, never cut by it. A stroke coming in from outside reads the edge row, column or
    corner nearest it. The council found the cut on ed20747: it left the rect empty or short, which panicked the CPU
    and set the device apart from it. A test for each side and each corner holds the CPU to a smudge written out
    plainly over the whole region, and the device to the CPU, every word equal on llvmpipe. Each of the sixteen
    failed before the fix: the CPU's eight on a missing patch, and the device's eight 0.67 to 0.88 from the CPU, with
    the CPU's read patched to clamp.
  - The stroke's first dab only picks up.
- **The mask is a raster `Mask`**, passed in: a selection's, once selection M1 gives one. It scales what each pixel
  takes, and changes nothing where it hides.
- **One undo step a stroke.** A `Painting` keeps the stack as the stroke began, and its state in patches of 64
  pixels over what the dabs reach. Patches are held to the stack's tiles and decompressed bytes before any is made.
  - `Painting::show` writes the layer under the stroke into a stack shown while it goes on.
  - `Painting::commit` writes every patch it touched in one `Document::change`, through `Stack::write`.
  - The layer is checked as it begins: there, a pixel layer, held by no lock, and not a U16 stack's (decision 0006).
- **The arithmetic is written once a side.** The functions of the paint crate's `dab` module are the oracle, and
  `Dab::WGSL` (shader `paint.dab`) is the same in the same order. The GPU is given each dab's radius, narrow radius,
  cosine, sine and core as the CPU worked them out, so neither works out a sine or a cosine.
- **On the GPU, a frame's dabs are one submission.** A `PaintCanvas` keeps a region of the layer on the device for
  the stroke: the layer before and under the stroke as half floats, the cover, the mask, and a smudge's layer.
  - **Paint and erase:** the frame's dabs are binned on the processor by squares of 16 pixels, in order. One dispatch
    takes each pixel of each square through every dab in its list, in order, and writes the pixel under the stroke.
    This is raster 6's style (decision 0011 on its lane): one dispatch for the batch, each invocation a pixel through
    every operation, and the work only where the dabs are.
  - **Smudge:** dabs reaching and reading at most 48 × 48 pixels go in runs, each run one workgroup. The workgroup
    gathers each dab's source into a scratch buffer, waits at a barrier, moves the dab's pixels, and waits again.
    A larger dab is two dispatches of its own, a gather and a move. All are in one pass, each given its place by a
    dynamic offset.
  - The pipelines are run once on nothing as the canvas is made, so a device that readies a pipeline on its first
    dispatch does so before the stroke.
  - A canvas is held to `MOST_PIXELS` and `MOST_BYTES` before anything is made on the device, and a frame to 65,536
    dabs. `PaintCanvas::commit` reads the touched cells back and writes them in one `Document::change`.
- **Held to the oracle.** The gpu crate's test holds the device to the CPU within `F16_TOLERANCE`. On the software
  device, which rounds as the CPU does, at most one pixel in a thousand may differ, by a half's step at most.

## Alternatives that lost

- **Argo's maximum, each dab's coverage kept where it is higher.** It has no flow worth the name: a dab of flow 0.2
  caps the stroke at 0.2, however often it passes. The build-up gives flow and opacity their separate meanings, as
  editors do, and stays order-dependent only where dabs differ in opacity.
- **Each dab composited onto the layer directly.** That is the simplest, but soft edges pile up where dabs overlap,
  and an opacity under 1 cannot cap a stroke. The cover over the layer before the stroke draws it once.
- **Dabs as one dispatch each, for paint.** On llvmpipe a dispatch cost about 0.075 ms however little it did: a
  smudge of radius 4, two dispatches a dab, took 0.15 ms a dab, and 64 dabs in a frame. That is some 220 dispatches a
  frame. Binned, paint of radius 16 lays 8,192 dabs in a frame.
- **Every pixel of the frame's bounding rect through every dab.** A long fast segment's rect is mostly empty, and
  its cost would be the rect's area times the dabs. Bins keep it to where the dabs are.
- **A smudge that carries one colour**, the mean under the dab mixed with what it lays. It needs a reduction a dab on
  the GPU, and it dulls rather than drags. Dragging pixels is the finger tool's behaviour, and it is a convex mix,
  so a rounding difference between the device and the CPU does not grow along a stroke.
- **The smudge's state as half floats.** It would halve its memory, but each dab would round, and the two sides
  could round a last bit apart many times over one pixel. In single floats the state is 16 bytes a pixel, 133 MB at
  4k, under the 128 MiB binding.
- **Writing every dab into the stack's tiles as it is laid.** Each write would then be a bounded change of its own,
  and undo would have to merge them. A painting keeps its own state and writes once a frame to a shown stack, and once
  a stroke to the document.

## Consequences

- The viewer (raster 5, decision 0010, and raster 6, under review) draws from the stack's tiles. A stroke reaches it through
  `Painting::show` on the CPU, or a canvas read back and written. Drawing the canvas's `under` buffer straight into
  the viewer's tiles, with no readback, is the step after both lanes land.
- The canvas holds its region whole on the device: 20 bytes a pixel for paint, 36 for smudge, 166 and 299 MB at 4k.
  A canvas as tiles kept on the device, as raster 6 keeps the layers', comes with that join.
- Selection M1 brings the mask. Until then a mask is any layer's raster `Mask`.
- Tilt rotates and flattens the dab, and nothing else. Rotation by the pen's barrel, textures, stamps, a stabiliser,
  taper, mirroring and mixing colours are later slices. Each adds a field to the brush and the dab, and a term to the
  arithmetic on both sides.
- The browser step (card rocketfactory-32) is not on this lane. The figures are llvmpipe's. A hardware GPU's are the
  RTX run's, whose command `docs/trials-results.md` gives.
