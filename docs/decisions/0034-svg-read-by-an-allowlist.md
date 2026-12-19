# 0034: SVG is read by an allowlist into shapes and groups, and joins the formats told by their first bytes

## Status

proposed

## Date

2026-12-16

## Context

Vector M1 asks for SVG in, and AGENTS.md for this: SVG is stripped of anything active, a format is told by an allowlist of
first bytes and never by a name, and a parser reads nothing from outside until the gate's fuzzer runs it (decision 0022).

SVG differs from the formats read so far in three ways. It is text, and has no signature of its own: a file may begin with
a declaration, a comment, a document type or the element itself. It can ask for things outside itself: scripts, pictures,
style sheets, other files. And a small file can ask for a very large drawing: a `use` of a `use` of a `use` grows with each.

## Decision

**What is read** is a short list: groups, paths, the basic shapes, `defs`, `symbol`, `use` of what is in the same file,
style rules by name, class and id, and the properties of fill and stroke. It comes to a `Drawing` (the vector decision),
which has shapes and groups and nowhere to keep anything else. So nothing active has to be found and taken out: a script, a
handler, an address, a picture or a foreign element has no way in. Nothing is ever fetched.

**What is left out is named**, each kind once with how many, and whether the picture is another without it. A displaced focus is. A
script is not. Reading a file as a drawing gives both. Reading it as a picture refuses where the picture would be another,
naming the first such thing: a wrong picture given as right is worse than none.

**Attributes, properties and values are an allowlist too.** An attribute with no prefix, or a property in a style, that
is not read is named, unless it is on a short list of those that draw nothing here: a font's and text's (text is never
read), those of elements never read (filters), a renderer's hints, custom properties, and what a file says of
itself or of links (`version`, `role`, `data-` and `aria-` names). A prefixed attribute is another's and draws in no
reader. A value that cannot be read is named: CSS drops a value it does not allow, but this reader cannot tell one from a
value CSS allows that it does not read (`lab()`, `var()`, `1em`). CSS's keywords are read in any capitals, and `inherit`,
`initial` and `unset` as CSS has them. `display` is read by CSS's own words, and one not known is named. A rectangle's
radius below 0, or one that cannot be read, is as if not said, as SVG has it, and named.

**Style sheets are read as CSS reads them, or named.** A style sheet whose `media` is not for every screen, or whose
`type` is not CSS, is not applied, and is named; so is one an instruction asks for in another file
(`xml-stylesheet`) or a `link` of other names, a style element of other names, and one within an element passed over
(`metadata`, `switch`).

CSS is read by one scanner, which knows what CSS's tokens keep apart: strings and their escapes, comments, an address
written without quotes (`url(…)`) and brackets matched by kind. A sheet is gone over once, by itself: each comment is a
space, as it parts words in CSS, and its rules are parted as it goes. So a `}` or a `;` in a string or an address ends
nothing, and `fi/**/ll` is two words, as CSS has them. A declaration's name is one name CSS allows, or the declaration
is dropped, as CSS drops it. A sheet or a `style` that ends with anything left open (a string, a comment, an address, a
bracket, a block), or with text that made no rule, is named. A rule nested in a block is named, and a name CSS does not
allow (`.1a`) makes no selector, whose rule is named.

**A symbol is its own viewport.** Its own opacity is kept, percentages within it are of its box (of its viewport where
it has none), and a percentage of a stroke handed into it from outside is named where the two viewports differ. Its own
`transform` is named, and `display` does not apply to it. It is cut to its viewport, which is not done here: where
anything it draws may reach past, that is named. What may reach past is asked of each path's box, grown by half its
stroke's width times its mitre limit where it has a join, or the square root of 2 for square caps. That box holds the
stroke, so nothing past is passed unnamed; some strokes within are named.

Each path's box is found once, as it is drawn, and kept while the symbols it is in are asked. Each symbol takes the
corners of every box beneath it through the transforms between, so a square turned and turned back is the square again.
A box made of the boxes below would be cheaper and looser: it grows at each turn, and would name symbols that fit. So
each item is looked at once for each symbol it is in, and each look is counted against a limit of its own.

**How it joins the allowlist.** A file is taken for SVG where it begins `<svg`, `<?xml`, `<!--` or `<!DOCTYP`, with or
without a byte order mark for the first two. That tells XML, not SVG: so its reader refuses one whose outermost element is
not `svg` under SVG's own names. Nothing else here is XML; the next format that is would be told by its outermost element.

**The XML reader is ours, and reads less than XML.** UTF-8 alone. A document type is passed over, and one that declares
anything is refused, so there are no entities but XML's five and characters by number, and nothing that grows on reading.

**Its limits** (`SvgLimits`), each counted before what it bounds is made:

| What | At most |
|---|---|
| bytes of file | 64 MiB |
| elements within elements in the file; groups within groups in the drawing, each counted where it is made (a `use`'s, a symbol's opacity, the outermost box), never more than a renderer takes | 64 |
| elements kept, and elements drawn, each time | 262,144 |
| segments and dashes drawn, each time | 4,194,304 |
| style rules, each for one selector, those not read too; the block they share is kept once | 4,096 |
| text of attributes and rules read while drawing, each time, and of blocks looked through while reading | 256 MiB |
| attributes of an element; prefixes for names at once | 128; 64 |
| bytes of all that is kept as it is read and drawn, each block charged before it is made | 1 GiB |
| items looked at to tell whether symbols stay in their boxes, each once for each symbol it is in | 16,777,216 |

The text read again is what time follows: a long attribute drawn a thousand times is read a thousand times. Reading a sheet
asks of each block once, however many selectors share it, whether it says anything, so a sheet is read in work its own
length bounds; a block is counted as read when it is asked, at its bytes and 16 for each declaration, as each attribute
is counted at 16 beside its value. Telling whether a rule is for an element walks the
rule's classes and the element's, both in order, so it compares no more than the two; each is counted as read, the
selector and the element's classes, for each rule near the element. Time follows text read most steeply where
declarations are shortest and name the most kinds of property not read, each looked up and named; the 16 bytes each is
counted at hold that to a few seconds at the limit, and the cost table on the card says how many.

**What is kept is charged before it is made**, through the one helper the JSON reader charges through (`Kept`): each
block with what the allocator may round it up to, an empty one too, and each list's room as it grows, the whole of each
new room. That is each text and value the XML reader reads, each element and its lists, each id, the sheets' text, rules,
classes and index, each name of what is left out, and the drawing: its items, each copy of a list of dashes, and each
path's lists as its builder grows them. An arc is counted at five quarters of the circle it reaches, and a circle at four,
each quarter as many cubics as the vector crate says it is drawn in (`quarter_cubics`): so a path is never more than it
was counted. What is made inside the vector crate and let go at once (the points an arc is cut at, at most 257) is not
charged.

**Drawing it is held by the host's clock.** What a picture costs to fill grows with the segments drawn, and within a row
as the steps where lines end part way down it times the pixels that touch them (the vector decision): a row 40,000 wide
with two bars begun in each pixel took about 21 s. The limits above bound what is held, not that time, and the reader has
no clock. So `picture` declares its time as every reader does (`Limits::cpu`), for the host that runs the read to hold.

**The fuzzer** has SVG's own mutations: numbers at the ends of what a number is, words that open, close or refer,
elements repeated, values and names exchanged. What is read has to be written again, and that read back the same with
nothing left out, and the file written to hold no script, address or handler. A dot, which the writer puts as a line of
no length, reads back as that line: the same picture and not the same value, so the round trip asks it by its pixels.

**Held to another renderer** (rocketfactory-96). The readers' `conformance` test draws every file of resvg's regression
suite and compares it with resvg's own picture, laying our colours in sRGB as SVG does. Each file is drawn as its
reference, refused, or listed with a kind, its figures and a sentence, a line each in `outcomes.txt`. The comparison
finds a colour, a coverage or a shape wrong by more than 8 of 255 on flat ground and 40 at edges. It cannot see a
difference within a pixel of an edge, nor, on a line up to 2 pixels wide, a colour about 40 off or a width or opacity
wrong by a quarter. `picture_of` draws a file at another size through the same checks as `picture`.

### Local linear and centred radial gradients

Read a local fragment in fill or stroke, including a plain fallback colour or none. Missing and wrong-kind
targets and zero-area object boxes use that fallback. A linear gradient defaults to the local geometry box
and a horizontal axis from 0% to 100%. For userSpaceOnUse each percentage uses the referencing viewport.
A radial gradient defaults to a centre at (50%, 50%) and radius 50%. User-space radius percentages use
the viewport diagonal divided by the square root of two. Compare a specified focus with the centre after
resolving units. Omitted focus coordinates follow the centre. Name a displaced focus, a negative radius
or a nonzero start radius as a drawing omission even when a fallback is given. Zero radius takes the last
stop if any. Write the centre and radius explicitly and leave the matching focus and zero start implicit.
Apply gradientTransform as in decision 0027. Read cascaded stop-color and stop-opacity, clamp offsets into
[0,1], then raise each to its predecessor if needed. No stops give no paint, one gives its colour, and coincident
ends use the last colour. Refuse stop 257. Name unsupported spreads, color-interpolation other than sRGB
and gradient inheritance by href, including xlink:href. Follow no inheritance link, even for a local fragment.
An unsupported definition remains named with a fallback. Picture reads refuse drawing omissions.

Resolve definitions once in document order. Charge their style traversals as for shapes, including ancestors,
and charge storage for arrays, reference-counted values and per-viewport copies before allocation. Share the
stops. Each resolved reference costs another 16 bytes of work against the text limit plus the size of the
stop slice checked, even off canvas. The writer validates first, generates local IDs in encounter order,
rounds encoded RGB to eight bits and preserves opacity, offsets and transforms with round-tripping numbers.
A caller publishing a file stages it until the write succeeds.

Gradient conformance pictures use the engine's linear composite encoded on readback. Two translucent overlaps
differ from compositing in encoded sRGB. Two empty gradients differ where the reference uses a fallback.
Keep all four differences with their exact comparison figures.

## Alternatives that lost

- **usvg and its tree** (Apache-2.0 or MIT), which the spec first named. It reads far more of SVG than this, text among it,
  and brings the packages that takes. Its numbers are f32, where ours are f64. Each package would need the owner's word
  (decision 0004), and what it leaves out would still have to be found and named here.
- **An XML crate** (roxmltree, quick-xml). The part of XML needed is 250 lines, and what is dangerous in the rest is
  easier not to write than to turn off.
- **Cleaning the file and keeping it as text.** A cleaner has to know everything that is active, now and later; a list of
  what is allowed has to know only itself.
- **Drawing what can be drawn and saying nothing.** A person would take the picture for the file's.

## Consequences

- Gradients, patterns, text, clipping, masks, filters, markers and blend modes are named and not drawn. Gradients are the
  first that people will miss (rocketfactory-69).
- A program's own property (one beginning `-`), a condition (`systemLanguage`) or a CSS transform is named, so many
  files programs write are read as drawings with what is left out, and refused as pictures until each is read or known
  to draw nothing. That is the price of never giving a wrong picture as right.
- A file that begins as XML and is something else is refused as no SVG, not as an unknown format.
- A drawing read is never deeper than a renderer or a writer takes: a file that would make one is refused, at 64
  levels of groups, those the reader makes for uses, symbols and the outermost box counted with the file's own.
- A picture read here is laid in linear light, where SVG's readers lay colours in sRGB: what is seen through looks other,
  black half opaque on white near 188 of 255 here and 128 there (the vector decision, 0027).
