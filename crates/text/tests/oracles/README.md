# Shaping fixtures

Eight unchanged Argo shaping outputs. The font files, licences and provenance
are in `crates/font/tests/fonts`. Each case identifies its fonts by SHA-256. Keep the JSON frozen. A change to
an expected value needs a named migration and reviewer.

`shape.rs` checks the glyph stream in font units before line layout. Legacy V1 stores unkerned scalar advances
and no glyph IDs. V2 includes pair positioning. The cluster fallback case also checks the three byte spans
and the Devanagari glyphs, offsets and advances. The mixed-bidi case checks the visual order and all
three fallback spans across runs. The vertical tests check Argo’s unchanged `japanese-vertical` IDs, ranges, steps and positions.
The unchanged `indic-deva` file comes from Argo’s argo-text/tests/fixtures/shaping directory.
`path-bidi` awaits text on a path.
