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
conformance case, in a compact form with its source's SHA-256, with the Unicode License v3 beside them. The owner approved the archive on 2026-12-17.
UCD.zip (9,101,877 bytes, SHA-256 `2066d1909b2ea93916ce092da1c0ee4808ea3ef8407c94b4f14f5b7eb263d28e`)
is unpacked outside the repository. Run `tools/unicode-tables` with RF_UCD pointing to its unpacked root.
The Unicode License v3 in `crates/unicode/data/license.txt` came from https://www.unicode.org/license.txt on 2026-12-18.
Its 1,995 bytes have SHA-256 `e7a93b009565cfce55919a381437ac4db883e9da2126fa28b91d12732bc53d96`.
In that directory, `sha256sum -c license.txt.sha256` verifies the separately supplied notice across regenerations.

| File | Address | Bytes | SHA-256 |
|---|---|---|---|
| UnicodeData.txt | https://www.unicode.org/Public/17.0.0/ucd/UnicodeData.txt | 2198209 | 2e1efc1dcb59c575eedf5ccae60f95229f706ee6d031835247d843c11d96470c |
| BidiMirroring.txt | https://www.unicode.org/Public/17.0.0/ucd/BidiMirroring.txt | 26827 | a2f16fb873ab4fcdf3221cb1a8a85a134ddd6ed03603181823ff5206af3741ce |
| BidiBrackets.txt | https://www.unicode.org/Public/17.0.0/ucd/BidiBrackets.txt | 8891 | dadbaf38a0d0246e5b805bf8725cb81b7c621f93d030595635f5ba2c2f179428 |
| LineBreak.txt | https://www.unicode.org/Public/17.0.0/ucd/LineBreak.txt | 263180 | e6a18fa91f8f6a6f8e534b1d3f128c21ada45bfe152eb6b1bcc5e15fd8ac92e6 |
| EastAsianWidth.txt | https://www.unicode.org/Public/17.0.0/ucd/EastAsianWidth.txt | 201595 | ea7ce50f3444a050333448dffef1cadd9325af55cbb764b4a2280faf52170a33 |
| auxiliary/GraphemeBreakProperty.txt | https://www.unicode.org/Public/17.0.0/ucd/auxiliary/GraphemeBreakProperty.txt | 99377 | d6b51d1d2ae5c33b451b7ed994b48f1f4dc62b2272a5831e7fd418514a6bae89 |
| emoji/emoji-data.txt | https://www.unicode.org/Public/17.0.0/ucd/emoji/emoji-data.txt | 107324 | 2cb2bb9455cda83e8481541ecf5b6dfda66a3bb89efa3fa7c5297eccf607b72b |
| DerivedCoreProperties.txt | https://www.unicode.org/Public/17.0.0/ucd/DerivedCoreProperties.txt | 1134783 | 24c7fed1195c482faaefd5c1e7eb821c5ee1fb6de07ecdbaa64b56a99da22c08 |
| Scripts.txt | https://www.unicode.org/Public/17.0.0/ucd/Scripts.txt | 192460 | 9f5e50d3abaee7d6ce09480f325c706f485ae3240912527e651954d2d6b035bf |
| ArabicShaping.txt | https://www.unicode.org/Public/17.0.0/ucd/ArabicShaping.txt | 41441 | 39afa01e680e27d0fd10b67a9b27be13fbaa3d0efecfb5be45991de9a0d267d0 |
| VerticalOrientation.txt | https://www.unicode.org/Public/17.0.0/ucd/VerticalOrientation.txt | 189196 | dcef09c3fb24d356b042569c328ec341efc5b53447700d799f2fb4834c3cd3cd |
| IndicSyllabicCategory.txt | https://www.unicode.org/Public/17.0.0/ucd/IndicSyllabicCategory.txt | 86695 | 3fc122f4cf58b0c19268d5f810263b04ab4e1e67743386ec0e0ada9c76aec5be |
| IndicPositionalCategory.txt | https://www.unicode.org/Public/17.0.0/ucd/IndicPositionalCategory.txt | 52257 | 68cedc29a7e57f984d90fe2c7712f2e6d0c717e253db219607daea8997d6c480 |
| CompositionExclusions.txt | https://www.unicode.org/Public/17.0.0/ucd/CompositionExclusions.txt | 9007 | 2f239196ef3b5b61db5cc476e9bd80f534d15aa1b74e1be1dea5d042a344c85f |
| ScriptExtensions.txt | https://www.unicode.org/Public/17.0.0/ucd/ScriptExtensions.txt | 20707 | ec2107e58825a1586acee8e0911ce18260394ac8b87e535ca325f1ccbeb06bc6 |
| extracted/DerivedBidiClass.txt | https://www.unicode.org/Public/17.0.0/ucd/extracted/DerivedBidiClass.txt | 173433 | 4867b4b7f0731ed1bfcd34cc6251211ff1542541fce0734b6fbda139ee80b3a4 |
| PropertyValueAliases.txt | https://www.unicode.org/Public/17.0.0/ucd/PropertyValueAliases.txt | 81858 | 64e9a5f76f7a1e8b5a47d6a1f9a26522a251208f5276bdfa1559dac7cf2e827a |
| auxiliary/GraphemeBreakTest.txt | https://www.unicode.org/Public/17.0.0/ucd/auxiliary/GraphemeBreakTest.txt | 126570 | e2d134d2c52919bace503ebb6a551c1855fe1a1faec18478c78fff254a1793ec |
| auxiliary/LineBreakTest.txt | https://www.unicode.org/Public/17.0.0/ucd/auxiliary/LineBreakTest.txt | 3166819 | e69884e0dde6a8724873f885d68c52dc14518abf9ae4ca9e2283b8773db3b752 |
| BidiCharacterTest.txt | https://www.unicode.org/Public/17.0.0/ucd/BidiCharacterTest.txt | 6880771 | a3e6e905ab5afbe318a96df5401d0372a04cd73ef139ab5e3cf0ae241c255488 |
| BidiTest.txt | https://www.unicode.org/Public/17.0.0/ucd/BidiTest.txt | 7959988 | 888bdfc8090652272d1f859cdb00ae659e2dc6c26740be61ef1d03998a687620 |
| NormalizationTest.txt | https://www.unicode.org/Public/17.0.0/ucd/NormalizationTest.txt | 2827429 | 5019ffd530751a741900c849c0e010332f142a3612234639bd200b82138a87db |

**The fifth commit, Unicode 17.0.0** (council approval msg_1ma49fa20a1141fn). The offline generator
uses Python's standard library. It checks the entire list above before generating little-endian tables. The
219,615 bytes used by the engine include an index of 256-code-point pages, pooled property records and script
lists, canonical mappings, mirrors and paired brackets. Only tests include the 7,004,621 bytes of packed cases.
The gate checks digests, input provenance and counts without the source directory. It runs 766 grapheme,
19,338 line, 91,707 bidi character, 490,846 bidi class (770,241 directions) and 20,034 normalization cases.
The normalization oracle tests the canonical operations only. Unicode has no runtime dependencies. Tests use
core to check SHA-256 and the allocation charge.

Analysis owns the scalar values, properties, decisions and UTF-8 byte boundaries. It resolves isolates and
levels once per paragraph, keeping CRLF together. Each line resets trailing whitespace and reorders a copy.
The conformance order omits X9 controls. Visual runs cover their bytes at the preceding level or the base at
the start. The shaper handles combining placement and consumes mirroring decisions. BD16 overflow discards
all candidate pairs in that isolating run sequence. The separate script stack keeps completed assignments,
clears pending brackets and disables pairing for the rest of the paragraph on the 64th unmatched opener.

Default line opportunities remain available separately. Layout forces a hard break after each terminated
paragraph, including U+001C through U+001E, suppresses optional cuts inside a grapheme and can apply Japanese
kinsoku. A final hard break, including VT, FF or U+2028, opens an empty line. End of text alone does not.
Thai and Lao SA spans lack dictionary segmentation and are exposed for the text engine to report.

The limits are 1 MiB of UTF-8 and 64 MiB of live allocations including scratch and one line. The host enforces
two seconds of CPU time. The charge includes four machine words per allocation. Retained analyses and any
additional simultaneous lines count toward the later text budget. Explicit levels stop at 125. Isolates are
linked by index, neutral sequences resolved in passes, bracket searches bounded by 63 and line reversals by 126
passes. At 1 MiB the measured peak charge was 54,526,016 bytes natively and 54,525,984 bytes on wasm32.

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


**The sixth commit, horizontal shaping and fallback.** `rocketfactory-text` takes the original UTF-8 string
and a caller-ordered list of up to 64 checked faces. Each extended grapheme gets one face and its original byte
range. An uncovered cluster takes the first face's glyph zero. Formatting controls can have no drawing. Logical
runs share face, script and level. They pass through substitution, horizontal metrics and positioning before
visual reordering. The output is one unwrapped baseline per paragraph. Frames, vertical and Indic belong to
commits 7, 8 and 9. The fallback fixture therefore checks the face and complete byte ranges of its Indic clusters
now. Japanese wrapping and legacy scalar line geometry are outside the horizontal glyph comparisons.
The mixed Arabic and Latin fixture checks visual order across runs and all three fallback spans.
Until rocketfactory-112 closes, Arabic and Hebrew combining marks can be silently misplaced because shaping
does not reorder them. That card must close before text M1, with the basmala (NFC vowel and shadda on Noto
Sans Arabic) and pointed Hebrew (shin dot and dagesh on Liberation Sans) checked for glyphs and offsets.

The font read now checks one Windows horizontal format-zero `kern` subtable, including length, strictly increasing
keys and both glyph bounds. Pairs use visual left-to-right order even in RTL runs. Other dialects stay unread. If the selected GPOS language lacks kerning, the pair
adjustment is split between advances with the second half also applied to the second glyph's placement.
Feature ranges must have scalar boundaries. Up to 256 settings and 64 distinct finite axis coordinates are
accepted. A primary coordinate outside its interval fails. A fallback coordinate is clamped with a note.
The em size is 0.01 through 65,536. After 4,096 diagnostics a summary carries counts and the affected span.

Each distinct source allocation counts once alongside the faces, capped at 1 GiB native or 512 MiB wasm32.
Input stays within 1 MiB. Shape storage, including analysis and simultaneous old and new vector capacities,
is capped at 256 MiB with core's block charge. The glyph cap is the smaller of 256 per scalar and 2^22.
Work is 2,048 steps per input scalar with a 65,536 floor and 2^25 ceiling. The rate rounds up eight times
the observed Arabic rate. The ceiling halves the trial cap after the 1 MiB Latin probe took 1.72 s in wasm32.
Charges include table selection, region work, lookup and coverage attempts, context comparisons, array movement,
attachment walks and reordering. Context depth is 64. Cursive links retain the lookup's direction and detach
an older edge before closing a cycle. The host enforces the two-second CPU limit.

`Layout::outlines` checks the entire ordered list of identities and reuses the saved coordinates. The whole
call has 128 MiB for paths within the remaining storage budget and 2^26 steps. Exhaustion returns a refusal
with the face and byte range. No partial layout or paths escape.
The text fuzzer uses the font corpus, including its kept crashes. The gate checks the engine's `fuzzes`
declaration and has a missing-binary canary.

**The seventh commit, drawing first.** The old reservation spent a full face limit on every glyph.
Each checked face now keeps one u32 per glyph plus the allocation charge. A draw debits a glyph-specific
bound before entering the font. TrueType uses 40 times the checked steps including every repeated
component, point, contour and gvar region, even inactive ones. This allows three passes per point per
component level (eight levels) and sixteen for parsing, interpolation, traversal and pen emission. The
draw checks its walk against the stored count in debug builds. Gather scratch reserves 320 bytes per
checked step and 4 KiB for short vectors and block headers. Sibling prefixes are disjoint and a child
can coexist with its copy in the growing parent. Type 2 reserves one plus four times the validated
interpreter steps, including calls, both seac branches and blend work. Drawing uses that interpreter
with the checked token budget. Hidden glyphs cost one. Scratch is released between glyphs. The same
whole-call ceilings now allow 4,096 simple Tuffy As. Complex or variable paths can exhaust them sooner.

**Horizontal frames.** Shaped borrows the checked font set. It shares immutable source, resolved settings,
face coordinates, paragraph analysis, logical glyphs and grapheme boundaries with its layouts. A layout
outlives the borrow. Resume requires identity of the shared allocation and copies the prefix unchanged.
Edits require new preparation. A resize lays out again from the beginning. Prefix and replacement count
together, shared state once. The 256 MiB limit includes growth overlap and scratch. Retained storage
is distinct from peak. Each preparation, layout, resume or alignment gets its own work allowance at
the sixth commit's rate. One meter covers all frames, Unicode line passes, rejected trials and retries.
Hosts hold the two-second CPU ceiling. Unrelated layouts held by callers count against their host.

An area uses the maximum scaled ascent, descent and gap across used faces and the primary, including
global metric variations. The strut is at least one em. Extra leading is split evenly. Point text anchors
the first baseline and can only end a thread. Up to 1,024 frames including empty ones, absolute origins
and nonnegative extents at most 2^24, measured positions at most 2^48, all finite. An area too short
consumes nothing. Overflow is the first unplaced byte, including the length while a trailing empty line
is pending. Empty input has an insertion line. A hard break opens another line. A plain end does not.
Equal widths give equal common lines across threads. Heights can be added without losing a line where
the nonfinal frames end exactly on line boundaries.

Greedy wrapping and alignment use the span between pen extremes of signed advances, excluding
logical trailing whitespace. Interior spaces count. Trailing spaces keep their glyphs, bytes and
carets on the line and can hang past either edge. The next line or resumed frame starts after them.
Line width measures the shorter span, while advance includes the whole line. A whitespace-only
line has zero width. A space with a visible combining mark stays in the measured span. Ligature
shares are provisional. Each nonempty line takes at least one grapheme. Apply L1 and visual reordering
to each trial within the original paragraph, retaining controls and taking the first retained level of
each grapheme. Internal cuts in runs with lookups, joining or legacy kerning are conservatively unsafe,
as are cuts through merged clusters. Reshape only the trial range with the original face choices if
either edge is unsafe or levels change. After at most two retreats, accept excess with an overwide note.
Alignment translates natural pen positions without shaping. Carets carry affinity at wraps and bidi
boundaries. Positions inside a ligature divide its span evenly and are marked approximate.

**Exact hard-line fits (card 115).** A box at least as wide as the reported point line
keeps that hard line intact. Use the same visual pen extremes for acceptance and reporting,
strictly, before translation. If the first greedy cut falls short at a hard start, try the
whole hard line once unless the bound below proves excess. On excess discard the glyphs,
keep the allocation and charge, and try the original cut with both retreats intact.
A resource refusal aborts even a speculative trial. Never speculate again at a soft wrap.
Frame preparation shapes each mandatory line separately, including its separator.
U+000B, U+000C and U+2028 end a run even inside a paragraph (card 120). Resolve bidi
and scripts once over the original paragraphs, retaining their base and embeddings.
Apply L1 within each hard line exactly as for a complete trial. No lookup crosses
its end. This avoids reshaping the full line merely because of the separator.
Soft cuts still reshape at unsafe edges or changed levels. Standalone shaping
keeps paragraph runs. Each new run pays for its own lookups, so dense breaks can
increase preparation cost. The same work and memory ceilings apply.

Disable skipping for any negative advance or U+001C–001E. Otherwise preparation
and the complete trial have the same boundaries and L1 levels. If the
provisional content pen at first excess exceeds width plus 2^-28 of the total text
advance, skip H. Otherwise try H. Only its strict visual span can accept.

For a proof let T be the exact sum of nonnegative advances, u = 2^-53, N = 2^22.
A chain of N rounded operations on positive sums has relative error at most
g = Nu/(1-Nu) < 4.66e-10. Summing glyph groups costs at most gT. For a group
of width W split k ways, the rounded share differs by at most uW/k. In repeated
subtraction each exact intermediate before rounding is bounded in magnitude by
W plus accumulated errors and uW. Thus residual error is at most g(1+u)W.
Adding that residual to the last share cancels the division error across the
group and costs at most 2uW. Partial groups never exceed W before these errors.
Logical summation adds less than 1.01gT. Visual summation perturbs either endpoint
by at most gT, including hanging glyphs, and span subtraction costs at most 2uT.
A content prefix cannot exceed the exact visual content span since advances are
nonnegative. The combined error is below 6gT, covered by 2^-28 even using
a rounded total and one rounded threshold addition for widths near or below T.
For widths above twice T no excess is possible. Zero advances are exact and the
font fixed-point scales and minimum size keep nonzero shares in the normal range.

Use the maximal logical suffix of whole extended graphemes whose **every**
scalar is in this closed list (hexadecimal Unicode values, inclusive).

| Members | Reason |
|---|---|
| 0009–000D, 001C–001E, 0085, 2028, 2029 | Tab and existing break controls and separators |
| 0020, 1680, 2000–2006, 2008–200A, 205F, 3000 | Ordinary spacing separators |
| 200B | Zero-width space can end a run in either order with spaces |

Thus 00A0, 2007 and 202F stay measured even before a hard break, emergency
cut or end. Their nonbreaking space is intentional. 2060 and 200D also stop
the suffix, so a preceding space counts. A space with a combining mark stays
whole and measured. This predicate creates no opportunity, alters no bidi
class and never skips source. CRLF stays together. Use the same predicate
in cut, retreat and measurement. Interior spaces count when content follows.
Keep all suffix bytes, existing glyphs (including hidden ones), advances and
grapheme stops. Do not synthesize ink or stops inside a grapheme. Align the
measured span by subtracting its minimum after applying Left, Right, Center,
Start or End slack as in step 7. L1 may put the suffix on the visual left.
A suffix-only line has zero width even in a zero-width area.

This changes step 7. For each of U+00A0, U+2007 and U+202F as N, at the width
of “aaa bbb”, “aaa bbbN” now wraps after “aaa ” instead of hanging N, including
before a hard break. At the width of “aaa”, “aaaNbbb” can now cut before N instead
of after. A wrapped layout’s widest line does not guarantee identical reflow.
In the council’s resize probe, breaks changed for Hebrew 1560/3661, Arabic 761/3930,
mixed 556/3707 and Ubuntu 157/3975. Card 121 covers that separate question.

In the council's English sample with the variable Ubuntu face, one `outlines` call reaches its work
limit at about 8,300 characters (bytes 8328..8329). Outlining a line or frame range has a separate
follow-up card. For 1,024 frames the council measured 425 thousand steps, 0.007 s and 2.6 MB peak in
one call and 9.85 million steps, 0.029 s and 5.4 MB peak resuming one frame at a time. That cost is
acceptable. Keep copying the prefix for now, with no additional Arc sharing of lines.

**Vertical columns (card 117, commit 8).** `Shaped::vertical_rl` fixes orientation per grapheme before wrapping.
Unicode U and Tu stay upright, R turns clockwise and Tr stays upright only if isolated vert changes visible glyphs.
The charged trial compares against common substitutions. The actual run can disagree without changing orientation.
Use vert and vkrn upright, omit vrt2, rotate horizontal visual order intact sideways. An upright root uses half the
varied horizontal advance and VORG, else TrueType yMax plus top bearing and top phantom delta, else centred face
metrics. Attachments follow the parent origin. Add vertical advance adjustments downwards. Missing metrics give
one em and a note. Columns progress left by the greatest of one em, used vertical struts and turned horizontal
struts. Alignment and hit testing follow the inline axis. Indic shaping remains separate.

For the centred origin the step is the varied vertical advance **before** positioning, or one em if
absent. Half the sum of that step and the signed horizontal ascender and descender locates the origin.
Vertical pair and half-width adjustments change the next pen only. Placement still moves the current ink.
Upright runs omit cursive joining (`curs`) with a feature note because its horizontal anchor calculation
would overlap the glyphs. Turned and horizontal runs keep cursive joining.

On 4,000 horizontal cases the column change increased charged storage by 8 to 4,128 bytes, up to 5.99%.
Text near its memory limit can therefore be refused even when it fitted before.

**Indic groups (commit 9).** Devanagari, Bengali, Gurmukhi, Gujarati, Odia, Tamil, Telugu, Kannada and
Malayalam select the new tag, then the old, independently for substitution and positioning. Default-only
substitution keeps the generic order and reports it. The face of each grapheme stays fixed. A virama can
link adjacent graphemes within the same run. Keep the original caret stops but allow even emergency breaks
only between groups. Hidden joiners and deleted glyphs retain source coverage. Broken groups can use a
dotted circle from their own face. A group split by fallback keeps both faces and reports the split.

Probe the actual font's pairs on charged copies before choosing the base. Apply staged substitutions
within the group. A successful initial ra substitution can move, while a Malayalam dot reph is encoded
directly. Place sign components by script and scalar, independently of the Unicode position category.
Keep each scalar start for feature checks. Stable bucket passes merge only the crossed grapheme intervals
for display. The interpreter, probes, storage and moves spend the same call budget. A long chain of
ligatures can exhaust that budget through repeated suffix movement and is then refused as a whole.

The written faces in `crates/text/tests/indic` exercise both tag plans against independent harfrust 0.5.2
results. In `pairs.txt` the columns are the full reph sequence and the leading half-form sequence. In
`signs.txt` each row gives script, plan, scalar, mapped glyph and visible output with half disabled.
U+094E, U+094F and U+A8FF use glyphs 46 to 48 after the other signs. U+A8FF is outside the Devanagari block.
Real-font coverage here is limited to Noto Sans Devanagari. The other eight are tested on written faces.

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
