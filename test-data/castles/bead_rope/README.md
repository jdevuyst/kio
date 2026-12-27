# bead_rope

A necklace maker rearranges a strand of beads of different widths. The clasp
marks the start of the strand. A tray holds one cut section while the maker
moves the clasp, flips the section or finds a new gap for it.

## Input

Each command and each argument occupies its own ASCII line in `input.stdin`.
The first line gives the bead count. For each bead in order, read its color
on one line and its positive width in millimeters on the next. Then read
commands until EOF. Numbers and the total width must fit signed 32-bit
integers. Beads, gaps and millimeters are numbered from zero.

| Command | Following lines | Effect |
| --- | --- | --- |
| `cut` | start, count | Remove that many beads starting at the given bead and put them on the empty tray. |
| `turn` | start, count | Reverse that section in place. |
| `flip` | none | Reverse the section on the tray. |
| `insert` | gap | Insert the tray contents after this many beads and clear the tray. |
| `clasp` | shift | Move the start by this many beads, wrapping in either direction. A positive shift moves beads from the front to the back. |
| `bead` | index | Find the bead at that position on the strand. |
| `mm` | distance | Find the bead covering this distance from the clasp. |
| `show` | none | List the strand and tray in order. |

A section must be nonempty and fit between the ends of the open strand.
Rejected edits leave both pieces untouched. The transcript includes a cut
with an occupied tray and an attempt to insert beyond the last gap.

## Reading the transcript

In the initial layout, `jade6 jade4` means two jade beads, one 6 mm wide
and one 4 mm wide. The 6 mm mark belongs to the second bead. A lookup
prints its index and the interval from its left edge up to, but excluding,
its right edge. After the first cut, flip and reinsertion, both bead 5
and the 30 mm mark identify the pearl spanning `[28, 36)`.

A color run is a maximal consecutive group of one color. The clasp separates
the last and first beads. The fixture starts with 19 beads in 14 runs and
ends with the same 97 mm of beads in 16 runs, with the tray empty.

## How the rope works

Each leaf holds a bead. Each fork stores a height, bead count, total width,
run count and the colors at both ends. When two touching colors agree,
joining the pieces merges two runs. Reversal swaps the cached end colors
and toggles a flag. Looking inside a reversed fork visits the right child
first and passes the reversal to both children.

Splits follow bead counts. Joins descend the taller side and use single or
double rotations to restore AVL balance. Both kinds of lookup use the same
descent, with the chosen measure determining which child contains the query.
An `ok` after an edit means a separate traversal checked both trees. It
rebuilds measurements from the leaves, checks every cache and requires two
nonempty children with heights differing by at most one at every fork.

## What this adds to the corpus

This rope maintains an editable sequence whose shape changes while
reversals are pending. The same recursive Kio value supports splicing,
rotation and a higher-order search in two units. The replay combines
`match` and `widen_sum` over the node shapes, row operations on cached
measurements, and tail and continuation calls through `rec(loop)`.
