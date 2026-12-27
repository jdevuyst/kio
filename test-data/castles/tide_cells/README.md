# Tide cells

Twenty floating counters share a six-by-four inlet. On each tide they all
try to move one cell at once. When a coral counter leaves a cell, it
exchanges that cell's flood and ebb outlets for subsequent tides. An
indigo counter leaves the outlets alone. A second coral departure from
the same cell restores the original pair.

The inlet and both current maps are fixed in `basin.kio`. The program
reads no input. Cells run from 0 at the upper left to 23 at the lower
right, in row order. Capitals are coral, lowercase letters are indigo,
and dots mark empty cells. The first tide is a flood.

```text
Counters    Flood     Ebb
AaBbc.      >v>>>v    v<v<v<
dCeD.E      ^<>>^<    >vv<vv
fFgGhH      >>>-><    vvvvv^
.ij.Ik      >>><<<    ^^^>>^
```

## Reading a tide

Each line shows the source cells' decisions, the resulting board and the
numbers of all cells whose outlets are now reversed. Slashes separate
rows. The first flood illustrates every decision.

- `-` means still water. G stays in cell 15.
- `!` marks a clash. D and E both claim cell 10, so neither moves.
- `x` marks a jam. The counter e cannot enter D's cell. Behind G, the
  jam extends three places upstream through g, F and f.
- `>` marks a moving convoy, in any direction. B, b and c advance together
  because cell 5 is empty.
- `o` marks a closed orbit. A, a, C and d rotate while h and H swap.
- `.` marks a source that began the tide empty.

The resolver records whether each destination has zero, one or several
claims. Still counters make no claim. A backward walk from empty cells,
still counters and clashes resolves every chain with an endpoint. Only
closed orbits remain. The program writes the moves to a fresh board and
flips the outlets at successful coral departures. No move depends on
which source the scan visited first.

## When the inlet repeats

The counter positions, reversed outlets and next tide together determine
the next state. The state after tide 15 first occurred after tide 3, so
the inlet repeats every 12 tides. On every step the program matches each
old cell to a distinct new one by colour and letter, including all four
empty cells. It also replays the inlet with the scan order reversed.
Both checks print `true`.

## What this adds to the corpus

A single tide combines competing claims, upstream blocking and simultaneous
rotations in a mutable network. The program uses arrays of nominal sums,
a worklist of predecessors and a second traversal order to check the
whole history, including the changes to the channel map. The
`testapi-array-root` runner supplies the arrays and loop. The package
uses the macro library privately for branching and sum construction.
