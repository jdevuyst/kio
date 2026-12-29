# Termination of bounded macro evaluation

**Theorem (language semantics).** In a well-formed compile-time environment, evaluation of a well-typed macro implementation on finite admitted inputs produces a result at its declared type or a specified compile-time error in finitely many evaluation steps. The result may itself contain a closure. The theorem covers the implementation action, including its ordinary helpers and calls of `__structural_recur__`. Validation of the returned recipe and the scheduling of other elaboration actions have separate arguments. [Macro calls](elaboration.md#74-macro-calls) · [Surface decidability](elaboration.md#10-decidability)

An admitted input is a value available at this phase under the declared primitive environment. Reflected types, checked terms, fill capabilities and data must satisfy their usual representation and scope conditions. At function type the premise is **computability**: applying the value to any computable argument finishes with a computable result or a specified fault. This premise follows from the typing induction for closures built by the language. Finite bytes alone would give no such guarantee for an arbitrary external callback.

## The recursive helper

Let `I(f)` and `D(f)` be the initial and recursive partial measurements. A fresh call with `I(f) = b` invokes the step with a callback saving the step, root `b` and current `b`. On a callback with saved current `c`, a recursive application succeeds exactly when `D(f′) = d`, `d < c` and `d < b`. It invokes the saved step with current `d`. A missing measurement or failed bound signals Totality. If both bounds fail, the current-bound diagnostic takes precedence. The model checks both bounds even for independently supplied inconsistent limits. [Measurement and operation state](../../kio-rs/src/normalization/structural_recursion.rs) · [Evaluator dispatch](../../kio-rs/src/normalization/execution.rs)

For each natural `n ≥ c`, the finite unfolding `Aₙ` agrees with this saved callback computation, at every result type. At index zero, no natural can be smaller than the current measure zero. At index `n+1`, a successful edge can use the preceding unfolding because `d < c ≤ n+1` implies `d ≤ n`. Illegal edges produce the same fault on both sides. Equality of the callbacks on all next fuels and states gives equality when passed to the same step, even when the step returns a function. This is `approx_eq_invoke`. Induction on the same index shows a computable step produces a computable result at each unfolding, giving `computesEnter` for a fresh invocation. [Lean iterator and fault semantics](../../verification/lean/KioSurface/StructuralRecursion.lean)

The induction on a program that uses the helper is separate from this induction on the index. At a helper expression, the typing induction first supplies computable fuel, state and a computable step. The iterator lemma then applies. The step may contain a fresh helper at any initial measure. An outer callback in the inner state retains its own bounds. Siblings can each call the same saved callback, and a returned closure can call it after the creating helper returns. No global nesting bound or total-call bound is needed. `Programs.fundamental` checks this composition for a typed higher-order language with variables, abstractions, application, products, projections and the helper at arbitrary modeled types. Its arrow clause applies to every computable input. Other Kio types can be supplied as interpreted atoms, with their candidate and typed fault neutral. The generalization to Kio's polymorphic and recursive types uses the written [candidate argument](prime.md#5-strong-normalization). [Lean typing induction](../../verification/lean/KioSurface/StructuralPrograms.lean)

## From Rust values to the two measures

[`Fuel.stack_correct`](../../verification/lean/KioSurface/Fuel.lean) proves the
work-list algorithm against a recursive sum on finite trees. With initial
subtotal `a` and pending forest `xs`, the answer is the mathematical sum
of `a` and the weights in `xs` if every observation succeeds and the sum
fits. The limit is a parameter. Removing a branch and pushing its children
strictly decreases the total size of the remaining trees, even if the stack
gets longer. Concatenation adds the weights of the children and the remaining
forest. Nonnegative contributions make overflow at any intermediate step
equivalent to overflow of the final sum on measurable inputs.

The [value walker](../../kio-rs/src/normalization/structural_recursion.rs)
starts with a single root. Its stack stores the next item last. Reversing
the children before pushing them makes their visitation order the same as
the model's head-first list. Each iteration removes that item, then either
returns failure or adds the following contribution.

| Input | Entry | Callback |
| --- | --- | --- |
| Scalar, name, variable, checked term or recipe | 1 | 1 |
| Reflected arity `n` | `n + 1` if representable | Same |
| Ordinary data | 1 plus its fields | Same |
| Reflected or projected type in a data field | 1 without opening it | Same |
| Direct reflected type | Count the unfolded nodes. Count a supplied neutral head as one and skip its arguments. | Require the complete count. |
| Direct projected type | Reject an unresolved root. Skip unresolved subtrees under a known root. | Reject any unresolved subtree. |
| Closure, primitive, residual, incomplete observation, fill capability or structural helper identity | Unavailable | Unavailable |

Two different forms of missing information explain the distinction.
A supplied neutral type constructor can discard every argument, but its
result has at least one node. In the [alias walker](../../kio-rs/src/pass/typecheck_core/aliases.rs),
`materialized_node_measure` first follows formal and transparent alias
redirects. It tests a bare head against the supplied neutral bindings
and the current protection context. A binder with the same name protects
the local occurrence. Known heads contribute one and enqueue their actual
children, including the arguments accumulated across redirects. Alias
expansion is finite by acyclicity of transparent definitions. A substituted
argument retains its caller's context. Equivalently, expand the finite
argument trees first, then substitute into a body whose aliases are earlier
in dependency order. Nominal occurrences stop expansion.

[Alias expansion](../../verification/lean/KioSurface/AliasExpansion.lean)
makes the termination argument precise for resolved, kinded inputs.
Number transparent declarations in dependency order. A captured argument
can itself contain a later declaration. Simply counting down the current
declaration number would therefore give the wrong induction.

Instead, a view at base kind must produce a finite measurement tree.
At an arrow kind it must also do so after receiving any computable
argument, with the corresponding requirement at the result kind.
The application rule pushes an argument with its environment. Looking up
a formal restores that argument's context. A saturated alias enters the
body with exactly its parameters and passes any suffix to its result.
Induction over the unsupplied parameters proves this property for an
alias given the property for its body. Induction over syntax and then
the declaration order discharges the body premise (`termination`).
A prefix in this proof is an intermediate application. The
[alias reference rule](prime.md) still requires the full declared arity
at a source occurrence. A saturated alias can return a higher-kinded head.

The observer erases rigid names and treats each structural node as
a rigid head applied to its children. A universal binder protects its
resolved occurrences as rigid. A supplied neutral head instead stops
the measurement. The observer is deterministic, succeeds at all
sufficiently large depths and always gives the unique expansion
(`sound`, `eventually`, `stable`). The depth parameter belongs only
to the executable comparison. The theorem supplies a bound for each
input. The resulting tree feeds the bounded stack calculation (`reflected`).

An import or an independent definition can change the positions of
aliases in dependency order. [Relocation](../../verification/lean/KioSurface/AliasRelocation.lean)
maps each existing alias to a position holding the same declaration
with all alias references updated. Formal indices stay local to their
declaration. A saved argument can come from another module, so its
environment must move with it. Induction on expansion and its child
derivations gives the same tree (`expansion`). In particular, mapping
a list of arguments commutes with splitting off the formals. The
original typing derivation suffices to recover both the tree and the
bounded measure in either mode (`preserved`).

[The compiler comparison](../../verification/lean/frontends/aliases.rs)
tries each of eight local types as both initial and recursive fuel. It
also tests twelve expressions across modules, before and after adding
declarations and an import and changing the order of independent types.
For example, the caller's `T` has five nodes, the provider's `T` three,
and the bound `T` in `[T] T -> T` one per occurrence. Inside that binder
`ext.T` still has three. The checker compares the descent verdict and, on
rejection, the exact initial, current and proposed measures. The proof
uses positions to model resolved identities. The Rust resolver supplies
the scoped definitions, formal indices and protected heads.

The [reflected-type proof](../../verification/verus/structural-fuel/aliases.rs.in)
checks the nested loops of `materialized_node_measure`. Use one node per
occurrence of a view in its binding context. A redirection costs a visit
and contributes no weight. At an application, count the arguments written
at the head followed by the ones supplied through redirections. A supplied
neutral stops this traversal. Its status depends on all four tests in the
Rust loop, including whether a local binder hides the ambient binding.
An inferred hole fails in both modes. An ordinary reflected goal counts its
arguments, unlike a projected hole. The inner loop consumes a redirection
or returns control with strictly less remaining work for the outer loop.

The materializer supplies the resolved head, binding information and
child views. Each argument view holds its original context. When following
a formal, Rust keeps the bound view's arguments first, then the arguments
written at this use, then the remaining arguments of the enclosing
application. An alias takes its declared number of arguments from the
front and passes any excess to its body. In the body, its own parameters
replace the caller's bindings. The body starts without the caller's
ambient names. Following a parameter restores the argument's saved context.
Entering a universal binder protects its name in that body. This accounts
for capture without having to print renamed binders. It relies on resolving
each head in the correct module and on well-scoped input.

[Lean](../../verification/lean/KioSurface/AliasArguments.lean) checks the
argument order for arbitrary trees of view identities. Each concatenation
stores the sum of its child lengths. When splitting inside the left child,
save the right sibling. When descending right, consume the entire left
child first. Reattaching saved siblings from the inside out reconstructs
the exact suffix. `bind_exact` shows that an applicable alias gets the
declared number of arguments and that appending the suffix recovers the
original sequence, including repeated views. This assumes representable
lengths. In Rust, new concatenations refer to older nodes. The zero ID
and concatenation with an empty sequence preserve the same list.
[The comparison](../../verification/lean/KioSurface/arguments.rs) calls
the extracted Rust construction, collection and split methods at every
cut of 441 trees. It also checks the original after each split.

A projected type instead has an authenticated structural carrier. In
[`projected_type_measure`](../../kio-rs/src/pass/typecheck_core/apply/fills.rs)
a nested `Goal` or `Infer` contributes zero at entry, including any arguments.
Thus a product with one unit child and one hole starts at two, but cannot
be supplied to the callback. A complete child can be supplied on its own.
A data wrapper around the same handle has weight two in either mode.

`Fuel.exact_entry` proves that a successful recursive reading gives the same
entry reading. `Fuel.accepts` instantiates the callback theorem with both
algorithms. A recursive edge is accepted exactly when the complete sum fits
and is strictly below both saved bounds. In [the evaluator](../../kio-rs/src/normalization/execution.rs)
the successful branch retains the root and step, sets the current measure
to that sum and schedules the handler. The rejected branch records a fault.
The proof of `computesEnter` applies with `Fuel.valueMeasures` at the target's
word limit, including when a saved callback outlives its original invocation.

### What runs against the implementation

[Verus](../../verification/verus/structural-fuel/check.rs) checks the
extracted value, projected-type and reflected-type loops against recursive definitions
for arbitrary finite inputs. At each loop head the weight already counted
plus the weight of the pending trees must give the original answer.
A blocked subtree or a sum above `usize::MAX` makes that answer unavailable.
The number of visits remaining strictly decreases even when a hole
contributes zero. For a shared child, count one occurrence per incoming
edge. The proof also checks both entry points, the representable arity
successor and the callback filter. The mathematical successor of the next
measure must fit under the smaller saved bound.

The [verification subject](../../verification/verus/structural-fuel/fuel.rs.in)
retains the constructors, their relevant children and the data guards.
It assumes the evaluator supplies finite values, the data accessors report
the indicated fields and the projection selects its authenticated carrier.
The reduced compiler uses the subset without projected values or fills.
The value loop accepts either reading from the separate reflected-type
proof. The extraction expands the standard reverse iterators into
checked loops and `Option::filter` into its two cases. The extraction checks
the constructor inventories. Negative controls drop fields and arguments,
miscount holes, open a nested handle, use entry rules on a recursive edge,
ignore a redirection or local binder, lose weight or weaken either bound.

The [comparison](../../verification/lean/native/fuel.rs) compiles
the actual value and projected-type walkers with small observation fixtures.
[Lean](../../verification/lean/KioSurface/FuelExamples.lean) supplies 34
inputs including the largest representable measure and its successor, all
single-field wrappers and all ordered field pairs. Each row compares both
readings and four pairs of bounds. The fixture supplies the result of ordinary
reflected-type resolution. It does not emulate alias expansion. The Rust
tests for `neutral_fuel_tests`, `reflected_fuel_measure_materializes_package_qualified_aliases`
and `projected_fuel_measure_uses_the_authenticated_structural_carrier` exercise
the actual resolver and carriers. The mapping from a resolved handle to
its observations and the correspondence of the two formal representations
still require the arguments above.

### Passing the measured bounds to the next call

A correct measurement alone would still allow a faulty evaluator to
give a callback its parent's bound. The Verus check follows both
paths in [the evaluator](../../kio-rs/src/normalization/execution.rs)
through construction of the task that will invoke the step.

- On entry the callback carries the initial measure in **both** slots.
- When a saved callback receives fuel and state, its own two bounds
  govern the call, independently of any other active helper. On success
  it passes on the same root bound and replaces the current bound with
  the measured value, strictly smaller than both saved bounds.
- Each successful path schedules the same step with three arguments
  in order, the new callback, the supplied fuel and the supplied state.
  An unavailable measure or a failed descent schedules no step.

The extraction represents a step and its cloned handles by one identity.
It reads the three array positions as a tuple and observes the task
passed to the queue. For a recursive call it starts with a successfully
unpacked pair. The Rust tests for structural recursion exercise packed
and separate arguments, shared handle identity, nested helpers and
rejected calls. Cache activity, unwinding and fault reporting are
outside this task construction proof.

## Other primitive operations

The primitive cases of that typing induction have the following termination arguments. Each concerns one invocation on finite, authenticated inputs. [Primitive inventory](../../kio-rs/src/comptime.rs)

| Operations | Reason evaluation finishes |
| --- | --- |
| Core constructors, eliminators and ordinary helpers | The core computability argument is closed under term and type substitution. Calling a supplied handler uses its arrow premise. At an opaque sum, symbolic splitting applies both handlers to computable fresh neutrals. Distribution over an existing case tree visits its finite pre-existing branches. |
| Type construction, observation, equality, substitution, display and host-converter lookup | These operations traverse finite syntax, bindings and declaration tables. Transparent aliases expand in an acyclic alias graph, with finite substitution for parameters. Unfolding stops at nominal identities. A required observation of unresolved information raises the specified error. A direct initial measure can use a lower bound for a known outer structure, while the recursive measure requires the specified complete observation. Inside data a reflected type counts as one. Measurements run no user callbacks. |
| Product, sum, argument, parameter-arity, arity and forall-prefix folds | Extraction consumes the finite unfolded spine, argument list, binder prefix or arity count. Each callback receives an item or performs one counted step. Its returned accumulator cannot extend the input. Induction on the remaining list or count, using callback computability, gives termination. Lean checks the finite-list composition lemma `computesFold`. [Fold extraction](../../kio-rs/src/normalization/execution/reflection.rs) |
| Reflected term construction, type binders, conditionals and intrinsic builders | A builder either constructs/checks finite syntax or invokes a fixed finite number of computable callbacks with fresh scoped handles. For example, a function builder assembles the parameter packet before calling the body builder. An ordinary conditional invokes its selected branch. A returned checked-term recipe represents object code and its construction does not execute a host call. [Binder callbacks](../../kio-rs/src/normalization/execution/callback.rs) |
| Fills, specialization and diagnostics | Appending a fill extends a finite immutable transcript. Specialization traverses finite types and constructs a recipe. Neither operation retries the macro or waits on the solver. Display and concatenation consume finite inputs. Rejection constructors build finite checked values. The surrounding validation interprets the returned recipe. [Fill and specialization rules](elaboration.md#74-macro-calls) |

The [primitive inventory](../../verification/lean/KioSurface/inventory.rs)
is compiled against the production `ComptimeBuiltin` enum. Its exhaustive
match separates type names, finite operations, binder and branch builders,
conditional thunks, folds and structural recursion. The
[comparison](../../verification/lean/native/fuel.rs) compiles
the evaluator's dispatch predicates and tests them on every variant.
For example, only the binder guard should select `TermLet`.
If it also matches a fold, an earlier return can hide the overlap when
running a program. Checking each guard separately exposes it. The Boolean
guard in branch preparation determines which branch operations need only
one body. Both fold paths must agree with the catalogue's fold predicate.

The callback counts bound direct applications in one attempt. Nested
work uses the computability premise of the callback. A compiled operation with a proof expression can make
a second attempt as explained below.
[Binder construction](../../kio-rs/src/normalization/execution/callback.rs)
invokes at most one body. [Branch construction](../../kio-rs/src/normalization/execution/branch_callback.rs)
finishes a Boolean operation after the right body, and a conditional or
either after the two branch bodies. In contrast, `ComptimeIfThenElse`
executes just the selected thunk. For counted folds, `FoldItems::next`
decrements a positive count or consumes one existing iterator entry.
A zero count ends the fold. The universal-prefix fold also returns the
untouched suffix. The callback cannot replace the iterator.

### Locating a rejected input

`__macro_error__` packages a finite message. `__macro_error_at__` can also
select an input of the current call. Start at its finite checked term with
an empty stack of product selectors.

- At a projection, push its left or right selector and visit the operand.
- At a checked pair with a pending selector, pop it and visit the chosen
  child. There is no need to inspect the other child.
- At an input quotation, return its slot and the remaining selectors in
  order from that input toward the component. Otherwise stop with no input
  selected. This includes a pair with no pending selector.

Each transition goes to a proper subterm, even when the selector stack grows.
No step evaluates the quotation, inspects an unresolved type, runs a callback
or resumes inference. The result adds at most a finite path to the message.
The checked term retains its usual atomic weight for structural recursion.

For a returned rejection, the compiler [locates the selected input](../diagnostics.md#macro-rejections)
in the current call. Each step through a written product consumes a selector.
At a computed product, stop at the expression supplying that product. With
no corresponding input, use the invocation. This finite source walk happens
outside evaluation. A [reused rejection](../../verification/lean/KioSurface/MacroReuse.md)
carries the same relative selection as a fresh one. The caller supplies
its own spelling and source positions in either case.

### Branch callbacks and residual expressions

The [continuation check](../../verification/verus/structural-fuel/branches.rs)
extracts `Finish` and the match in `Finish::resume`. Its
[Verus condition](../../verification/verus/structural-fuel/branches.rs.in)
uses distinct identities for operands, names and types when they differ.
The proof treats the checked-term test, type comparison and authentication
of a projected callback result as independent Boolean inputs.
The final observation is the ordered packet supplied to a constructor.
The proof stops before that constructor checks or builds the term.

Consider the state just before invoking a handler. Give it weight two
when both handlers are outstanding, one otherwise. Inspect `prepare`
after the packet-length check.

- A Boolean builder needs one right body. Its return finishes the attempt.
- A conditional starts with an empty left slot. A direct builder can
  reject the first body. Otherwise the return fills the slot, and the
  second call takes no argument. Its result follows the saved body.
- An ordinary sum builder starts with neither left body nor right binder.
  A failed check ends the attempt. On success the first return saves the
  body and a fresh right binder together. The right handler receives the
  corresponding payload. The second return uses that binder and retains
  both bodies in left-to-right order. Either handler can return a term
  captured from the macro invocation. Its type is checked when the
  completed term is checked against the resolved arguments.
- A projected sum builder starts with a prepared right payload and no
  left body. The first return exchanges the payload for the body and
  passes the payload to the right handler. Exactly one slot is occupied
  at each call. Consequently the invalid combination is unreachable.

Verus checks the result of each transition and that every `Next`
preserves these invariants and reduces the weight by one. This includes
the early exits. The frame check follows the use of handler zero at
entry and handler one on resumption. While evaluating a handler, nested
calls push their own frames above this one. By the arrow premise they
finish or report a fault. Returning therefore consumes precisely the
saved frame. Eight negative controls change a check, a saved slot or
the argument to the next handler. Each must fail a postcondition.

There are two further steps to account for in the
[evaluator](../../kio-rs/src/normalization/execution.rs).

1. If a compiled builder cannot produce a result, `finish_callback`
   constructs a residual application. `DirectResidual` evaluates one
   handler *expression* and possibly a second, clearing the right slot
   before doing so. It never applies either handler. The compiler's
   [direct forms](../../kio-rs/src/normalization.rs) require these operands
   to be obvious values. In particular, evaluating a function literal
   here constructs a closure without entering its body. With a value
   packet the evaluator already has the operands.
2. A handler can capture a projected term even when the header contains
   only ordinary values. A compiled binder or branch with a marked proof
   therefore evaluates the proof, the header operands and the handler
   expressions in order and calls `reflect` once. An ordinary callback
   uses its direct form once. Neither route retries the handler. A
   two-branch builder applies at most two handlers.

For other operations `ProofedReflection` saves one `Proofed` frame.
After the direct child returns, only a residual headed by the same
primitive with a projected operand can trigger `ProofRetry`. The frame
has already been popped. Its replacement evaluates the proof child
and calls `reflect` on values, without installing a new retry frame.

`proofed_reflection_keeps_the_ordinary_direct_fast_path` checks the
ordinary path. `proofed_compiled_term_type_fn_accepts_a_projected_callback`
checks a capture, and `nested_proofed_binders_run_each_handler_once`
counts the work for nested callbacks.

### Fold inputs and callbacks

[Extraction](../../verification/lean/KioSurface/Extraction.lean) starts with
a finite view after alias unfolding and authentication of the projection.
A spine consumes one left child and continues down the right. A universal
prefix consumes one variable and returns the first non-binder as the
remainder. A path supplies its arguments in order. The identity of a child
includes its binding context. An unknown head blocks a query only when
the query inspects that head. In particular, collecting the arguments of
a known path does not inspect their heads.

Induction on the view proves agreement of the accumulating walk with the
recursive specification for every starting prefix. Each continuation
descends to a strict subview. On success the callback trace therefore
visits exactly the specified identities in order (`completes`).
[The comparison](../../verification/lean/native/evaluation.rs)
runs both Rust extractors on 1,456 views with distinct identities, mixing
products, sums and binders above blocked heads, atoms and paths. It
supplies the observations at each node. A neutral binding and an
unresolved projected head exercise the two ways to block a query.
The production functions must obtain those views from their own scopes.

[The fold proof](../../verification/lean/KioSurface/Fold.lean) separates
extraction from invocation. A cursor represents either an ordered list of
values or a count of calls with just the accumulator. Removing the next
input shortens that sequence by exactly one (`cursor`). Each return resumes
the saved cursor. A handler may perform nested work or raise a fault, but
it cannot replace that cursor. Induction on the remaining length shows
that the accumulator and first fault agree with `foldInputs`, including a
fault recorded before entry (`agrees`). If evaluation returns, the trace
contains every input in order (`order`). If every call on a computable
accumulator returns a computable accumulator, the loop returns after
exactly the specified number of direct callbacks (`total`).

[The comparison](../../verification/lean/native/evaluation.rs) compiles
the extracted Rust iterator, initial and resumed calls, suffix frame and
first-fault recorder. The driver supplies a fixed handler and checks each
argument packet, final value, saved suffix, first fault and stack balance.
It runs all lists of up to six items from a four-element alphabet with
and without a suffix, and counts through 32. Each runs with an empty
fault slot and with a fault already recorded. This tests the continuation
logic after extraction. The computability of each callback body comes
from the premise on its function type.

These are written arguments about the production paths. The inventory
checks dispatch by primitive identity. It assumes the extracted guards
control the corresponding calls. The [evaluator tests](../../kio-rs/src/normalization.rs)
compare specialized instructions with generic dispatch on valid and invalid
operands. The proof for a handler must also account for its body, including
what it schedules when observations are missing.

The Lean proofs establish the stack, fold and callback results. They
assume finite authenticated observations, computable callbacks and enough
resources to represent the inputs and intermediate structures.

### The arity bound

Follow one reflected arity through a computation. Start at zero, a
declared kind or the input supplied by the caller. Let `a` be that
initial count and `s` the number of successor calls in the history of
this particular value. A sufficient bound is `a + s ≤ usize::MAX` in
natural arithmetic. It applies to intermediate values even if the final
result would fit after some arguments have been consumed.

- A declared parameter count comes from finite syntax. A bound variable
  introduced by a builder inherits its supplied arity. Viewing the binder,
  saving a callback, reusing an earlier result or passing through a fold
  preserves that history. When a result selects one of two values,
  follow the selected input. No operation adds their arities together.
- Applying a constructor to arguments can only lower its remaining
  count. The reflected variable path uses saturating subtraction.
  A successor increments the count by exactly one. Induction over these
  changes proves the bound at each step, including the last increment.
  [The Lean proof](../../verification/lean/KioSurface/Operation.lean)
  gives agreement with natural arithmetic under this bound (`sufficient`).
  Without a decrease, all increments fit exactly up to the bound (`tight`
  checks the last possible count).
- The [Rust implementation](../../kio-rs/src/normalization.rs) uses plain
  addition. On an internal input of `usize::MAX` an additional successor
  panics with overflow checking or wraps to zero without it. The result
  above assumes representable intermediate arities. Finiteness alone
  gives no machine bound. The [structural measure](../../kio-rs/src/normalization/structural_recursion.rs)
  checks its own additions and can return an unavailable measurement.

[Verus](../../verification/verus/structural-fuel/check.rs) checks the
increment under its bound and the evaluator's subtraction for all operand
sizes. After unfolding a reflected type, only a path with one segment can
refer to a local variable. If the environment binds it, applying `k`
arguments to an arity `n` leaves `max(n − k, 0)`. Otherwise the evaluator
uses the first binder's arity for a universal type and zero otherwise.
A qualified path cannot pick up a same-spelled binder. Ordinary macros
and `impl(fills)` use this same calculation. For the latter, the outer
constructor must already be known and the binding comes from the
scope attached to the observed type.

The extraction checks the shape of the path guard, translates a
one-element slice pattern to a length test and retains the Rust arithmetic.
It takes the result of unfolding, lookup and canonical kind inspection as
inputs. The Rust test `reflected_arity_consumes_arguments_of_the_open_binder_only`
opens a two-argument binder and observes the arity before and after
application, including a qualified name that must use the fallback.

## Faults and checking the proof

An evaluated descent fault yields a typed neutral internally. Strict evaluation threads the first fault through later computations, including a continuation that discards its input. The outer operation reports that first fault. Starting the next operation clears it. Constructing an uncalled closure does not evaluate its body. An equivalence probe that does apply a closure participates in its own enclosing operation. In Lean, `bind` preserves the first recorded fault while allowing later work, `firstFault` proves the public observation, and `None` at the computation level denotes divergence. Neutral computations at bottom remain admissible even though bottom has no closed introduction value. [Fault observation](equiv.md#27-structural-recursion-totality-faults)

[Operation.lean](../../verification/lean/KioSurface/Operation.lean)
compares a complete history with the single fault slot in the evaluator.
The invariant after each event is the first entry of the history, or
no fault if it is empty. Entering a nested operation leaves the slot
intact. Only the outermost finish reports it. Dropping that outer guard
clears the slot even on unwinding. The proof treats the order of map
updates under the lock as the sequence of events. Filtering the sequence
by thread gives exactly that thread's final frame (`isolation`).

[The comparison](../../verification/lean/native/evaluation.rs)
uses the Rust map and operation guards, with distinct small values for
results and faults. Each of the 15,625 six-event sequences runs through
both finish methods. A request to close an empty stack does nothing in
the harness. An actual guard is consumed exactly once. A second thread
records and returns its own error while the first operation is live.
The argument assumes properly nested guards, successful lock operations
and representable depths. It concerns the order of recording errors.
Individual primitive rules determine when an error must be recorded.

Run `kio-ci test run verify-proofs` for the combined Lean, Rust and Verus checks. Run `sh verification/lean/check.sh --model-only` from the repository root with the [pinned Lean](../../verification/lean/lean-toolchain) on `PATH`. The driver checks the listed theorem axioms and evaluates a returned callback, sibling calls from a larger inner root, distinct entry and recursive measurements, and both bounds. The suite also rejects mutations that substitute the entry measurement on a callback or let a later fault win. The production corpus separately exercises escaped callbacks, siblings and nested roots through Kio source. [Lean driver](../../verification/lean/KioSurface/TerminationExamples.lean) · [Kio composition case](../../test-data/goldens/00_success/structural_recur_composition)
