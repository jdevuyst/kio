# Railway Viterbi decoder

Four stations lie in order along a railway. Once per tick a train can stay
put, travel one stop east for a penalty of one, or travel one stop west for
two. It can start at A, B or C for zero, zero or two respectively.

The fixed readings in `testapi/main.kio` need no stdin. Each character in
the left column is one tick. The observation matrix below gives the penalty
for each reading at each station. A dash in the reading means silence.
An × in the table forbids that combination.

| Station | Silent `-` | West `w` | Middle `m` | East `e` | A platform `<` | D platform `>` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 0 | 0 | 4 | × | 0 | × |
| B | 0 | 1 | 0 | 5 | × | × |
| C | 0 | 5 | 0 | 1 | × | × |
| D | 0 | × | 4 | 0 | × | 0 |

The decoder minimizes the sum of starting, travel and observation penalties.
For each tick and possible destination it keeps the best cost, the number
of ways to achieve it, and a link to the first winning predecessor. Ties
favor the lowest station letter at the last tick, then the preceding tick,
and so on. Tracing those links back gives the winning route after the arrow.
For example, `w` favors A, yet `we` starts at B to reach C in time.

`optimal` counts all routes at the minimum penalty. `legal` counts all
routes that satisfy the hard constraints. The empty trace has one empty
route. An impossible trace has none. A separate search visits legal
suffixes in reverse time and compares its first minimum, score and tie
count with the decoder. The `verified` field reports agreement. These
short traces keep exhaustive validation and all counts within bounds.

## What this adds to the corpus

This case pairs dynamic programming over hidden states with an exhaustive
route search in the opposite direction. The decoder keeps optional cells in
a mutable array of rows, combines counts when paths merge, and reconstructs
one route. The search shares a scratch route across recursive branches and
copies a winner before backtracking. The cases cover competing prefixes,
multiple optimal end states, missing readings, and failures at both the
first and later ticks.
