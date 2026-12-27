# Tiling by exact cover

How many ways can a given set of pieces fill a board with holes? Use every
piece once and cover each open square exactly once. The eight puzzles and
their piece coordinates are in [main.kio](workdir/src/testapi/main.kio). The
program takes no input. Coordinates start at the upper left, with positive
x to the right and positive y down the board.

Each letter names one piece. Two dominoes with different letters count as
different pieces. A piece may turn through multiples of 90 degrees. In
`turns+flips` puzzles it can also be turned over. Rotations or reflections
of a piece that occupy the same squares count only once. The board stays
fixed throughout.

| Puzzle | Pieces | Solutions | What changes |
| --- | --- | ---: | --- |
| Blank | None | 1 | The blocked square leaves exactly one empty tiling. |
| Too narrow | IQ | 0 | The straight triomino cannot fit anywhere. |
| Ring | ABCD | 48 | Two domino layouts around the center hole each admit 24 labelings. |
| Notch | ABCD | 0 | Moving the hole to the top edge leaves unequal checkerboard colors. |
| Bay | LPQ | 1 | Two holes force a unique fit with rotations alone. |
| Rectangle | UPFY | 4 | Four pentominoes may turn and flip. |
| Cutout | VITLA | 12 | The asymmetric board admits rotations alone. |
| Cutout | VITLA | 23 | Allowing flips adds 11 solutions on the same board. |

## Reading the result

Each heading gives the board dimensions, labels in input order (`-` for
none) and permitted motions. The next line counts legal single-piece
placements, complete solutions, choices tried and dead ends. A dead end
is a position where an unmet constraint has zero remaining placements.
`restored=true` means every horizontal and vertical link and every column
size matches its value before the search.

A grid shows the first solution, with `#` for each hole. Before printing
it, the program replays the chosen placements on a fresh board and checks
piece use, overlaps and gaps. An impossible board prints `no tiling`.

## What this adds to the corpus

This search builds a sparse exact-cover matrix from geometry. Each placement
has one entry for its piece and one per square it occupies. Algorithm X
branches on the shortest remaining column. Ties follow board squares in
row order, then pieces in input order. Placement order follows the pieces,
their clockwise turns starting at zero, then any turns of their left-right
reflections. Each orientation slides across the board one row at a time.

The matrix uses dancing links. An array-backed stack stores one intersection
per choice. Removing a node changes only its neighbors, so its own links
remember where to put it back. Undoing the changes in reverse order lets the
search resume from that same intersection. The snapshot used for the final
comparison never participates in backtracking.
