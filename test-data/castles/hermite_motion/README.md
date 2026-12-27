# Hermite motion

A point travels from `(1, 2)` to `(9, 6)` in one unit of time. Its starting
velocity is `(8, 12)` and its final velocity is `(4, -8)`. These four vectors
determine a cubic Hermite curve in the plane. The program takes no input
and uses no random seed.

The first cut at a quarter of the journey produces `left` and `rest`.
Splitting `rest` halfway produces `middle` and `right`. Each cut builds two
new curves from the positions and tangents at the ends of each piece.

The `whole` trace shows the endpoints and the two cuts. Each shorter trace
shows the start, midpoint and end of that piece. Every row reports the
original time `t`, position `p` and derivative `tangent` with respect to the
piece's own parameter, which runs from zero to one. At the first cut the
two pieces meet at `(3.1875, 4.6875)`. The tangent on `rest` is three times
the tangent on `left` because it spans three times as much time. The two
equal halves of `rest` have matching tangents where they meet.

## What this adds to the corpus

This case combines planar interpolation with repeated subdivision. A
segment pairs its time interval with a function that captures the cubic
coefficients and evaluates both position and derivative. The sampler
passes these functions through two rounds of splitting. All sample times
are fractions with power-of-two denominators, so these calculations with
small integer controls give exact binary64 results.
