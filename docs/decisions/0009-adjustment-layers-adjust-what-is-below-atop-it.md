# 0009: Adjustment layers map the colour below them and blend it back atop it, in the working space, held to 0 to 1

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-36 (raster 4) brings three adjustment layers: levels, curves, and hue and saturation. Each is an
entry in the tree with a mask, applied to what is below it in the working space, with its parameters as plain values.
Curves are monotone splines of up to 16 points a channel and a master. Each has a CPU oracle, and the GPU is held to
it within F16. It builds on raster 3 (decision 0008), whose composite is a plan of operations both sides run, and is numbered
after it.

**What Argo gives, as a contract** (`argo-raster`'s `effects.rs`, read only):
- levels as a floor, a ceiling and a midtone gamma;
- curves as five fixed stations joined by a Fritsch–Carlson monotone cubic, each channel's curve first and the
  master's over it ("the Photoshop reading", its comment says), tabulated into 256 entries;
- hue, saturation and lightness by its own HSL formulas.

All three act on the straight colour, held to 0 to 1.

**Measured.** On the software device (llvmpipe, Mesa 26.0.3), 2026-12-15:
- **The documents.** raster 3's six seeded documents now each have an adjustment layer of every kind. Levels sits
  in a group, curves (5 to 10 points) is clipped to a layer, and hue and saturation is over everything. Some are
  masked, all at random opacities and in the modes dealt out in turn.
- **The plans.** They came to 116 operations, every kind among them, Adjust included.
- **The match.** Over 7,680 pixels a document the device came within 5.0e-7 of the CPU: levels' `exp2` and `log2`
  are the device's own. Blending alone had matched to the bit.
- **Faults planted in the WGSL** were each refused, with the pixel and both values:
  - levels' gamma scaled by 1.01 differed by 2.0e-3;
  - hue's degrees divided by 359 for 360 differed by 3.6e-3;
  - a mask scaled by 0.999 differed by 2.1e-3.

## Decision

- **An adjustment layer is an entry of the tree.** It has an id, a name, an opacity, a blend mode, visibility, a
  lock, a mask and clipping, and holds an `Adjustment`. It has no pixels and no fill.
  - `Stack::insert_adjustment` puts one in, and `Stack::set_adjustment` changes what it does. A change of its
    parameters is one undoable step, as every change is.
  - Its parameters are checked when they are given. Out of range, they are refused in a sentence that names the
    channel or curve, and nothing changes.
- **What it does to what is below it.** It acts on the buffer it is composited onto, as an operation of the plan
  (`Op::Adjust`). For each pixel there that has any alpha:
  1. the colour is unpremultiplied and held to 0 to 1;
  2. it is mapped by the adjustment;
  3. it is blended back onto the pixel by `BlendMode::atop` in the layer's mode, at its opacity, the mask's value
     standing as the source's alpha.

  So an adjustment layer never changes alpha, adjusts nothing where nothing is, and at full opacity in normal mode
  with no mask replaces the colour below with the mapped colour.
- **How far it reaches.** That is the buffer it is composited onto:
  - in a pass-through group, or the stack itself, everything below it there;
  - in an isolated group, only what the group holds below it;
  - clipped, only its base's set, so it adjusts that one layer (and what is clipped to it below the adjustment).

  As in raster 3, a clipped entry needs a pixel layer as its base. A clipped adjustment with none under it adjusts
  as if unclipped.
- **Levels.** Each of red, green and blue has its own channel, then the master is applied over all three.
  - A channel has an input black and white (0 to 1, black below white by `LEAST_GAP` at least), a gamma (0.1 to 10)
    and an output black and white (0 to 1, either way round, so a channel may invert).
  - It maps `x` to `ob + t^(1/γ) × (ow − ob)`, where `t` is `x`'s place from the input black to the white, held
    to 0 to 1.
  - `t^(1/γ)` is computed as `exp2(log2(t) / γ)`, 0 at `t` = 0, on both sides.
- **Curves.** Each of red, green and blue has its own curve, then the master is applied over all three.
  - A curve is 2 to 16 points `(x, y)`, each within 0 to 1, `x` rising by `LEAST_GAP` at least.
  - **The least gap is 1/65536**, between a curve's points and between levels' input black and white. The council
    found that points closer than that could make a slope infinite (points at 0 and 1e-40, or at 2.0e-38 and
    2.5e-38). Levels' division could also meet a number a device flushes to zero. Across 1/65536 a slope stays under
    3 × 65536, and neighbouring 16-bit values (1/65535 apart) are still a curve. Tests hold both refusals, and hold a
    curve at the least gap finite everywhere.
  - It is a monotone cubic through them: Fritsch and Carlson's, with Fritsch and Butland's tangents for uneven
    spacing (a slope of 0 where the curve turns). On each span it stays between that span's two `y`, so it never
    overshoots a point, and a rising curve never falls.
  - Beyond its first and last points it is level.
  - It is evaluated exactly, span by span, not read from a table. A test holds every curve of 2 to 16 random points
    to pass through its points and stay within each span.
- **Hue and saturation.** Argo's HSL formulas, with `rem_euclid` written as `x − m × floor(x / m)` so the CPU and
  WGSL agree to the bit.
  - Hue turns the wheel by −180 to 180 degrees.
  - Saturation, −1 to 1, scales the saturation by `1 + s`.
  - Lightness, −1 to 1, moves toward white or black.
- **In the working space, on 0 to 1.**
  - The three act on linear values, as the card asks, not on values encoded for a display.
  - They are tone tools defined on 0 to 1, so a working value below 0 or above 1 is held to it before the map, and
    what they give is within it.
- **Regions.** A change's region is raster 3's (decision 0008: the runs the composite reads, one function for both),
  and where an entry it reaches is or holds an adjustment layer, the bounds of every entry in the stack. An
  adjustment layer changes whatever is below it, and once its base goes it may reach past any base. raster 3's
  seeded random test holds it exactly with adjustment layers in its trees. Those adjustment layers are of every kind,
  clipped or not, masked, in random modes and opacities, and the random changes include inserting one and changing
  its parameters.
- **The GPU.**
  - The functions are `Adjustment::WGSL` (shader `raster.adjust`): `rocketfactory_levels`, `rocketfactory_hermite`
    for a span, and `rocketfactory_hue_saturation`. `gpu.composite` uses them.
  - The composite step `Adjust` (kind 4) reads the adjustment's parameters from a storage buffer. That buffer holds
    the code, then four levels channels of five numbers each, or four splines of 49 (their number of points, then
    16 x, 16 y and 16 slopes, padded), or hue, saturation and lightness.
  - The tangents are computed once on the CPU, and the device is given the same numbers. The device finds the span
    as the CPU does.
  - The test holds the device to the CPU within `F16_TOLERANCE`, and on the software device within 4e-6. That is
    eight times the 5e-7 measured there for the device's own `exp2` and `log2`.

## Alternatives that lost

- **Argo's 256-entry tables.** Reading a table adds an interpolation error, a table needs a texture or a buffer on
  the device, and a curve of 16 points is cheap to evaluate exactly.
- **Argo's five fixed stations.** The card asks for up to 16 points anywhere on 0 to 1, which a hand-drawn curve
  wants.
- **Blending the mapped colour over what is below** (`BlendMode::over` with the mask as alpha). Over a pixel with
  some transparency it would raise the alpha, and an adjustment would then make a half-transparent layer more
  opaque. `atop` keeps the alpha, and so has the same arithmetic as a clipped layer's.
- **Acting on display-encoded values**, as editors working in an encoded space do. Levels' midtones and curves'
  shapes would then look as those editors' do. But the working space is linear by colour M1's first rule, and the
  card asks for the working space. A later decision may add an encoded reading if people need it.
- **Not holding values to 0 to 1.** Levels' white point and a curve's ends mean "white" and "black". Beyond them
  the formulas either are not defined (`log2` of a negative) or extend in ways no one asked for. An HDR tone tool
  is a later choice of its own.
- **Adjustments baked into a layer's pixels**, as a filter is. That is destructive, and the card asks for
  adjustment layers, which stay editable and undoable.

## Consequences

- Another adjustment is a new `Adjustment` kind. It needs its checked parameters, its `Prepared` map, its WGSL, and
  its place in the parameter buffer, and nothing else in the plan changes.
- The browser step (card rocketfactory-32) is not on this lane. The figures are llvmpipe's, and a hardware GPU's are
  a trial's to measure.
- Adjustments in a document of 16-bit integers wait, as all compositing does, for the stack to name its file's
  encoding (decision 0006).
