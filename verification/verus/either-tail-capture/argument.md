# Preserving the tail binder during structural recovery

An immediate right continuation has one value parameter and dispatches on that
parameter with saturated `__either__` and two immediate handlers. Flattening
that part of the sum spine replaces the parameter's complete tail value with
the payload of the selected variant. The rewrite may discard the parameter
only if neither handler can read it. The recognized dispatch scrutinee is
consumed by the rewrite. A reference anywhere in either handler, including in
a closure constructed by the handler, must still have its original binder.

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

The checked collector uses the scope and capture decision as a premise.
The source correspondence for `arm_from_handler` relates the verified
arguments to the parameter, body and metadata it returns. A staged handler
is applied through its binding. A literal arm retains its body and parameter
scope, and a computed handler is applied to the payload. The enclosing
match's scrutinee type carries the sum shape used for positional selection.
Handler-body reconstruction, evaluation order, downstream routing and
the host's positional selection are separate from the collector theorem.
