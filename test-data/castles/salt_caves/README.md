# Salt caves

Two roof inlets feed a chamber divided by a rib of rock. Ten grains of
sand start above and between salt pillars. As the pillars dissolve, even
a pile that has sat still for several turns can start moving again.

The map and the sixteen one-drop injections are fixed in the package.
There is no stdin or random seed. Coordinates start at the upper left
corner of the 13 by 9 map, including the rock border, with x increasing
to the right and y downward.

## One turn

1. **Shift the sand.** Scan bottom to top and left to right within each
   row. Each grain tries straight down, then diagonally down toward the
   active inlet's side, then the other diagonal. It swaps with the first
   air or liquid it finds. Each move is visible immediately. The sweep
   has already visited the destination row, so a grain moves at most once.
2. **Inject water.** Alternate between (3, 1) and (9, 1), starting in
   the west. A drop can travel down or sideways through air and liquid.
   It occupies the deepest reachable air cell. Ties go to the shortest
   route, then the smallest x. Existing liquid stays in place.
3. **Dissolve salt.** Scan top to bottom and left to right. Each fresh
   drop tries the adjacent cells below, left, right and above in order.
   At the first salt crystal, the drop vacates its cell and moves into
   the crystal as brine. Brine carries one crystal and cannot react again.
4. **Drain.** Every fourth turn a pump opens, alternating between (10, 6)
   and (2, 6). It removes the whole liquid component touching the outlet.
   This flood can move in all four cardinal directions. A dry outlet
   removes nothing.

The inlet itself is always an available landing site. The first sand
sweep clears row 1, and the first two drops reach row 7. By the third
sweep the sand has cleared rows 2 and 3. Together those rows have 20
reachable spaces and there are at most 18 liquid units in the entire
run. Every subsequent drop therefore finds a deeper site. Sand and
reactions can displace liquid only below those rows.

## Reading the history

The map uses `#` for rock, `.` for air, `o` for sand, `S` for salt,
`~` for fresh water and `b` for brine. Each line gives the turn and
inlet column, straight falls, diagonal slips and how many of those moves
displaced liquid. The landing is `x,y@steps` before any reaction. The
next fields show crystals dissolved this turn, the drain column (`-`
when closed), fresh and brine losses this turn, and the four remaining
stocks in `o/S/~/b` order. Each pump event prints cumulative losses,
total dissolution and a new map.

The final flag compares a fresh inventory with the running ledger.
All ten grains must remain. Every dissolved crystal must turn up as
retained or drained brine. Fresh water and brine together, including
both kinds of discharge, must equal the two starting drops plus the
injections.

Watch the west pillar on turn 10. An injection from the east dissolves
the crystal at (3, 6), and sand slips again on turns 11 and 12. The last
drop chooses (8, 5) over the equally close (10, 5). The pumps have
removed seven fresh drops and seven brine drops, leaving ten grains,
eight crystals and four fresh drops.

## What this adds to the corpus

This simulation couples ordered, in-place sand motion to two different
reachability problems. A fixed array of tagged cells serves both a
polymorphic row traversal and a breadth-first search whose passability
predicate and allowed directions change with the phase. The same cavity
can carry a drop across the chamber and later isolate a pool from a
pump. The history checks route choices alongside independent inventories
of the materials that move and react.
