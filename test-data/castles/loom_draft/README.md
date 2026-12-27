# Four-shaft loom

This loom weaves a narrow sample and checks how far a thread stays visible
on the front of the cloth. Each of the 25 vertical warp threads passes
through one shaft. Read the threading across the top of the drawdown.
The shafts rise from 1 to 4 and return to 1, meeting at each turn.

Each line of `input.stdin` names one treadle. Pressing it raises the
two shafts in the tie-up below. The shuttle then carries a horizontal
weft thread through the opening, making one row (a pick). An unknown
treadle prints a warning and leaves the cloth unchanged.

| Treadle | Shafts raised |
| --- | --- |
| A | 1 and 2 |
| B | 2 and 3 |
| C | 3 and 4 |
| D | 4 and 1 |

A `#` shows warp above weft. A `.` shows weft above warp. For each pick,
the **warp** column gives the longest vertical run of `#` ending on that
row. The **weft** column gives the longest horizontal run of `.` in the
row. Runs count crossings, including single crossings.

The fixture makes 14 picks. On the first pick, the weft crosses over
shafts 3, 4 and 3 in succession, matching the sample's longest weft
float of three. The second pass through the pattern doubles the C
pick. Follow the fourth column down through picks 9 to 12 (`C C D C`)
to see the longest warp float of four.

## What this adds to the corpus

The loom uses the same polymorphic walk over a mirrored threading to
print shaft numbers and to interlace each pick. It measures weft floats
during that walk. Warp threads on the same shaft always rise together,
so four counters suffice to measure vertical floats as the draft arrives
one line at a time.
