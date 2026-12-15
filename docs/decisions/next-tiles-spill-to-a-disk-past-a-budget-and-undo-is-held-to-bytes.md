# next: A stack's pixel tiles spill to a disk past a budget and are read back when read, and undo is held to bytes as well as steps

## Status

proposed

## Date

2026-12-15

## Context

Decision 0006 left two things for later. An 8k × 8k document of 20 layers whose every tile holds its own pixels is
10 GiB, past the 4 GiB a wasm32 module can address. And the history is bounded by steps, not by bytes: 100 whole-layer
changes on an 8k layer hold about 50 GiB. Card rocketfactory-39 asks for both. Tiles not in view spill to disk, the
origin's private file system (OPFS) in a browser and a file natively, and are read back on demand. Undo is held to a
byte limit as well as its steps, the oldest dropped first. It asks for an 8k document of 20 full layers to be
measured opened, panned and undone, within the browser's memory and natively.

Two facts of 0006 shape the answer. A tile's words never change once a tile holds them: a write makes a new tile,
copying the old words where another holds them. And every stack and undo step shares the tiles it did not change.

## Decision

- **A stack may be given a spill** (`Stack::with_spill`): a `Disk` and a budget of bytes (`Spill::new`). Every pixel
  tile its layers write from then on counts against the budget, whichever stack or step holds it.
  - Past the budget, the tile read longest ago goes to the disk and its words are let go. Reading it again reads it
    back, and the next tile read longest ago may go instead.
  - A tile written to the disk keeps its place there. Its words cannot change, so a tile read back and let go again
    costs no write. The place is given back when no stack and no step holds the tile, and the next tile of that size
    takes it.
  - "Read longest ago" is kept roughly. A tile read again within 64 reads of others is not moved, so a run of reads of
    one tile costs one lock, not one for each pixel.
  - A tile written whole is not read first, so a spilled tile is not read back only to be overwritten.
  - Where a tile is kept is not part of what a stack is: a spilled stack equals one kept in memory with the same
    pixels. Tiles written before the spill was given stay in memory. Masks, a selection's among them, are not spilled.
  - **A tile is known by its cell** (raster 6, decision 0013). A device that keeps a copy of a tile knows it by its
    place, which is the cell's, whether its words are in memory or on the disk, and holds it by a weak pointer to the
    cell, so the place is given to no other tile. `Shared::values` reads the words, from the disk where they are there,
    and the GPU composite asks for them only for the chunks it sends. So a tile spilled and read back is not sent again,
    and finding a tile kept on the device reads nothing from the disk: a test holds both on the GPU.
- **A disk is the host's**, behind a two-call trait (`Disk`): write bytes at an offset, read them back.
  - `FileDisk`, natively: a new file in a folder the host names, readable and writable by its owner alone (mode
    0600 on Unix), since it holds the person's picture. On Unix it is unlinked as soon as it is open, and on Windows it
    is opened to be deleted when closed, so the system frees it however the process ends, killed included; nothing
    is left to clean up. It is not built for WebAssembly, which has no files of its own.
  - `MemoryDisk`, for tests and wherever there is no disk; it saves no memory.
  - In a browser, OPFS through a binding the host gives (see Consequences: not yet built).
- **Failures.**
  - A write the disk refuses keeps the tile in memory, past the budget. It is counted, and nothing is lost.
  - A read that fails stops the program in a sentence. A spilled tile is the only copy of its words, as memory
    swapped out is, so there is nothing to go on with. Reads stay infallible, so no read of the stack changes shape.
- **What a spill holds is counted** (`SpillCounts`): bytes and tiles in memory, bytes on the disk, tiles let go,
  written and read back, and writes refused. `Memory` counts the spilled tiles beside the rest (`spilled_tiles`,
  `spilled_bytes`, `in_memory`).
- **Undo is held to bytes as well as steps** (`Document::with_history_bytes`, 4 GiB unless the document is told
  another number).
  - What counts is what the steps hold beside the document as it stands (`Document::history_bytes`). That is the
    tiles, masks and maps only they keep, each shared thing counted once, in memory or spilled. A disk is bounded too.
  - Past it, the oldest step goes first, as past the count of steps. A change whose step alone holds more cannot be
    undone, and 0 keeps no step that holds anything.
  - **The limit is applied when a change is made**, as the count of steps is. An undo keeps what it undid, to be
    redone, and does not trim, so after an undo the steps may hold more than the limit until the next change.
  - **A browser host sets its own limit.** The default, 4 GiB, is all the memory a wasm32 module can address, so in a
    browser a document is to be given one well below it, as its spill's budget is.
  - Counting the history recounts every step on each change: with 20 layers of 1,024 tiles and 100 steps, a small
    change costs 4 to 5 ms more. Card rocketfactory-52 counts each step's own bytes instead.
- **Tested** against a stack kept in memory, natively and in WebAssembly. A spilled stack reads, composites and
  compares the same, within its budget, and so do eight threads reading at once. A tile read back and let go again is
  not written again. Undo and redo give back what was spilled. Places are given back when nothing holds their tiles,
  and taken again. A disk that refuses every write keeps the tiles in memory. A `FileDisk` holds the tiles for its
  owner alone and leaves no file behind. The history keeps the five newest steps that fit its bytes.

**Measured natively** with the crate's `spill` example (`cargo run --release --offline --locked -p rocketfactory-raster
--example spill -- --folder target/spill`), on the development machine (Linux under WSL2), 2026-12-15. The machine
was loaded, at 25 to 29 over one minute. The document is 20 layers of 8192 square in half floats, 10,240 MiB of
tiles. The budget is 1,024 MiB of tiles in memory, and the history 1,024 MiB.

| Part | What was done | Time | Disk | Resident set |
|---|---|---|---|---|
| Opened | every layer written whole with noise, a band of 256 rows at a time | 64.8 s | 18,432 tiles written, 9,216 MiB | 1,031 MiB |
| Panned | a 1920 × 1080 view composited at 32 places 256 px apart, across the canvas and back | 472 ms a place (median), 2,993 the first | 190 MiB read back a place (median), 380 most | 1,062 MiB |
| Panned, still | the same view composited again where it stood, its tiles in memory | 368 ms (median), 475 worst | none | |
| Undone | 48 steps of 2048 square made in 7.1 s, 25 kept within the history's 1,024 MiB, each undone | under 0.01 ms an undo | | 1,062 MiB |
| Undone, drawn | the view's part of the 8 steps that changed it composited | 231 ms (median), 1,051 worst | 12 MiB read back (median), 314 most | |

- **The process held 1,126 MiB at its peak** for a 10,240 MiB document: the budget, and the composite's buffers.
- **Reading back costs about a quarter of a panned frame.** A place took 472 ms against 368 ms composited where it
  stood. The CPU oracle composites 20 layers either way; the GPU viewer (decision 0010) would draw it in a fraction.
- **Undo itself costs nothing** whatever is spilled: a step is a stack swapped in. Only drawing what it changed reads
  tiles back.
- Single runs; the run's own output is the source of every figure.

**Not measured: the browser.** The engine runs in WebAssembly, and its tests pass there with a `MemoryDisk`. But OPFS
can only be reached from wasm32-unknown-unknown through JavaScript. Within today's rules nothing in the repository can
make that call:
- the workspace forbids `unsafe`, and an import is an `unsafe extern` block;
- an export needs `#[unsafe(no_mangle)]`;
- `web-sys` comes in only through wgpu, without the features for a file system (decision 0004);
- no other WebAssembly target is installed.

## Alternatives that lost

- **Removing the file when its last stack goes**, the first version. A process killed first left its file behind, 9 GiB
  in the measured case, and the file was readable by other users (mode 0644).
- **A tile known by the address of its words**, as raster 6 knew it. A tile read back has new words, so a device would
  be sent it again, and looking it up would read the disk for one the device already holds.
- **Spilling whole layers.** It is simpler, but a view needs every layer's tiles where it stands, and a layer is
  512 MiB: two in memory would be the budget.
- **Memory-mapping the file natively.** The operating system would page tiles in and out, but a browser has no such
  thing, and the two would spill by different rules.
- **Exact least-recently-used order.** It needs a lock for every pixel read through `Pixels::get`, as a brush reads.
  Within 64 reads is as good for a view, which reads tiles a few hundred at a time.
- **Reads that can fail.** Every read of a stack (composite, read, get) would change its shape for a failure that
  leaves nothing to go on with.
- **Undo counted in memory only.** Steps whose tiles were spilled would then hold the disk without bound.
- **Keeping undo to steps and lowering the count.** One step can hold 512 MiB and another a few bytes, so no count
  bounds what a history holds.

## Consequences

- An 8k document of 20 full layers runs natively in about 1.1 GiB, whatever the history, as the budget says.
- **The browser half waits for card 44's `crates/wasm`**, through which the owner has approved `wasm-bindgen`
  directly; `web-sys`'s file system features are to be put to the owner then. The three ways that were open:
  - `web-sys`'s file system features (`FileSystemSyncAccessHandle` and what it needs) and `wasm-bindgen` used
    directly, in a wasm-role crate that binds a `Disk`, under decision 0004. Card 44's lane asks the owner for
    `wasm-bindgen` directly for its own reasons.
  - Two imported functions, a write and a read, in one crate admitted to hold that much `unsafe` by a decision of its
    own.
  - Or the binding of card 44's `crates/wasm`, once it lands.

  Each then runs this measurement in headless Chromium, in a worker holding a sync access handle, as the trials'
  browser check does.
- Masks are not spilled; a document whose masks pass the budget needs them spilled the same way.
- The composite below the active layer, cached (docs/spec.md), is the next saving for a view.
