# next: Layers, masks and adjustment layers are session handles, each a step, the chosen layer their default

## Status

proposed

## Date

2026-12-16

## Context

The first demo (docs/spec.md, *Pieces and sizes*; card rocketfactory-91) needs layers with blend modes and masks, and
levels, curves and hue and saturation as adjustment layers, all undoable. The raster engine has them all
(`Stack::set_blend`, `add_mask`, `insert_adjustment`, decisions 0007 to 0009), and `Document::change` makes any change
one undo step. The session offered none of them: a host could add a layer and choose one, nothing more.

## Decision

- **Ten handles**, each one undo step through `Document::change`:
  - `raster.layer.blend`, `opacity`, `visible`, `remove` and `move` (up, down, to the top or the bottom);
  - `raster.layer.mask` (showing all, hiding all, or from the selection) and `raster.layer.mask-remove`;
  - `raster.adjust.levels`, `curves` and `hue-saturation`.
- **`layer=0`, the default, is the chosen layer.** A palette that runs a handle with its defaults then changes what is
  chosen. `raster.layer.choose` now chooses any entry, an adjustment layer too. A stroke on an entry with no pixels is
  refused in a sentence, rather than painting another layer unasked.
- **An adjustment's `layer=0` adds a new adjustment layer** above the chosen one, and chooses it. Where a selection stands,
  the new layer is masked by it, as image editors do. Any other id changes that adjustment layer: the one channel
  `channel` names for levels and curves, the whole for hue and saturation. A layer of another kind is refused, not changed.
- **A mask from the selection is the selection word for word.** It is made at the selection's depth, its background
  the selection's, and its stored tiles copied one at a time. So no copy is larger than a tile.
- **A curve is written `x,y;x,y;…`**, as the lasso's points are. The session reads it only up to 16 points, counted
  before any is read. Each coordinate is held finite and within 0 to 1 as given, in `f64`, before it is narrowed to
  raster's `f32`, which would round `1.00000001` or `-1e-50` into range. Core's `Curve` holds it ascending, and
  raster's own check holds the points far enough apart.
- **A change to what is already so is said and is no step:** the blend mode a layer has, a layer already on top, the same
  levels, a mask the layer has already, a mask removed where there is none. The history holds only what changed, and
  what could be redone is kept. A mask is made first on a copy of the stack and held to the layer's by the mask's own
  equality, not tile by tile: writing a mask drops a tile that holds only its background.
- **The state says each entry whole:** its kind, blend mode, opacity, whether it shows and has a mask, and an adjustment
  layer's parameters by channel, so a host's panels draw from it with nothing else to ask.

## Alternatives that lost

- **An adjustment layer always added at the top.** That is simpler, but the chosen layer is where a person is working,
  and an adjustment between layers is the usual case.
- **A handle for each channel of levels and curves.** That would be twelve handles for one idea; a `channel` choice
  matches the spec's own example handle (`raster.adjust.curves`, docs/spec.md).
- **Choosing only pixel layers**, as before. Then a host could change an adjustment layer's blend or opacity only by its
  id, and a palette could never reach it.
- **The selection's mask handed whole to the layer** (sharing its tiles). That is cheaper, but it needs a new raster call
  that sets a mask of another size of tile. Copying a tile at a time uses only what raster already offers.

## Consequences

- The manifest grows from 18 handles to 28. Each is in the palette and the `?` sheet once the page lists it; the page's
  side is the next commit of the card.
- `raster.layer.choose`'s summary and its sentence change for an entry that is not a pixel layer ("Chose Levels.").
- The adjustments are composited on the processor, one thread in the worker. On an 8k picture, an adjustment's change
  takes about 15 s to make sharp at Fit, old tiles standing in. That is measured on the card, and its design is on its own.
