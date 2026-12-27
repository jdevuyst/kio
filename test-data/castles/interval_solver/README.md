# Integer interval solver

Find every pair of integers `(x,y)` that satisfies a set of arithmetic
constraints. Seven small problems are built into [main](workdir/src/testapi/main.kio).
They use inclusive ranges, keep every intermediate value within signed 32-bit
bounds and take no input or seed.

Each report starts with the original search box and the constraints. A single
number denotes an exact value. For example, `(x + y) in 19` means `x + y = 19`.
The solver computes a range at each expression node, then sends the required
range back down to both operands. For multiplication, it drops endpoints that
cannot produce a value in the target range with any value of the other factor.
This also handles negative factors and ranges that include zero.

`passes` counts sweeps of the constraints on the original problem, including
the sweep that finds a conflict or confirms a fixed point. A fixed point can
still hide a contradiction. In **Parity gap**, two equal integers would have
to sum to five. The bounds stay unchanged until the solver bisects the box
and rules out both halves.

Search splits the wider axis, choosing `x` on ties, and visits the lower half
first. Each child goes through another round of narrowing. `rejected` counts
branches that end in a contradiction, including the root if it fails.
`witnesses` lists the surviving points in search order. A separate integer
evaluation checks every point of the original grid. `agree=true` means each
solution appears exactly once and there are no extra witnesses.

## What this adds to the corpus

A polymorphic fold over recursive expression trees handles printing, concrete
evaluation and construction of inverse functions. Those functions capture
the forward ranges of sibling subtrees and narrow a shared pair of unknowns.
The search builds a second tree of splits, witnesses and rejected branches,
so the exhaustive check can detect missing or duplicate answers even when
the final count looks right.
