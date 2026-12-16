# 0026: A timeline is an edit list of lengths on one whole clock, changed by edits that are values and undone by shared snapshots

## Status

proposed

## Date

2026-12-15

## Context

The owner, 2026-12-15: video starts now, and timeline M1 comes first, since it is values and no codecs (card
rocketfactory-61, docs/spec.md, *Pieces and sizes*). It is to hold tracks, trims of every kind, nesting, keyframes,
speed changes and an interchange, and to answer one question fast and always alike: what frame of what source is on
screen at this moment.

Four things make that hard, and each has broken an editor:
- **Time.** 29.97 frames a second is 30000/1001. A float drifts, a rounded rate lies, and sound is cut between frames.
- **Rates that do not divide.** A 24 frame source in a 29.97 sequence must repeat the same frames on every machine,
  and a cut through it must change none.
- **Speed that varies.** The place a ramp has reached is an integral. Rounded part way, a frame is lost or doubled.
- **Length.** A feature is 10,000 clips. An insert at the head moves them all, on every drag of the pointer.

Argo has the mapping of one clip (`argo-media`'s `timeline.rs`), keyframes (`argo-core`'s `anim.rs`) and retimes, taken
here as contracts. It has no track of clips, no ripple and no nesting of sequences to take.

## Decision

**The model: plain values, shared until changed.**
- A `Timeline` holds media, sequences and the next id to give. A `Sequence` has a clock and tracks, bottom first. A
  `Track` is of pictures or of sound, and is a list of items, each a clip or a gap **with a length and no place**.
  Where an item starts is the sum of what is before it. So two clips cannot overlap, a hole is always a gap somebody
  can see and close, and a ripple changes one length.
- The items are kept in shared runs of at most 128, each with its length summed. An edit copies one run and the list
  of runs. A lookup searches the sums.
- A nested sequence is a clip whose source is a sequence of the same timeline, so a change in it is seen wherever it
  is used. A sequence that would hold itself is refused. So is one whose layers, counted through every nesting, could
  pass a limit: ten levels of ten would otherwise be ten thousand million layers at one frame.

**Time: whole ticks of one clock a sequence.**
- A sequence's clock is the least common multiple of its frame rate's numerator and its sample rate: 240,000 ticks a
  second for 30000/1001 and 48,000, where a frame is 8,008 ticks and a sample 5. Every place and length is a whole
  number of ticks, an exact rational with no fraction to reduce.
- Pictures stand on whole frames. Sound stands on any tick, so it is cut exactly where its picture is: a frame at
  30000/1001 is 1,601.6 samples, and sound held to whole samples would leave a hair of silence at each linked cut. Each
  sample still comes from one clip, the one there at the moment it starts.
- **What that asks of a mixer, and clicks.** A clip at the sequence's own sample rate is heard as its source's samples
  one after another, none lost and none twice, wherever between two samples it starts. The part of a sample over is
  dropped, so the clip is less than one sample late or early throughout. A mixer asks the place of a clip's first
  sample and counts on from there.
  - A cut through one clip is therefore not heard at all, on a sample or off it. A click at a cut between two clips is
    the step from the one's wave to the other's, and it is as loud on a whole sample. What cures it is a short fade
    across the cut, which a mixer may add to every cut and a person may lay as a transition.
  - A cut in sound alone may go to the nearest sample (`Clock::nearest_sample`), and an editor may offer it. It is
    for handing sound to tools that know only whole samples, and changes nothing that is heard. For sound linked with
    its picture it is not offered, since it would part the two by up to half a sample at every cut.
- A clip keeps the source instant its own zero shows as a `RationalTime`, and its head, the ticks between that zero
  and where it starts. **A trim moves the head and never the instant**, so ten thousand trims make no fraction longer
  and come back exactly.
- Speed is an exact ratio (nothing, backwards and faster among them), or a ramp: speeds in whole thousandths at
  places in the clip's own time, held or straight between. A straight ramp's integral is a quadratic with whole
  coefficients, and the frame it has reached is worked out in 128-bit integers, exactly, with no step and no grid.
- **The frame on screen** is the one that holds the source instants just after the moment asked about. Forwards that
  is the floor. Backwards it is the frame before a boundary, so a reversed clip shows its source's frames, each once,
  in the other order.
- The question is asked at a rate: the source's frames, its samples, or a file's own ticks. A source of a varying rate
  is asked for its tick, and the media crate finds the frame that holds it. A nested sequence is asked for its frame.
- Limits make the arithmetic unable to overflow: they are constants, checked as a value comes in, and past one a
  sentence says so.

**How long a clip's source instant can get.** It is a whole number over a whole number, held to 2^22 seconds and to
2^36 below the line.
- A trim moves the head alone, so a thousand trims leave it as it was, to the digit. So do a ripple, a roll and a slide.
- A change of speed takes the instant at the head, which divides by the sequence's rate and the old speed's
  denominator. With speeds in tenths of a percent at 30000/1001, what is below the line never passes 30,000,000,
  however many changes there are. A slip by the source's own frames brings in that source's rate, once.
- Speeds each of another fine denominator could pass 2^36. The clip is then put to the edge of the source frame its
  head shows: its start, or its end where the clip then runs backwards. So the frame there is the same, and the change
  says it did so. Nothing is rounded with no word.
- A freeze on a boundary between two frames shows the one it was come to from, and the instant alone does not say which.
  So where a clip stood still at its head, or is to stand still from there, it is put to the edge of the frame it shows
  if the instant would show another. Frozen and run backwards again and again, it stays on one frame.
- A clip that was moving and is turned about starts from where it ended instead, and shows its last frame first (*Another
  speed*, below). That is the one case in which a change of speed shows another frame at the head.
- A source at 44,100 in a sequence at 48,000 needs no rounding: the sample is the floor of an exact ratio, with no
  drift. A telephone's film of no one rate is asked in its file's own ticks, and shows the frame whose time had begun.

**A sequence given another rate after it was cut** (`Timeline::with_clock`). What is on screen at a moment stays, and
the cuts move.
- The new clock is that of the two rates, as at first. Each cut goes to the first frame of the new rate at or after it
  (the first tick, for sound), worked out from where it was, so no error adds up and no cut moves a whole frame.
- So each new frame shows what was on screen at the moment it starts. With the sample rate changed alone, no picture
  moves.
- A length is kept whole where both its cuts fall on a new frame: all of them from 24 to 48, few from 24 to 25.
- The first frame keeps its label. At the same frame rate nothing of the labels changes. At another it has the same
  hours, minutes and seconds and is as far into the second, and drop-frame stays where the new rate has it: frame
  107,892 of a drop-frame sequence is 01:00:00;00, and at 24 its first frame is 86,400, 01:00:00:00.
- It gives the new timeline and a list to be said before it is taken:
  - the clips a cut of which moved, and by how long;
  - the clips on screen at the start of no new frame (one frame of 60, in 24), which are gone;
  - the clips whose ramp has a speed, or whose effects have a key, at no tick of the new clock, moved by less than a
    tick;
  - the clips whose ramp lost a speed, or whose effects lost a key, for want of a tick.
- Speeds of a ramp, or keys of a setting, that a coarser clock brings together are kept while there are ticks for them:
  each goes to the first tick after the one before it, less than a tick from where it was. A rise over four seconds with
  a drop one tick later so keeps both. As first built, the later of two took the place of the earlier, the rise went
  with it, and the picture was six seconds out from there on (card rocketfactory-87). Only where there are more of them
  than ticks does one take the place of the one before it, and then the clip is said to have lost one.
- A finer rate may ask a clip past its source's last frame. The clip ends there, and the list says how much earlier.

**Edits: values, each whole or not at all.**
- An `Edit` is plain data: trim, ripple and roll of an edge, slip, slide, split, lift, extract, remove, insert,
  overwrite, move, speeds, transitions, markers, links, names, tracks, sequences, media and another clock; effects and
  keys come with their card. `Timeline::edited` gives the timeline a list of them makes, or a refusal in a sentence that
  says which of the list it was. A list is one step, all or none.
- It says what it laid and what it let go: clips, and transitions whose cut went. A clip moved is neither.
- **Undo keeps the timeline as it was**, as raster does (decision 0006). It shares every run an edit did not touch. So
  an undo is the same value, and the same bytes written out, for every edit there is or will be.
- **What a ripple moves.** Tracks are kept in step unless one is told not to be. An edit that takes time out of the
  sequence or puts some in moves every clip that starts at or after that place, on every track kept in step, by the
  same ticks. A clip that started before the place stays, unless it is linked with one that moves.
  - **Linked clips move together.** Sound is often cut earlier or later than its picture, so one of a pair may start
    before the place and the other after. Then both move, with all that follows the earlier one on its track, and what
    is linked with those in turn, until nothing more is. Only tracks kept in step are so pulled along.
  - Where one of them has not the room to go the whole way, the edit is refused and its track named. Where it stands at
    or before the clip edited, on that clip's own track, the edit is refused and the two linked clips are named.
  - The place of a ripple is the end of what went, or the start of what came. So a title that starts with a clip stays
    with its start as that start is rippled shorter.
  - An insert opens a clip it falls inside, and an extract takes its range from every track in step. The pictures open
    by whole frames, though what is laid is sound of any length.
  - A clip removed and closed up closes by one length on every track, whatever the lengths of what is linked with it, so
    that what follows stays in step.
  - The clips edited move their own tracks, and where one of those is kept in step every track in step moves with it. On
    tracks none of which is, a ripple moves those alone.
- **A ripple with no room says the way out.** Where a track kept in step has less room than must close, nothing is
  changed, and the refusal lists each such track: its id and name, the ticks of room it has, the ticks asked for, the
  clip that stands in the way, and the clips that would fall out of step, by the ticks asked, if that track were not
  kept in step. So a panel can offer the three ways out: the most that fits, the track let out of step, or the clip in
  the way moved. A track that is locked and would move is refused by name.
- Clips linked together are trimmed, slipped, slid, split and taken away together unless the edit says not to. They
  are one to a track.
  - **It is one edit whichever of them is named.** Where one place or one length must stand for all, it is that of the
    clip with pictures; of several, the lowest track's; and where none has pictures, the lowest track's of all. A split
    is the one exception: it is refused where the clip named is not at its place, though another linked with it is.
  - **A cut divides a linked group at its place.** What starts before it stays linked together, the earlier halves among
    it. What starts at or after it is linked together anew, the later halves among it. One left by itself is linked with
    nothing. So where sound runs two frames ahead of its picture and is cut between, the picture is linked with the
    sound that runs under it, and not with the two frames. A clip on a locked track may so be linked anew, though nothing
    else of it changes, since a locked sound would otherwise keep its picture from being cut. To link one by hand, its
    track is unlocked.
- **Another clock is an edit too**, and says all that it did: the whole list above, beside the clips that are gone. It
  cuts locked tracks again with the others, since a sequence has one clock, and a track left on the old one would no
  longer be at the moments it was.
- What a list of edits let go and laid is said of the list as a whole: a clip taken away, laid again and covered is
  gone, and one laid and taken away was never there.
- A clip is never trimmed past what its source has. The refusal says how many frames there were.
- **A transition is a span at a cut**: frames before it and frames after it, in which both clips are on and each runs on
  at its own pace. So what leaves must have the source for what is after, and what arrives for what is before. A fade is
  a transition with nothing on one side.
  - It is kept by the clip it leads into, or, where nothing follows, by the clip it leads out of. An edit may name the
    cut from either side.
  - How far through it is, is taken at the middle of each frame. So a dissolve of one frame is half of each, and one run
    backwards is the same one.
  - It stays with its cut as long as the same two things meet there: through a ripple, a roll, a slide, a slip, a change
    of speed, and a split of either clip outside it. An edit that parts them takes it away and says so.
  - An edit that keeps the cut and leaves too little room is refused, with the frames there are room for. One that lays
    over a range or takes one out takes the transition away instead, and says so. Nothing is shortened with no word.
- **A clip is moved by one edit**: lifted from where it is and laid where it goes, over what is there, with its id, what
  is linked with it going as far on its own track. A fade goes with it, unless it comes to stand beside another clip. It
  is not moved together with a clip it is linked with to the track that one is on, since one would lie on the other.
  Moved alone it may go there, and what it covers whole is gone and said, that clip among it.
  The refusal speaks of the move: how far it could go, or why the track has no place for it.
- **Another speed** shows at the head what was there. Turned about, a clip starts from where it ended, so it shows the
  same stretch the other way. Frozen, it holds the frame at its head. A ramp given to a clip that has one is read in the
  same time, so its speeds are dragged without the clip moving under them. An edit may also fit the length to the
  stretch, down to whole frames, and what follows moves as in a ripple. Linked clips are then stretched to one length,
  and refused where they start or end at different places.
  - **Linked clips change about one moment**, the head of the picture, or its end where it turns about. Sound that starts
    two frames before its picture, changed about its own head, would be a frame out at twice the speed. Where the picture
    is put to the edge of a frame, its sound is put as far, so leaving one ramp after another parts them by nothing.
- **Markers** are on a sequence or on a clip. Those on a sequence move with what they mark as an edit in step moves it,
  and one in a range taken out goes to its start, since a note is not to be lost. One with a length that ends at a cut
  grows as the clip before the cut grows at its end, and does not for what is put in there or comes before the next
  clip. Those on a clip are in its own time: a trim does not move them against the picture, and at another speed they
  stay where they are on screen.

**Two people on one timeline, later.** Nothing is built for it. What these edits would do is this:
- Edits that name a clip, a cut, a track or a transition by id, and say by how much, survive another's edit landing
  first. They apply to the clip wherever it is now, or are refused because it is gone.
- Edits that name a place (insert, overwrite, lift, extract, a marker on a sequence) do not. Another's ripple before
  them moves what they meant. They will need the place said as a clip and a distance from its start, beside the ticks.
- Ids are given from a count, so two people who each add a clip to the same timeline would give the same one. One
  party must put the edits in order and give the ids.

**Keyframes and effects** live in the clip's own time, the ticks from its zero, as a ramp's places do. So a trim or a
split moves no key against the picture, and both halves of a split look as the one clip did. A slip leaves the keys
where they are and moves the picture under them, and at another speed each stays as far into the clip as it was.
- **An effect is data**: a handle's id, whether it is on, and its parameters by name, each a setting or keys. The kinds
  of setting are those a handle's parameter may have. What a clip's opacity or its place on the canvas is, is an effect
  too, so nothing about a clip's look is a case of its own. A transition has a handle's id and settings, with no keys.
- The timeline gives the effects that are on with their settings at a moment (`Layer::effects`), and never runs one. It
  does not know which handles there are, so a setting no handle has is kept, and said by whoever runs it.
- **A key has a value and how it is left**: held, straight, or along a curve of two handles normalised to its segment
  (Argo's contract). Before the first key and after the last the nearest holds. Numbers and colours have something
  between, and the rest hold until the next. One setting's keys are all of one kind.
- A place along a curve is found with the four operations alone, kept between two bounds, so it is the same number to
  the last bit on every machine. Here a float is right: it says how much, and never when or which frame.
- **What a setting comes to is always a number.** Keys near the most a number may be, or a handle that reaches a
  thousand times past them, would pass it on the way; what is between is then worked out in halves, and held to the
  most. A held key gives its own value, with no arithmetic.
- A key does not change what kind a setting is: one of another kind is refused, on a setting with no keys too.
- A setting has one spelling: no number is written as nothing below zero, and an instant is in its lowest terms.

**Written out** as its own document (`Timeline::to_json`): JSON, exact, with one spelling for one timeline. So an undo
gives the same bytes, and an edit changes the lines of what it edited, since each item, track and medium has its own.
- Ticks and counts are whole numbers, rates and instants are fractions in lowest terms (`"30000/1001"`), and a float is
  as short as reads back to the same bits. What is as usual is left out: no effects, a speed of one, a track that is on.
- It begins `{"rocketfactory-timeline":1`, by which it is known as any format is (`identify`), with no name or
  extension asked. The number is the version, and a version nothing here knows is refused.
- The next id to be given is in it, so a timeline read back gives the ids the first would have.

**Read back** by `rocketfactory-readers` (`timeline::read`), which alone reads files, fuzzed as decision 0022 asks. The
timeline crate reads none, and takes the parts (`Timeline::from_parts`).
- **Nothing in a file is passed over.** A key not known is refused with its line, and not kept or dropped: dropped, it
  would be gone when the timeline is saved, with no word.
- What is read is held to `Timeline::check` whole, so no file says what no edit could have made. It may be spelled
  another way (spaces, order, gaps in two), and is written again in the one.
- **What a file can make the reader do is charged before it is done.** No tree is made of the text. Each list is held to
  the most there may be in it as it is read. Everything kept is charged against 256 MiB before it is kept: each thing's
  size and its text, each list's room as it grows, a node of each map as it is opened, a track's own blocks (itself, its
  name, the list of its runs) and each run of 128 items as it is started, each text or list a file leaves out and is
  kept as an empty one, and each copy the timeline makes in being built. Each block is charged too what the allocator
  may round it up to, through the one way a block is charged. A map's node and that rounding belong to the standard
  library, which does not publish their sizes, so their charges are estimates, made high.
- A setting is put in its one spelling as it is read, in place. `Timeline::from_parts` makes again only a track one of
  whose settings is spelled otherwise, so what a reader gives it is never held twice.
- **Measured** on files just within the charge, thirty-two shapes, each the most of its kind that is read: the cost table
  `74-cost-tracks.md` on card rocketfactory-74, with its probe. No read held more beside its file than was counted,
  natively or in wasm32; the figures are there. Before nodes, tracks and runs were charged, a file of 126 MiB of
  one-setting effects held 2,383 MiB, and one of 78 MiB of empty tracks 499 MiB.
- **Fuzzed as it is used.** A timeline read is written and read again the same. Then each sequence is asked what it
  shows and plays at frames from the least a number may be to the most. Every setting there must be a number, and
  every place given at the coarsest and finest rates asked. Then some forty edits by numbers at their extremes are
  each a whole timeline or refused in a sentence. On its first run this found an edit that overflowed (card
  rocketfactory-88). Two runs of a million inputs, from two seeds, found nothing more: 97,000 read, and of their
  edits 1.2 million made and 2.4 million refused.

**An interchange** in the shape of OpenTimelineIO's schema, for other tools (`Timeline::to_otio`, and
`rocketfactory_readers::otio::read`).
- Written: tracks, clips, gaps, transitions, markers, nested sequences and constant speeds, each time exactly. A place
  on whole frames is written at the frame rate, any other at the clock's own ticks, and a source instant at the
  media's rate where that holds it whole, else, the first frame and all, exactly at its own rate in lowest terms where
  that is a rate a source instant may have, else at the nearest frame. The rates written as floats are listed again,
  as fractions, in the timeline's metadata; each reference says beside it its rate, its first frame and which media it
  is, and each nested sequence its labels: its first frame, labels a second and drop-frame.
- What the shape cannot hold is listed as it is written (`Uncarried`): a ramp, effects' settings and keys, links, a
  locked track or one out of step, a transition's settings, a clip's markers where it does not run at its source's own
  speed, a sequence shown twice (written once for each), a start or a clip's marker no float holds, and a head no
  instant within the limits holds, each written at the nearest frame, a half rounded up. A head's nearest frame is the
  frame the clip shows at twice the rate, halved, so no sum of fractions can overflow on the way. A head whose nearest
  frame, as rounded, is past the 2^22 seconds of its source a reader takes, or a frame past 64 bits, is refused
  (`Unwritable`), never written as another; so every head written is a frame a float holds exactly. Writing stops once
  it passes 256 MiB, what the reader takes, and is refused.
- Read: a float rate is taken back to the exact one by that list, else to a whole number, to so many thousand over
  1001, or to a fraction of a denominator up to 2^16 that the float is to within four steps of its last digit. Any
  number at all is within a millionth of a millionth of some such fraction, so nothing looser tells one that was a
  fraction from one that was not. A rate none of these holds is refused. A speed is taken back the same way. Every
  number after is an exact fraction, each step checked, so no file can make one wrap.
- Media are joined within a kind: references to one place and name are one media where they say the same rate, first
  and length, or the same media by the number the writer gave it. Else they are media of their own, and sound joins
  the first of them whose sound is not said. A reference that says no range takes its first from its metadata, or
  from one of its rate. A clip or a stack whose range is null shows the whole of its media or its tracks.
- What is not read is passed over and said (`Unread`): things of schemas not read here, with a gap where they had a
  length, other tools' metadata, a clip that shows nothing read and a transition into it, a transition that closes no
  clip just before it, a track's, a gap's or the stack's own range, effects and markers, a clip's references beside the
  one it shows and an active key it lacks, sound counted in frames, a time put to the nearest tick. A transition's type
  decides a dissolve, and a dissolve's own name is said; a time warp or a freeze switched off is left out and said, and
  so is the stack of the whole switched off, which is read as on. Everything kept is charged as the document's own
  reader charges it, what is said too, and the parts are held to every check once.
- Tested: a sequence of all the shape carries, written and read, shows the same at every frame and plays the same at
  every hundredth sample, and is written again in the same bytes; a file as another tool writes one is read with its
  rates exact; and the gate's fuzzer reads mutated files, writes each one read again, reads that, and asks it what
  the document's fuzzer asks. Its clips' heads are trimmed before it is written, and where nothing was said to be lost
  either way, it plays what it played, its nested sequences labelled as they were. What the fuzzer cannot see, since
  it is lost in the first read, is compared with what the file said, case by case (`tests/readers/carried.rs`).

**Built so far**: the model, the clock, the lookup, speeds, nesting, timecode and another rate after the cut (card
rocketfactory-70); the edits, links and undo (card rocketfactory-71); transitions, markers, moves and changes of speed
(card rocketfactory-72); keys and effects (card rocketfactory-73); the document and its reader (card rocketfactory-74);
the interchange (card rocketfactory-75).

**Tested** natively and in WebAssembly, against answers found another way:
- a ramp against the sum of its speed over every tick, on 300 random ramps with turns and freezes;
- how far a ramp reaches against every frame of it looked at, on 300 more;
- drop-frame labels against a count kept by hand, and what is at a tick against a walk of the list;
- a clip cut anywhere against the clip uncut, at seven speeds, 24 frames in 29.97;
- another rate against what the old sequence had on screen at each moment, for every pair of five rates;
- the arithmetic with every number at its limit, in a build where an overflow ends the test.

The edits, on random lists of them over five tracks, against an oracle that knows no items: each track a row of slots,
one a frame, in which an edit is a line, and which clips are linked. Clips are linked at random with others that
stand near them on other tracks, so that pairs start and end at different places. After each edit:
- the pictures, the cuts and the links are what the oracle says, and it was refused where that has no room for it;
- where it was refused, that is a refusal this edit may come to there, by a list: a run that counted every refusal as
  fair would hide an edit that leaves what the timeline's own checks refuse;
- it is the same edit, or the same refusal, named by any of the linked clips;
- clips linked before and after are as far apart as they were, unless one was asked for alone;
- the whole timeline passes every check it is held to as it is laid (`Timeline::check`), as it does after each change of
  clock, with sequences nested, markers, and numbers near the most there may be;
- the list is tidy, every id is given once, what is said to be laid and gone is so, and every clip could be laid again.

Undone one after another, a hundred random steps gave back every timeline there was.

**What the first oracle could not see.** It knew rows of frames and nothing of links, so its edits were all of clips
alone, and the linked ones were tried only on pairs cut at the same places. The council tried sound cut earlier than its
picture, and found it left ten frames behind. An oracle finds only what it has been told about: a new relation between
things is taught to it before the edits that must keep it are believed.

Keys, natively and in WebAssembly: a curve against the same cubic drawn by its parameter, on 200 random ones; six values
along two curves the same to the last bit on both; and the setting at every picture the same through each trim, split
and change of speed.

Faults were put in one at a time, for each card and at each mending. Each was found by the tests; those missed at first
have tests written for them. Two faults of the edits the oracle found by itself:
- a ripple by nothing took away what was beside the clip on another track;
- a clip moved onto the track of one it is linked with could cover that one whole, and it was gone.

**Measured** (`cargo run --release --offline --locked -p rocketfactory-timeline --example long`) on the development
machine (Linux under WSL2), 2026-12-15, with other work on it at a load of 20. A tenth of the clips are ramped.

| Sequence | Frames | A frame at random | Each in order |
|---|---|---|---|
| 10,000 clips on one track | 701,541 | 0.21 µs | 0.13 µs |
| 40,000 clips on four tracks | 701,541 | 1.26 µs | 0.47 µs |
| the first, shown through two more sequences | 500,000 | 0.30 µs | 0.25 µs |

Building and checking the first took 3.9 ms.

Each edit 2,000 times, on clips at random of 40,000 on four tracks, the old timeline kept, three rounds at a load of 12.
The middle time is the least and most of the three rounds:
- *none*: clips linked with nothing;
- *pairs*: 20,000 linked pairs, the sound cut up to three frames before its picture, the links numbered as they were cut;
- *mixed*: the same pairs, their links numbered at random, which is the worst there is for finding who is linked to whom.

| Edit, in µs | None | Pairs | Mixed |
|---|---|---|---|
| a trim, a roll or a slide | 5 to 8 | 9 to 12 | 21 to 24 |
| a split | 5 to 7 | 20 to 24 | 49 to 51 |
| an overwrite | 3 to 4 | 3 | 3 |
| a ripple, every track in step | 17 to 21 | 32 to 37 | 470 to 502 |
| an insert, every track opened | 28 to 32 | 418 to 451 | 537 to 554 |
| an extract of 20 frames of every track | 26 to 33 | 383 to 393 | 530 to 548 |

Looking for what must go along is the cost of an insert and an extract among linked clips: half a millisecond at 40,000.
Where links cross for a long way, so that each clip pulled along pulls one more, every clip is still looked at once: a
ripple that pulls along all of 16,000 clips a track took 4 ms, and all of a million 0.9 s.
The worst single edit of any took 9.7 ms, with other work on the machine. A history of 1,000 ripples over the four
tracks held 21.8 MiB more than the timeline.

## Alternatives that lost

- **Items with a start and an end.** Every ripple rewrites every later item, overlap is a state to be guarded against,
  and a gap is nothing that can be named.
- **A `RationalTime` for every place.** Exact too, but each sum reduces a fraction and each denominator is the file's to
  choose: 10,000 of them can pass 64 bits, where core's sums saturate. Places on one clock need no division.
- **One clock for every sequence** (a flick, 705,600,000 to the second). It divides every usual rate, and keys would
  need no changing from one sequence to another. But it divides no odd one (23.98 written so), and its numbers are
  3,000 times larger: a place worked out from a source instant as fine as is kept here would pass 128 bits. A
  nanosecond divides neither film's rates nor sound's.
- **Frames alone.** Sound is slipped by samples, and a nested sequence has another rate.
- **Sound held to whole samples**, as this entry first had it. A cut at a frame falls between two.
- **A ramp summed step by step** (core's `integrate`). It is exact for straight ramps but walks every frame from the
  start: an hour in, a lookup would take 86,400 steps.
- **Undo by each edit's inverse.** Each edit then needs a second one written and kept right, and what an overwrite
  covered must be kept anyway.
- **A graph of nodes for each frame**, as some compositing tools have. Effects may be one later; the order of cuts is a
  list, and everything here that must be right is about that list.
- **The nested sequence copied into its clip.** A change would be made in each copy.

## Consequences

- Changing a sequence's rate and changing it back does not give the cuts back where they were. Undo does.
- A place between two ticks cannot be said.
- Sound begins part way between two samples where its picture does. Whoever mixes it reads each sample's place here.
- Rates whose clock passes 2^25 ticks a second are refused. The usual ones are within it: the most is 17,640,000, for
  120000/1001 beside 44,100.
- The audio crate and the GPU's effects read the same lookup, so picture and sound cannot map a clip differently.
