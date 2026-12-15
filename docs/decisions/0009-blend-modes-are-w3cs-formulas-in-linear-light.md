# 0009: The blend modes are W3C's formulas, applied in the linear working space on premultiplied values, with three guards beyond 0 to 1

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-34 (raster 2) brings the 17 blend modes raster M1 promises (docs/spec.md, Pieces and sizes). It
asks for each mode defined once, from an open specification, in the working space with premultiplied alpha, with a
CPU oracle and a WGSL shader, and the GPU held to the oracle within F16 over a grid of inputs. It builds on raster 1
(decision 0008), and is numbered 0009 after it; 0006 and 0007 are taken on lanes not yet merged.

**Where the formulas come from.** The W3C's Compositing and Blending Level 1 defines sixteen modes, each as a blend
function `B(Cb, Cs)`. Its general formula mixes the blend with the source by the backdrop's alpha, and then
composites source-over. The seventeenth mode is Argo's `add`. Level 2 defines its sum as `plus-lighter`, a
compositing operator that clamps; here it is a blend function, not clamped. The names and order are Argo's
(`argo-raster`'s `blend.rs`, read as a contract), and so are the formulas' forms. Argo is straight alpha, f32 and
CPU only.

**What the specification leaves open.** It defines the modes on colours within 0 to 1, and these colours are not
held there. The working space is linear, and a 16-bit float layer (decision 0008) holds values below 0 and above 1.
Written as they stand, three formulas misbehave on such values:
- colour dodge and colour burn test for exactly 0 and 1;
- `ClipColor` divides by `L − n` and `x − L`, which are 0 for a colour all one value;
- `ClipColor` turns a colour inside out when its luminosity is past 1, since its factor `(1 − L) / (x − L)` is then
  negative. That case was found writing the tests.

**Measured.** The pass ran on the software device (llvmpipe, Mesa 26.0.3, through Vulkan), 2026-12-15.
- The grid has 7 values a channel: −0.25, 0, ¼, ½, 0.8, 1 and 1.5, which takes in every mode's branch points and
  values past both ends.
- Every pair of the grid's 343 colours was run, with alphas of 0, 0.4 and 1 on each side taken in turn, and
  strength 1 or ½. That is 117,649 cases a mode, 2,000,033 in all.
- All 17 modes came within **0** of the oracle, every channel equal to the bit, against an allowance of 2e-3.
- With one mode's WGSL made wrong on purpose (luminosity's target × 1.01), the test failed, naming the mode, the
  case and the difference (1.3).

## Decision

- **The 17 modes**, in this order and by these names:
  - normal, multiply, screen, overlay, hard-light, soft-light;
  - darken, lighten, colour-burn, colour-dodge, difference, exclusion;
  - hue, saturation, colour, luminosity, add.

  Each blend function is the specification's, cited in the source; add is `Cb + Cs`. A document keeps a mode's
  name, and a name that is not one of these is refused, never taken as normal. The GPU is given the mode's number,
  `BlendMode::code`, its place in that order.
- **Applied by the general formula, on premultiplied values.** First `Cs' = (1 − αb) Cs + αb B(Cb, Cs)`, then
  `co = Cs' αs + cb (1 − αs)` and `αo = αs + αb (1 − αs)`.
  - The backdrop is the composite below, premultiplied; `Cb` is it unpremultiplied (0 where it has no alpha).
  - `Cs` is the layer's straight colour.
  - `αs` is the pixel's alpha times the layer's opacity times its fill.
  - Normal is computed as raster 1 computed it, to the bit.
- **In the linear working space.** The modes act on linear values, not on values encoded for a display.
  - `Lum` keeps W3C's weights (0.3, 0.59, 0.11), whatever the working space's primaries.
- **Beyond 0 to 1, each formula is evaluated as written, with three guards.** None of them changes a result for
  colours within 0 to 1:
  - colour dodge and colour burn compare with `≤ 0` and `≥ 1` where the specification says `= 0` and `= 1`;
  - `ClipColor` moves a colour toward grey only when its luminosity is within 0 to 1, where that can bring it within
    0 to 1, and leaves it as it is otherwise;
  - a colour all one value is never divided by its zero range.
- **One source each, held to each other.**
  - The CPU oracle is `BlendMode::blend` and `BlendMode::over` in `rocketfactory-raster`. The composite uses them
    for every layer.
  - The WGSL is `BlendMode::WGSL` (`raster.blend`): a function each, `rocketfactory_blend`, and
    `rocketfactory_blend_over`.
  - `rocketfactory-gpu`'s `BlendPass` (`gpu.blend-sample`) runs the WGSL over a list of cases. Its test holds every
    mode to the oracle over the grid within `F16_TOLERANCE`: 2e-3, per channel, absolute, Argo's.

## Alternatives that lost

- **Blending on display-encoded values, as the specification's examples and most web renderers do.** Multiply and
  screen would then match a browser's, but the working space is linear by colour M1's first rule. Mixing light in
  an encoding makes a mode's result depend on the display it was meant for.
- **The working space's own luminance in place of W3C's weights.** It would be closer to the light's real
  luminance, and would change with the primaries (sRGB's, P3's, ACEScg's). It lost for now, because the weights are
  then no longer the specification's that the oracle is cited from, and the shader would need them as a uniform. A
  later decision may take it with a measured case.
- **Clamping every input to 0 to 1 before blending.** It is simple, but it loses what a float layer is for: a
  highlight added past white, or a P3 colour in linear sRGB, would be clipped by every mode, normal included.
- **Clamping `add` as `plus-lighter` does.** That would cap a float layer at white, and the clamp belongs to an
  output, not to a working value.
- **Straight-alpha compositing, as Argo's is.** It divides by the output's alpha at every layer, and a GPU
  composites premultiplied. Premultiplied, the oracle and the GPU do the same arithmetic.
- **Seventeen shader modules, one a mode.** One module with a function each and one switch gives the composite one
  pipeline. The card's "a shader each" is met by the functions, each named for its mode.

## Consequences

- A layer has a blend mode (`Layer::blend`, `Stack::set_blend`, refused on a locked layer). The composite blends
  every layer in its mode, so raster 1's results are unchanged for normal layers.
- The browser step is not on this lane. That is the gate's run of every shader through the browser's WebGPU, which
  card rocketfactory-32 brings. Until 32 lands and this joins it, the blend modes are held on the software device
  natively and not yet in a browser. Once both are on main, its run takes `raster.blend` with the other shaders on
  the list.
- What a hardware GPU gives against the oracle is a trial's to measure, as `Adapter::Fastest`'s documentation says of
  the display table. llvmpipe's 0 is no promise for another device, and `F16_TOLERANCE` is the bound a device is held to.
- Groups, masks and clipping come in later slices of raster M1, and each blends through `BlendMode::over`.
