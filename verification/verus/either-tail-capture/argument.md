# Preserving the tail binder during structural recovery

An immediate right continuation has one value parameter and dispatches on that
parameter with saturated `__either__` and two immediate handlers. Flattening
that part of the sum spine replaces the parameter's complete tail value with
the payload of the selected variant. The rewrite may discard the parameter
only if neither handler can read it. The recognized dispatch scrutinee is
consumed by the rewrite. A reference anywhere in either handler, including in
a closure constructed by the handler, must still have its original binder.

[Recognition and lexical scope](../../lean/KioSurface/Backend.md#recognizing-a-continuation)
give the Lean specification of the candidate and the induction on reads
under a binder. The comparison there runs the Rust recognizer, scanner and
memo query together. The Verus contracts below use the individual steps.

For a checked Prime expression, an unqualified value path resolves to the
nearest lexical value binder of its name if one exists. A qualified path, a
type argument, and a type parameter never read that binder. The scan tracks a
name precisely while its nearest lexical binder is a candidate tail. On
ordinary functions, remove all value parameter names for the body and restore
them on return. On a let, inspect the initializer before masking the binder
for the body, then restore it. A nested candidate replaces its parameter's
active entry while scanning both handlers and restores the previous entry
afterward. A sequence visits both children under the same enclosing scope. A
call visits the callee and every value argument.

Induct on the finite Prime expression tree. Child visits preserve their
incoming scope and mark any active candidate reached by a lexical value
path. For a nested recognized dispatch, omitting the scrutinee cannot hide
an enclosing capture. That scrutinee is an unqualified path to the nested
candidate's own parameter. It is the one read that the nested rewrite
replaces. The omitted callee and any packet-building calls are reserved
intrinsics, and type arguments carry no term reads. Every other
value read is visited by the recursive scan.

A capture flag is initialized once per candidate in a scan, before either
handler, then changes only from false to true. A visit to a sibling cannot
reinitialize another candidate because the underlying checked expression is
an owned tree and its nodes have distinct addresses for the duration of a
function's recovery. The memo returns results only for those same live
expressions and is cleared between definitions. A candidate's flag depends
only on lexical resolution of its own parameter inside its handlers. Its
flag therefore agrees whether a scan starts at that continuation or reaches
it from a larger subtree.

In the production guard, a recognized continuation with a sum tail flattens
only when the memo or fresh scan says the binder is unused. Recovering a
capturing continuation as a final arm keeps the binder alive across the
nested dispatch. The separate immediate-handler check preserves when handler
values are evaluated. This argument concerns eliminating lexical value
binders. It leaves the host representation of sums, the validator's type
soundness, and the emitter's preservation of the recovered IR to their own
contracts.

## Staging the three operands

The [staging check](staging.rs) extracts the three argument indices,
purity tests, staging branches and the operands supplied to the collector
from `recover_either`. The [Verus subject](staging.rs.in) operates on
the complete three-value packet of a recognized intrinsic call. A read
of a present value slot becomes an array lookup. The subject keeps the
original decision in `recover_or_stage_call_value` and the push from
`stage_call_value`. It drops spans, represents a recursive result by
its identity and takes each fresh name as an input at the corresponding
staging site. Recursive recovery can allocate additional names. There
is no requirement that the names used here are consecutive.

The postcondition gives the entire let sequence and the operands that
the match uses. A computed scrutinee is staged exactly when at least
one producer requires staging. The left and right producers follow, each
present exactly when its purity test failed. Every staged use refers to
its own binding. A direct scrutinee and the original handlers keep their
respective identities even if two operands are syntactically equal.

`wrap_staged_values` iterates in reverse, wrapping the previous body in
a let at each step. Reading the initializer of the outermost let first
therefore prepends the last remaining binding to the already wrapped
suffix. `fold_order` proves by induction that this yields the original
order followed by the body. The extraction checks the fold direction
and the let fields separately. The connection relies on Rust iterator
semantics, fresh names, [sound purity](../../lean/KioSurface/Optimization.md#when-evaluation-can-skip-an-operand)
and immediacy tests, and preservation
of each recursively recovered operand. A deferred producer must be
observationally pure and total. An invoked handler can still have effects.

The negative checks reverse factory order, skip the scrutinee, read the
wrong slot or purity fact, omit or exchange factories, exchange an arm
binding, invert the immediacy test and evaluate a staged operand again.
Each altered body must fail its own postcondition. The [host
argument](../../lean/KioSurface/Backend.md#recovering-and-emitting-a-match)
continues from the recovered match to the selected call.

## Staging Boolean operands

`recover_conditional` uses the same three-slot postcondition. Read
condition, true producer and false producer for scrutinee, left and
right. The extraction follows the two binding arguments into
`recover_branch_thunk`. Check the three possible invocations separately.

1. A saved binding is called with no arguments. Reusing the source
   expression here would run a producer twice.
2. A nullary literal with no binding supplies its body. A call would
   extend the environment with zero parameters, so recursive recovery
   sees precisely the same enclosing bindings.
3. Otherwise the recovered expression supplies the callee of a nullary
   call. The missing binding requires that producer to be pure and total.

The extractor checks the Rust branches and the nullary test structurally.
The correspondence of each recursive call uses the induction hypothesis
for its proper subexpression.

For `recover_short_circuit` even a literal left operand must have a single
value shared between the test and the result. Only a path can remain
direct. Verus checks the two indices, the sequence of bindings and the
test and both results in `short_circuit_conditional`. For conjunction,
the false result uses the original value and the true result invokes
the right thunk. Disjunction reverses these destinations. Any computed,
effectful right producer is bound after the left and before the test in
both cases. The [Boolean argument](../../lean/KioSurface/Backend.md#boolean-control-flow)
takes these plans through execution.

Four changes to conditionals and five to short-circuit operations must
fail the corresponding postcondition. They change operand selection,
purity, the source of a binding, its use or the polarity of a branch.

## Preserving arm order

The root `__either__` packet supplies the scrutinee, left handler and right
handler in value positions zero, one and two. The nested recognizer checks the
scrutinee is its continuation parameter and reads its two handlers in the
same positions. The extracted nested selection and forwarding are checked
once the packet and parameter are identified. A left injection makes the
original dispatch call that level's left handler on its left payload. On a
right injection, a recognized safe continuation repeats the decision on the
right payload. If recovery
cannot flatten that continuation, the original right handler receives the
whole right payload. Any dispatch within that handler remains separate.

Induct on the structural right payload type. One collector call preserves
the existing arms and appends the result of calling `arm_from_handler`
with the current left handler, optional staging binding and payload type.
A safe continuation contributes its arms in order by induction, with the
smaller structural right child as the new right type. Otherwise the
collector calls `arm_from_handler` with the original right handler,
optional staging binding and unpeeled payload type for its final slot.
Given positional selection, each right injection at a flattened level
advances one slot. A left injection selects the corresponding left slot,
and the final right slot receives the entire remaining payload.

The checked collector calls the extracted memo query. Start with an
empty map. For each live recognized node with an entry, the stored bit
must equal the lexical capture predicate for that node. A hit reads
this bit. On a miss the scan described above records the queried node.
Each resulting recognized entry either retained its value or received
the result of its own scan. Verus proves that either case preserves
the invariant and that the new lookup gives the right answer. Recursive
calls can therefore query other nodes without a new assumption.

The projection records each call to `arm_from_handler`. In production
a staged handler needs no recursive recovery. The remaining cases
recover a unary body, a nullary body for a unit payload, or the handler
expression itself. Each is a strict subtree of the dispatch. By induction
these calls preserve the invariant, though they can populate more
entries. Any two consistent maps give the same answer at the next
query, so the projection can leave the map unchanged for this step.

### From an arm position to its body

Apply the `build_arm` result at each position supplied by the collector.
Only a literal with one checked signature group can supply its body
directly. One value parameter supplies the name and body to `as_unary_fn`.
An empty list supplies the body to `as_nullary_fn`. These cases are
disjoint. Each additional empty group requires another invocation even
though it contributes no parameters. The general call path keeps those
groups on the literal and consumes only the first group.
Project the next fresh name at this arm to an arbitrary unused identifier.
The source generates it from the reserved prefix and the function's
counter. The argument requires the counter to fit and the name to be
distinct from all enclosing and staged binders.

The extracted constructors preserve four cases.

- A staged handler takes priority over either literal shape. Apply the
  saved function to the new parameter. There is no second recovery of
  the handler.
- For a unary literal, recover its body once under the extended local
  stack. The arm binds that same parameter.
- With a unit payload and a nullary literal, recover the body once in
  the original scope. The new parameter is unused.
- Otherwise recover the whole handler once and apply its result to the
  new parameter.

Verus checks the stack at the recursive call and on return, along with
the callee, argument and binder identities. The child result is labeled
by the expression being recovered. By induction on that strict subtree
it has the child's meaning in the recorded scope. A recovered local
path reads the staged function or payload because the corresponding
binder is still in scope and the new parameter is fresh. These are the
same operations as applying the original handler to the selected value.
The source location and trivia fields do not participate in this
argument. The enclosing match still supplies the payload type through
its scrutinee. The staging and emission arguments cover when the
handler runs and which native branch is taken.
