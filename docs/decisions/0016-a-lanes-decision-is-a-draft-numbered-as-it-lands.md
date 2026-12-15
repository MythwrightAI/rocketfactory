# 0016: A lane's new decision is a draft with no number, checked whole by the ledger, and numbered as it lands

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
  - Text names it by its token alone, `next-<words>`: the word `next-` and lower-case words joined by hyphens, with no
    letter, digit or hyphen either side. It is found wherever it stands, code included, however a line wraps around
    it and however many drafts a sentence names. A placeholder such as `next-<words>` is no token.
  - There is no bare form: the words "decision next" name nothing. The bare form needed the word before it, so it was
    missed where a line wrapped between them, and it read "the decision next to it" as a name.
  - It is found in every file of the repository: every one git carries there, tracked or untracked and not ignored,
    the gate script, the tools, the trials and scripts with no extension among them. (A tree that is not a checkout,
    such as a canary's, is read whole, `target`, `.git` and `.lanes` aside.) The gate script names no draft of its own:
    its canaries spell their drafts' names with a marker and make them as each tree is planted.
  - A text file is one whose bytes are UTF-8 with no NUL, and its names are rewritten as the lane lands. A binary file
    is searched byte by byte, and a link's target is searched too. Neither can be rewritten, so a lane refuses its own
    draft named in one, and the tool refuses to number while one does.
  - A link's target is a path somebody wrote, so any name in it is refused, in a lane and on main: a lane's own draft
    because it cannot be rewritten, any other because it is no draft there.
  - **Assumed: the repository holds no text in UTF-16.** Such a file is read as binary, and a name in it, its letters
    apart, is not found.
  - An entry may be superseded by a draft in a lane: `superseded by [next](next-<words>.md)`, where that draft is.
- **The ledger checks a draft whole but for its number**: its title, every section, its status and date, and its index
  row, as it checks a numbered entry.
  - It also refuses a file there named neither way, a draft's row above a numbered one, an index row with no entry,
    a supersession by a draft that is not there, and a name of a draft that is not there.
  - It reads names through `tools/number-decisions --names`, the very pattern the tool rewrites by, so the gate and the
    tool cannot disagree about what is a name. Nothing is told apart as code, so a span that wraps cannot mislead
    either. Each line is the name, what the file is, and the file last, so a file's name with a tab in it is read
    whole.
- **Main holds no draft and names none, in text or in a link.** A checkout is a lane when the folder above it is
  `.lanes`, as ./check already tells. Elsewhere a draft, or a name of one, is refused, so main's entries still run from
  0001 with no gap.
  - Binary files are the exception: a picture or an archive may hold `next-` and a word by chance, and main does not
    refuse it. A lane still refuses its own draft named in one, as the tool would refuse to number it.
- **The landing numbers the drafts**: `tools/number-decisions`, run once the lane is rebased onto main.
  - The drafts take the numbers after main's highest, in the order the index lists them.
  - Each draft's file is renamed `NNNN-<words>.md`, and its title, index row and any entry it supersedes are numbered.
  - Every name of it in the repository's text is rewritten: `next-<words>.md` to `NNNN-<words>.md`, `next-<words>`
    to `NNNN`, in code too.
  - Every change is worked out before any is written, and it refuses to write while a name of a draft it numbers would
    be left, in text or in a binary file or a link. So a refusal leaves the tree as it was. It writes text as it read
    it, line endings and all.
  - Run with no draft it changes nothing, and it refuses an index and a folder that disagree.
  - It is Python's standard library alone, which ./check already needs (3.11, for its `tomllib`), and git, to list a
    checkout's files.
- **The gate holds the convention with canaries**, as its other steps do.
  - A control ledger must pass as a lane's. It holds a draft that supersedes an entry, and a note that names the
    draft on one line, in the plural, wrapped across lines, in code, and in a code span that wraps with an even number
    of backticks on its closing line, and names it as well in a gate script, a script with no extension, a trial and
    a page.
  - The tool must number that control into a ledger main passes. The note must come out as `sed` makes it from the
    control's, apart from the tool, with every name rewritten, and a second run must change nothing.
  - Thirty-three trees with one thing wrong each must each be refused, for the reason each plants, in a lane or on
    main. They include a name of no draft in each of the forms and files above, and in a file whose name has a tab in
    it; a draft named in a binary file and in a link; a name in a link, in a lane and on main; a name in a file a git
    checkout tracks and in one it has not yet tracked; and a supersession by a draft that is not there.
  - The tool must also refuse to number a tree whose binary file names its draft, and change nothing. Main must pass a
    name in a binary file and in a file its checkout ignores.
  - Each part of the step was broken in turn on 2026-12-15, and the canaries for it each failed. The council found the
    wrapped, plural and wrapped-span names and the supersession by a draft in its first review, and in its second the
    files outside five extensions the scan then left out. In its third it found a name in a link spared on main, a
    file's name with a tab in it hiding its row, and the git listing held by reading alone.

## Alternatives that lost

- **Numbering on the lane, renumbering by hand at landing**, as on 2026-12-15. Every lane but the first fails its
  ledger on a gap it cannot help, and the renumbering is by hand.
- **Letting a lane's ledger skip gaps.** Then a gap made by mistake on a lane is not seen until main, and two lanes
  still hold the same number.
- **A draft named with no prefix at all** (`<words>.md`), as the card allowed. It cannot be told from a stray file in
  the folder, which the ledger refuses, so `next` is the one form.
- **Numbers reserved on the board as a lane begins.** A lane that never lands leaves a gap on main, which the ledger
  refuses, or a hole someone must fill by hand.
- **A shell tool.** The rewrite of names by a token's edges is plainer in Python, and the gate already needs it.
- **Names read after the word "decision", outside code**, the first version on this lane. A name wrapped onto the next
  line, one in the plural and one in a span that wraps were missed, and the gate and the tool could disagree about
  where code began. The token is found the same way everywhere.
- **Pairing backticks across a paragraph** to keep code apart. It would mend the wrapped span, but a draft's path in
  code is a name of it too, and after landing it would point at nothing. Rewriting in code needs no such pairing.

## Consequences

- A lane's `./check` passes whole with its drafts, so a reviewer sees its own failures, not the queue's.
- Landing is: rebase onto main, `tools/number-decisions`, `./check`, commit, merge.
- Lanes still open with numbered entries when this one landed (the device feather's 0016 and formats' 0014 among
  them, numbers main now holds) are turned into drafts by hand once, and from then on numbered by the tool.
- Any word shaped like a draft's token in the repository's text is read as one: in a lane it must be a draft there,
  and on main it is refused. Main holds none today. Text writes around such a word, as the convention's own
  placeholder `next-<words>` does.
- The tool is one way. A lane numbered and then overtaken on main is renumbered by hand; the gate sees the clash.
