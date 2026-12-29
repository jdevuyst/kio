# Typed rewrites and observable effects

The [optimizer](../../../kio-rs/src/pass/optimize.rs) rewrites enriched
expressions before routing. The semantic observation at a fixed expression
type consists of the result or exception, the trace in order and the
resulting heap. Equality holds for every starting heap. For functions,
use observations of subsequent calls with related arguments. Keep the
typing of the entire output tree as a separate obligation. A computation
can produce the right result with a stale annotation that will later
mislead an emitter.

## When evaluation can skip an operand

A function may call an argument. Even if the declaration is pure,
passing a host callback to it can make the call observable. Conversely,
creating a closure that captures a host callback has no immediate effect.
[Purity.lean](Purity.lean) uses two judgments over resolved references.

- The weak judgment rules out a host request while obtaining the value.
  Reading even an unknown parameter and forming a closure qualify.
- The strong judgment also protects later uses of that value provided
  every argument to it satisfies the strong judgment. Both the callee
  and all supplied arguments must pass this test to skip a call.

`free` equates the strong judgment with checking all free executable
references in the modeled forms. An unsupported operation fails this
check even under a binder. `declared` extends the environment with a
checked function. When inspecting its body we may mark a parameter
as safe because any use of the function justified by this argument
will supply a safe value. `untrusted` adds arbitrary inputs, including
host functions, without that mark. For a local binding or a match
payload the mark depends on which judgment established its origin.

`quiet` proceeds by induction on a bound on evaluation depth. It excludes
a first host request at **every** depth, even if the host would never
reply. At a call the callee cannot be a host function. For a closure,
recover its original environment, extend it with the checked argument
and apply the induction hypothesis to its body. A strong pair or sum
gives the corresponding fact for its components. A conditional keeps
the old environment and a sum branch receives the payload.

This result alone would also hold for a diverging local computation.
Use [progress and normalization](../../../specs/formal/normalization.md)
for the well-typed producer. The premise of `inert` says it either
reaches a local value or reaches the first request. A local value
depends on the immutable bindings and has the same representation
on every heap. No constraint is placed on execution after a request.
The theorem eliminates the latter possibility for a weakly checked
expression, supplying exactly the premise of `Operand.sound`. The
result may be a function with effects. `stage` and `ordered` allow the
ready value to move into an arm while preserving all effects of other
producers and of the selected invocation.

For the [explicit term language](../../../specs/formal/normalization.md#returning-a-callback-without-invoking-it),
`delivered` derives termination without a request from typing, the
declarations and the weak test. The [linked example](PurityExamples.lean)
imports a polymorphic function and a callback in a different order from
their installed slots. The machine can return the callback immediately.
Invoking it directly or through the polymorphic function needs a reply.

[Compare](../native/solver.rs) both judgments with the complete
[Rust traversal](../../../kio-rs/src/pass/purity.rs). The driver maps
indices to names, including locals shadowing pure declarations. It
varies local and qualified references, closures, ignored type arguments,
projections and both alternatives of branches. It checks restoration
of the scope after each expression. Change the analysis to trust an
arbitrary callee, callback argument or local initialized by a host
reference. In each case the wrong test approves an expression which
reaches a host request.

The comparison assumes resolved identities and correct classification
of imported declarations. Read a call with several value arguments as
a call on their product, and a type stage as a call with no new host
capability. Packing, projection and nominal field access are local.
Literal conversion and truth testing have the
[host purity requirement](Backend.md#boolean-control-flow). These
premises apply to all emitters that consume the shared result.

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
| `inject_then_match` | `Fusion.inject` binds the payload once and requires the payload type of the selected arm. At index `i`, both views take `i` right steps. A final slot retains the residual tail and an earlier slot takes its left component. Rust checks the index against both widths and requires the same final-slot decision. Otherwise it keeps the typed dispatch intact. |
| `let_fuse` | For an unused binding, keep its effects or apply `discard`. For a single unconditional use, `move` requires an inert binding or prefix. A delayed or conditional use needs an inert binding and capture-free substitution. |
| `beta_reduce_unary_iife`, `beta_reduce_nullary_iife` | `immediate` binds the only argument once. `nullary` distinguishes an omitted argument from a supplied expression of unit type. The literal callee has one value stage. |
| `dead_code_elimination` | `discard` requires successful inert evaluation of the discarded expression. |
| `newtype_identity_elision` | `inverse` uses the round trip law for the same resolved wrapper and projector. Each direction needs its own law. Both uses must have the same type arguments, including the kinds of unused binders. Rust checks that premise in [the type comparison](../../../kio-rs/src/pass/enriched_type.rs). The input expression executes once. |
| `constant_fold` | `branch` selects only the arm determined by the literal Boolean. |

`impossible` shows that when the operand cannot return a value, running
the continuation contributes no effects. Replacing the whole expression
still requires its result type. For example, in a sequence that evaluates
`__absurd__[.](stop())` and then yields a function, the first expression
has type Unit. Substituting it for the sequence would put Unit in the
callee position if the result is applied. The optimizer keeps the
continuation in this case.

`bounded` composes observation-preserving passes, running the child pass
after a changed sweep. It permits early termination or any finite cap.
For the Rust loop, instantiate the pass list for the current mode and use
the version without match fusion when revisiting children. Child rewrites
need the same result type and lexical environment at every occurrence.
The theorem assumes those local preservation facts. It does not prove
termination of the recursive implementation of each pass.

## Executable correspondence

The [driver](OptimizerExamples.lean) and [native comparison](../native/evaluation.rs)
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
