# 0025: What a strip costs is told apart into what every strip pays, what beginning a tile adds and what each row takes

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
- **How many tiles a strip begins at once is told from the frame being made** (`StripCost::tiles_within`). A frame's
  first whole tile is made alone. Then as many go together as fit what is left if each costs the most one has in this
  frame, and if the strip costs what strips lately say.
  - **The bound.** A strip of several tiles takes at most what was left for it, times how much busier the machine has
    grown since the frame's dearest tile, and times how much dearer its tiles are than that one. A tile among others
    shares its strip's own cost, so where tiles cost alike it costs no more than one alone did. What one tile takes is
    held by nothing but the estimate, as a strip's rows are.
  - **Where tiles cost unalike** the bound is weak. A chunk that is empty, solid or already on the device is not sent,
    so a cheap tile may come before dear ones. In the council's model, a tile in 3 ms and 12 ms a frame, a run of
    cheap tiles and then dear ones takes 29.0 ms at worst, and took 28.8 before this card. So the longest frame is no
    worse than before, but not every frame: with one cheap tile at the head of each row of eight the worst is 14.6 ms
    against 12.9, or 15.3 against 12.8, by how cheap it is. A safeguard and its cases are card rocketfactory-82, due
    before any host calls `draw_within`.
  - **Why not what strips lately cost, alone**, as this was first written. The line is fitted through a few small
    strips, and noise among them can leave rows looking free. The council's model showed it on a card that makes a
    tile in 3 ms, against a frame of 12: up to eight tiles at once, and frames of 26 ms.
  - **What it costs.** One submission more a frame, and fewer tiles together where the frame's first was a dear one:
    the table below. Holding a strip to four times the most rows made lately does not close the gap, since one whole
    tile already allows four. One tile at a time overshoots least, and takes a quarter more frames on a fast card.
- **What strips cost comes down where tiles are made whole.** Where every strip begins a tile, none measures the line
  again. So a strip that began its tiles for less than its rows alone were thought to take brings the line down. Left
  out, a fast card took 52 frames after a busy spell where it needed 39 in the council's model, and 58 where it needs
  41 in the test's own case.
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

Frames over their budget were no fewer: one round in six after the fix had 31, and one before it 16. The fifth round
after the fix was the worst: 18 frames over, one of 44.2 ms, and the last view sharp after 1,064 ms, where the rounds
before the fix took 96 to 429. The load had risen to 27 by its end, so it may be the machine's. Hardware was not measured
before and after; what the card does now is below.

The crowd's runs and these rounds were taken at 8b8f221's rule for tiles begun together, and not again since that rule
changed. What the change costs is in the council's model, below: one submission more a frame.

**Faults put back**: charging a strip's whole cost to its rows takes the table of cases from 12 frames to 256, and it
fails; raster 6's, a child found made and not held, fails the still view's test, which counts the pieces made once it
is sharp. Of the batch: the rule as first written, the same held to four times the most rows, the frame before's tiles
counted for this one's, and a line that never comes down, each refused by the new cases. A fifth was not: the frame's
dearest tile forgotten for its last, which no case tells from the rule. A dear tile, then a cheap one, then a batch
would; that case is card rocketfactory-82's too.

**The batch, in the council's model**: made-up machines, 400 tiles, the middle of 200 runs, timings uneven by a fifth
either way and one strip in fifty 2.6 times as dear. Worst frame in ms, and frames taken:

| Machine, and its frame's budget | Before this card | As first written | One tile at a time | This frame's tiles |
|---|---|---|---|---|
| a tile in 3 ms, 12 ms | 15.2, 127 | 26.3, 96 | 15.9, 112 | 20.3, 106 |
| the same, rows 10 times dearer at once | 19.7, 797 | 73.3, 696 | 32.8, 714 | 32.6, 707 |
| a tile in 0.4 ms, 4 ms | 4.6, 39 | 5.9, 34 | 4.4, 44 | 5.8, 36 |
| a tile in 0.4 ms, 12 ms, calm after busy | 14.5, 40 | 13.3, 44 | 12.4, 52 | 14.7, 40 |

The test's table holds a fixed list of timings, 0.7 to 1.4 of a strip's cost, begun at each of its places in turn. No
strip of several tiles may take more than twice what was left, nor a frame after the first more than twice its
budget. The worst was 1.6 times what was left, and a frame of 16.0 ms within 12. As first written, 2.96 times, and
31 ms.

**On the RTX 4070 Ti**, 2026-12-15, `frames --adapter fastest --budget` built from 608db70, whose viewer
is the one this decision lands with: one run through Vulkan (driver 610.88) and one through Direct3D 12 (32.0.16.1088), with nobody at the
machine. 8192 × 8192, 20 layers and 3 adjustments, a view of 1920 × 1080, within 16.7 ms less drawing and 2 ms.

| Phase | Frames | Over 16.7 ms | Vulkan: p50, p95, worst; sharp | Direct3D 12: p50, p95, worst; sharp |
|---|---|---|---|---|
| cold | 1 | 0 | 9.8 ms; 0 | 9.8 ms; 0 |
| pan at 100% | 120 | 0 | 0.3, 5.3, 14.2 ms; 119 | 0.3, 6.2, 14.8 ms; 119 |
| zoom out | 35 | 0 | 14.3, 14.6, 14.7 ms; 21 | 14.2, 14.6, 14.9 ms; 17 |
| pan zoomed out | 60 | 0 | 0.3, 0.4, 14.6 ms; 58 | 0.4, 14.3, 14.5 ms; 55 |
| zoom in | 35 | 0 | 0.3, 0.4, 0.4 ms; 35 | 0.4, 0.5, 0.7 ms; 35 |

- No frame went past 16.7 ms in any phase, so decision 0013's frames still hold.
- Zooming out fills its whole budget and falls behind what is shown: the longest the view was not sharp was 217 ms
  through Vulkan and 259 ms through Direct3D 12, with up to 24 and 28 tiles blank meanwhile. That is card
  rocketfactory-47's.
- It does not show that the batch is safe: a tile takes that card about 0.4 ms, where the model finds no fault in any
  of the rules. The table of cases is what holds the batch. Nor does it say how a browser draws on that card.

**The RTX command.** In WSL, from the repository, cross-built for Windows with cargo-zigbuild from `RF_ZIGBUILD`, as
decision 0021's was. The program draws into buffers and opens no window.

```sh
"$RF_CAPPED" env PATH="$RF_ZIGBUILD:$PATH" CARGO_BUILD_JOBS=8 cargo zigbuild --release --offline --locked \
  --target x86_64-pc-windows-gnu -p rocketfactory-gpu --example frames
mkdir -p "$RF_WINDOWS_SCRATCH/frames"
cp target/x86_64-pc-windows-gnu/release/examples/frames.exe "$RF_WINDOWS_SCRATCH/frames/"
cd "$RF_WINDOWS_SCRATCH/frames"
WSLENV=WGPU_BACKEND WGPU_BACKEND=vulkan cmd.exe /c "frames.exe --adapter fastest --budget > vulkan.md 2>&1"
WSLENV=WGPU_BACKEND WGPU_BACKEND=dx12 cmd.exe /c "frames.exe --adapter fastest --budget > dx12.md 2>&1"
```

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
