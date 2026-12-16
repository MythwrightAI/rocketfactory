# next: SVG is read by an allowlist into shapes and groups, and joins the formats told by their first bytes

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

**What is left out is named**, each kind once with how many, and whether the picture is another without it. A gradient is; a
script is not. Reading a file as a drawing gives both. Reading it as a picture refuses where the picture would be another,
naming the first such thing: a wrong picture given as right is worse than none.

**How it joins the allowlist.** A file is taken for SVG where it begins `<svg`, `<?xml`, `<!--` or `<!DOCTYP`, with or
without a byte order mark for the first two. That tells XML, not SVG: so its reader refuses one whose outermost element is
not `svg` under SVG's own names. Nothing else here is XML; the next format that is would be told by its outermost element.

**The XML reader is ours, and reads less than XML.** UTF-8 alone. A document type is passed over, and one that declares
anything is refused, so there are no entities but XML's five and characters by number, and nothing that grows on reading.

**Its limits** (`SvgLimits`), each counted before what it bounds is made:

| What | At most |
|---|---|
| bytes of file | 64 MiB |
| elements within elements, a `use` counted where it is drawn | 64 |
| elements kept, and elements drawn, each time | 262,144 |
| segments and dashes drawn, each time | 4,194,304 |
| style rules, each for one selector; the block they share is kept once | 4,096 |
| text of attributes and rules read while drawing, each time | 256 MiB |
| attributes of an element; prefixes for names at once | 128; 64 |

The last but one is what time follows: a long attribute drawn a thousand times is read a thousand times.

**Drawing it is held by the host's clock.** What a picture costs to fill grows with the segments drawn, and within a row
as the steps where lines end part way down it times the pixels that touch them (the vector decision): a row 40,000 wide
with two bars begun in each pixel took about 21 s. The limits above bound what is held, not that time, and the reader has
no clock. So `picture` declares its time as every reader does (`Limits::cpu`), for the host that runs the read to hold.

**The fuzzer** has SVG's own mutations: numbers at the ends of what a number is, words that open, close or refer,
elements repeated, values and names exchanged. What is read has to be written again, and that read back the same with
nothing left out, and the file written to hold no script, address or handler. A dot, which the writer puts as a line of
no length, reads back as that line: the same picture and not the same value, so the round trip asks it by its pixels.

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
- A file that begins as XML and is something else is refused as no SVG, not as an unknown format.
- A picture read here is laid in linear light, where SVG's readers lay colours in sRGB: what is seen through looks other,
  black half opaque on white near 188 of 255 here and 128 there (the vector decision, 0027).
