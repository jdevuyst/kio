# Pulse algebra

A drummer splits a line between two hands. Does the new score leave any
beats out? Do the hands ever strike together? This program answers those
questions for periodic rhythms on a shared grid. Each part is a set of
nonnegative integer ticks, starting at zero. Parts repeat forever.

## Reading the score

The first line of `input.stdin` gives the grid length in ticks, from 1 to
360. Each remaining record has one ASCII line per field, including the
command word. The table shows adjacent fields separated by spaces. For
example, the four lines `pulse`, `up`, `4`, `-2` put a hit two ticks before
each multiple of four. There is no seed.

| Record | Meaning |
| --- | --- |
| `pulse N d r` | Define part N to hit on ticks congruent to r modulo d. |
| `union N A B` | Play A and B together, counting a simultaneous hit once. |
| `meet N A B` | Keep only simultaneous hits. |
| `invert N A` | Play on each rest of A. |
| `same A B` | Do A and B hit on exactly the same ticks? |
| `partition T A B` | Does the union equal T, with no double hits? |
| `cancel A B` | Does removing every B hit from the union of A and B recover A? |
| `demorgan A B` | Compare the rests of the union with the intersection of the rests. |
| `distribute D A B` | Compare D intersected with the union to the union of the two intersections with D. |

A name is a nonempty line. Each definition needs a fresh name and all
operands must have been defined earlier. A stride d must be positive and
divide the grid length. A phase r can be any signed 32-bit integer.
The score ends at EOF between records. A malformed record stops playback
with an explanation.

## Reading the report

For each definition the program prints the smallest positive period, the
number of hits in that period and a disjoint cover. Each `phase/stride`
pair describes one repeating pulse. For example, `0/2 3/6` plays all even
ticks plus tick three of every six. Silence and a continuous stream of hits
both have period one.

A question beginning with `?` prints `ok` or the earliest counterexample.
The two sounds give the left and right sides of the comparison in table
order. For `cancel` they give the reconstructed part and the original A.
For `partition` they give T and the union, with a double hit taking priority
at the same tick.

The fixture has four ticks per quarter note. Alternating quarter notes and
offbeats recovers the eighth notes. Adding dotted eighths creates a double
hit at zero. A five-tick pulse combines with the offbeats to produce an
accent every 20 ticks, starting at tick 14. Its first coincidence with the
dotted eighths comes at tick 54, which exposes the failed cancellation.
Near the end, `shifted` hits on ticks 1 and 4 of every six. A ghost note at
tick 3 breaks the shorter three-tick period.

## How the clock compiler works

- `pulse/algebra` advances two cursors to the next hit, advancing both on a
  tie. One least common multiple of their periods suffices for the merge
  or the comparison. The all-ticks pulse supplies the other cursor for
  complementation.
- `pulse/clock` tries distances from the first hit to later ones in ascending
  order. A candidate period must divide the cycle. The next copy's first hit
  must be the first event at or after the proposed boundary. Comparing the
  overlapping lists translated by that distance verifies all copies.
- `pulse/cover` takes the earliest uncovered hit and chooses the shortest
  divisor stride whose entire congruence class remains. Removing that class
  makes every subsequent choice disjoint. The full period always works for
  a single remaining hit. This greedy rule gives deterministic output without
  promising the fewest possible classes.

## What this adds to the corpus

The score is a symbolic algebra of repeating event sets. It combines sparse
cyclic merges, period reduction and disjoint residue extraction with law
checks that produce musical counterexamples. The same persistent list
library carries the score, the phase sequences and the cover. The program
passes gates and tests as functions and handles the different failure
witnesses with nominal sum branches.
