# Wax tablets

A scribe paints overlapping intervals on a strip of wax. An older stroke
can arrive late, or the scribe can correct a stroke at its original time.
Each edit creates a revision. Undo and edit again to fork the history,
then compare the two strips at any point in their chronology.

## Input and output

The `testapi-compute` runner reads `input.stdin` one ASCII line at a time.
Each command word and each argument below occupies its own line. Times,
coordinates and revision numbers are signed decimal integers. A color
takes a whole line. Ranges include the start and exclude the end.
Reading stops at EOF or the first invalid command or argument.

| Command and arguments | Effect |
| --- | --- |
| `paint time start end color` | Add a stroke on a nonempty range. The same time replaces the entire previous stroke. |
| `erase time` | Remove that stroke. Erasing a missing time also records a revision. |
| `undo` | Return to the current revision's parent. The blank revision `v0` is its own parent. |
| `visit revision` | Return to a numbered revision, including a sibling branch. |
| `at cutoff x` | Find the latest stroke covering `x` strictly before the cutoff. |
| `show cutoff start end` | Print the visible runs on a nonempty range at that cutoff. |
| `diff revision cutoff start end` | Print just the spans that differ, from the named revision to the current one. |

The transcript in `expected.stdout` gives each edit a sequential number
and names its parent. A visible mark includes both pigment and time, for
example `ivory@30`. Bare areas read `wax`. In `v6`, changing the cutoff
from 40 to 41 hides the ivory at position 5 under soot. Erasing that soot
in `v7` reveals four runs. Undoing the erasure and correcting the rose
stroke creates a sibling, `v8`. Revisiting both branches shows that their
changes survive independently.

## What this adds to the corpus

The program combines retroactive interval painting with persistent branches.
Its search tree orders strokes by time and gives heap priority to the
furthest right endpoint. Splitting at a timestamp separates the past and
future, and joining rebuilds only the paths affected by an edit. A point
search skips expired subtrees and tracks the earliest start of a newer
stroke to the right. That boundary lets the comparison walk two trees
in lockstep across a two-billion-cell window. Recursive nominal types,
non-tail `recur(cont)` calls and a `do` block reader all run through one
host entry point.
