# 0027: Vector's paths are checked f64 curves of our own, its booleans are solved on an integer grid by snap rounding and put back on the curves, and it stands above raster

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

**The fill.** Each pixel takes the exact area the path covers in it under its rule. The winding left of a pixel is known
at every height of it. Where that is one number and one edge passes through the pixel, the area is one product, and
quick. Elsewhere (an edge that ends part way down, a crossing, a shared edge, a path wound twice) the pixel is cut into
slabs at every height where something changes, and each is measured under the rule. A sum of signed areas is not enough
even where no edge crosses another: a shape that ends at 10.4 above one that starts at 10.6, drawn the other way, sums
to nothing in the row they share. Raster's lasso sums signed areas and clamps, and its tests say where that is wrong:
lobes that cancel, edges counted twice.

**What a fill holds is counted first.** A line leaves a cell of 48 bytes in every pixel it passes through, so a few lines
across a tile take far more than themselves. All that is held at once is counted before it is held, against one limit,
the bytes the stack allows: the lines, which of them reach which rows, which shapes reach which tiles, the tiles in hand
and their cells. Where the cells are too many, fewer rows are cut at a time, and then the tile is made alone; both give
the same words. Only a single row that could not be held alone is refused, whatever the number of threads. What a
thread keeps from one shape to the next counts too, and is let go where the next needs the room; and no list grows by
doubling, which would hold twice what was counted and more. Measured by an allocator that counts: a fill of 4,000 lines
across a tile held to 8 MiB took 6.7 at the most, where uncounted it took 50.

**A crowded row's steps are put in order by a sort, and still read pixel by pixel.** The winding left of a pixel changes
at every height where a line has ended part way down the row, and lines from a file may end at a million heights in one
row. What one pixel's lines add is put in order by itself and merged into what is there, in room counted at the row's own
size. Putting each in its place alone took the square of their number: bars that begin along one row and run past it took
68 ms for 20,000 and 250 for 40,000, which would be a minute for 640,000. Merged, 40,000 take 35 ms and 640,000 0.72 s
(`--example page`, at a load of 26). That is the cost of putting them in order, a sort for each pixel. Keeping and reading
them still costs the steps times the pixels that touch them, since each crowded pixel merges and goes over the whole list
again, and each pixel reads every step to its left: a row 40,000 wide with two bars begun in each pixel takes about 21 s
(the council's probe, single runs). A reader of files bounds that work itself, or leaves it to the host's clock knowingly
(card rocketfactory-68).

**Measured** (`cargo run --release --offline --locked -p rocketfactory-vector --example page`, the middle of seven runs on
8 threads of the development machine, at a load of 15 to 22): a page of 10,000 shapes in 80 ms at 2,048 pixels square and
1.1 s at 8,192, where storing 67 million pixels on one thread is most of it; what a 1,920 by 1,080 window sees of the
larger in 32 ms, since what is off the canvas given is not made; one shape in under a millisecond, and one circle across
the larger page in 0.1 s.

**The boolean.** Four steps, the first three on whole numbers:

1. **The grid.** Both paths are flattened within the tolerance and put on a grid of points. A curve that passes
   within four grid steps of another's end is first split there, at that end, and stretches that then run along each
   other are made one, so what two shapes share (one cut from the other, or both read from a file of four decimals) they
   share to the bit.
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
the middle of the two paths' bounds rounded to a whole number of steps. So the spots of the grid are the same points of
the plane whatever the two paths are: a chain of booleans does not drift, and whole numbers are always on it. A drawing that reaches further gets the step doubled until it fits, never
a number that wraps: at the furthest a path may reach, 2^32, the step is 2^-8. The answer says the step it was made at.
Differences of grid numbers take 41 bits and their products 83, so no product is made in 64 bits: each sign is taken in
f64 where the rounding cannot have changed it, and in i128 elsewhere. Rounding a crossing takes 126 bits, in i128.

**One point for each corner.** Step 4 could spoil a right answer, so it keeps to one rule: each corner of the solved
answer has one point, chosen once, and every piece that ends there takes it.

- Where two curves that end there cross nearby, it is that crossing, found on the curves, if it suits every other piece
  that ends there too: if the place where each ends on its own curve is within the tolerance and four steps of it.
- Otherwise it is the grid's point: where only their lines crossed and the curves do not (two nearly equal circles, cut
  differently), where several corners fell into one grid square, or where a third curve does not come by the crossing.
- Where a piece ends on its curve and the point it ends at go together. A corner put back on the grid puts the ends of
  all its pieces back where their lines had them. If that turns a piece about, so that it would run its curve the other
  way, its other corner goes back as well, and so on until none is turned. A corner once put back stays so; so this ends.
- A piece kept as lines has every corner it passes on the grid, at its ends and on its way. Its lines are the solver's
  own, near their curve and crossing nothing; put through a corner two other curves had moved, they would be neither.
- A piece keeps its curve's shape but for its ends, which are moved to its corners: by no more than the tolerance and four
  steps.

So every curve of an answer lies within two tolerances and four steps of a curve given, whether any was kept as lines or not.

**The law of the answer, and what is done where it fails.** Every answer is held to a law, and not only in tests. Read at
a quarter of the tolerance:

- no two of its pieces cross but at corners they share;
- no two lie along one another;
- no piece runs its curve the other way than its lines did: its ends have not changed places.

Where a piece breaks it, the pieces concerned are kept as the lines the solver had and their corners go back to the
grid's points. A corner that moves moves for every piece that ends there, so no gap opens, and the answer is asked
again. The lines alone are the solver's own answer, which keeps the law, and each asking turns at least one more curve
to lines; so it ends, and ends right. To bound the work, after four askings a contour that fails is all made lines, and
after eight everything is: it is asked ten times at most, and every asking counts towards the limit on comparisons. The
answer says how many curves it kept as lines.

**Limits, declared.** 10,000 edges may cross 50 million times, so a cap in proportion to the square is none. A boolean
is given limits, with defaults: the lines both paths flatten to (2^20), the crossings found (2^20) and the pairs of
edges compared (2^30). The first two bound its memory, the third its work.

- Everything that may grow past the paths' own size is counted before it is kept: the lines, before anything is made of
  the paths and again where they are split at one another's ends; those splits; the crossings; the pieces edges are cut
  into; and the lines the answer is read as for its law, four times the first limit at most.
- The work limit counts work, not questions. Seeking the nearest place on a cubic takes as long as asking about 500
  boxes, and is counted as 512 before it is sought. Uncounted, 8,000 cubics crowded in a twentieth of a unit took 81 s to
  be refused, and the time grew as the square; they take 3.0 s, and four times as many 3.2.
- Every thread counts against the one limit, not each against its own. Passing one refuses the whole in a sentence.
- Measured by an allocator that counts: at the limit of crossings alone 0.6 GB was held at the most and 3 s taken, at that
  of lines alone 0.4 GB and 4 s, and at both at once 1.0 GB and 7 s. What is refused holds little: 64 million crossings
  36 MiB, and a hundred million splits 53.

**What it promises.** The lines are solved exactly: they are the boolean of two paths, each within the tolerance and a
grid step of the one given. The curves put back follow them within as much again, and keep the law. A contour
that is nowhere wider than eight grid steps may be let go, as lines or once back on its curves: what is filled then
changes only that near its own edge. That it is nowhere wider is shown, not judged by its area over its length, which a
hair long enough makes small for any shape: two hands go from one point of it, one each way round, and meet again
without ever being further apart. It is read for that at no more points than four times the limit on lines, counted
before they are held; past that it is kept. One thing is not promised: where two curves run within the tolerance of each other and do not
cross, which of them is the outer is decided on their lines, and the curves may have it the other way. Where the step
would be coarser than the tolerance (a fine tolerance on a drawing that reaches far), it is the step that says how near
the answer is, and the answer says the step.

**Measured** (`cargo run --release --offline --locked -p rocketfactory-vector --example boolean`, the middle of five runs
on 8 threads of the development machine, at a load of 6):

| | Time |
|---|---|
| two shapes of 50 cubics, 300 units across, united | 3.0 ms |
| the same of 500 cubics | 10 ms |
| two rings of 10,000 cubics crossing 5,000 times, each operation | 0.71 to 1.17 s |
| the same of 10,000 lines | 32 to 41 ms |
| 10,000 overlapping shapes made one | 0.36 s |
| 10,000 squares each within the last, by the even-odd rule | 0.29 s |

The time goes with the lines: the 20,000 cubics flatten to 679,000 at the default tolerance, and 20,000 lines are 20,000.
Of one union of the cubics about a seventh was spent on what the two share, under half on flattening and rounding, a
tenth on the windings, an eighth on going back to the curves, and a sixth on the answer's law. The law found curves to
keep as lines in the cut and the exclusion alone, 6 and 12 of 15,000 and 30,000: pairs whose curves cross once more than
their lines do, within the tolerance of a sharp corner.

**Strokes and offsets.** A stroke is a path to fill by the nonzero rule: the path moved half the width to each side, its
corners joined, its ends capped, whole or in dashes. Every point within half the width of the path is covered, also
where a thick pen folds over a tight bend. There the side within the bend runs backward and takes off what the rest put
on, so what lies between it and the centres the path turns about is put back (Levien and Uguray 2024), bounded by the
very curves that took it off. The centres are followed by chords, which err by covering up to the tolerance more:
lines that touch them would leave a hair of what the pen passes over bare. A moved curve is followed by cubics with its ends and its velocities, halved until they
are within the tolerance: down to a millionth of a millionth of a curve, where one that turns about in a hair needs it.
One band is not yet right: a handle between 1e-10 (the least measured) and 3e-8 of its curve's size (1e-6 to 3e-4 units
on a curve 10,000 across), where the moved curve turns about faster than the halving can follow and slower than standing still. With such
handles at both ends of a curve, up to a third of such curves are out there, by up to nearly half the pen's width
(card rocketfactory-89). Cusps missed by as little are right.
What that makes is counted as it is made, the centres too, so a fine tolerance is refused in a sentence before it is held.
An offset is the resolved path and a stroke of twice the distance, united or the one taken from the other, so a shape
shrunk past itself parts or vanishes and never turns inside out. A miter is made only on the side the offset moves to,
and the other side is beveled, which is exact there, since what a bevel leaves out is filled already or empty. A round
join is round on both sides, which is exact everywhere: beveled, it would leave a notch where the sides meet going back.
Dashes that add up to more than a number holds are refused, the sum asked being the very one the dashes are cut by,
added one length after another, and where a contour starts in them is found exactly.

**Round is round to the tolerance.** A circle is as many cubics as keep to the tolerance: four up to a radius of 57 at the
default, 16 at 10,000. The same holds for rounded corners, round joins and caps. Four at any size, as editors often have
it, would be 2.7 units out at 10,000, and an offset or a boolean would carry that on. `ellipse_within` takes a tolerance
for a shape that is drawn much larger than it is measured.

**A drawing is shapes and groups, a plain value.** A shape is a path with a fill, a stroke over it, or both; a group is
drawn together. Each has a transform, which holds for all within it, and an opacity, which holds for it as a whole: what
overlaps within a half opaque group does not show through. So such a group takes the part of a tile it reaches while
that tile is made, counted like the rest, and a group wholly opaque takes none; a shape filled and stroked is one. All
that rendering makes of a drawing is counted before it is held, since a file of a few lines can ask for much: its paths
brought to the canvas, its strokes' outlines, and what making an outline holds on the way. That last is worked out from
each list the stroke keeps (its curves, their measures, a round of dashes, the dash in hand and its pieces), allowing for
lists that double and curves cut in four, and the outline is given that much less room.

**SVG out is that and no more.** Every shape is written as a `path`, every group as a `g`, every transform as a matrix.
Each number is the shortest text that reads back to the same f64, so a drawing read again is the same to the bit. Its
colours are not: a file's are sRGB in 8 bits a channel, as every reader takes them. Nor is a dot, an open contour of one
point: a move alone is drawn by no reader, so it is written as a line of no length, the same picture and not the same
value. And what is seen through looks other in a reader, which lays colours over each other in sRGB where this lays
them in linear light: black half opaque on white is near 188 of 255 here and 128 there. A path is checked as it is built, so
no text from a caller reaches the file, and there is nothing in it to escape. A stroke no pen has (a width of 0 or
below, a miter limit below 1, a dash below 0) is refused, as rendering refuses it: a reader would take it as another.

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

### Linear and centred radial paint in a drawing

An item may replace either or both solid colours with gradients. The paint alpha remains a multiplier.
Each axis has two distinct finite ends in the coordinate range. Undo the combined map at each covered pixel centre,
even on a fully covered tile. In forward order this is the gradient affine, the optional local path box before
stroking, then the shape, groups and canvas maps. An empty box uses the solid fallback. A collapsed shape draws
nothing. Refuse singular gradient maps and projections whose intermediate values cannot be bounded. Normalize
the axis by its largest absolute component before taking the squared length.

A centred radial gradient has a finite centre and a strictly positive finite radius in the same range.
Use the same inverse map, then take the Euclidean distance from the centre divided by the radius.
This keeps a non-square object box elliptical. All stop, opacity, colour and work rules apply equally.

Keep 2 to 256 nondecreasing offsets and straight encoded sRGB channels including alpha, all finite in [0,1].
Strictly outside take the nearest endpoint colour. At a tie take the last stop there. Otherwise interpolate
each channel separately between adjacent stops, decode RGB and convert to the stack's linear primaries.
Coverage, stroke over fill, shape opacity and group opacity follow the existing compositor. For the black to
white midpoint allow one binary16 step about 0x32d9, which can encode as 127 or 128.

Before rendering a drawing with gradients, charge eight bytes per whole pixel of each reached tile for staged
output, in addition to paths, prepared paints, index, outlines and scratch. A prepared paint occupies room in
the flat shape list even for a solid, so a drawing near its byte limit can be refused sooner. Sum each indexed
gradient paint's tile area clipped to the page region, including overdraw, fill and stroke separately. Refuse
above 2²⁸ with no publication. A retry uses the same reservation. Solids add zero gradient work. Four full
8192 by 8192 paints reach the limit. This bounds evaluations and leaves the time limit to the host.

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

### Card 64 council amendment on 799ac7f

Claude, Codex and Opus approved with conditions. The rows combine all three votes, including
Codex's acceptance of the narrower counter guarantee and the final overrun rule.
T denotes tolerance and g the reported grid step. L, C and W limit lines, crossings and search work.

| Condition | Correction | Regression or review case |
|---|---|---|
| 1. Contact | Separate solids at a point and empty intersection at a mere touch require exact contact or contact established by preparation within 4g. Other near curves within T can join, part or leave a sliver. | Compare shared ends with a rotated circle and a gap of 0.001. |
| 2. Contours | A contour may revisit a point without crossing. At a single shared point solids stay separate, while a hole joins its outer or the other hole it touches. Winding is one inside and zero outside. | Two squares, a diamond touching a square from inside and two touching holes. Check contour counts and winding under both rules. |
| 3. Assertions | Direction and pinning are debug assertions. Construction preserves both in release. | Run the reversal and interior pinning cases in both builds. |
| 4. Refinement | The two crossing curves end at the refined crossing. Each other incident piece must come within T + 4g at its parameter. | Bundle 822 puts a third curve there. |
| 5. Sharing | Only the first 16 distinct stretches per unordered pair of ends serve as representatives. | Compare differently split matches to representatives 16 and 17. |
| 6. Charges | W counts only searches, including nearest precharges. Flattening, refinement, thin proof and sorting are uncharged, linear or n log n for sorting in the bounded data per pass. The 4(L+C) allowance counts every spot visited per line including both ends. | Isolate spot demand with collinear lines. Check nearest charges on crowded cubics. |
| 7. Overrun | Include the search passing W and one per other unfinished 512-line share, even unstarted. Serial preparation can run the nearest search whose precharge passes W and finish counting its boxes. | Measure all shares against the bound below, and preparation against one tree plus 512. |
| 8. Counts | Support requires lines, spots, labels and directed ways to fit u32, signed multiplicities to fit i32 and W plus outstanding charges below 2^64. Larger settings carry no such guarantee. | Check default headroom and saturated derived limits near u64::MAX on small inputs. |
| 9. Boundaries | Equality fits. One less refuses mandatory work. Simultaneous excesses may name either resource. | Repeat exact and short allowances with all available workers, including split, validation and optional thin-proof boundaries. |
| 10. Crossings | Check both 10,000-segment rings independently of the solver tree and broken. | Sweep flattened segments by x under both rules and all operations. Detect an injected crossing. |
| 11. Area and membership | For both rules check U + I = A + B, S = A − I and X = U − I using filled areas. Absolute error per identity at most 1 square unit for rings, 2 for circles and 1e-8 for touching polygons. Exclude points within 2T + 4g of either input boundary from membership comparisons. | Lines and cubics with 5,000 crossings, and all touch fixtures. Detect a dropped contour by area. |
| 12. Circles | Check distance at sampled points on each output piece within 2T + 4g, membership outside that band and winding zero or one. Area loss and fallback counts are observations. | Radii 60 and 40, shared end and 30 degree rotation. Record both measurements. |
| 13. Standing | This adds to decision 0027. Its original terms govern any conflict. | Review the additive diff and confirm unchanged production solver. |

For an eight-way tree of n leaves, B(n) = 2n + 1 bounds all boxes including parents.
For a parallel pass on m lines, excess is at most ceil(m/512) B(n). Preparation allows
B(n) + 512 and a serial winding search B(n). A failed pass stops the operation, so the
maximum suffices. With defaults, m is at most 4L = 2^22 and n at most 4(L+C) = 2^23
(including the winding tree). There are at most 2^24 directed ways. Thus even
2^30 + 8192 (2^24 + 1) + 512 is below 2^38. This bounds the actual atomic sum
without assuming that atomic addition saturates.
