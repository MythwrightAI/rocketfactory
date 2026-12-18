# Horizontal shaping fixtures

Six unchanged Argo shaping outputs, approved by the owner on 2026-12-16. The font files, licences and provenance
are in `crates/font/tests/fonts`. Each case identifies its fonts by SHA-256. Keep the JSON frozen. A change to
an expected value needs a named migration and reviewer.

`shape.rs` checks the glyph stream in font units before line layout. Legacy V1 stores unkerned scalar advances
and no glyph IDs. V2 includes pair positioning. The cluster fallback case also checks the three byte spans
and reserves Indic substitutions for commit 9. The mixed-bidi case checks the visual order and all
three fallback spans across runs. `japanese-vertical` belongs to commit 8 and `indic-deva` to commit 9.
`path-bidi` awaits text on a path.
