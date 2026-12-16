# 0029: The selection is drawn from a picture found as it changes: marching ants, or a tint, and a transform set by its box

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-50 takes up what decision 0028 left out:
- the selection drawn as marching ants, and as a tinted mask switched by a key;
- grow, shrink and transform as handles, the transform's handles drawn by moon glass's `CanvasMarks`;
- the polygonal lasso;
- a lasso denser than a command holds refused in a sentence, where card 49 drew it more loosely without a word.

A selection is a mask of the document's size (decision 0012), up to 8192 × 8192 here. The page can't read it each
frame, and the worker draws frames from tiles of the composite, which hold no selection.

## Decision

- **The session finds a picture of the selection each time the selection changes** (`rocketfactory_session::Picture`),
  never each frame. It holds:
  - a grid of cells, each the selection's value at the cell's middle, 0 to 255. The grid covers the selection's tiles,
    or the whole document where everything outside them is selected. A cell is a pixel for a selection up to 1,024
    pixels across, and a square of pixels past that, so a grid is at most 1,024 cells a side;
  - the edge between cells half selected or more and the rest, as an SVG path of straight runs along the cells' sides,
    in the document's pixels. The document's own edge counts as an edge of what is selected.
  - An edge of more than 20,000 runs is found again on cells twice as coarse, up to 64 pixels. One still past it is
    not drawn, and the picture says so (`dense`): a selection of speckled noise is drawn as its bounds alone.
- **The worker hands the page the picture** after every change of the selection (undo and redo too), its cells as
  bytes transferred, once each change. The native host answers `selection` with the same.
- **Marching ants**: an SVG on the marks' plane in the document's pixels, so a pan moves only the plane's transform;
  lines and dashes a screen pixel at the plane's zoom. White dashes step over black four times a cycle; they stand
  still where moon glass's motion is calm.
- **The tinted mask**, Q: the grid's cells on a canvas on the marks' plane, red over what is not selected, with bands
  round it where everything outside the grid is unselected. Q again goes back to the ants.
- **Grow, shrink and transform are handles**: `raster.select.grow` and `raster.select.shrink` (a radius), and
  `raster.select.transform`. The transform's parameters are a scale across and down about a point, a turn about the
  same point in degrees, then a move: selection's own `Affine`, resampled as decision 0012 says. Each is one undo step.
  A scale of 0 is refused.
- **The transform is set on the canvas**: Ctrl+T puts the selection's bounds in moon glass's `CanvasMarks` with its
  eight handles. A handle drags its side, and a drag inside the box moves it. The options bar holds the turn. The ants
  follow as it is set, by the same transform on their path. Enter applies it as one command, and Esc lets it go.
  - **The far side stays put**, also once a side is dragged past it: the box flips, as image editors do. A handle
    pulls the edge it is drawn on, a flipped box's too: which edge is settled as it is pressed, and kept for the drag.
  - **Each side stops at a 64th of where it began**, or at a pixel where that is more: raster's resampling averages
    64 pixels into one at most. So a box shrunk and not turned shows only what Enter can apply. A box enlarged past
    64 times is refused, and so, now and then, is a turned box at the 64th (21 turns of 3,600, the council's run),
    its rounding saying 64.0 is more than 64. The box stays open either way. The command carries every number whole.
  - **It ends with its selection.** Any change of the selection (undo, redo, Ctrl+D, a new marquee, its own applying)
    lets it go, heard in one place: the worker's `selection` message. A drag stops with the transform it began with.
  - **A refused transform stays open** to be set again, the refusal said. Enter with nothing set adds no step.
- **The polygonal lasso** (P) is the page's: a point a click, the next side following the pointer. A double click, a
  click on its first point, or Enter closes it into the lasso's command. The page counts the double click itself: a
  press within half a second and 4 screen pixels of the last point. Backspace takes back a point, and Esc lets it
  go. It is not Shift+L, as some editors key it: moon glass reads Shift with a letter as the letter itself.
- **A lasso is simplified to within a screen pixel and no further.** One whose points pass what a parameter holds
  (1,024 characters, `rocketfactory_core::handle::MOST_TEXT`) is refused by the session in a sentence, which says to
  draw it with fewer turns or in parts with Shift. Nothing is selected by it.
- Grow and shrink are keyed (Ctrl+Alt+= and Ctrl+Alt+-) in the Select menu with the mask's switch; Enter, Esc and
  Backspace act on the gesture under way. All are in the `?` sheet.

**Measured** on this machine (Ryzen 9 7950X, WSL2), 2026-12-15, the 8192 × 8192 test picture at 100% in headless
Chromium (`web/check.mjs`), a page of 1440 × 900, with other work on the machine (load average 12 to 15 of 32).
From a command to the selection's picture on the page (the selection made, its picture found and handed over):

| Rung | An ellipse the size of the view (393,216 cells of 2 px, 1,178 runs) | The whole picture's (1,048,576 cells of 8 px, 2,398 runs) | Feather 20 px of that | Late of 120: nothing selected | ants | tint | nothing selected, after |
|---|---|---|---|---|---|---|---|
| WebGPU (SwiftShader) | 35 ms | 152 ms | 312 ms | 18 | 58 | 44 | 41 |
| WebGL2 (SwiftShader) | 26 ms | 118 ms | 288 ms | 0 | 0 | 0 | 0 |
| Canvas 2D | 25 ms | 123 ms | 294 ms | 0 | 0 | 0 | 0 |

- Handing the picture over took under 1 ms. The feather's time is mostly the feather's own.
- **A pan of 120 frames** over the view's ellipse, 6 pixels a frame, is read beside the same pan with nothing selected
  just before and after. On WebGL2 and the 2D canvas neither the ants nor the tint makes a frame late.
- **On WebGPU (SwiftShader) the pans are late, and the ants latest.** Its row is the run of 2026-12-16 on commit
  108d0e0 with moon glass 0.218.0, load 16 of 32. Nothing selected, 18 frames were late of 120 before and 41 after; the
  ants', 58, the most; the tint's, 44. The rung is late with nothing selected too (card rocketfactory-79), so how much
  of that is the overlays' is not shown. Before the GPU's fence, the run stopped at a screenshot.
- The ants are on the marks' plane, so a pan moves only the plane's transform, and their dashes step four times a cycle
  rather than moving each frame.

## Alternatives that lost

- **The ants traced on the page from the mask's pixels.** The mask lives in the worker; sending it whole would be up to
  64 MiB a change, and the page would trace it on its own thread. The worker finds the edge once and sends a path.
- **The selection drawn into the frames by the worker.** It would cost a lookup in the mask for every pixel of every
  frame, and every tile made again at each change of the selection. The selection changes far less often than the
  view, so it is drawn over the frames.
- **Ants along a smoothed contour** (marching squares). Image editors draw them along pixels' edges; runs along cells'
  sides are what the grid says, and are cheap to draw.
- **A lasso drawn more loosely until it fits**, as card 49 did. It selected something other than what was drawn, and
  said nothing.
- **A lasso's points as samples, beyond what a parameter holds.** A lasso is one change, so it is one command. Raising
  what a parameter holds is the manifest's choice for every handle, not this card's.

## Consequences

- **A selection larger than 1,024 pixels across is drawn on coarser cells**: its ants step by the cell (8 pixels for
  the whole 8k picture). Zoomed in on such a selection, the ants are a few pixels off its true edge. A picture of the
  view's part at its own scale is the next step if that matters.
- **A speckled selection** (the wand over noise) is drawn by its bounds alone, the picture saying `dense`.
- **The transform's turn is set by its number**, not by dragging outside the box.
- **A large shrink makes the worker wait**, answering nothing else meanwhile, undo included: raster samples each pixel
  on a square of as many points a side as the box shrinks, though only one axis may (card rocketfactory-90).
  An 8,000 × 8,000 selection, natively, the council's runs, one each: shrunk to 4,000 across, 1.3 s; to 1,000, 12 s;
  to 500, 41 s; to 125, 348 s. In WebAssembly on the page, 2026-12-16: on commit 75bda51, a box of 640 pulled to 10
  took 14 s and one of 48 pulled to 1, 8 s; on the same page code before it was committed, 8,000 pulled to 125 had no
  answer in 240 s.
- **Once a turn is set, a handle does not keep the far side still.** The handles pull the box as it was before the
  turn, about its middle; a turned box's sides are not where its handles drag them. Dragging a turned box's side is the
  next step if it matters.
- **What is not built**: grow and shrink of a selection's edge with corners kept square; a perspective or warped
  transform; the selection's own handles on the canvas outside a transform.
