# Truss Tracks

A repair crew needs to cover three parallel lanes of a damaged rail bed.
Which rebuild costs least, and how many ways can the crew achieve that
price? The four surveys and requested plan numbers live in
[main.kio](workdir/src/testapi/main.kio). The program reads no stdin.

## Reading a work order

Each column of the survey has three cells. Rock (`.`) and clay (`~`) can
support the ends of a piece. A gap (`x`) must lie under the middle of a
bridge. Every cell belongs to exactly one piece, including those suspended
middles. Supplies are unlimited and pieces of the same kind are identical.

| Piece | Direction | Cells | Drawing | Stock cost |
| --- | --- | ---: | --- | ---: |
| Tie | Across lanes | 2 | `^v` vertically | 4 |
| Stringer | Along a lane | 2 | `<>` | 5 |
| Arch | Across lanes | 3 | `^\|v` vertically | 7 |
| Truss | Along a lane | 3 | `<->` | 8 |

A tie or arch needs two units of packing for each end on clay. At each
cut between columns, a lane has a joint if its cells on the two sides
belong to different pieces. Each adjacent pair of lanes with joints at
the same cut adds one unit to the bill. The strip below each drawing
shows this charge under the column to the right of the cut. A dot costs
zero, `!` costs one and `*` costs two.

| Survey | Legal rebuilds | Minimum bill | Optimal rebuilds | Requested ranks |
| --- | ---: | ---: | ---: | --- |
| Needle | 41 | 55 | 1 | 1, 2 |
| Clay Bend | 40 | 76 | 5 | 1, 3, 5 |
| Iron Wash | 7,953 | 128 | 1,458 | 1, 938, 1,458 |
| Split Cut | 0 | — | 0 | — |

Ranks start at one and include only optimal rebuilds. Compare columns
from left to right. At the first difference, the order is no piece
across the lanes, upper tie, lower tie, then arch. A free cell left over
after that choice must start a stringer or a truss, decided by whether
the next cell is a gap.

Needle has no second plan at the minimum price. At Clay Bend, plan 3
saves two units of stock relative to plan 1 and pays them back in
seams. At Split Cut, both outer gaps force trusses starting in the
second column. Both outer cells of the first column then need a tie
to the same middle cell, so a complete rebuild is impossible.

## What this adds to the corpus

[The solver](workdir/src/tracks/ledger.kio) uses frontier dynamic programming.
Three base-three digits record how many cells in each lane still belong
to pieces from earlier columns. The 27 profiles suffice to price aligned
joints and extend each partial layout. Working backward from an empty
final profile gives both the count of all completions and the count
attaining the minimum. Arrays retain the winning moves in rank order.

[Rank selection](workdir/src/tracks/rank.kio) uses mutually recursive walks
to skip whole groups of tied completions. [Inspection](workdir/src/tracks/inspection.kio)
stamps the chosen placements onto a fresh grid, checking bounds, supports,
gaps, overlaps and coverage. It prices seams by comparing neighboring
piece identities. A plan earns `verified` when this independent bill
agrees with the minimum.
