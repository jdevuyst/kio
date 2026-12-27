# Coast mesh

How does a rising tide change the coastline of an archipelago? This program
traces every exposed unit edge at three tide levels. It uses the fixed height
chart in [chart.kio](workdir/src/chart.kio) and reads no stdin. A square is dry
when its height meets or exceeds the tide. Dots denote zero.

```text
33.....2333..
3333333...3..
3.....3..33..
3.....3..3.33
3.33..3113333
3.32..3..3..3
3..1..3..3333
3332333......
```

The southwest corner is (1,1). East increases x and north increases y. At
tide 1, low causeways join the land into one island. Tide 2 submerges both
causeways, leaving a small island inside the western lake. Tide 3 breaches
the lake's south wall. The small island now faces the sea.

## Reading the rings

Each line pairs the island on the left of the walk with the water on its
right. The starting vertex and the sequence of E, N, W and S steps specify
the entire walk. New rings start at the first unused directed edge in order
of y, x, then E, N, W, S. Region numbers restart at each tide in the same
south-to-north, west-to-east scan order.

At a diagonal contact such as (8,8) at tide 2, turn left to keep walking
around the same land square. Land connects across edges, water across edges
or corners. A single ring can visit a vertex twice. Only a return to the
starting edge closes it.

Perimeter counts steps. Signed area sums `x * (next_y - y)` along the
walk. An island's outer coast makes four net left quarter turns and adds
area. A lake's rim makes four net right quarter turns and subtracts area.
At tide 2 the western outer coast encloses 51 squares, the lake subtracts
25 and its island adds 4 back.

| Tide | Islands | Lakes | Perimeter | Signed area sum | Euler characteristic |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 | 1 | 2 | 98 | 53 | -1 |
| 2 | 3 | 2 | 96 | 50 | 1 |
| 3 | 3 | 1 | 94 | 47 | 2 |

`verified=true` checks closure, consistent neighbors and orientation on
each ring. A separate flood fill identifies islands and lakes, each of
which must own one ring of the right sign. The program compares total
area to the dry square count, perimeter to four sides per dry square less
two per shared side, and the signed ring count to islands minus lakes.

## What this adds to the corpus

The same lattice drives two distinct traversals. A stack of coordinate
pairs labels connected regions, while a walk over directed edges resolves
saddles and integrates area. The chart uses nested variadic array literals.
The walks combine generic lattice folds, nominal compass directions,
`match`, row projections and `rec(loop)` with mutable host arrays. The
transcript pins individual routes, including a nested island and the
change in connectivity as water crosses a causeway.
