# 0033: Levels at a gamma of 1 and the identity curve are not evaluated, so an identity channel gives its input back to the bit

## Status

proposed

## Date

2026-12-16

## Context

Decision 0009 says levels' `t^(1/γ)` "is computed as `exp2(log2(t) / γ)`, 0 at `t` = 0, on both sides", and that a curve
is "evaluated exactly, span by span, not read from a table". On the first demo's stack, one layer under levels, curves,
hue and saturation and an overlay layer, a level-0 tile costs 9.1 ms natively and 14.4 ms in WebAssembly, against 0.93
and 1.26 ms for the layer alone (card rocketfactory-91). Levels' arithmetic alone takes 3.51 ms a tile, because every
channel pays a `log2` and an `exp2`, an identity channel among them. Curves pay two splines a channel, the identity's
among them. The compositing design (card rocketfactory-91, approved 3 of 3) chose this as its first way, on the council's
terms: skip on the gamma, not on the whole channel; skip the identity curve in the GPU's span-finding caller too; and
record here what changes in 0009.

## Decision

- **At a gamma of 1, levels does not bend the midtones:** `bent` is `t`, not `exp2(log2(t))`. This is in `LevelsChannel::apply`
  and the same in `rocketfactory_levels` (`Adjustment::WGSL`). This sentence of 0009 no longer holds at γ = 1; it holds
  at every other gamma.
- **A curve of exactly (0, 0) and (1, 1), each with a slope of 1, is `x`:** `Spline::at` finds no span. The GPU's caller
  that finds the span, `curve_at` in `crates/gpu/src/composite.rs`, does the same, and checks the slopes too. The slopes
  are public, so the same two points with other slopes are another curve, evaluated as before: with slopes of 0 it is
  0.15625 at 0.25. Curves stay evaluated exactly, span by span, never read from a table: 0009's sentence on curves holds
  for every other curve.
- **What changes in the picture:**
  - An identity channel and the identity curve give their input back to the bit: the result equals the input.
  - Before, the result was often not the input. Over every half float from 0 to 1 and a million f32 between, identity
    levels' `exp2(log2(x))` was off at 17% of them, by up to 11 ulp near black. The cubic through (0,0) and (1,1) was
    off at 45%, by up to 2 ulp; either was off at 57%. That is why the old result is not kept as the oracle.
  - A gamma-1 channel that moves its black or white is within 2⁻²² absolute of its old arithmetic, worst seen
    6 × 10⁻⁸. In ulp of a small result that is more: up to 5 seen, as a result near black has small ulp.
  - **Brush strokes change too.** `Spline::at` is also paint's pressure response, and `Response::linear()` is exactly
    the identity curve. The session sets it for size whenever pressure is on (`crates/session/src/tools.rs`). A dab's
    radius now takes the pressure as it is, where before it could be up to 2 ulp off it.
  - No bound is claimed for a whole stack. A steep master after a channel amplifies any ulp from below, by its own
    slope, as it did before.
- **0009's tolerance stands.** The device is held to the processor within it, as before. Nothing more is promised: at
  γ = 1 with a moved black or white, WGSL allows its division 2.5 ulp of error, so the device is not said to match
  exactly, and no test holds it to that.

## Alternatives that lost

- **Skipping a channel only when it is `LevelsChannel::IDENTITY`.** That misses a channel that moves only its black and
  white. The gamma is what costs the `log2` and `exp2`.
- **Tables for levels and curves** (Argo's 256 entries). 0009 refused them for their interpolation error and their texture
  on the device, and nothing here changes that.
- **Keeping the old result for an identity channel.** It was not the input, so keeping it would keep an error for no reason.

## Consequences

- Levels with one channel set, the usual case, costs about a third of what it did. The identity curve costs nothing.
  What a tile of the demo's stack costs now is measured on the card.
- Four tests hold it, natively and in WebAssembly:
  - every half float from 0 to 1 and a million f32 come back to the bit;
  - the same two points with slopes other than 1 are not the identity, and `Spline::at` gives their cubic to the bit;
  - a gamma-1 channel that moves black and white stays within 2⁻²² absolute of its old arithmetic;
  - random levels and curves are run old against new. A difference is allowed only as the stack's slope there amplifies
    an ulp, and the worst case is reported with that slope.
- The GPU's own tests hold the WGSL to the processor as before. They build curves from points, so they cannot reach
  two points with slopes other than 1; `curve_at` checks the slopes as `is_identity` does, and is held to it by reading.
