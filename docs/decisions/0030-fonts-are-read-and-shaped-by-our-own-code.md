# 0030: Fonts are read by a parser of our own, whole before any query, and text is shaped by code of our own, in three crates with text under vector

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
| `FontMatrix`: the default only when the top DICT and the FD both lack one, and only at 1,000 units; no skew or shift in either; each axis of the product within one part in 1,000 of 1 over units per em (0.000488 and 0.000488281 for 2,048), the design's "at the digits written" dropped at the second commit's review | 2 |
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

**The outlines, read by the second commit.** `loca` and `glyf`, and `CFF ` named or CID-keyed, are read whole, and every
glyph is drawn at read through a pen that keeps nothing, so drawing a glyph of a read font meets nothing unchecked. Each
of the council's conditions for it is shown by a test and a planted fault in that commit's ballot:

- **Composites and subroutines as a graph.** A glyph among its own components is refused by name (`Cycle`), and
  components nest at most 8 deep (`COMPONENT_DEPTH`), whichever way the read comes to them; `maxp`'s figure is not
  read. Each glyph's steps, points and farthest point are found once, kept 32 bytes a glyph while the read lasts, and
  a glyph past its 65,536 steps is refused for its steps. Subroutines nest at most 10 deep (`SUBROUTINE_DEPTH`).
- **The worst case over every coordinate** is the default's until variations are read; the third commit counts every
  `gvar` tuple and region.
- **`FontMatrix`**: the default only where the top DICT and the Font DICT both lack one, and then only at 1,000 units;
  where both give one, their product. Each given matrix must have no skew and no shift. Each axis of the scale must be
  within one part in 1,000 of 1 over the units per em, however many digits it is written with: `|m u − 10^E| ≤
  ⌊10^E / 1000⌋` in whole numbers, for a mantissa `m` of `E` digits after the point. A number with more digits than are
  kept is refused before the comparison, and so is an exponent below −36, which keeps `10^E` in `i128`.
- **A `seac`'s glyphs** are found by their names in the `charset`; where it gives one name to several glyphs, the lowest
  is taken, as a reader that walks the `charset` from glyph 0 finds it.
- **A DICT's work is its bytes.** Each operator and operand is a step, and a real number a step more for each byte it
  reads, so a long run of zeros is paid for. A Private DICT that many Font DICTs name is walked again for each, and
  paid for each time: a font whose Font DICTs together walk past its budget is refused at the `CFF ` table.
- **A glyph of no contours that ends with its box**, without a count of instructions, is read as empty, as other
  readers read it, rather than refusing the font.
- **A component placed by matching points** reaches no farther than the glyph so far plus twice the component, its
  offset being at most the sum of the two.
- **`ROUND_XY_TO_GRID` is not done**, and the font says so (`Unread::GridRounding`), as it says its hints are not used.

**The limits the outlines set**, from the five real fonts read whole and from a read at each limit, natively and in
WebAssembly (the second commit's ballot holds the table):

| Limit | Set to | What set it |
|---|---|---|
| A read's steps | 64 a byte, at least 2^20 and at most 2^26 (the design's 2^27, halved) | The real fonts take at most 0.9 a byte and 4.1 million in all (Noto Sans JP). A read of simple glyphs at 2^27 took 1.7 s in WebAssembly, too near the 2 s of `Limits::cpu`. At 2^26 the costliest shape measured, charstrings drawing `0 hlineto`, takes about 1 s there, about half of it |
| A glyph's steps | 65,536 | A glyph at it draws in 2.5 ms natively |
| A point's reach | 2^24 units | Every value stays under 2^40 in 16.16 |
| What is kept | 32 MiB, as before | A read keeps at most 2 MiB more while it reads, for 65,535 glyphs made of components, and 256 KiB for a font with `seac` |

**Variations, the third commit.** A face exposes the axes and named instances of `fvar`. Up to 64 settings are
clamped to the design range and normalised once, through `avar` version 1 where present. Unknown axes and nonfinite
values are refused. The last setting for an axis wins. Every query taking `Coords` checks the file hash and face
number, even when the requested metric has no variation data.

- The reader holds a face to 64 axes. Every `gvar` tuple is charged for the full point count including four phantoms,
  three coordinates per axis and one header step. A composite counts its components here and includes each child's
  full work in its own 65,536 steps. A tuple's largest absolute delta bounds interpolation on either axis.
  The sum across tuples is added to the default reach before a component is transformed. Point matching uses
  the varied points. Interpolation walks each contour cyclically, uses the original coordinates on each axis and
  rounds the change once, ties away from zero. Advances use phantom differences where the metric store is absent.
- Every region and item row is read, including unused rows. A row reserves 65,535 units for the base metric and
  adds every absolute delta. A single adjustment takes at most 65,536 region and axis steps. An omitted advance
  map must cover every glyph through data set zero. The pair of all-ones indices means no adjustment in maps
  and `MVAR`. `metric_delta` gives the adjustment by tag, and `vertical_origin_at` adjusts a `VORG` origin.
- CFF2 permits 513 operands in DICTs and charstrings, with implicit returns in charstrings. Each Private DICT and charstring `vsindex` must select an
  existing data set. A blended operand cannot select a subroutine, a data set or a blend count. Every region axis
  and every blend delta costs a step. A conservative bound sums the absolute values of all source operands in
  the glyph, including hints and inactive deltas. This can refuse a long path that doubles back within the box.
  The same 2^24 units hold throughout. The drawing operators have a separate stack frame so ten nested calls
  also fit the WebAssembly stack. The reader checks the stack effect of Private DICT blends and discards
  their defaults and deltas because it draws without hints.
- The reader refuses even harmless departures such as an empty `avar` map, a single-valued axis or a CFF2
  variation store with a nonzero `itemCount` or `wordDeltaCount` in any data set.
- CFF2 has been tested only with synthetic fonts and remains untested against a real CFF2 font.
- The two new written fuzz seeds exercise both outline formats at nondefault coordinates. The Ubuntu variable
  face in the tests takes 302,100 steps and peaks below 3 MiB on the native test build. The axes, named instances, maps,
  tuple regions, point lists, deltas and metric stores together cost about 8.5 times the size of Ubuntu's
  `gvar` table, with a smaller charge in WebAssembly because point indices and vector lengths use 32-bit
  `usize` there, so a face near the 32 MiB limit may pass there and fail on a 64-bit target.
  The existing read limits stand. The variation tests pin a digest of every glyph and horizontal advance at width 87.5 and weight 500.

**OpenType layout, read by the fourth commit.** GDEF 1.0, 1.2 and 1.3 precede GSUB and GPOS 1.0 or 1.1.
The face keeps GDEF's variation store. Everything else is a checked view into the file. A view selects the first
matching feature variation using the face's normalised coordinates. It exposes nested lookup indices without
following them. The depth limit on applying those lookups belongs to shaping. Extension lookups cannot nest.
The reader checks anchor coordinates, packed device lengths and variation indices, including indices in caret
values. Unhinted queries use design coordinates with variation deltas and ignore pixel corrections. Attachment and
caret point numbers are metadata and never index an outline here. The reader checks size and character variant
parameters but offers labels only for stylistic sets. Other parameter formats and conditions beyond format 1
are refused. Legacy kerning remains on the unread list.

Each table has its own temporary set of checked offsets. Its slot count is the integer part of the table length
in bytes divided by three, clamped to 64 through 524,288 and rounded up to a power of two. Each slot costs 24
bytes on the native test machine and 16 in WebAssembly, plus one BLOCK per allocation. Exhausting the set or
the face's memory or work budget refuses the read. Each probe costs a step, including collisions. The key includes
the structure kind and any parameters that change how it is read, including both pair value formats or the mark
class count. Each parent checks the shared coverage count or highest class against its own array. Contextual
format 2 treats a missing class set as no rule. PairPos format 2 and mark arrays require every class to fit.

SingleSubst format 1 searches the sorted coverage for the intervals that would translate to an absent glyph
under modular addition. In the shared coverage test, 4,096 subtables and one 16,384-glyph coverage take 123,210
face steps. On the native test build Ubuntu now takes 482,931 steps and peaks at 9,384,797 charged bytes. The
existing limits stand. The written layout seed uses the zero-delta variation index without a store.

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
