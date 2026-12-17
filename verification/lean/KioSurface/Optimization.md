# Typed rewrites and observable effects

The [optimizer](../../../kio-rs/src/pass/optimize.rs) rewrites enriched
expressions before routing. The semantic observation at a fixed expression
type consists of the result or exception, the trace in order and the
resulting heap. Equality holds for every starting heap. For functions,
use observations of subsequent calls with related arguments. Keep the
typing of the entire output tree as a separate obligation. A computation
can produce the right result with a stale annotation that will later
mislead an emitter.

## Nested matches

In [MatchFusion.lean](MatchFusion.lean), a sum carries an arm index and
a payload of that arm's type. Each arm binds its own payload. A block
can observe its lexical environment only through its free names.
`leaf` passes the values of those names to an arbitrary computation.
`dispatch` combines the dependencies of the scrutinee and the branches,
excluding each branch's local binder in that branch only.

Consider an inner match from type S to T and an outer one from T to U.
The original expression first evaluates the scrutinee of type S, then
one inner arm, then one outer arm. The rewritten expression matches on
the same scrutinee. It embeds the second dispatch under each inner binder.
Only the chosen arm runs. `no_capture` shows that the extra binding does
not change any observation of the selected outer arm. `preserves` uses
associativity of sequencing, including failure in either of the first
two computations. `footprint` preserves the full set of free names for
a nonempty inner match. `guarded` also checks that a rejected opportunity
retains its original block.

In Rust, `can_fuse_matches` borrows the scrutinee, checks the total outer
size and compares every inner parameter against the union of free names
in the outer bodies. It can reject even a name shadowed by the outer arm
parameter. This conservative guard implies the premise of `no_capture`.
When the guard fails, the catch-all arm returns the input by move.
The two `match_fusion_preserves_inner_type` tests compare the whole tree
on size and capture rejection. On success, the new root has the original
inner scrutinee of type S and result U. Each copied dispatch has the
corresponding inner body as its scrutinee of type T and result U. Moving
that body keeps its original parameter. The outer arms stay in order.

## Obligations of the other rules

[Optimization.lean](Optimization.lean) uses the same sequencing operation.
An inert operand returns a fixed value at this lexical environment with
no trace, heap change or error. This premise is stronger than having no
visible writes. For example, a read of mutable host state may observe a
different value after reordering. Check the [purity analysis](../../../kio-rs/src/pass/purity.rs)
and the treatment of function values when using it.

| Rust rule | Reason the result and effects are preserved |
| --- | --- |
| `project_after_tuple` | `field` starts with the complete operand list. Only a pure selected item or an entirely pure suffix permits moving the selected item last. `drop` keeps the other effects in order. `suffix` keeps every remaining component when the last slot represents a product. Rust obtains its type by peeling the same number of right edges. |
| `compose_recovered_tail_access` | `compose` adds both the index and arity offsets through the final slot. The Rust walk checks both additions and the right spine. An intermediate ordered suffix reconstruction denotes the same tail. Field unwrapping stays outside the composed selection. |
| `let_tuple_reconstruction` | `bindOnce` sequences the initializer once and rebuilds all of its bound slots in order. The explicit complete arity and final suffix are essential. |
| `propagate_bound_tuple_slots` | `retain` leaves the one computed or shared item at its eager evaluation point. All other items are inert. Apply `quiet` if there is no retained item. Rust checks that uses are projections and that substitution cannot capture a free name. |
| `let_bound_tuple_projection` | `select` permits any list of valid indices into inert values. The call path requires every slot in order and an independent callee. Moving an inert argument across the callee or a type stage uses `move`. |
| `recover_bound_conditional` | `retain` keeps the condition at entry. `thunks` forces only the chosen thunk. The guard checks literal nullary closures, their call packets and purity of the other slots. |
| `inject_then_match` | `Fusion.inject` binds the payload once to the arm selected by its index. Rust checks the index before taking the arm. |
| `absurd_propagate` | `impossible` preserves the trace, exception and heap for any continuation result type if the operand cannot return a value. This requires actual elimination of bottom. A function waiting for its bottom argument does not have this property. |
| `let_fuse` | For an unused binding, keep its effects or apply `discard`. For a single unconditional use, `move` requires an inert binding or prefix. A delayed or conditional use needs an inert binding and capture-free substitution. |
| `beta_reduce_unary_iife`, `beta_reduce_nullary_iife` | `immediate` binds the only argument once. `nullary` distinguishes an omitted argument from a supplied expression of unit type. The literal callee has one value stage. |
| `dead_code_elimination` | `discard` requires successful inert evaluation of the discarded expression. |
| `newtype_identity_elision` | `inverse` uses the round trip law for the same resolved wrapper and projector. Each direction needs its own law. The input expression executes once. |
| `constant_fold` | `branch` selects only the arm determined by the literal Boolean. |

`bounded` composes observation-preserving passes, running the child pass
after a changed sweep. It permits early termination or any finite cap.
For the Rust loop, instantiate the pass list for the current mode and use
the version without match fusion when revisiting children. Child rewrites
need the same result type and lexical environment at every occurrence.
The theorem assumes those local preservation facts. It does not prove
termination of the recursive implementation of each pass.

## Executable correspondence

The [driver](OptimizerExamples.lean) and [native comparison](check_optimization.py)
exercise five unmodified Rust functions on [small expressions](optimizer.rs).
The comparison checks the entire resulting match tree, including arm
order, binder, metadata and all three type identities, on both sides of
the size limit and with each possible overlap in the examples. For
tuples of width two through six it checks every selection and every
purity mask, including the trace of retained operands.

The small expressions supply free names, sizes and purity facts at their
leaves. Establishing those facts on arbitrary input, connecting indexing
to type recovery and checking that other branches of the optimizer use
these rules are separate obligations. The [proof index](../../../PROOFS.md)
distinguishes the Lean results, native comparisons and written mappings.
