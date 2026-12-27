# Shuttle yard

Three shuttles must cross a single-track line before their individual deadlines.
The dispatcher compares two orders through the center block, then checks how
closing a berth at either siding changes the best timetable.

```text
West (2 ticks) -- Oak -- Center (1 tick) -- Elm -- East (2 ticks)
```

West, Center and East each carry one train at a time, in either direction.
Every train stops for at least one tick at each siding. Its berth remains
reserved through the departure tick, when it also claims the next block.
An opposing train can meet it there only if a second berth is available.
Trains can wait at their origin or at a siding.

## Input

[The fixture](input.stdin) gives one ASCII value per line. The first twelve
lines describe trains 1, 2 and 3 in order. Each train takes four lines.

1. Direction, `E` for eastbound or `W` for westbound.
2. Earliest departure tick.
3. Latest arrival tick, inclusive. Both times must be in 0–60, with the
   deadline at or after release.
4. Delay weight, an integer in 1–99.

Each subsequent pair gives the available berths at Oak and then Elm, one or
two each. Each pair starts a fresh plan for the same trains. An invalid
record stops the run with a message.

## Reading the dispatch log

The two searches put train 1 before train 2 through Center or vice versa.
Train 3 can precede, separate or follow them. The dispatcher charges each
train's weight per tick beyond its seven-tick trip from release. Lower total
cost wins. Ties favor earlier departure times in train order, then leg order.

Each `depart` triple lists the ticks when a train enters its three blocks in
travel order. A separate validator checks release, dwell, deadline, priority
and cost, then rebuilds the reservations tick by tick. In the table, `-`
means empty and comma-separated digits name the trains using a resource.
For instance, `1,2` under Oak records two reserved berths. A `meet` marks
opposing directions at the same siding. Each revision first replays the
previous dispatch and reports the first overbooked tick, if any.

| Oak | Elm | Best dispatch in [the expected log](expected.stdout) | Weighted delay |
| --- | --- | --- | --- |
| 2 | 2 | 2 before 1, beating the other order by one point | 4 |
| 1 | 2 | 1 before 2, with both meets at Elm | 13 |
| 2 | 1 | 2 before 1, with both meets at Oak | 4 |
| 1 | 1 | Hold all trains because neither order meets the deadlines | — |

## What this adds to the corpus

This planner branches on conflicting reservations. The list library holds
a stack of alternative precedence constraints on nine departure events.
Each branch propagates lower bounds on times until they settle or a positive
cycle exposes a deadlock. A settled board gives the earliest times under its
constraints, so missing a deadline rules out the whole branch.

The search scans resources west to east. A collision on a single track
splits into two possible orders. Three overlapping visits to a two-berth
siding must separate at least one pair, giving six possible ordered pairs.
The log counts these splits as `pairs` and `triples`. The leaf counts
`deadlocks`, `late` and `clear` describe branches. Several branches can lead
to the same timetable. The independent replay uses the three departure times
per train without consulting the search graph or its interval comparisons.
