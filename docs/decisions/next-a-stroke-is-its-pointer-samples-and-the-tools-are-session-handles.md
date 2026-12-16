# next: Paint's brushes and selection's tools are handles of the session, a stroke sent as its pointer samples

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-49, toward the photo-editor demo, asks to wire paint M1 (decision 0011) and selection M1
(decision 0012) into host M1's session (decision 0024) as handles:
- the brush from pointer samples, with pressure and tilt from moon glass's events; paint, erase and smudge;
- the marquee, the lasso and the wand; feather and invert;
- each an undo step, in the History panel;
- keys and `?` sheet entries for every tool;
- the selection drawn over the canvas as moon glass's marks.

The session stood in the raster crate, and paint stands above raster in the crates' layers, so raster's session
could not use it.

## Decision

- **The session is a crate of its own**, `rocketfactory-session`, in the layer of `media` and `formats`, above
  `paint`. The worker, the native host and the command line use it as they used raster's session; nothing else
  changed in what it does.
- **Eleven handles more**, each in the manifest with its parameters:
  - `paint.brush`, `paint.eraser` and `paint.smudge`, tools whose gesture is one undo step: size, hardness, opacity
    and flow (the brush), strength (the smudge), the colour as `#rrggbb` in sRGB, whether size follows pressure, and
    how far tilt flattens a dab.
  - `raster.select.marquee` (a box, or the ellipse in it), `raster.select.lasso` (its points as `x,y;x,y;…`) and
    `raster.select.wand` (a point, a tolerance, joined or anywhere), each with how it meets the selection standing:
    replace, add, subtract or intersect.
  - `raster.select.feather`, `raster.select.invert`, `raster.select.all` and `raster.select.none`. Each selection
    handle is one undo step of the document, as selection's changes are.
  - `raster.layer.choose`, the pixel layer strokes paint, by its id: no step of the history. A click on a row of the
    Layers panel runs it, and the row is marked.
- **A stroke is three calls**, since its samples come as the pointer moves: `stroke_begin` with a brush's handle and
  its parameters, `stroke_to` with the samples since the last call (six numbers each: x, y, pressure, tilt across and
  down, milliseconds since the stroke began), and `stroke_end`.
  - A stroke paints the layer chosen or last added, else the top pixel layer, inside the selection (paint's mask).
  - While it is drawn, a frame shows the document with the stroke on (paint's `Painting::show`). Each call makes the
    part of every kept tile it reached again in place, at every level (raster's `remake_region`): the block of the
    document's pixels under that part composited, then halved level by level as `downsample` halves, rounded to a
    half each time. That is to the word what a full make gives, and needs none of the finer tiles under it, so a
    stroke at Fit, where one tile stands for many of the document's, waits for no finer tile; the worker hands the
    frame over at once. Measured at 6 pixels a frame, nearly level, it keeps up with the pen.
  - **A fast diagonal at Fit does not.** A call makes again one box round all its samples, mostly empty of paint. In
    the council's native probe, a radius of 24 pixels, 60 pixels a frame took 40.6 ms a call at p95 and ended 174 ms
    behind the pen; 100 pixels, 59.6 ms and 262 ms. That is card rocketfactory-86.
  - It is written into the document as one step when it ends. A call paint refuses lays none of its samples, and the
    stroke goes on. No other command is taken while a stroke is drawn.
  - The worker exports the three calls; the native host answers `stroke-begin`, `stroke-to` and `stroke-end`.
  - **The page gives each stroke a number of its own**, beside each request's. The worker takes samples and an end only
    for the stroke the engine accepted, since it hears them in order and the page learns of a refusal later. Samples
    of any other are dropped without a word, and an end of one is answered as dropped, which the page shows nobody. So
    a refusal is the last thing said, and no gesture's samples reach another's stroke. A canvas closed with the
    pointer down ends its stroke where it is.
- **The selection's bounds** are found as it changes, cut in to the first row and column of the document with
  anything selected, the whole document scanned where everything outside the selection's tiles is selected (an
  inverted selection's bounds are what of the document it selects). The state says apart whether a selection stands
  (`selected`) and its bounds (`selection`). One that stands with nothing of the picture in it (the whole picture
  inverted, a box off it) has no bounds, is said on the canvas's foot, and refuses a stroke in a sentence; a click
  of the marquee lets it go all the same. The page draws them as a `CanvasMarks` box named with its size, the
  marquee's box while it is dragged as the marks' hover box, and the lasso's path as a line on the marks' plane.
- **The page's tools** are moon glass's tools: Brush (B), Eraser (E), Smudge (R), Marquee (M), Lasso (L), Magic wand
  (W) and Hand (H), in moon glass's tool strip down the left, each keyed and in the `?` sheet. Their settings are in
  the options bar; `[` and `]` size the brush.
  - A brush sends every coalesced pointer event of each move, with its pressure (a mouse's as 1) and tilt. A stroke
    or a drag is the pointer it began with: another (a palm, a second finger) adds nothing to it and ends nothing.
  - Shift adds to the selection, Alt takes away, both intersect, as image editors do. A click of the marquee with no
    box lets the selection go.
  - Select all, Select none, Invert and Feather are keyed (Ctrl+A, Ctrl+D, Ctrl+Shift+I, Shift+F6) in a Select menu.
    A tool's handle run from the palette chooses the tool.

**Measured** on this machine (Ryzen 9 7950X, WSL2), 2026-12-15, the 8192 × 8192 test picture at 100%.

In headless Chromium (`web/check.mjs`), a pen's stroke of each brush at actual size, and the brush at Fit: 90 pointer events, one each
animation frame, 6 pixels apart, pressure and tilt changing. A stroke's latency is from a pointer event's time to the
animation frame that put the first frame showing it on the canvas:

| Rung | Brush: p50, p95, worst | Eraser: p50, p95, worst | Smudge: p50, p95, worst | Brush at Fit: p50, p95, worst | Laid and made again, p95 | Frames late (over 18.7 ms) | Frames showing new samples, of 90 events: brush; eraser; smudge; at Fit |
|---|---|---|---|---|---|---|---|
| WebGPU (SwiftShader) | 22.1, 41.2, 50.0 ms | 22.5, 45.8, 75.1 ms | 25.2, 44.0, 49.0 ms | 21.4, 38.7, 62.7 ms | 1.2 to 3.4 ms | 43 of 356 | 83; 78; 79; 82 |
| WebGL2 (SwiftShader) | 17.4, 20.3, 22.1 ms | 17.4, 19.0, 24.2 ms | 17.5, 19.5, 34.0 ms | 17.4, 18.5, 40.1 ms | 1.0 to 2.7 ms | 0 of 356 | 90; 90; 89; 90 |
| Canvas 2D | 17.3, 17.8, 18.0 ms | 17.3, 17.7, 18.1 ms | 17.3, 17.8, 18.1 ms | 17.3, 18.3, 33.8 ms | 1.2 to 3.2 ms | 0 of 356 | 90; 90; 90; 90 |

- On WebGL2 and the 2D canvas a sample shows in the next animation frame after the one it came in, at 100% and at Fit
  alike, read from the oldest sample a frame is the first to show. The worker laid a frame's samples and made their
  tiles again in under 1 ms at the median at 100%, and 2 ms at Fit.
- **On software WebGPU the strokes are late, for a cause not yet known** (card rocketfactory-79). In the table's run
  they stayed within the check's 50 ms at p95, with 43 of 356 animation frames late. In three others they did not: 44
  to 84 ms, 45 to 51, and 54 to 67. In the first of those and in the table's no other work was on the processors in
  the pans just before. The worker laid and made again in 3.4 ms at p95 in the table's run and the canvas held no draw,
  so neither the engine nor the canvas was behind there; in the last run it held 5 to 10 draws a stroke.
  - In three runs of the check a screenshot asked for after the strokes did not come in 30 s. With all of the page
    hidden but the canvas, one came in 0.3 s.
  - The check now goes on past a picture that does not come, and every step that is not a frame time passes on
    WebGPU as on the others: the selection's, the pointers', the canvas closed and opened, the engine's traps.
- A pen's stroke given as the browser gives it (Chromium's own pen events, with pressure and tilt) is one step,
  "Brush", in History.
- The marquee, the lasso with Shift and the wand with Alt, then feather, invert and none by their keys, are six steps
  in History; the marquee's box and the lasso's path are marks while dragged; the selection's mark goes with Ctrl+D.

## Alternatives that lost

- **Remaking a stroke's tiles whole, from the finer tiles under them**, as the first build did. At Fit each kept tile
  stands for up to 64 of the document's, mostly let go: the council measured 24 to 37 ms at the median and 142 to
  164 ms at p95 for a call, the pen seconds ahead. Merging calls a frame only slows the queue; remaking the part in
  place removes the wait.
- **A stroke as one command** with all its samples. It would draw nothing until the pointer is let go; a brush must
  show each sample as it comes.
- **The stroke's state kept by the page**, each call a command of its own. The session would have to rebuild paint's
  painting from the document each call; it keeps one stroke, as a document has one pointer.
- **The selection drawn as marching ants of its edge.** It needs the edge traced from the mask each change, and a
  mark moon glass's kit does not have; its bounds are a box the kit has. The ants come with a mark for them.
- **The session left in raster**, paint's handles registered by paint. A session that paints must use paint, and
  raster cannot; a crate above both holds them, as the spec's layers want.
- **The lasso's points as samples**, like a stroke's. A lasso is one change when it closes, so it is one command. Its
  path is simplified to within a screen pixel (Ramer, Douglas and Peucker) to fit a text parameter's 1,024
  characters, about 100 points, and more loosely only where it still does not fit.

## Consequences

- `rocketfactory-raster` holds the stack, history, selection and views; the session's five tests moved with it.
- **What is not built:**
  - a fast diagonal stroke at Fit that keeps up with the pen (card rocketfactory-86);
  - marching ants, and a selection's mask shown tinted;
  - a lasso whose path needs more than about 100 points within a screen pixel, and the polygonal lasso;
  - grow, shrink and transform as handles; selection's code has them.
- **The browser figures are from software rungs.** The RTX's are the coordinator's to take, by opening the page with
  `?measure` in the host's browser.
