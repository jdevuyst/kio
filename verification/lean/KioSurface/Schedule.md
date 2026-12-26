# Scheduling module checks

A package may have several independent, expensive macro expansions. The
checker can start a module when its providers finish. Consider two consumers
of a library. One is slow. The other exports a trivial helper. A client of
the helper can start before the slow consumer finishes.

## Which results are observable?

The reference order is the package’s import levels, with module paths sorted
within each level. Stop after reporting every error in the first failing
level. In the parallel execution a later failure can arrive first. In that
case the earlier levels must still finish. A newly discovered earlier failure
can further shorten the visible prefix.

[Schedule.lean](Schedule.lean) models an arbitrary set of modules, their
levels, their imports and the outcome of checking each module against a
fixed snapshot. `keep` proves that updating the exclusive limit retains a
level exactly when the previous limit allowed it and it comes no later than
the failure. Thus successive updates intersect the permitted prefixes.
`complete` proves by induction that all modules in the retained prefix
finish, assuming progress for every ready job. `same_prefix` proves that
the retained completed modules are exactly those reached by the serial
checker. The proof allows a discarded module to finish or fail.

## Production correspondence

- [Resolution](../../../kio-rs/src/pass/resolve.rs) identifies providers
  from the same imports as cycle checking. The [schedule](../../../kio-rs/src/pass/resolve/schedule.rs)
  counts each distinct provider once. A module enters the next level when
  its count reaches zero. Sets keep paths in order. Every provider
  therefore occupies a strictly earlier level.
- A worker checks a module outside the lock. Under the lock it records the
  result in its fixed slot and either reduces the limit or decrements
  outstanding counts for retained consumers. A failure excludes all later
  levels. When the count reaches zero, the last successful provider
  dispatches its consumer once. Cancellation discards the whole check.
- [The editor and compiler](../../../kio-rs/src/pass/typecheck_core/modules.rs)
  merge successful elaborations in their original order. [The package
  checker](../../../kio-rs/src/cmd/check.rs) forces the required bodies
  before taking the snapshot. Only after the workers join does it store
  cache entries, including successes alongside errors in the first failing
  level. A later level cannot populate that cache.
- The proof assumes a fixed outcome per module, correct collection and lock
  operations, worker progress and successful allocation. It does not prove
  Rayon scheduling, memory use or the absence of deadlocks. The
  [macro reuse argument](MacroReuse.md) and [batch planner](../../verus/macro-batch/README.md)
  address sharing within and between calls. The scheduler tests compare
  all failure sets for a graph with a fork and a join, check for early or
  duplicate execution and exercise cancellation.
