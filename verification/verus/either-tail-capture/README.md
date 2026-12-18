# Structural recovery tail-capture certificate

The [scope argument](argument.md) concerns one transformation in
[`structural_recovery.rs`](../../../kio-rs/src/pass/structural_recovery.rs).
It justifies dropping the complete right-tail value from an immediate
`__either__` continuation when its handlers have no reference to that binder.
The [arm-order argument](argument.md#preserving-arm-order) relates the
recovered sequence of handlers to the original injection path.

Run `check.sh` with `VERUS` pointing to the project-pinned verifier and
`TMPDIR` set to a writable temporary directory. The subject uses Python 3 and
creates its verification inputs in temporary storage. It compiles no
repository Cargo target.

## Mechanically checked claims

The checked routines take the production branch statements from the live
source. They establish the following properties in the abstract name and
identity model.

- An unqualified value path marks exactly the active tail it refers to.
- The callee and value-argument transfer visit the intended child in the
  incoming scope. A type argument causes no visit.
- A let initializer sees the incoming scope. Its body sees the scope without
  the let name. A sequence gives both children the incoming scope.
- The ordinary function body sees value parameters masked. The nested
  candidate gives both handlers the candidate parameter's binding, and
  its capture bit is the union of their observations.
- These branches restore the incoming scope on normal return. A cached or
  fresh query supplies the intended Boolean under the memo and scan
  contracts, and the final selector requires both the correct shape and
  an unused binder before accepting flattening.
- For an admitted continuation packet, the extracted handler reads select
  value positions one and two. The immediate-continuation check forwards
  those handlers in that order with the original parameter when both
  handlers are immediate.
- The extracted recursive collector extends any existing prefix with the
  right spine's ordered sequence of arguments to `arm_from_handler`. The
  projection records each handler, optional staging binding and payload
  type at its output arm position. Recursion decreases the right payload type.

The negative checks edit the production text before extracting it. They
remove the final capture guard, miss a path observation, omit the right
handler, mask the let initializer, incorrectly expose a function parameter,
and negate the answer on a memo hit or miss. Another control returns the
correct bit and corrupts the entry for the next query. The selection controls
swap the two packet positions and reverse the immediate-continuation
forwarding. The collector controls swap nested handlers and give the
terminal right arm the left payload type. Each must fail a proof in
the associated function.
An unrelated verifier error does not satisfy this check.

## Recovering the payload type at the emitter

The collector records which type belongs to each arm. An emitter can
also need to recover that type from the scrutinee, arm position and
actual number of arms. These two views must agree even when the last
arm consumes a sum. For example, with three arms on `A | B | C | D`,
position two receives `C | D`.

The [slot proof](slots.rs.in) checks the loop and return paths extracted
from [`right_spine_sum_slot_for_arity`](../../../kio-rs/src/ast.rs).
The specification removes the first alternative and decreases the
remaining arity on each right step. At arity one the remaining type
is the answer. An out-of-range position or missing required sum yields
no type. The lookup only traverses the requested path. The caller must
establish that the complete set of arms fits the scrutinee.

The extraction checks the signature, names the unused loop counter and
adds an invariant relating the original request to the remaining one.
It retains both children of each sum. Every other constructor maps to an
opaque leaf because this lookup can only return it unchanged or fail to
split it. The proof checks structural equality under this projection,
not pointer identity. Tags, spans and type phases are outside the model.
Four controls admit an out-of-range arm, reset the cursor to the
root, discard the final type or
return a whole sum in place of its left child. Each must fail the
corresponding loop invariant or postcondition.

See the [emitter mapping](../../lean/KioSurface/Backend.md#recovering-and-emitting-a-match)
for the callers and the independent check of payload values.

## Correspondence and remaining proof obligations

The extraction adapts Rust let chains to nested conditions and reference
patterns to dereference bindings. The isolated capture selector observes
only the Boolean decision. The collector proof runs the extracted
memo query, arm construction, append and recursive call statements
against a projected accumulator.
It projects singleton segments, value versus type arguments, and sum types
to the corresponding small Rust types in `guard.rs`. There is no separate
implementation of the visitor. The source digests fence the scanner,
selector, packet recognition and function-local lifecycle, including code
reviewed by the written argument. A digest update requires checking that the
proof still corresponds to those source regions.

The proof uses these contracts at the boundary between the production code
and the abstract checks.

- **Names and identities.** Name IDs preserve exact string equality.
  Node IDs preserve equality of addresses of stationary live Prime
  expressions, distinct across nodes in the current owned tree.
  This proof does not verify address uniqueness, Rust lifetimes, or the
  validator's lexical-resolution rules. Production resolves ordinary local
  paths in [routing](../../../kio-rs/src/pass/route.rs).
- **Capture map.** The proof requires a well-formed map on entry and
  establishes that it stays well formed after each local step. The
  production scan starts with an empty memo. It only reads the memo and
  inserts flags keyed by stable node addresses. Neither the key nor its
  hash changes while stored. The child and fresh-scan contracts carry this
  property through the same induction as the capture flags.
- **Map and iterator operations.** The adapters use native `HashMap`
  operations. Their contracts specify lookup, removal, insertion, and
  restoring the removed entries via `extend`. The ordinary function's
  production iterator is extracted as a whole. Its contract assumes that
  it masks exactly the value parameter names and saves the removed entries.
  Duplicate names can remove a given entry only once. The call loop's
  production control structure is checked by extraction. The proof of the
  per-argument transfer uses the ordinary iteration contract to account
  for every argument in order.
- **Recursive descent and selection.** Child contracts assume that
  the lexical traversal restores its state and records the child's
  semantic observations. The written induction discharges this use of
  child facts at strictly smaller expressions. The continuation projection
  starts after the unary binder, intrinsic classification and scrutinee
  checks. The reviewed source justifies these checks and the immediacy
  predicate. The value slice projects the classified packet. The extracted
  slot reads and forwarding are checked against independent indices in
  that slice. The root packet is reviewed separately in the source.
- **Arm construction.** The collector proof records arguments to
  `arm_from_handler` under the existing recognition and capture contracts.
  [Arm construction](argument.md#from-an-arm-position-to-its-body)
  then checks the extracted `arm_from_handler` statements for any such
  arguments. Its controls redirect a staged call, pop a binding too
  early or leave it in scope, change the unit test and recover a
  computed handler twice. Classification of literals, fresh names
  and recursive recovery of each child have separate arguments.
- **Memo lifetime.** Verus checks that the empty map is consistent
  and that the collector preserves the correctness of all recognized
  entries still in the map. The scan must populate
  the requested row and either retain or correctly compute each surviving
  recognized entry. The [written argument](argument.md) establishes
  those facts, node identity, clearing between definitions and the effect
  of recursive arm construction on the map.

The [captured-tail golden](../../../test-data/goldens/00_success/exec_either_captured_tail/)
observes the source-level behavior. The unfixed shared pass emitted a JS
program with a missing binder while the unchanged dynamic Prime program
returned all expected values. The repair at `8c9440641d`, tested in integration revision `fb1ec859c2`, passed that golden
and the [eager handler control](../../../test-data/goldens/00_success/exec_handler_factory_order/)
across all eight host backends through both compilers, plus dynamic Prime.
These executions check the production integration independently of the
Verus projection.
