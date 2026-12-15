# next: A lane's new decision is a draft with no number, checked whole by the ledger, and numbered as it lands

## Status

proposed

## Date

2026-12-15

## Context

Card rocketfactory-48. On 2026-12-15 six lanes each held decisions numbered above numbers held on other lanes, 0010 to
0014. The ledger allows no gap, so each lane's `./check` failed on its ledger alone, and every landing renumbered by
hand: files, titles, index rows and every "decision NNNN" in the code and the docs. A gate that fails on every lane
for a reason that is no fault of the lane shows nothing, and a renumbering by hand misses a name now and then.

What the ledger is for stands: on main, entries run from 0001 with no gap, each whole, the index saying each one's
status and date. The question is only when an entry gets its number.

## Decision

- **A lane's new entry is a draft.** Its file is `next-<words>.md`, its title `# next: ...`, and its index row
  `| [next](next-<words>.md) | ... |`, listed after the numbered rows.
  - Text names it as `decision next-<words>`, or as `decision next` where the lane has one draft.
  - Text is the repository's .md, .rs, .toml, .txt and .wgsl files, read outside `code`. The gate script and the tools,
    which spell the convention out in their own words, are not text in this sense, and are never rewritten.
- **The ledger checks a draft whole but for its number**: its title, every section, its status and date, and its index
  row, as it checks a numbered entry.
  - It also refuses a file there named neither way, a draft's row above a numbered one, an index row with no entry,
    and a name of a draft that is not there.
  - It refuses `decision next` alone where a lane has more than one draft, since that names none of them.
- **Main holds no draft and names none.** A checkout is a lane when the folder above it is `.lanes`, as ./check
  already tells. Elsewhere a draft, or a name of one, is refused, so main's entries still run from 0001 with no gap.
- **The landing numbers the drafts**: `tools/number-decisions`, run once the lane is rebased onto main.
  - The drafts take the numbers after main's highest, in the order the index lists them.
  - Each draft's file is renamed `NNNN-<words>.md`, and its title and index row are numbered.
  - Every name of it in the repository's text is rewritten to the number, inside `code` left alone.
  - Run with no draft it changes nothing, and it refuses an index and a folder that disagree.
  - It is Python's standard library alone, which ./check already needs (3.11, for its `tomllib`).
- **The gate holds the convention with canaries**, as its other steps do.
  - A control ledger with a draft named in a note must pass as a lane's.
  - The tool must number that control into a ledger main passes, with the file, the title, every name rewritten and
    code left as it was, and a second run must change nothing.
  - Sixteen trees with one thing wrong each must each be refused, for the reason each plants, in a lane or on main.

## Alternatives that lost

- **Numbering on the lane, renumbering by hand at landing**, as on 2026-12-15. Every lane but the first fails its
  ledger on a gap it cannot help, and the renumbering is by hand.
- **Letting a lane's ledger skip gaps.** Then a gap made by mistake on a lane is not seen until main, and two lanes
  still hold the same number.
- **A draft named with no prefix at all** (`<words>.md`), as the card allowed. It cannot be told from a stray file in
  the folder, which the ledger refuses, so `next` is the one form.
- **Numbers reserved on the board as a lane begins.** A lane that never lands leaves a gap on main, which the ledger
  refuses, or a hole someone must fill by hand.
- **A shell tool.** The rewrite of names outside `code`, with a word's edges, is plainer in Python, and the gate
  already needs it.

## Consequences

- A lane's `./check` passes whole with its drafts, so a reviewer sees its own failures, not the queue's.
- Landing is: rebase onto main, `tools/number-decisions`, `./check`, commit, merge.
- Lanes now open with numbered entries above main's (selection's 0013 and 0015, formats' 0014) are turned into drafts
  by hand once, and from then on numbered by the tool.
- The words `decision next` followed by a word other than a draft's (as in `the decision next to it`) read as a name
  of a draft; text writes around them, or in `code`.
