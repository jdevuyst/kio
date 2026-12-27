# Service build batches

A release engineer needs to know which services must build together and
which can build in parallel. The fixed checkout fixture in
[`testapi/main.kio`](workdir/src/testapi/main.kio) gives 14 services and 25
direct dependencies. Each `needs(graph, a, b)` says that building `a`
requires `b`. The program takes no stdin.

The report assigns a batch number to each strongly connected component.
Members joined by `+` build together. A cycle can also involve just one
service, as with the self-dependency of `events`. Each `needs` list names
other batches required directly, counting each once even when several
members need it.

A stage lists batches that can run concurrently. The clean build schedules
every batch. Each subsequent plan starts with a single changed service,
reuses unaffected builds and schedules the changed batch and its transitive
dependents. For example, changing `pricing` rebuilds all four services in its
cycle. Then `catalog` and `dashboard` can run together. Even though
`gateway` depends directly on the changed batch, it must wait for `catalog`.
Changing the isolated `heartbeat` service rebuilds only that service.

## What this adds to the corpus

This case combines iterative Tarjan traversal with incremental build
scheduling. [The traversal](workdir/src/components.kio) keeps suspended calls
and unassigned vertices on separate stacks. The edge from `pricing` to
`ledger` reaches a vertex whose call has finished but whose component is
still open. Components leave the second stack in dependency order, so
[the planner](workdir/src/planner.kio) can deduplicate cross-component edges
and assign stages in a single forward pass over the resulting graph.
The program uses mutable arrays of nominal records, optional stack results,
and a request sum to share one scheduler across all four plans.
