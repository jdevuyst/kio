# Theatre cues

A stage manager has one rehearsal slot and several crews. Each cue takes
a fixed number of minutes and holds all of its crews from start to finish.
Two cues can run together if their crews are disjoint and their dependencies
allow it. The planner finds the earliest possible finish, even when that
means leaving a crew idle until a more urgent cue becomes available.

## Cue cards

Each nonempty block in `input.stdin` is a show. A blank line separates shows.
The first two lines give the title and the deadline in minutes from the start
of rehearsal. Then come 1 to 64 cue cards. Each card has these fields in order.

1. A unique cue name on one line.
2. Duration in minutes.
3. The earliest minute the cue may start.
4. One or more crew names, one per line, followed by a line containing `.`.
5. Zero or more prerequisite cue names, one per line, followed by another `.`.

Names are case-sensitive ASCII text and may include spaces. Each list
must have distinct entries. References may point forward. Times are integers
through 1440. Durations and deadlines start at 1, release times at 0.

For example, this card reserves both Lighting and Sound for three minutes
once Playback has finished.

```text
Line check
3
0
Lighting
Sound
.
Playback
.
```

## Reading the plan

The first finish time ignores crew conflicts. For each conflict the planner
tries both orders by adding a prerequisite and recomputing earliest starts.
An added edge can only delay a start. This lets the search discard a branch
when its finish time and sum of start times can no longer beat the best
complete plan. It minimizes finish time first, then the sum of starts,
keeping the first plan on a complete tie. Search and critical path enumeration
can both grow exponentially, so these examples use small casts.

Each cue row gives its start and finish, crews and slack. A cue may start
exactly when another releases a crew. Slack is the difference between the
earliest and latest starts with that crew order and finish time fixed.
A backward pass finds the latest starts. On critical paths, `->` marks a
prerequisite and `+>` marks a handoff forced by a shared crew. The call
sheet shows peak simultaneous demand and each crew's work and idle minutes
between its first and last cues.

`Verified` means the program has checked both the early and late plans against
the original cards, including dependencies, release times, crew exclusivity
and the chosen crew order. A missed deadline still produces a verified
best plan. A cycle reports all remaining blocked cues, including downstream
ones. Invalid input rejects only the affected show.

## Expected results

- **Harbour at midnight** needs 21 minutes. The fly crew adds six minutes to
  the 15-minute dependency path. It works continuously for 19 minutes.
- **Firefly** finishes in 15 minutes by holding House lights until Lift ends.
- **Changeover** needs 11 minutes despite a ten-minute deadline.
- **Duet** has two critical paths that meet at Waltz.
- A cycle, a missing reference and a zero duration each prevent a plan.
  **Encore** then starts five minutes into rehearsal and finishes at minute 8.

## What this adds to the corpus

The planner combines a line parser built with `do`, persistent lists of
alternative cue books, a branch-and-bound search and two passes over the
dependency graph. A separate check reconstructs the plan from the original
cards. The same show tests both dependency paths and critical paths that
appear only after assigning crews.
