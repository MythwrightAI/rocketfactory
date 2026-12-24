# Decisions

Each architectural decision, with its reasons, the alternatives that lost and the owner's word. A decision that no
longer holds is superseded by a later entry, never rewritten or deleted.

A lane's new entry is a draft, `next-<words>.md`, listed after the numbered ones as `[next]`; `tools/number-decisions`
gives it the next free number as the lane lands (decision 0016).

| Entry | Decision | Status | Date |
|---|---|---|---|
| [0001](0001-a-compute-layer-of-its-own.md) | The compute layer is a repository of its own, beside moonglass and Mythwright | accepted | 2026-12-13 |
| [0002](0002-the-language-is-chosen-by-trials.md) | The language is chosen by measured trials of Rust, Mojo and C++ | superseded by [0003](0003-rust-with-explicit-vectors.md) | 2026-12-13 |
| [0003](0003-rust-with-explicit-vectors.md) | rocketfactory is written in Rust, with explicit vectors for its hot loops (supersedes 0002) | accepted | 2026-12-13 |
| [0004](0004-outside-crates-by-the-owners-word.md) | An outside crate comes in only by the owner's word, dev-only and build-time included | accepted | 2026-12-14 |
| [0005](0005-a-links-key-that-links-nothing.md) | A `links` key whose build script links nothing may come in by the owner's word | accepted | 2026-12-14 |
| [0006](0006-tiles-of-16-bit-words-and-undo-by-shared-snapshots.md) | Raster tiles are 256-pixel squares of 16-bit words, and undo keeps the stack before each step, sharing what it did not change | proposed | 2026-12-15 |
| [0007](0007-blend-modes-are-w3cs-formulas-in-linear-light.md) | The blend modes are W3C's formulas, applied in the linear working space on premultiplied values, with three guards beyond 0 to 1 | proposed | 2026-12-15 |
| [0008](0008-groups-masks-and-clipping-as-one-plan.md) | Groups, masks and clipping composite as one plan of six operations, run alike on the CPU and the GPU | proposed | 2026-12-15 |
| [0009](0009-adjustment-layers-adjust-what-is-below-atop-it.md) | Adjustment layers map the colour below them and blend it back atop it, in the working space, held to 0 to 1 | proposed | 2026-12-15 |
| [0010](0010-a-cache-of-composited-tiles-at-mip-levels-drawn-by-lookup.md) | A view is drawn from a cache of composited tiles at mip levels, invalidated by what changed, each pixel looked up nearest | proposed | 2026-12-15 |
| [0011](0011-a-stroke-builds-coverage-toward-each-dabs-opacity-and-its-dabs-are-binned-into-one-dispatch.md) | A stroke builds coverage toward each dab's opacity over the layer as it was, a smudge drags the layer as it is, and a frame's dabs are binned into one dispatch | proposed | 2026-12-15 |
| [0012](0012-a-selection-is-a-mask-beside-the-stack-its-background-none-or-all.md) | A selection is a mask channel kept beside the stack in raster, its background selecting nothing or everything, changed by exact operations on its words | proposed | 2026-12-15 |
| [0013](0013-tiles-made-off-the-frame-within-a-budget-from-tiles-kept-on-the-device.md) | Tiles are made off the frame within a budget, coarser tiles standing in, from layers' tiles kept on the device | proposed | 2026-12-15 |
| [0014](0014-children-made-into-their-parent-are-let-go-first.md) | Children made into their parent are let go first | proposed | 2026-12-15 |
| [0015](0015-threads-through-cores-executor-on-scoped-threads.md) | Threads go through core's one executor, on the standard library's scoped threads until rayon is admitted, and the same work gives the same answer on any number of them | proposed | 2026-12-15 |
| [0016](0016-a-lanes-decision-is-a-draft-numbered-as-it-lands.md) | A lane's new decision is a draft with no number, checked whole by the ledger, and numbered as it lands | proposed | 2026-12-15 |
| [0017](0017-a-sandboxed-codec-helper-on-linux-one-crate-allowed-unsafe.md) | The system's codecs run in a sandboxed helper process on Linux, its own crate allowed `unsafe`, with the dependency ask narrowed to the admitted `libc` | proposed | 2026-12-15 |
| [0018](0018-the-gpu-tests-run-in-a-browser.md) | The GPU tests run in a browser, with wasm-bindgen's command line as a tool the gate uses | proposed | 2026-12-14 |
| [0019](0019-tiles-spill-to-a-disk-past-a-budget-and-undo-is-held-to-bytes.md) | A stack's pixel tiles spill to a disk past a budget and are read back when read, and undo is held to bytes as well as steps | proposed | 2026-12-15 |
| [0020](0020-the-writers-come-first-streaming-with-a-deflate-of-their-own.md) | The format writers come before the readers, in a formats crate that reads nothing, streaming to their destination with a deflate of their own | proposed | 2026-12-15 |
| [0021](0021-a-feather-on-the-device-from-the-laid-out-tiles.md) | A selection's feather is laid out as tiles and windows, which the CPU or a device makes, the device held to the CPU within a word | proposed | 2026-12-15 |
| [0022](0022-the-gates-own-fuzzer-lets-the-readers-in.md) | The gate's own fuzzer lets a parser in, and the readers of PNG, 16-bit TIFF and the layered format are the first | proposed | 2026-12-15 |
| [0023](0023-what-the-steps-hold-is-kept-count-of.md) | What the history's steps hold is kept count of as steps come and go, by the maps of tiles each state holds | proposed | 2026-12-15 |
| [0024](0024-a-session-served-by-a-worker-and-a-native-host.md) | A document's session answers commands as data and draws frames, behind a worker, moon glass's surface and a native host | proposed | 2026-12-15 |
| [0025](0025-what-a-strip-costs-is-told-apart.md) | What a strip costs is told apart into what every strip pays, what beginning a tile adds and what each row takes | proposed | 2026-12-15 |
| [0026](0026-an-edit-list-of-lengths-on-one-whole-clock.md) | A timeline is an edit list of lengths on one whole clock, changed by edits that are values and undone by shared snapshots | proposed | 2026-12-15 |
| [0027](0027-vector-paths-in-f64-and-booleans-by-snap-rounding.md) | Vector's paths are checked f64 curves of our own, its booleans are solved on an integer grid by snap rounding and put back on the curves, and it stands above raster | proposed | 2026-12-15 |
| [0028](0028-a-stroke-is-its-pointer-samples-and-the-tools-are-session-handles.md) | Paint's brushes and selection's tools are handles of the session, a stroke sent as its pointer samples | proposed | 2026-12-15 |
| [0029](0029-the-selection-is-drawn-from-a-picture-found-as-it-changes.md) | The selection is drawn from a picture found as it changes: marching ants, or a tint, and a transform set by its box | proposed | 2026-12-15 |
| [0030](0030-fonts-are-read-and-shaped-by-our-own-code.md) | Fonts are read by a parser of our own, whole before any query, and text is shaped by code of our own, in three crates with text under vector | proposed | 2026-12-16 |
| [0031](0031-audio-mixed-flat-from-a-stateless-mixer-measured-in-bins.md) | Audio is two crates, a mixer that keeps no state between calls and mixes nested sequences flat under a budget, and loudness counted in bins | proposed | 2026-12-16 |
| [0032](0032-layers-masks-and-adjustment-layers-are-session-handles.md) | Layers, masks and adjustment layers are session handles, each a step, the chosen layer their default | proposed | 2026-12-16 |
| [0033](0033-levels-at-gamma-one-and-the-identity-curve-are-not-evaluated.md) | Levels at a gamma of 1 and the identity curve are not evaluated, so an identity channel gives its input back to the bit | proposed | 2026-12-16 |
| [0034](0034-svg-read-by-an-allowlist.md) | SVG is read by an allowlist into shapes and groups, and joins the formats told by their first bytes | proposed | 2026-12-16 |
| [0035](0035-the-mp4-container-read-by-its-tables.md) | An MP4 is read as its container only, by its tables, through a source of bytes, known by a signature with bytes that may be any | proposed | 2026-12-16 |
| [0036](0036-export-muxes-what-the-reader-reads.md) | Export muxes what the reader reads: one table of boxes in a media crate, one decode-time rule, and a join that never encodes again | proposed | 2026-12-16 |
| [0037](0037-reader-bands.md) | Read raster samples in bands and refuse a failed reservation | proposed | 2026-12-21 |
