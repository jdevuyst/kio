# Selecting macro template computations

The typechecker can compute a macro template once for several calls. Calls
in the same semantic bucket can still differ in what their macros observe,
including which captured term or type binder is in scope. The batch planner
consults a separate reuse guard before sharing a computation. During replay
each caller supplies its own terms, binder context, capture imports and span.

## Manual argument

Suppose a batch contains a call with presentation A, a second call in the same
bucket with incompatible presentation B, and another A. The first call
schedules a computation and records its position. The second schedules another
computation. The third may reuse the first. The first representative stays in
the bucket even when an incompatible caller arrives.

For an arbitrary prefix, each scheduled job records its original caller, and
that caller selects its own job. Every other caller selecting the same job
comes later, shares its semantic bucket and passes the reuse guard against the
stored key. An input without a key schedules its own job. A caller that
already has a template has no scheduled job. The empty plan satisfies these
properties. Appending a request preserves every previous choice. A guard hit
reuses a checked position, while each new job is appended at the old length.
An incompatible hit leaves the indexed representative in place.

This also determines who receives a computation failure. The typechecker
visits callers in their original order and immediately returns an outer
computation error. A caller that shares a failing job can never be the first
to report it because the job's own caller selected it earlier. A macro's semantic
error message is a different result, carried in a successfully computed
template result and located during replay. The declared-result check also
produces a separate outcome per caller. Replay reports these outcomes in
caller order, so a mismatch can use the type names visible at that call.

## Checked scope

[The Verus proof](plan.rs) checks these invariants and the first-error
consequence for sequences of arbitrary length. A bucket identity models the
production key's equality and hash. Presentations distinguish keys within a
bucket. The reuse predicate may be any relation on those keys, so the proof
also covers different presentations for which reuse is explicitly allowed.

[The driver](check.rs) extracts the selection and updates from
[`discharge_user_macro_batch`](../../../kio-rs/src/pass/typecheck_full.rs).
It translates standard map and vector operations into their Verus models
and the loop's early continuation into two branches of a single step.
Induction composes that step over the input sequence. The driver also checks
the production initialization, ordered serial and indexed parallel
collection, one validation entry per caller, replay order, and the indexing
and early return for an outer fault. The argument relies on the standard
collections and the indexed iterator retaining these contracts. It assumes
successful allocation.

As soon as two distinct computations are ready, the parallel checker can
distribute them among workers. Building a shared evaluator still uses the
sequential path so its owner can make progress while other workers wait
for it. Both paths use the same computation and preserve the order of the
input indices. The driver rejects three alterations to this correspondence.
It checks that the execution policy cannot be bypassed, the parallel results
cannot be reversed and the sequential iterator cannot skip the first item.
The proof assumes the scheduler makes progress.

The proof establishes which computation is selected. The [guard and replay argument](../../lean/KioSurface/MacroReuse.md)
covers the inputs to that computation and the worklist that consumes a
successful recipe. The in-memory memo's lock protocol and on-disk cache invalidation
are separate from this planner. Changing the production owner requires
rechecking this correspondence.

Run `sh verification/verus/check.sh` with the [pinned verifier](../verus-version).
The driver also checks four altered planner decisions. Sharing without the
guard, always selecting index zero on a hit, replacing an existing bucket
representative, and dropping the placeholder for a precomputed caller each
fails a proof obligation.
