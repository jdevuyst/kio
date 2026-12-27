# Dominance frontiers and phi placement

A compiler converting a function to static single assignment (SSA) form must
decide where different definitions of a variable meet. This program finds
those joins, discards merges whose results are dead, and gives each read
a version of its variable. A phi at a join selects the version associated
with the edge taken into that block.

## Inputs

The five functions in [blocks.kio](workdir/src/blocks.kio) supply fixed
control-flow graphs. There is no stdin or random seed. Block numbers and
variable numbers are zero-based array positions. Execution starts at block
0. A block reads its inputs, writes its definitions, then jumps, branches
or returns. Each variable has an initial value available on entry.

- **Straight line** checks successive writes with no merge.
- **Bypass** numbers a join before its predecessors, forcing multiple
  passes over the blocks. Definitions in blocks 2 and 3 meet at block 1.
  That merge itself reaches a second join at 6.
- **Nested loops** carries a running total through both loops. Each new
  row resets the column index, making a column phi at the outer header
  unnecessary.
- **Two latches** has two backedges to one header. One path keeps the
  previous value of `saved` and the other replaces it.
- **Two-entry cycle** combines an irreducible cycle, a self-loop and an
  unreachable pair of blocks. The dead edge into block 3 contributes no
  phi operand.

## Reading the report

Each reachable block lists its successors, its dominators (`dom`), its
immediate dominator (`idom`, with `-` for the entry) and its dominance
frontier (`df`). A block dominates another if every path from entry to
the latter passes through it. Its frontier consists of blocks where it
dominates a predecessor but does not strictly dominate the block itself.
This allows a loop header to appear in its own frontier.

Loop lines group backedges with the same header and report their sources
(`latches`), the natural loop body and the destinations of edges leaving
that body. The two-entry cycle has no single dominating header. Only its
neighboring self-loop produces a loop line.

For each variable, `defs` gives its reachable writes and `live` gives the
blocks whose incoming value can reach a read before another write. The
full iterated frontier (`idf`) includes merges even for unused variables.
The second worklist restricts insertion to live blocks (`phi`).

Read and phi operand lists pair a block number with a version. Each
variable has its own names. `arg` denotes its initial value, `w2` a write
in block 2 and `p1` a phi at block 1. In the bypass graph,
`p6 <- {1=p1,5=w0}` means that `amount` arrives from the first merge on
one edge and directly from the entry write on the other.

All checks should print `true`. The program removes each vertex in turn
to check dominance, checks parent depths and the frontier definition,
and tests loop membership by searching forward to a latch with the
header blocked. For each variable it checks the liveness equations and
incoming versions along edges. Every retained phi must receive at least
two distinct versions, while all incoming edges to a live block without
a phi must agree.

## What this adds to the corpus

This case connects forward dominance, backward liveness and dominator
tree renaming in one compiler analysis. Nested mutable arrays represent
block sets, while nominal alternatives distinguish branch terminators
and SSA versions. The `testapi-array-root` host supplies arrays and the
loop capability. Variadic collection expressions, imported control and
record macros, generic folds and explicit worklists combine to compute
a report that includes backedge operands and dead-code pruning.
