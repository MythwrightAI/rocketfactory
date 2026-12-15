# 0021: A selection's feather is laid out as tiles and windows, which the CPU or a device makes, the device held to the CPU within a word

## Status

proposed

## Date

2026-12-15

## Context

Selection M1 (decision 0012) feathers on the CPU, and decision 0015 spread that over threads: 0.38 s at 250 pixels
over an 8k ellipse on eight threads, from 2.68 s on one. The coordinator asked for the feather on the GPU, through the
gpu crate, held to today's CPU results as the oracle, measured on llvmpipe, with the command for the RTX written. The
composite is the pattern (decision 0008): raster lays the work out as a plan, the CPU runs it as the oracle, and the
gpu crate runs the same plan on a device.

## Decision

- **Raster lays the feather out** (`Selection::plan_feather`), as a `Feather`: the tiles it makes again, each one's
  window (the tile grown by the reach each side), and the weights.
  - `Feather::blur(i)` makes tile `i` on the CPU, the oracle. Each sum runs over its taps in order from `−reach`,
    across and then down, rounded to the nearest word.
  - `Selection::apply_feather` puts made tiles in place. It refuses, in a sentence, work laid out from another
    selection or from this one before it changed, and tiles of the wrong count or size.
  - `Selection::feather` is now that plan, blurred over the selection's threads, then applied: the same arithmetic as
    before, and its tests pass unchanged.
- **Raster tells a device what to read**: `Feather::key(i)`, tile `i`'s place; `Feather::near()`, how many tiles a
  window reaches each way; `Feather::source(key)`, a tile's words, or its one word (`Source`); and `Feather::held(key)`,
  a promise that the tile's stored pixels stay as they are (`Held`, raster 6's, decision 0013).
  - A mask never writes stored pixels in place: every write makes new ones. So a handle held from before, equal to the
    tile's now, means the same words, and they need not be read again.
  - The handle is a weak pointer. It keeps the pixels' place from being given to other pixels, not the pixels: once
    no mask has them they are freed, and the handle says it is gone.
- **The gpu crate makes it on a device** (`FeatherPass`, shader `gpu.feather`), keeping the selection's tiles there
  between calls and gathering the windows there.
  - **What is sent.** Each tile read goes once, two words to a `u32`, into a slot of the tiles the pass keeps, found
    again by its `Held`. Feathered again, at any radius, a selection sends only the tiles written since. A tile all
    one word is that word, in a table of each made tile's neighbours, and is not sent. No window is sent.
  - **What is kept.** Up to the largest storage binding of tiles (128 MiB, 1,024 tiles of 256), fewer as
    `keep_at_most` says, the tile read longest ago giving way first. The work's buffers are kept too: 512 MiB at most
    between calls, which `forget` lets go. After a failure nothing is kept.
  - **Across.** A workgroup for each row of a made tile's window loads the row from the tiles into workgroup memory,
    gathering it there. Each column's sum then runs over its taps from that memory, in the CPU's order from `−reach`.
  - **Down.** A workgroup for each pair of a tile's columns loads both columns of the blur across into workgroup memory,
    and sums down them the same way.
  - **Rounding there.** Each sum is rounded as the CPU rounds it, `u32(clamp(v + 0.5, 0, 65535))` (a conversion that
    cuts toward zero, as Rust's `as` does), and a pair's two words go back in one `u32`, half the readback's bytes.
  - **Bounds.** Workgroup memory holds a window of 1,536 (two columns of it, and 512 taps: 14 KiB, within WebGPU's
    default 16). A group of made tiles is read back at once, held to the binding for its words and to the tiles kept
    for its reads; a batch of it is held to the binding for its blur across and to 65,535 workgroups a side. A window
    past the shader, or fewer tiles kept than one made tile reads, is refused, `too_large`, before anything is created.
  - **Timed by parts** (`run_timed`, `FeatherTimes`): on the host the gather; then the upload, the passes (with the
    device's own time between timestamps, where the adapter has them) and the readback, the device waited for
    between them (`work_done`, as the viewer waits; a wait that fails is returned as an error). In a browser the device
    cannot be waited on, so there its work and the readback are awaited, and the host's parts read 0, having no clock.
    The readback is read where it is mapped, one copy on the host, on the machine's threads.
- **Held to the CPU to the word on the software devices**, which sum as the CPU does: the gpu crate's test runs five
  radii (1 to 250 pixels) on tiles of 32 and 64. Two more hold the kept tiles to it: a selection feathered again, at
  the same radius and another, sends no tile and one written in one tile sends that tile alone; with nine tiles kept
  the feather runs in groups, letting tiles go and sending them again, still to the word.
  - **Each software device has a bound of its own, by name**, and each is 0: `LLVMPIPE_FEATHER_WORDS` natively and
    `SWIFTSHADER_FEATHER_WORDS` in the browser. The three tests run in both (decision 0018). In headless Chromium
    149, on SwiftShader, every word of every tile was the CPU's at all five radii, with the tiles kept, and in groups.
  - In a browser trial on hardware the words apart are measured and said, and fail nothing, as for other shaders.
  - **Timestamps ran in the browser**: Chromium offers `timestamp-query` on SwiftShader, so `run_timed` asked for it
    there and had the passes' own time back (1.32 s for a first call at 12 pixels). Where a device has them, a test
    holds that the time comes back, and where it has none, that it does not.
  - Every tile must be the CPU's `Feather::blur`, and the selection it makes, put in place, the CPU's feather.
  - On a hardware device a fused multiply-add may round a sum otherwise; the RTX 4070 Ti came within one word.
  - Faults planted in the WGSL were each refused. In the first version: a blur across scaled by 1.0005 (33 words
    apart), and a blur down missing its last tap (713). In this one: a window gathered a pixel off (64,111), a pair's
    two words swapped (63,614), and a rounding by +0.49 for +0.5 (1 word, which a bound of one word would have let
    through: the software device is held to none for it).

**Measured** with the gpu crate's `feather` example (`cargo run --release --offline --locked -p rocketfactory-gpu
--example feather`), on the development machine (Linux under WSL2), 2026-12-15. The device is llvmpipe (LLVM 21.1.8,
Mesa 26.0.3), eight processors given to the run. Selections are 8192 square, on 256-pixel tiles: the ellipse inscribed
in the canvas less 512 a side, and a lasso of 10,000 points. The device's time runs from laying the feather out to its
tiles being in place. "First" is the first version on this lane, which sent each tile's window and skipped windows of
one word on the host; "gathered" the pass that gathered windows on the device, each call sending its tiles; "kept" the
pass above, called first with nothing kept and again with the selection's tiles kept.

| Selection | Radius | Tiles | CPU, 1 thread | CPU, 8 threads | First | Gathered | Kept: first / again | Words apart |
|---|---|---|---|---|---|---|---|---|
| ellipse | 4 | 324 | 0.049 s | 0.023 s | 0.27 s | 0.31 s | 0.46 / 0.36 s | 0 |
| ellipse | 32 | 324 | 0.13 s | 0.029 s | 0.82 s | 0.68 s | 1.30 / 1.11 s | 0 |
| ellipse | 250 | 324 | 2.82 s | 0.45 s | 18.5 s | 7.47 s | 11.7 / 10.8 s | 0 |
| lasso | 4 | 349 | 0.049 s | 0.013 s | 0.20 s | 0.29 s | 0.33 / 0.28 s | 0 |
| lasso | 32 | 349 | 0.14 s | 0.024 s | 0.82 s | 0.71 s | 1.43 / 1.37 s | 0 |
| lasso | 250 | 349 | 3.03 s | 0.46 s | 20.0 s | 8.06 s | 12.7 / 11.1 s | 0 |

- **At 250 pixels gathering on the device is 2.5 times the first version's speed** on llvmpipe; at 4 a little slower,
  since the host no longer reads every window to skip those of one word.
- **The kept column ran on a busier machine** (a load of 17 to 19): its CPU's eight threads took 0.70 s at 250
  pixels, against 0.45. On llvmpipe the passes are 96% of a call or more (11.09 of 11.10 s at 250 pixels), so
  keeping the tiles saves only their gathering and sending, 9 to 19 ms.
- **llvmpipe is still slower than the CPU's own code.** It runs the shader on the same processor, through its own
  compiler. The device's case rests on a hardware GPU.

**The first version on the RTX 4070 Ti** (driver 610.88), 2026-12-15, the example at b5fc8da, through Vulkan and
Direct3D 12, is what this pass answers. The CPU columns are the Windows host's, on 1 thread and on its 32.

| Selection | Radius | Tiles | CPU, 1 thread | CPU, 32 threads | Vulkan | Direct3D 12 | Words apart |
|---|---|---|---|---|---|---|---|
| ellipse | 4 | 324 | 0.042 s | 0.026 s | 0.12 s | 0.10 s | 1 |
| ellipse | 32 | 324 | 0.13 s | 0.030 s | 0.19 s | 0.16 s | 1 |
| ellipse | 250 | 324 | 3.15 s | 0.27 s | 1.96 s | 1.68 s | 1 |
| lasso | 4 | 349 | 0.050 s | 0.029 s | 0.14 s | 0.12 s | 1 |
| lasso | 32 | 349 | 0.14 s | 0.036 s | 0.23 s | 0.18 s | 1 |
| lasso | 250 | 349 | 3.45 s | 0.28 s | 2.61 s | 1.57 s | 1 |

- It beat one thread and lost to all 32 at every radius.
- It was not the host's preparing: reading the 324 windows of the ellipse at 250 pixels (741 MB as floats) and making
  their bytes took 0.04 s on the development machine. Each tile's words went 8.7 times in overlapping windows, and each
  tap was a read from device memory. This pass sends each tile once and reads each tap from workgroup memory.
- Single runs; the run's own output is the source of every figure.

**The gathered pass on the RTX 4070 Ti** (driver 610.88), 2026-12-15, the example at 78ffdae, built and started as
below, through `cmd.exe /c`, beside the first version's figures above. The CPU columns are the Windows host's.

| Selection | Radius | CPU, 32 threads | First: Vulkan / D3D12 | This: Vulkan / D3D12 | Words apart |
|---|---|---|---|---|---|
| ellipse | 4 | 0.031 / 0.032 s | 0.12 / 0.10 s | 0.10 / 0.097 s | 1 |
| ellipse | 32 | 0.038 / 0.039 s | 0.19 / 0.16 s | 0.091 / 0.089 s | 1 |
| ellipse | 250 | 0.26 / 0.27 s | 1.96 / 1.68 s | 0.35 / 0.28 s | 1 |
| lasso | 4 | 0.030 / 0.034 s | 0.14 / 0.12 s | 0.11 / 0.11 s | 1 |
| lasso | 32 | 0.036 / 0.039 s | 0.23 / 0.18 s | 0.11 / 0.10 s | 1 |
| lasso | 250 | 0.30 / 0.28 s | 2.61 / 1.57 s | 0.40 / 0.35 s | 1 |

- **Five to six times the first version at 250 pixels**, and within one word of the CPU's oracle on both backends.
- **Still behind the CPU's 32 threads**: by 5 to 33% at 250 pixels (Direct3D 12 0.28 s against 0.27 on the ellipse,
  Vulkan 0.40 against 0.30 on the lasso), and 2.3 to 3.6 times at 4 and 32 pixels.
- **Little of it is the taps.** With 9 taps at 4 pixels a run takes about 0.1 s, and with 501 at 250 pixels 0.3 to 0.4
  s: a cost of about 0.1 s comes with every call whatever the radius. The kept pass splits it.
- Single runs; the runs' own output is the source of every figure.

**The kept pass on the RTX 4070 Ti** (driver 610.88), 2026-12-15, the example at 16ce60d (02e99f3 once rebased onto
decision 0015's fixes, which touch neither the feather nor how many threads it uses), built and started as below.
"First" is a call with nothing kept on the device, "again" the next, the selection's tiles kept from it.

| Selection | Radius | CPU, 32 threads: Vulkan run / D3D12 run | Vulkan: first / again | D3D12: first / again | Words apart |
|---|---|---|---|---|---|
| ellipse | 4 | 0.027 / 0.021 s | 0.061 / 0.034 s | 0.064 / 0.035 s | 1 |
| ellipse | 32 | 0.035 / 0.030 s | 0.052 / 0.035 s | 0.063 / 0.034 s | 1 |
| ellipse | 250 | 0.26 / 0.25 s | 0.25 / 0.067 s | 0.30 / 0.081 s | 1 |
| lasso | 4 | 0.023 / 0.020 s | 0.083 / 0.034 s | 0.060 / 0.034 s | 1 |
| lasso | 32 | 0.022 / 0.017 s | 0.051 / 0.031 s | 0.053 / 0.034 s | 1 |
| lasso | 250 | 0.27 / 0.28 s | 0.26 / 0.074 s | 0.34 / 0.076 s | 1 |

Each part of a call "again", in milliseconds, through Vulkan (Direct3D 12 in brackets where it differs by more than
5 ms). The plan, the gather and the apply are the host's; "on the device" is between the passes' timestamps.

| Selection | Radius | Plan | Gather | Upload | Passes | On the device | Readback | Apply |
|---|---|---|---|---|---|---|---|---|
| ellipse | 4 | 0.3 | 0.2 | 0.1 | 1.8 | 1.3 | 22.4 | 8.0 (14.0) |
| ellipse | 32 | 0.3 | 0.3 | 0.1 | 4.1 | 3.5 | 19.7 | 9.4 |
| ellipse | 250 | 0.3 | 0.3 | 0.2 | 42.0 (48.2) | 39.1 (46.5) | 22.0 | 8.3 (13.5) |
| lasso | 4 | 0.3 | 0.4 | 0.1 | 2.1 | 1.4 | 19.9 | 7.6 |
| lasso | 32 | 0.2 | 0.3 | 0.1 | 5.0 (11.9) | 4.5 (11.1) | 20.1 | 6.4 |
| lasso | 250 | 0.3 | 0.4 | 0.1 | 42.8 (52.3) | 41.7 (50.5) | 21.5 | 3.8 |

- **The cost of every call was the sending and the readback.** A first call sends 108 to 131 tiles (12 to 25 ms of
  upload, 1.5 to 11 ms of gather), and its buffers are made. Kept, both are under a millisecond.
- **The readback was 35 to 49 ms** at 0d04022 (6960ee3 rebased), which copied the words three times on the host.
  Read where they are mapped, once, on the host's threads, it is 19 to 24 ms. A probe on the same commit with three
  more clock readings (not kept) split it: 13 ms for the device to copy 42 MB to where the host maps it, and 6 to 7 ms
  to make the words.
- **Kept, the device is 3.0 to 3.9 times the CPU's 32 threads at 250 pixels** (0.067 against 0.26 s on Vulkan). At
  32 and below it ties or loses by up to 2 times (0.034 against 0.017 s, the lasso at 32 on Direct3D 12): the
  readback and the apply, about 30 ms together, are more than the CPU's whole feather.
- **Runs vary on that desktop**: the passes at 250 pixels took 39 ms in one Vulkan run and 76 ms in another.
  Single runs; the runs' own output is the source of every figure.

**The RTX command for this pass.** In WSL, from the repository, cross-built for Windows as the earlier RTX runs were
(`docs/trials-results.md`), with cargo-zigbuild from `RF_ZIGBUILD`:

```sh
"$RF_CAPPED" env PATH="$RF_ZIGBUILD:$PATH" CARGO_BUILD_JOBS=8 cargo zigbuild --release --offline --locked \
  --target x86_64-pc-windows-gnu -p rocketfactory-gpu --example feather
mkdir -p "$RF_WINDOWS_SCRATCH/feather"
cp target/x86_64-pc-windows-gnu/release/examples/feather.exe "$RF_WINDOWS_SCRATCH/feather/"
cd "$RF_WINDOWS_SCRATCH/feather"
WSLENV=WGPU_BACKEND WGPU_BACKEND=vulkan cmd.exe /c "feather.exe --adapter fastest > vulkan.md 2>&1"
WSLENV=WGPU_BACKEND WGPU_BACKEND=dx12 cmd.exe /c "feather.exe --adapter fastest > dx12.md 2>&1"
```

- Where cargo-zigbuild is not on `PATH`, zig links it alone, as the first run was built: `cc` and the linker a wrapper
  running `zig cc -target x86_64-windows-gnu` (the GNU runtime's own libraries left to zig, its `-lunwind` added), and
  `-Cdlltool` zig's `dlltool`, through `cargo build` with the target's linker, `CC` and rustflags set to them.
- It starts through `cmd.exe /c` because, started directly from WSL, the first version failed twice before it ran, in
  WSL's own interop (`UtilAcceptVsock: accept4 failed 110`), while `cmd.exe` and the paint example started there.
- Each run's first line names the device and its backend; each prints the two tables above, every tile checked on the
  host against the CPU's oracle. Afterwards `rm -r "$RF_WINDOWS_SCRATCH/feather"` takes the folder away.

The lane is one commit on main at 1558725 (decisions 0017 to 0019), and was on 27d8e61 (rasters 6 and 7) before that.
The commits named above are its own from before either, and the figures are theirs: none was taken again.

## Alternatives that lost

- **The tiles sent with every call**, the gathered pass. On the RTX it cost 12 to 25 ms a call, and made its buffers
  each time; the kept pass sends only what changed and keeps the buffers.
- **A tile found again by its place and a count of the selection's changes.** The count would say when a tile might
  have changed, not which: every tile would go again after any change. The stored pixels' own handle says which.
- **Each tile's window sent**, the first version on this lane. At 250 pixels its windows were 741 MB for 324 tiles,
  each tile's words sent 8.7 times, and on the RTX it lost to the CPU's threads at every radius.
- **A whole region on the device at once**, the selection's bounds grown by the reach. It needs no tiles, but an 8k
  region is 256 MiB a buffer in floats, past WebGPU's 128 MiB binding, so it would be cut into pieces anyway. The
  selection's own tiles are the pieces, and the CPU's oracle is already per tile.
- **A sliding sum on the device**: each sum made from the one before by a tap in and a tap out. That holds only for
  equal weights, a box. A Gaussian would become several box passes or a recursive filter, a few operations a pixel
  whatever the radius, but neither is the oracle's Gaussian, so it would be held within a tolerance, not to the word.
  Workgroup memory in the CPU's order keeps the software device exact.
- **Rounding on the host**, the first version's. It is the CPU's own line of code, but the same expression on the
  device halves the readback, and the software device holds it to the word.
- **Skipping windows of one word on the host**, the first version's. It needs every window read on the host, the
  very cost this pass moves to the device, where a window of one word blurs to that word.

## Consequences

- Feather has three ways that give the same words: the CPU on one thread, on many (decision 0015), and the device
  (to the word on the software device, within one on the RTX). The editor picks by measure: on the RTX, with the
  selection's tiles kept, the device wins by three times and more at 250 pixels, and the CPU's threads at 32 and below.
- **Keeping the tiles helps where the same selection is feathered again**: its radius dragged, or a part of it changed
  and the whole feathered anew. It does not help the first feather of a selection. Nor does it help the next feather of
  a selection already feathered: putting one in place makes its tiles new pixels, which must be sent.
  - A first call at 250 pixels on the RTX, sending every tile, only ties with the CPU's 32 threads through Vulkan
    (0.25 and 0.26 s against 0.26 and 0.27) and loses through Direct3D 12 (0.30 and 0.34 s against 0.25 and 0.28).
- A pass keeps up to 512 MiB on the device between calls. An editor that feathers rarely calls `forget` after, or
  bounds the tiles with `keep_at_most`.
- Grow and shrink are laid out the same way when they need a device: the visiting of tiles is already shared
  (`reach.rs`).
- What is left of every call is bringing the made tiles back: the device's copy (13 ms for 42 MB), making the words (6
  to 7 ms) and putting them in place (4 to 14 ms). Leaving the made tiles on the device, for the viewer and the next
  change to read there, takes all three away; it waits on a selection kept on the device, not only its tiles. A
  Gaussian by box passes would change the arithmetic for what is not, by these figures, most of the time.
