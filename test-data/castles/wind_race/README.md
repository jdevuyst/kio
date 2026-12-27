# Wind race

Kite and Swift run four head-to-head sailing heats. Both skippers sail a
prearranged series of orders on the same wind field. Each boat has its own
clock, so it can sail through another boat's track without interference.
The courses, starting positions and orders are in the package. The program
takes no stdin.

## Reading a replay

East is positive x and north is positive y. Each boat begins at y = -1.
One order consumes a tick. The first letter identifies the order and the
second records the resulting tack, P for port or S for starboard.

| Order | Motion before wind drift |
| --- | --- |
| B, beat | Two rows north and one column east on port or west on starboard |
| R, run | Three rows south |
| T, tack | Switch sides in place |
| H, hold | Keep the current tack in place |

Wind adds a horizontal displacement to every order. Each line shows the
tick, order, wind, and resulting position. Sample wind at the beginning
of the tick using the previous position.

- In the Estuary, the drift is one column west at y ≥ 4. Below that it
  runs one column east through tick 4, then dies away.
- In the Narrows, the drift is one column east at y ≥ 5. Below that it
  is calm through tick 3, then runs one column west.

The gates below list a row and an inclusive interval of x coordinates.
A boat must cross them in order.

| Course | Start northbound | Mark northbound | Finish southbound |
| --- | --- | --- | --- |
| Estuary | 0, [-3, 3] | 6, [0, 5] | 1, [-1, 4] |
| Narrows | 0, [-3, 3] | 7, [-4, 0] | 2, [-2, 2] |

The umpire draws a straight segment between successive positions. Arriving
on the line counts. Leaving it or crossing backwards does nothing. Passing
outside the two buoys adds two ticks and leaves the gate pending. Crossing
the start between or on the buoys before the horn at the end of tick 1
costs three ticks and requires another start. Otherwise touching either
buoy counts as passing and adds one tick. Each attempt draws at most one
penalty.

Two rows per beat and three per run make sixths sufficient for exact
crossing positions and times. For example, Kite finishes heat 3 by moving
from (-1, 4) to (-2, 1) during tick 8. It reaches row 2 two thirds of the
way through, at x = -10/6 and time 46/6. A finish ends the replay even if
orders remain. Running out of orders first gives a DNF.

## Results

The lower finish time plus penalties wins. Equal totals favor fewer
penalty ticks, then the earlier windward mark. A remaining tie is a dead
heat.

1. Swift wins the Estuary on penalties. Kite touches the east mark buoy
   and both total 48/6.
2. Kite misses the Narrows mark, runs back and tacks to pass it. Swift
   crosses the finish first but pays for an early start and a buoy touch.
   Kite wins 78/6 to 84/6.
3. Both finish the Narrows cleanly at 46/6. Kite reached the mark a tick
   earlier and wins.
4. Kite misses the Estuary mark and sails home without correcting.
   Swift restarts and is the only finisher.

## What this adds to the corpus

The regatta combines composed steering functions with a separate umpire
that inspects directed line crossings between discrete moves. The same
orders race on different wind fields and from different positions. Typed
race stages carry a mark time into the finish, where a chain of delayed
tie breaks can reverse the order in which boats crossed the line.
