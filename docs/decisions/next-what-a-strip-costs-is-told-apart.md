# next: What a strip costs is told apart into what every strip pays, what beginning a tile adds and what each row takes

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-53. A test that holds a still view in five slots until it is sharp failed now and then, on a loaded
machine: not sharp after 20 frames of 200 ms. The council asked what it waits for, and for the cause rather than more
frames.

**What it waits for** is the rows its tiles still lack: four tiles of 256. Within a budget a frame makes a tile a
strip at a time, as many rows as are thought to fit (decision 0013), and at least 4.

**Brought out** by 30 copies of the test at once on one processor: 30 of 30 failed. Each piece, printed, showed why:

| A strip of | Alone | In the crowd |
|---|---|---|
| 4 rows, going on with a tile | 0.8 ms | 100 to 130 ms |
| 64 rows, going on with a tile | 1.1 ms | 120 to 140 ms |
| any, beginning a tile | 15 ms | 440 to 640 ms |

Nearly all of a strip's time is recording it, submitting it and waiting for the device, whatever it holds. Raster 6
divided the whole of it by the rows. So 4 rows at 110 ms made a row 27 ms, 8 rows were thought to take 220, and every
frame made 4 rows and no more, for good. The fault is the viewer's and not only the test's: anybody's view fills in
that slowly where the machine is busy.

## Decision

- **`StripCost` keeps three costs apart**, each from what strips have cost lately.
  - What every strip pays and what a row takes are the two ends of a line fitted through the strips measured, each
    weighed three quarters of the one after it.
  - What beginning a tile adds (its layers' tiles sent to the device) is kept by itself. Left in the line, it made
    rows look dear again at every tile: the still view took 40 frames in the crowd rather than 15.
- **A strip takes every row its tile has left where they fit**, or else 4 doubled as often as fits. It goes no further
  than four times the most rows made lately, since what is measured says little of what is far from it.
- **A larger strip is tried where nothing lately says what one costs.** Strips all of one size fit any line. So a
  frame's first strip may be twice the last, if that one fitted. One that does not fit is not tried again for a frame,
  then two, up to 64.
- **What decision 0013 says still holds**: with any budget a frame makes its first piece, the fewest rows where no more
  are thought to fit.
- **Tests wait for the work, not for a number of frames.** A view is drawn until it is sharp. Every frame must make a
  piece, and the pieces are held to 64 for each tile it lacked when it began, counted beforehand. A still view that
  is sharp must come to a frame that makes nothing within one tile's pieces more, and stay so.

**Measured** on llvmpipe, 2026-12-15, on the development machine (Linux under WSL2), the tests' debug build.

| The still view until sharp, 30 at once on one processor | Least | Middle | Most |
|---|---|---|---|
| charged to the rows, as before | 48 | 62 | 156 |
| every strip's cost apart | 37 | 40 | 59 |
| beginning a tile apart too | 22 | 28 | 30 |
| and every row left taken where it fits (90 runs) | 12 | 15 | 23 |

Before the fix the test as it was, at most 20 frames, failed 30 of 30 in that crowd. The test as it is now passed 90 of
90 with the fix. The most it took, 23 frames, is past the 20 it used to be given, which is why it counts the work and
not the frames. Six whole viewer suites at once on four processors passed before and after.

Frames within a budget on the large document (`frames --budget`, release), six rounds of each in turn, with other work
on the machine at a load of 16 to 27; medians, the cold frame aside:

| | Before | After |
|---|---|---|
| the whole document sharp, zoomed out | 7.4 s | 5.3 s |
| tiles made a frame | 1.7 | 2.0 |
| frames sharp of the 120 of the pan | 76 | 89 |
| frames over 16.7 ms | 5.5 of 687 | 6.5 of 555 |

Frames over their budget were no fewer: one round in six after the fix had 31, and one before it 16. Not measured on
hardware; the card's own runs are the place to see what a submission costs there.

**Faults put back**: charging a strip's whole cost to its rows takes the table of cases from 12 frames to 256, and it
fails; raster 6's, a child found made and not held, fails the still view's test, which counts the pieces made once it
is sharp.

## Alternatives that lost

- **More frames, or a longer budget, in the test.** It would pass more often and say nothing of why; the council asked
  for the cause.
- **A larger smallest strip.** 32 rows would be sharp in fewer frames here, and would pass the budget where rows are
  what is dear: a slow device, or a stack of many layers. The measures say which machine it is.
- **A cost kept for each size of strip.** What one size cost says nothing of the next, so each has to be tried, on
  every change of load.

## Consequences

- Where not even 4 rows fit a frame's budget, a frame still makes 4 rows and no more, as decision 0013 has it. A
  machine so busy that one submission takes longer than a frame fills a view slowly still.
- `StripCost` is plain arithmetic with no clock, so its table of cases runs in a browser too, where budgeted drawing
  does not yet (card rocketfactory-51).
