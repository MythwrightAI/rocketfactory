# 0023: What the history's steps hold is kept count of as steps come and go, by the maps of tiles each state holds

## Status

proposed

## Date

2026-12-15

## Context

Decision 0019 holds undo to bytes as well as steps: the oldest step goes while the steps hold more than a limit beside
the document as it stands. It counted that by walking every map of tiles of every step, on every change and again for
each step let go. With 20 layers of 1,024 tiles and 100 steps, its council measured 4 to 5 ms more for a small edit,
and 87 to 146 ms to let 49 steps go at once. Card rocketfactory-52 asks for a count that does not.

A step keeps the whole stack and selection as they were, and shares nearly all of it. So what one step holds is no
figure of its own: it depends on what the steps beside it and the document hold. A tile a step let go may also come
back, where an older stack is put back.

## Decision

- **A ledger counts how many states hold each map of tiles** (`history/ledger.rs`): the document as it stands, and its
  steps. Under that it counts how many of those maps hold each tile. What the steps hold alone is kept as a sum, and
  is what `Document::history_bytes` gives.
- **A map's tiles are walked only as the map comes into the document, leaves it, or is let go by the last step that
  held it.** So a change walks the maps it changed, and letting a step go walks those nothing else holds, however
  long the history is. What enters is counted before what leaves, so a map in both is never walked.
- **Undo and redo keep the count too**, since each moves a state between the document and its steps.
- **The count begins at the first change**, by one walk of the document. It is set aside while a change is made. A
  change refused puts it back with the stack. One that panics part way (a spilled tile its disk lost, decision 0019)
  leaves it gone, and the next change counts again from nothing.
- **What the limit means has not changed**: the same steps are let go at the same change.

**Tested** against a count of every state from nothing. 800 changes of every kind at random, under five pairs of limits,
give the same bytes after each. Wherever a step was let go, keeping one more is shown to pass the limit. Natively and
in WebAssembly.

**Measured** (`cargo run --release --offline --locked -p rocketfactory-raster --example history`) on the development
machine, the example the same and the history's file alone before and after. 20 layers of 1,024 tiles of 32 pixels, 100
steps kept. Three rounds of each in turn, with other work on the machine at a load of 12 to 13. Each figure is the least
and the most of the three rounds' middles, over 400 changes, 100 steps and 20 cuts a round:

| A change, ms | Before | After |
|---|---|---|
| one tile painted | 5.7 to 7.1 | 0.08 to 0.17 |
| a layer's opacity alone | 1.4 to 3.0 | 0.02 |
| 49 steps let go at once | 223 to 323 | 0.5 to 0.7 |
| a step undone | under 0.001 | 0.03 to 0.05 |
| a step made again | under 0.001 | 0.02 to 0.03 |

- **Undo and redo cost a little where they cost nothing**: they walk the maps the step changed.
- **What remains of a painted tile's cost** is the copy of the layer's map and its walk, 1,024 entries each way. It
  grows with the layer painted, not with the layers or the steps.

## Alternatives that lost

- **Each step's own bytes, noted as it is made**, as the card first put it. It is simpler, and wrong where a tile let go
  comes back: put an older stack back, and its tiles would count for a step while the document holds them.
- **A recount only now and then**, or of the oldest steps alone. The limit would be passed between counts, by a step
  that may hold half a gibibyte.
- **The count of each tile's own pointers** (`Arc::strong_count`). It counts a clone anywhere, a composite's or a
  device's, as if a step held it.

## Consequences

- The ledger holds an entry a tile of the document and its steps, 16 bytes and the table's room, beside tiles of 8 KiB
  to 512 KiB each.
- Every way a step or the document's state changes must tell the ledger. They are four, all in `history.rs`, and the
  random test covers each.
