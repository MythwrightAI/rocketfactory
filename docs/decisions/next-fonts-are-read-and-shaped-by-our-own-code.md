# next: Fonts are read by a parser of our own, whole before any query, and text is shaped by code of our own, in three crates with text under vector

## Status

proposed

## Date

2026-12-16

## Context

Card rocketfactory-92 is text M1 (docs/spec.md, Pieces and sizes): shaping, fallback, bidi, vertical, point and area
text, features and variable axes, and outlines to vector. A font file is hostile input, so the design went to the
council before any code. The council turned its first version down (0 of 3) and kept its shape. It approved the second
(3 of 3) on conditions, which are written below and each shown by a test in the ballot of the commit named beside it.

Argo's text crate, which the spec counted on for about 6,000 lines, is mostly glue to three outside crates: ttf-parser
reads its fonts, cosmic-text drives harfrust for shaping, bidi and line breaks, and unicode-segmentation gives
clusters. What ports from it is its contracts: clusters as byte ranges of the unchanged source, cluster-atomic
fallback, alignment that never reshapes, the vertical column's geometry and kinsoku, and nine frozen shaping outputs.
About 1,500 lines of code and as many of tests port; the rest is new.

**The owner's word, 2026-12-16**, on the card ("approve recommendations"):

- The Unicode Character Database 17.0 may be downloaded, under the Unicode License v3.
- Argo's five test fonts and its nine frozen shaping outputs may be copied as test data, never changed where they are.
- No outside font or Unicode crate comes in.
- Later the same day: an Ubuntu variable font from this machine, under the Ubuntu Font Licence, may be used as test data
  for variations, its licence beside it.

## Decision

**Three crates, text under vector.**

| Crate | Role | Layer | Depends on |
|---|---|---|---|
| `rocketfactory-unicode` | engine | 1, beside core | nothing |
| `rocketfactory-font` | parser | 2, beside colour | core |
| `rocketfactory-text` | engine | 3, as the spec has it | core, unicode, font |

- Together they come to about 31,000 lines with their tests, past the 25,000 of one crate. The font reader is a parser
  and the gate holds it as one.
- Vector, at 4, takes text's placed outlines and makes them paths. Decision 0027 expected text above vector. It stays
  under: shaping and layout need nothing of vector, captions in timeline (4) need text below them, and putting text
  above 4 would move eight crates up a layer.

**The allowlist.** `Format::Font` has three signatures: `\0\x01\0\0` (TrueType outlines), `OTTO` (CFF outlines) and
`ttcf` (a collection). Each differs from every other row at its first or second byte. WOFF, WOFF2 and Apple's `true`
are not on the list in M1; WOFF and WOFF2 come on a card of their own.

**`BLOCK` is core's.** What the allocator may round a block up to moves from the timeline crate into core, and the
timeline crate offers core's. The readers, the timeline and the font charge alike.

**A font is read whole, once, before any query.** `Source::new` checks every face's directory lies in the file and
hashes the bytes once. `Font::read` reads a face and checks everything a query can reach. So a query of a read font
meets nothing unchecked, and every prefix of a file is refused or read the same as the whole. The order of the read is
fixed, each table read once what it references is checked: the directory and `head`; `maxp`; the metrics, `OS/2`,
`post`, `name` and `cmap`; `fvar` and `avar`; the outlines with `gvar`; `HVAR`, `VVAR` and `MVAR`; GDEF; GSUB and GPOS.

**Shaping, bidi, line breaks and graphemes are written here.** The properties come from tables generated from the
Unicode Character Database by a tool of ours. The shaper is written from the OpenType specification, HarfBuzz's
behaviour as ideas. Scripts with shapers of their own in M1 are Arabic, Syriac and Mongolian joining, Hebrew, Hangul,
Thai and Lao, and the Indic scripts; Khmer, Myanmar and the Universal Shaping Engine's scripts are shaped by the
generic plan, with a note saying so, until a card of their own.

**The Unicode files are fetched once, kept outside the repository and recorded here.** The generator reads them from
`RF_UCD` and refuses a file whose SHA-256 differs from the record. The repository holds the generated tables and every
conformance case, in a compact form with its source's SHA-256, with the Unicode License v3 beside them. The commit
that brings the unicode crate fetches them and fills this table: each file's address, size and SHA-256.

| File | Address | Bytes | SHA-256 |
|---|---|---|---|
| (filled by the commit that fetches) | | | |

**Where a font is read.** In a browser's worker and by the command line, each of which can be ended whole. The native
host reads no font until the process of its own that AGENTS.md asks for a file from outside exists. No engine looks for
fonts on the system: the host hands their bytes over.

**The council's conditions on the second design** (msg_1m9zx1jfr8z9q4gp), each shown by a test in its commit's ballot:

| Condition | Commit |
|---|---|
| `cmap` format 4: a segment by delta is refused unless its first glyph, `(start + delta) mod 65,536`, plus its length less one, in wider arithmetic, is below the glyph count; a segment by the glyph array has every nonzero entry plus its delta checked; a seed for each | 1 |
| The file's identity is hashed a step for each 64 bytes, once for a file however many of its faces are read, and the read's budget has a floor for small fonts | 1 |
| Composites and subroutines checked as a graph at read: a cycle refused by name, depth at most 8 (`maxComponentDepth` not trusted), subroutines at most 10 deep, each glyph's steps, points and bound found once and held to 65,536 steps, the worst case counted over every coordinate (every `gvar` tuple and region, those zero at the default too); seeds of a cycle, a chain one past the depth and a chain just past the steps that says which refusal it got | 2 |
| `FontMatrix`: the default only when the top DICT and the FD both lack one; 1 over units per em accepted at the digits written (0.000488281 for 2,048) | 2 |
| A component placed by matching points has its own bound, the parent's plus the child's | 2 |
| `ROUND_XY_TO_GRID` is ignored, and said so: it is for the pixel grid when hinting, and rounding to whole units would make accents jump as an axis moves | 2 |
| CFF2's `vsindex` (in the Private DICT and the charstring) below the store's data count; `MVAR`'s outer and inner indices within its store; `HVAR` and `VVAR` with no map use the glyph as the inner index of data set 0, and a glyph past its end is refused; `0xFFFF`/`0xFFFF` a zero delta in maps and `MVAR` as in device tables | 3 |
| The interpolation of untouched points pinned at its edges, on x and y apart: two touched points at one coordinate give their delta if equal and zero if not; a point outside them takes the nearer one's; a contour of one touched point shifts whole, one of none is left; a seed for each and a test at each rounding's tie | 3 |
| In contextual lookups of format 2, a class past the rule sets means no rule, and is read; the refusal stays for PairPos 2 and the mark matrices | 4 |
| The shaping steps and the size of a text set together from the measured figures, with a floor for short texts; a cap on steps and on kept bytes for the whole of `Layout::outlines` | 6 |
| Threads: two layouts' lines are equal where every frame but the last ends on a line, and the lines both have are equal otherwise; each `lay_out` call has one budget for shaping line ends again, apart from what `Shaped::new` spent, refused by name past it; the claim that a byte is shaped at most seven times is dropped | 7 |
| Vector's `glyphs` held to the same cap for the whole call as `Layout::outlines` | 10 |

The limits in the designs' brackets stand until the real fonts' figures set each, in the ballot of the commit that
brings what it holds. The composite depth is 8, the subroutine depth 10, and contexts nest at most 64 deep.

## Alternatives that lost

- **Admitting read-fonts, skrifa and harfrust, and four Unicode crates** (in the cargo cache: read-fonts 45,529 lines,
  skrifa 36,526, harfrust 34,329, font-types 3,795, unicode-bidi 5,814, unicode-segmentation 6,583, unicode-script
  4,203, unicode-linebreak 304). It would bring every script HarfBuzz shapes, and about 16,000 fewer lines to keep.
  It lost on AGENTS.md's model: an outside parser of hostile files would read them in the engine with `unsafe` in its
  tree (font-types casts a raw pointer; bytemuck throughout), its reads lazy and charged to nothing here, and harfrust
  stops shaping past its steps and returns what it has.
- **Reading a font lazily, as each query asks.** Less work at read for a font of which little is asked. It lost because
  a query could then fail late, on a table cut short, and every prefix would not be refused or read the same.
- **Text above vector, as decision 0027 expected.** It would let text make vector's paths itself. It lost on the
  layers it moves and on captions in timeline, which need text below them.
- **One crate.** It would pass the 25,000-line ceiling before M2.

## Consequences

- The shaper is ours to keep right. Its case is the conformance files, Argo's nine frozen outputs on its fonts, and
  fonts the tests write.
- Scripts past M1's shape with the generic plan and a note, until their cards.
- `./check` gains the layers of unicode and font and the format `font` for the fuzzer; text gets a fuzz binary of its
  own when the shaper lands, and the fuzz rule is widened to require it.
- Each M1 commit names here which condition it meets.
