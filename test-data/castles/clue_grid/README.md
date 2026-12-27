# Clue grid

A nonogram gives the lengths of the painted runs in each row and column.
Consecutive runs need at least one blank between them. The clue `2,1` on a
line of five cells allows `##.#.`, `##..#` and `.##.#`. All three paint
the second cell, so that cell is certain before the other clues get a vote.

The four puzzles live in [the gallery](workdir/src/grid/gallery.kio). Each
contains row clues from top to bottom and column clues from left to right.
There is no stdin or random seed. In the transcript, `/` separates clues
and `-` denotes an empty line. The grid uses `#` for paint, `.` for a
blank and `?` for a cell still in doubt.

| Puzzle | Solutions | What to look for |
| --- | ---: | --- |
| Iris | 1 | The three runs in the middle row of a 7 by 5 board leave no spare space. Deductions finish the picture. |
| Fault line | 1 | The empty middle column is certain. Two splits and two contradictions establish the rest. |
| Four ways | 4 | The last row changes from `?.#.?` to `#.#..` when the solver compares all four completions. |
| Broken weave | 0 | Rows and columns each require eleven painted cells. Every branch still leads to a contradiction. |

## Reading the proof

[Pattern generation](workdir/src/grid/patterns.kio) tries each legal position
of each run, reserving enough room for the remaining runs and separators.
[Deduction](workdir/src/grid/deduce.kio) sweeps rows and then columns. Each
line loses the patterns that disagree with known cells and fixes every
cell on which the survivors agree. A trace line appears whenever this
fixes a new cell. For instance, `2 R2 [2/6] ??..#` means that on pass
two, row two has two of its original six patterns left. The picture is
the whole row after this deduction. The sweeps stop when a complete pass
adds no information or a line runs out of patterns.

[Search](workdir/src/grid/search.kio) splits on the first unknown cell in
reading order and tries paint before blank. Each branch has a fresh board
and a separate table of remaining choices. Branches share the immutable
patterns. The transcript keeps the deductions before the first split
separate from the cells common to all solutions. When several solutions
exist, the first completion shows one possible picture.

[An independent check](workdir/src/grid/check.kio) counts through all binary
strings of the board width and scans their runs to find legal rows. It
combines those rows and reads the resulting columns directly. Agreement
requires that every picture found this way occurs in the search results
and that the counts match. Since every combination of rows occurs once,
this also detects a repeated solution hiding a missing one.

## What this adds to the corpus

This solver narrows whole sets of line patterns to a fixed point and
compares all completions to expose deductions that local reasoning missed.
It combines nested array literals, nominal row and column alternatives,
a deduction callback, and branching `rec(loop)` searches with
`recur(cont)`. The same `testapi-array` host runs a second enumeration
that shares neither candidate generation nor propagation with the search.
