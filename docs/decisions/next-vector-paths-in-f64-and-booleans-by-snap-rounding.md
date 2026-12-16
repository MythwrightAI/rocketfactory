# next: Vector's paths are checked f64 curves of our own, its booleans are solved on an integer grid by snap rounding and put back on the curves, and it stands above raster

## Status

proposed

## Date

2026-12-15

## Context

The owner, 2026-12-15: start vector now. docs/spec.md's vector M1 asks for paths in f64 with arc length, nearest
point and offset, strokes, booleans right on paths of 10,000 segments, filling into raster's tiles, and SVG both ways.
The spec planned the curves on kurbo, an outside crate, and the fill in a crate beside raster. Everything here is the
design the cards build (rocketfactory-62 to 68); a card that departs from it says so in a decision of its own.

Two things make a boolean hard. Where curves nearly touch, rounded arithmetic answers two questions that cannot both
be true, and the result has a hole or a missing side. And a professional editor wants curves back, not the thousands
of short lines a polygon solver gives.

## Decision

**The crate.** `rocketfactory-vector`, an engine with no outside crate. It depends on raster, whose tiles it fills, so
it stands a layer above it, at 4, where paint is.

**The path.** A `Path` is contours; a `Contour` is a start, its segments (a line, a quadratic or a cubic) and whether
it is closed. Its points are f64. A path is checked as it is built: every number finite and within 2^32 of the origin.
So no operation asks again, and none can meet a number it cannot hold. A path is a plain value.

**Precision and tolerance.**

- Bounds, area, splitting and evaluating work on the curves themselves, to f64's rounding.
- What needs lines takes a tolerance: the furthest a line may stray from its curve. It is the caller's to give, in the
  path's units, with a default of 1/64.
- Flattening reads a curve the same from either end, point for point, so two shapes that share an edge drawn opposite
  ways share its lines too.
- **The same numbers everywhere.** Only arithmetic IEEE 754 fixes to the bit is used: the four operations, square root,
  comparing and rounding. A sine or a cube root is the system library's own, and differs between systems, so the few
  needed are written here from those.

**The fill.** Each pixel takes the exact area the path covers in it under its rule. Where at most one edge crosses
each height of a pixel, that is the signed area of its edges, and quick. Elsewhere (a crossing, a shared edge, a path
wound twice) the pixel is cut into slabs and each is measured under the rule. Raster's lasso sums signed areas and
clamps, and its tests say where that is wrong: lobes that cancel, edges counted twice.

**The boolean.** Four steps, the first three on whole numbers:

1. **The grid.** Both paths are flattened within the tolerance and put on a grid of points. Curves that run along each
   other for part of their length (a shape cut from another and joined again) are first split where they part, so they
   share lines.
2. **Snap rounding** (Greene and Yao 1986; Hobby 1999; Guibas and Marimont 1998). Every crossing is found exactly and
   rounded to its grid point; then each edge is rerouted through every such point and corner whose grid square it
   passes. The published result is what makes it right: after it, edges meet only at their ends, and none has moved
   further than the grid square it passed.
3. **Windings carried around each corner.** Edges that fell together are one edge with a count for each path. Around a
   corner the edges are sorted by angle, and crossing each changes the count by a whole number. From one corner of
   each connected piece, whose count comes from the edges left of it, every other follows. An edge is kept where the
   answer differs across it.
4. **Put back on the curves.** Each kept edge knows the curve it came from and where on it. A run on one curve becomes
   one piece of that curve. Where two curves cross, the crossing is refined on the curves themselves. So the result has
   the input's own segments, cut, and not more of them.

**The grid's step and width.** The step is the power of two at or below 1/256 of the tolerance: 2^-14 at the default.
Grid numbers are held to 2^40, so at that step a drawing may reach 2^26 (67 million) units from the grid's origin,
which is the middle of the two paths' bounds. A drawing that reaches further gets the step doubled until it fits, never
a number that wraps: at the furthest a path may reach, 2^32, the step is 2^-7. The answer says the step it was made at.
Differences of grid numbers take 41 bits and their products 83, so no product is made in 64 bits: each sign is taken in
f64 where the rounding cannot have changed it, and in i128 elsewhere. Rounding a crossing takes 126 bits, in i128.

**The law of the answer, and what is done where it fails.** Step 4 is where a right answer could be spoiled: two curves
whose lines only meet may cross once they are curves again, and a refined crossing may leave its neighbours' order. So
the answer is held to a law, checked on every answer and not only in tests: **no two of its edges cross but at their
ends, read at a quarter of the tolerance.** Where two do, both are kept as the lines the solver had, their ends back on
the grid, and the answer is checked again. Each round turns at least one curve to lines, and the lines alone are the
solver's own answer, whose edges meet only at their ends; so it ends, and ends right. The answer says how many curves
it kept as lines.

**Limits, declared.** 10,000 edges may cross 50 million times, so a cap in proportion to the square is none. A boolean
is given limits, with defaults: the lines both paths flatten to, the crossings found, and the pairs of edges looked at.
The first two bound its memory, the third its work. Each is counted as it goes, and passing one refuses the whole in a
sentence.

What it promises: the answer is the exact boolean of two paths each within the tolerance of the one given. Parts
thinner than a few grid steps may vanish.

**Kurbo, or our own.** Our own, for now. The case is below, since the spec said otherwise; admitting it later stays
the owner's word (decision 0004), and the path type does not stand in its way.

**The cards**, each one landing, in this order:

| Card | What it brings |
|---|---|
| rocketfactory-62 | the crate and this decision; paths, bounds, area, inside, flattening, arc length, nearest point |
| rocketfactory-63 | the fill into raster's layers and masks |
| rocketfactory-64 | the booleans, and one path resolved by its own rule |
| rocketfactory-65 | strokes as outlines: joins, caps, dashes, the miter limit |
| rocketfactory-66 | a path offset outward and inward |
| rocketfactory-67 | a drawing of shapes and groups, rendered, and written as SVG |
| rocketfactory-68 | SVG read |

**SVG.** The writer is in formats and the reader in readers, behind the gate's fuzzer (decision 0022). How a text
format joins an allowlist of magic bytes is the reader's card to decide.

## Alternatives that lost

- **Kurbo 0.13.1** (Apache-2.0 or MIT, in the cargo cache). It would bring 2 packages the lock lacks, itself and
  polycool 0.4.0, with no build script in either; arrayvec and smallvec are in the lock. It gives curves, arc length,
  nearest point and a stroke expansion better tested than ours will be. It has no booleans. Its sines and roots are the
  system's, so its numbers differ by system unless its `libm` feature is on. What we would use of it is about 1,500
  lines, and every step above needs its flattening and its curves to follow our rules.
- **A sweep in floating point with an epsilon** (Martinez, Rueda and Feito 2009; Greiner and Hormann 1998). Shorter, and
  the usual source of booleans that fail on shared edges: an epsilon makes each test right alone and the set of them
  contradictory.
- **Intersecting the curves directly**, in a sweep over curves. It keeps the curves with no step back, and near
  tangencies it needs the order of two curves that no rounding can tell apart. The method above settles the order on
  lines, where it is exact, and asks the curves only where exactly they cross.
- **Exact rational arithmetic with no rounding.** Right, and the numbers grow with each operation on a result.
- **Rounding crossings and solving again until none is left** (what several polygon libraries do). It needs no square
  test, and has no bound on its rounds or on how far an edge drifts.
- **Vector beside raster, at layer 3**, with the fill elsewhere. The spec had it so. The fill would need a crate of its
  own between two that are both its neighbours.

## Consequences

- The solver is ours to keep right. Its tests are its case: a fine raster oracle, area laws that hold whatever the
  shapes, hard cases by hand, and faults planted and seen.
- Two curves that touch within the tolerance without crossing may be joined or parted there. The caller who needs
  better gives a finer tolerance, and pays in lines as its square root.
- Text, which gives outlines to vector, will need a layer above 4 when it comes, and formats one above text.
