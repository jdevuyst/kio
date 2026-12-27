# From a Kio′ call to its host

[Backend.lean](Backend.lean) proves properties of operations shared by
the eight emitters. The arguments below identify the corresponding code
and the assumptions each target needs. These results apply to a call
through a well-formed, successfully generated interface. They do not
establish that generation always succeeds or that every generated function
has its declared type.

Run `ci/target/debug/kio-ci test run verify-proofs` from the repository
root. The [driver](BackendExamples.lean) prints the transitive axioms of
each result. The [negative controls](../mutations/mod.rs) first compute
a wrong outcome, then require the indicated theorem to reject the change.

The [comparison drivers](../hosts/readers/mod.rs) obtain the host targets
from the compiler's baseline inventory. For each projection and dispatch
case, the drivers require one observation per host and a second
observation for Rust with `thread_safety send_sync`. These checks detect
omissions and duplicates, including a repeat of one mode in place of
another. The Lean drivers share an independent [expected order](BackendCases.lean)
and check the observations for each example.

## Checking a package before execution

A test that invokes a function can miss an unbound name in its other
branch. [Formation](Formation.lean) starts with a derivation of
[the source body's type](BackendSignatures.lean). It checks the
[generated plan](BackendBody.lean) against its target signature before
taking any branch. The target judgment `accepts` uses a finite list of
local types and the declarations available to a caller.

- A load needs an entry at its exact position. Mapping the parameter
  types to host representations preserves that position. A closure
  extends the list with its formal parameter. A local binding extends
  the list for the body only. Discarding a result adds no binding.
- A branch needs a value with the sum representation. Each arm gets
  its own payload type, and both must give the requested result.
- A call needs an applicable signature and a write for every input in
  order. A write checks the next operand and consumes one slot.
  `complete` proves that every accepted plan has exactly the required
  arity, including an empty plan. `formed` and `planned` prove that
  emission meets these conditions by mutual induction.

This argument allows distinct Kio types to use the same representation.
Closure and sum representations must respect their component types.
Each primitive operation must accept the translated input types and
offer the translated result type. A uniform carrier can meet this
static test even if a cast at run time would fail. The
[value relation](#what-a-declaration-proves) is essential in that case.

### Checking all the bodies together

In `linked`, an operation is either a primitive or a reference to a
declaration in the package. Start with the requests for each generation
and [enough admissible names](#choosing-a-name-and-proving-there-is-room).
The requests visible in the current scope and the declarations of the
program must describe exactly the same owners. The two directions matter.
An owner without a key can break a call. A key without an owner could
advertise a declaration the program never supplied.

`assign` runs the allocation argument over the history. Each visible owner
occurs once. Looking up that owner gives its actual key, even if a
different owner has that number as its key. The result excludes reserved
names and holds for any fallback value used outside the program's domain.

Route signatures and bodies separately to a finite list of files
with distinct paths. Both routes must be total and each file must read
back as printed. [Delivery](BackendDelivery.lean) lets us look up
both parts after any ordering of the writes. Each part has exactly
the assigned keys, without duplicates.

Take a call whose source identifies a declaration and a type
substitution. Look up its assigned key in the files. Coherent allocation
and the two routing proofs give the declaration **and** the body of
that same owner. Apply the substitution to the declaration before
mapping its argument and result types. This supplies the operation rule
needed by `formed` for the call. Apply this reasoning to every body
using the same delivered files. It works even for cycles, since
looking up the callee's signature does not require executing its body.
For the same code and key the theorem gives the execution result of
[the typed call argument](#declared-results-of-effectful-calls) under
its additional hypotheses about values and operations.

### Calling a delivered body

For a call within the package, signature lookup alone would leave an
important assumption. The operation that calls the other function would
itself have to preserve types and effects. [PackageCalls](PackageCalls.lean)
derives that fact by induction on the depth of calls to named declarations.

Use the same pages for each invocation. `Formation.linked` supplies
`Published` by taking the delivered result for every owner at the chosen
state, event and value types. The source uses the declaration number to
find the expression. The target uses its allocated key to read code.
`entered` proves that, given another level, each side actually begins
the appropriate body with the supplied arguments in order. This excludes
a lookup that silently skips the call on both sides.

Suppose the caller chooses type arguments τ for the callee, and the
caller itself runs at σ. Substitute σ into each argument in τ.
`twice` proves the resulting equation for every type. `forward` uses
it for the entire packet. `bindings` puts each value at the position
specified by the declaration. What occupies slots beyond that list
cannot affect a well-typed load.

At depth zero a further named call stops with a distinct failure.
Wrap host events and exceptions in `some`, leaving `none` for the
depth limit. The lookup proof excludes a missing body, the other
way to stop with this answer. At the next depth, use the preceding
depth's rules for **every** callee at its composed substitution.
Then the [typed body theorem](#declared-results-of-effectful-calls)
gives agreement of the calls, including their trace and the state at
the first fault. This gives the operation rule in `rules` and the
entry point result in `invoke`. Siblings each have the same depth
available. A finite execution fits once the depth exceeds the deepest
chain of nested calls. The depth measures a derivation. No target has
to keep a counter, and the argument makes no termination claim for
foreign code.

The remaining local rules are for primitive operations, choice and
the representation of captured closures. Calling a function **value**
uses the [callback argument](#using-a-function-returned-by-a-package).
The [cross-module example](../../../test-data/goldens/00_success/exec_cross_module_generic_order)
passes a string and unit in reverse order through two type arguments
and then passes two different strings through a common parameter.
The latter call can typecheck while returning the wrong string.

### Relating the plan to the emitted program

Use the [routed expression cases](#composing-an-expression-body) for
the local induction and [the package paths](#delivering-the-emitted-package)
for the file argument. A logical declaration and body can share one
native definition. An internal call can address a private definition
instead of the public wrapper. Resolve the key in its own scope.

| Emitter | How to interpret a checked plan |
| --- | --- |
| JavaScript | Each load refers to an enclosing parameter or a local in the emitted block. Check the factory's property and follow its wrapper through the type stages to the value call. JavaScript can accept a wrong argument count, so count the supplied slots independently. |
| TypeScript | Use the JavaScript body and compare its parameter positions with the declaration after applying its binders. An accepted declaration alone cannot justify a JavaScript load. |
| Python | The stub supplies the signature. Read the generated package's actual method and follow its parameter packet into the interpreter's environment. A dictionary lookup needs the right binding even when no type checker runs. |
| Java | Check both the public method and its erased descriptor. Continue through the registered plan to the interpreter. A successful cast cannot identify which parameter of that type supplied the value. |
| Rust | Typecheck the generic wrapper and its bounds in the selected storage mode. Connect each opaque handle to its input or capture slot and decode the result with the witness for that slot's type. |
| Go | Check the receiver and generic argument order. Follow the method through the argument temporaries to the final conversion. Assignability of the carrier alone cannot distinguish two incoming handles. |
| Swift | Check the receiver constraints and callable stages at the selected member. Each closure must use the environment at its creation and the argument list for its own stage. |
| Haskell | Check the exposed binding and its internal worker together. Carry the constraints and effect context [inherited from callees](#propagating-requirements-through-haskell-calls). The binding's type must also hold for an unevaluated body. |

For the [projection comparison](#reading-a-declaration-and-its-implementation),
`ProjectionExamples.formed` derives the load judgment from the actual
reader's acceptance condition. A right-nested packet of parameter leaves
determines a unique list of indices. Its empty, single and paired cases
have distinct outer constructors. Successively stripping a pair
recovers the whole list. The selected position therefore has the
published result type even if several parameters have that type.
The [result proof](ProjectionExamples.lean) also identifies the exact
position and checks its value after specialization.

These results cover the body plan and its delivery. Translating a
particular host file into that plan requires a faithful reader.
Native syntax, resource limits and the behavior of external libraries
remain assumptions of the corresponding host arguments.

## What a caller can observe

A computation takes a heap and produces a trace, a final heap and either
a value or an exception. An event can contain the receiver, operation,
arguments and response. Use a common representation of events on the two
sides of a comparison. Host and callback computations can depend on all
earlier responses. The model describes finite executions, including ones
that raise an exception. It assumes each modeled operation produces an
outcome and gives no host termination guarantee.

Assume the [host obligations](../../../specs/backends/README.md#cross-cutting-ffi-conventions),
a faithful implementation of the target language, adequate resources and
the same responses to corresponding host operations. In particular ordinary
field reads are stable and have no effects. A host may change the contents
of its own opaque object. The slot holding the object still denotes that
same object.

### Evaluating a call

`staged` proves by induction over the operands that filling temporaries
from left to right and reading them back in argument order is equivalent
to evaluating the operand list. The accumulator contains the prior
temporaries in reverse order. If evaluation fails, no later argument runs,
and the prefix of the trace and its heap changes survive. `call_order`
prefixes both executions with evaluation of the callee and applies it once
to the completed list. One step here is one execution group. When a call
returns another function, its invocation is a separate step. Joining two
such groups requires a separate justification.

[Multiple stages](BackendStages.lean) make that boundary explicit. Give
each type application its own invocation with no value operands. A value
stage with no operands also invokes its callee. A reference that stops
after type application has no further invocation. A unit expression with
effects must still be evaluated, even if the host ABI passes no slot for
it. Packing the evaluated values and adapting the result belong to the
implementation of the invocation.

The source folds successive applications over the callee computation.
The target reads operands into temporaries and invokes the current
closure at each boundary. It clears the temporaries and keeps the returned
value as the next callee. Each invocation can inspect the heap and
produce a different closure. `Stages.ordered` proves equal outcomes for
arbitrary finite sequences and `Stages.append` permits stopping after
any complete stage and continuing from the result. `Stages.failure` and
`Stages.operand_failure` preserve the exact trace, heap and exception up
to failure, including a failure partway through the arguments. No
argument of a later group runs early.

The correspondence starts at a resolved first-class call. Follow a
`LowIndirectCall` from its callee, or a `LowClosureCall` from its local
binding. Each type argument consumes one stage before the value operands.
A `LowTypeApplication` consumes just one type stage. Applying this rule
recursively to a callee expression gives the groups in execution order.
For each target, the invariant after a stage is that its result is the
only input from that stage to the next call, apart from the heap.

| Host | How the next call gets its callee and operands |
| --- | --- |
| JavaScript and TypeScript | [`emit_canonical_call`](../../../kio-rs/src/backends/js/emit.rs) nests one `.advance()` per type argument in the callee position. JS evaluates that expression before the domain, whose components occur in order. The [TypeScript factory](../../../kio-rs/src/backends/ts/emit.rs) uses the same JS lowering. |
| Python | [`eval`](../../../kio-rs/src/backends/python/runtime.py) obtains the closure once. `_apply_type_stages` finishes before the argument list comprehension, then `_call_value` uses its result and that list. |
| Java | The [interpreter](../../../kio-rs/src/backends/java/runtime.java) evaluates the indirect callee as an argument to `call`. Inside it, `advance` runs before the loop that appends evaluated operands. `productFromSlots` packs the resulting values for `applyValue`. |
| Go | [`emit_erased_type_applications`](../../../kio-rs/src/backends/go/emit.rs) emits a statement for each type step. `emit_apply_adapting` evaluates successive arguments or splits a [complete product](#passing-a-complete-product-to-a-call) once, then applies the saved callee. |
| Rust | [`emit_erased_type_applications`](../../../kio-rs/src/backends/rust/emit.rs) recovers and invokes one nullary closure at each step. `rust_value_call` evaluates the callee before the arguments. For a [complete product](#passing-a-complete-product-to-a-call), `emit_apply_adapting` saves the callee before preparing the reader and passes the saved value to `rust_value_call`. |
| Swift | [`emit_type_applications`](../../../kio-rs/src/backends/swift/emit.rs) nests `__kioAdvance` with the corresponding witnesses. `emit_value_call` binds the result once, binds the argument next and passes both locals to the witness. |
| Haskell | [`emit_effectful_staged_apply`](../../../kio-rs/src/backends/haskell/native.rs) binds the action for each visible type application to a fresh name before `emit_effectful_apply_tupled` sequences the operands. The [strictness argument](../../../specs/backends/haskell.md) covers pure bindings. |

This argument assumes correct stage selection, faithful adapters and
effect-free witness and binding lookup. It does not permit reordering
an effectful operand when the callee is pure. The
[local callee](../../../test-data/goldens/00_success/exec_local_callee_stage_order),
[residual calls](../../../test-data/goldens/00_success/exec_type_application_effect_staging)
and [closure adapter](../../../test-data/goldens/00_success/exec_function_adapter_type_stage_order)
compare traces from emitted code. The failure theorems concern host
operations that signal failure through the outcome model.

For a strict `__either__` call, `either_order` proves equality of the two
outcomes, including the order of the scrutinee, left producer, right
producer and selected invocation. A ready operand is already a value.
Treating a computation as ready requires it to terminate without effects
and yield the same value in either position. Purity of the returned
function alone says nothing about the producer.

### Composing an expression body

[BackendBody.lean](BackendBody.lean) relates source and host expressions
with different values, heaps and operation representations. Use the same
event vocabulary after mapping host values back to their observations.
The result includes the final heap and either a related value or the same
error. Thus an expression can fail after a visible prefix. No later
operand runs on that path.

Work with a resolved body. Number its lexical bindings from the inside
out. A host environment can be a chain of native scopes, a record of
captures or an interpreter map. At each visible position it must return
a value related to the source binding. The following table gives the
decomposition of each routed form. An operation receives **values**.
All evaluation needed to obtain those values belongs in its operands.
In particular a call with several stages has one node per stage.

| Routed form | Construction and local obligation |
| --- | --- |
| `LowBoundRef` | Read the resolved slot. The [binding argument](#recovering-bindings-at-the-use-site) identifies it after renaming. |
| `Unit`, `StrLit`, `IntLit`, `FloatLit`, `BoolLit` | Use a nullary operation with the resolved type and literal value. Preserve the [string token](#preserving-string-values), checked numeric value and role conversion. Unit occupies a semantic position even at an empty value stage. |
| `Let`, `Seq` | Evaluate the first child once. Only a binding extends the environment for the body. Discarding a value still preserves its trace. |
| `FnExpr` | Save a body and the visible environment without invoking it. Repeat for later groups. On entry extend with the [reconstructed domain](#how-the-argument-slots-reach-the-body). |
| `EnrichedTuple`, `EnrichedInject` | Collect the operands in order, then pack using the recorded product width or sum index and width. Packing previously computed values has no effects. |
| `EnrichedProject`, `EnrichedFieldGet` | Read one target. Use the [selected slot](#projecting-a-product) and, for a field, unwrap its exact nominal carrier. |
| `EnrichedMatch`, `EnrichedConditional` | Evaluate the selector once and enter only the selected branch. For sums, iterate binary tests on the right tail until the selected arm or final payload. For a Boolean, ignore the fresh payload slot in both branches. |
| `LowHostFnValueRef`, `LowModuleFnValueRef` | A nullary lookup returns the callable for this declaration and instance. Preserve all remaining type and value stages. |
| `LowHostCall`, `LowModuleCall`, `LowQualifiedModuleCall` | Start with the lookup above, resolving any module qualifier first. Apply type and value groups in execution order. A returned function is an ordinary result. |
| `LowClosureCall`, `LowIndirectCall`, `LowTypeApplication` | Make the loaded or computed callee the first operand. Use its result once. Advancing a type stage consumes no value arguments and may run a body. |
| `LowNewtypeCtor`, `LowNewtypeProj`, `LowQualifiedNewtypeMember` | Apply the [declaring nominal operation](#which-newtype-operations-a-host-can-use) to one evaluated operand. A transparent representation can return that operand unchanged. |
| `LowCpsProjectorApply` | Obtain the receiver before evaluating the continuation. Open the packet at its own witnesses. Advance the continuation through the hidden type stages, then deliver the payload at its zero- or one-slot ABI. |
| `LowAbsurdCall` | Evaluate the bottom-typed operand. There is no value case for a conforming host. Effects, failure or divergence while obtaining it remain observable. |

For a match, each extra test refers to the saved residual sum. Shift
outer references across its temporary slot. For a Boolean the same
shift keeps the unused slot invisible. The slot shift is a description
of lexical distance, including when no native variable is printed.
For a call, nesting each completed group as the first operand of the
next one gives the order proved in [evaluating a call](#evaluating-a-call).

The generator is structural on expressions and operand spines. It
produces a body and a plan to store each operand in a temporary.
`collected` relates the source operand list to the list read from the
temporaries, with any already evaluated prefix. Each write extends the
reversed accumulator. The final reversal restores argument order.
`body` uses this fact in the application case. In the binding and branch
cases it extends both environments with the related results. In the
function case it applies induction under **every** related argument.
The closure operation must preserve such a relation when storing the
body. This is where the [saved environment](#saving-and-resuming-a-closure)
and [instance](#packages-and-callbacks) arguments are needed.

A backend can realize a temporary by the evaluation rules of the
language. It need not allocate an array or reverse one at run time.

- [JavaScript](../../../kio-rs/src/backends/js/emit.rs) uses
  `lower_expr`. Evaluated argument positions supply the temporaries.
  Blocks with local bindings use function scope. The
  [TypeScript build](../../../kio-rs/src/cmd/build.rs) calls the same
  body renderer before adding its own declaration file.
- [Rust](../../../kio-rs/src/backends/rust/emit.rs) and
  [Swift](../../../kio-rs/src/backends/swift/emit.rs) use `emit_expr`.
  A block or immediately called closure holds results needed across
  casts or multiple uses. Moving between the erased and precise views
  must preserve the same stored value, including its instance.
- [Go](../../../kio-rs/src/backends/go/emit.rs) gives `emit_into` a
  destination. When a result is needed later, `emit_value` assigns it
  to a fresh local before the next operand. Returning from one selected
  branch and assigning to a common destination are two implementations
  of the same branch result.
- [Haskell](../../../kio-rs/src/backends/haskell/native.rs) separates
  `emit_pure` and `emit_effectful`. A pure value binding forces the result
  to the required depth. Effectful operands run through monadic binds
  in source order. For a continuation projector, both receiver and
  continuation binds precede the GADT eliminator. Delaying a bind until
  a selected arm would require the separate readiness proof above.
- [The serialized body](../../../kio-rs/src/backends/serialized_runtime_ir.rs)
  provides a tag for each routed form. A call can pass a
  [complete product](#passing-a-complete-product-to-a-call) as one operand.
  The [Python](../../../kio-rs/src/backends/python/runtime.py)
  and [Java](../../../kio-rs/src/backends/java/runtime.java) evaluators
  read the tag, extend a copy of the current bindings at entry and
  evaluate children in their selected arm. Their argument list stores
  the values in forward order. The evaluation that reads the next
  operand completes before the next insertion.

[The inventory check](../hosts/body.rs) compares the table with the phase
witnesses, native consumers, delegation, serialized tags and interpreter
dispatches. It checks that a serializer arm writes its own tag. For
native Rust dispatches it reads the outer arm patterns in formatted
source. A nested pattern inside another arm cannot stand in for a
missing case. For Python it reads comparisons on the expression tag.

Check the Haskell routes separately. The effectful emitter can lift
pure leaves. The pure emitter excludes direct host calls and computed
type applications. The child traversal must cover the forms with
children, including closure bodies for constraint collection. A control
removes just the effectful `Let` arm. The pure arm is still present.

These checks detect drift in the scope of the induction. The semantic premises
are separate. In particular the theorem requires related operations,
consistent tag inspection, and faithful closure storage. Testing for the
presence of a match arm cannot discharge any of these premises.

### Propagating requirements through Haskell calls

A Haskell function that invokes a host operation through another
function needs the same effect context. A function that merely returns
a closure need not run its body. Yet compiling that body can require
a type class constraint, even if nobody invokes the closure.

Fix a single fact, either the need for the monad or membership of one
constraint in a signature. Give each module function a vertex. Seed
the vertices that need this fact directly. Put an edge from a caller
to each function whose requirement it inherits. The intended result
is the set of vertices with a finite path to a seed, including paths
of length zero. A cycle alone supplies no evidence.

In [the emitter](../../../kio-rs/src/backends/haskell/native.rs)
the two graphs have different edges.

- `EffectFacts` visits evaluated children, leaving closure bodies for
  invocation. Host calls, calls through closures or indirect values,
  computed type applications and CPS projector applications seed the
  analysis conservatively. Module calls with no residual stages add
  edges. Arguments contribute their own effects even at partial calls.
  `is_pure_expr` queries the closed table for those same edges.
- `ExactConstraintFacts` descends under closures and records the
  constraints of literal annotations and Boolean tests. It follows
  module function values and partial applications as well as saturated
  calls. Bindings in lets, parameters and match arms supply the local
  types for that traversal. Membership of a particular constraint in a
  union is the disjunction of its memberships in the input sets, so
  the argument applies independently to every constraint.

Both analyses key a reference by the emitting declaration. Selective
imports use their source module and member. For qualified calls the
[router](../../../kio-rs/src/pass/route.rs) checks the import alias
before trying an exact module path. The emitter observes this same
priority. The proof assumes those resolved keys, direct facts and edges.

[Lean](Propagation.lean) proves that adding a caller preserves a path
witness and never removes an earlier one. After a pass, each caller of
a previously marked callee is marked. At stability induction on path
length therefore gives the converse. Every changing pass decreases the
number of unmarked rows, including when rows repeat. For sets of
constraints, sum that measure over the finite union of direct labels.
This proves termination and the same result for any enumeration of the
rows. The effect loop sees earlier insertions in the same pass. The
constraint loop reads a snapshot. The theorem covers both.

The [native comparison](../native/backend.rs) extracts the propagation
part of `compute_effects`, including initialization and final labels,
and all of `propagate_exact_constraints`. It compares both against
[Lean's results](PropagationExamples.lean) on every graph and seed set
on three vertices, then on longer chains and cycles. Each constraint
table includes the labels for all its seed sets at once. These graphs
test the loops independently of routing and collection.

The Haskell [emitter](../../../kio-rs/src/backends/haskell/native.rs)
uses the same constraint edges in the opposite direction to select the
function bodies for [delivery](#checking-all-the-bodies-together). It
starts at the live exported functions and follows references from each
caller to its callees. Every addition extends a path from an export.
Conversely, each reached function is visited once, so induction on path
length gives every target, even through a partial call or a reference
inside a delayed closure. The effect graph alone would miss such edges.

Given the resolved references above, an omitted function has neither a
public entry nor a reference from a retained body. The emitter still
reconstructs every body before deciding whether to keep its equation.
Host calls use the host record. For nominal operations, each call to a
private helper records the same identifier it emits, even inside a
closure. Taking the union over the retained bodies and the public member
wrappers therefore supplies every required helper. The nominal type
itself can still appear in a signature without either operation. This
argument about body selection is separate from the Lean result on
propagation.

Two scopes matter when checking a polymorphic call. In a local type
annotation, `(forall a. ...)` keeps the binder within the type. The
expression's type abstraction binds its own variable. In contrast, a
generic host adapter uses its declared type variables in its body.
Those variables and a callback's inner binders can overlap the caller's.
The emitter gives each overlap a fresh `schema_` prefix, matching whole
identifiers. Ordinary type variables begin with `t_`. A generated host
adapter or conversion has no free type variables besides `h` and `m`.
The caller's operands and the application at the caller's types lie
outside it. For a separate annotation the emitter excludes every free
type variable from renaming. For a partially applied module function
only the remaining stages introduce binders. Thus the supplied arguments
keep their meaning under each change of bound names.

For an opaque newtype without existential parameters, the Haskell
emitter applies the private constructor or projection helper to the
checked type arguments in binder order, including those absent from
the payload. Each application substitutes the corresponding
argument in the remaining type. These applications have no value
operands, so they leave the evaluation of the payload unchanged.
For a host type constructor, applying the associated family to the
host already saturates the family. Its result accepts the remaining
arguments. Supplying a prefix therefore leaves exactly the kind of
the unapplied suffix.

A private declaration can reuse the name of a retired type. A body
refers to the current declaration. A retained signature refers to
the definition recorded for that signature. The two lookups use
separate contexts, with distinct Haskell names when both types are
needed. For a retained host type the internal type equation refers
to the same associated family as the public method. Substitution of
an older host's instance thus gives the same input type in the method
and its public alias. Only live requirements contribute constraints
to package creation.

### Carrying a numeric value into a host

Start at [literal checking](../../../kio-rs/src/pass/typecheck_core/synth.rs).
The chosen declaration determines the role. The surface
[substitution pass](../../../kio-rs/src/pass/substitute/mod.rs) reads the
value for the expression occurrence. The [Prime checker](../../../kio-rs/src/prime/typer.rs)
independently records the value by site and writes it back during baking.
In either case the emitter needs the checked token. Reusing the source
spelling would let native leading-zero rules and intermediate rounding
decide the result.

For [integers](../../../kio-rs/src/numeric_literal.rs), let the limit be
two to the width for unsigned roles and two to one less than the width
for signed roles. The largest magnitude admitted by any role fits in
`u128`. A larger input therefore cannot succeed at any width.
[`integral`](BackendNumbers.lean) gives the exact signed or unsigned
interval for the magnitude test, including minus zero and the extra
negative value at each signed width. At width 128 the unsigned upper
test is automatic by representation. Printing the magnitude in base ten
gives a nonempty digit sequence without a leading zero unless it is
zero. Only a negative nonzero integer has a minus.

For floats, write the unsigned digits as leading zeroes, a nonempty
significant part and trailing zeroes. Let their lengths be *l*, *s*
and *t*, with *k* digits before the source point and explicit exponent
*e*. After normalization the first digit precedes the point and the
printed exponent is *e + k − l − 1*. The remaining *s − 1* digits
follow the point. When there are none, a fractional zero contributes
one decimal place and a matching factor of ten. `point` and `zeroes`
prove equality of the coefficient and scale after restoring the *t*
discarded places. An all-zero coefficient takes the separate signed
zero path.

The exponent accumulator reads nonnegative digits, so saturation during
the fold gives the minimum of the exact magnitude and the largest
`i128`. Apply the sign and add the point shift with saturation. The shift
is bounded by the source length, at most a 64-bit addressable length.
`extremes` proves agreement after clipping both answers at ±400.
Outside that interval a normalized nonzero decimal necessarily overflows
or rounds to zero in either role. This accounts for cancellation by long
mantissas before passing the token to Rust.

Assume correctly rounded decimal input and round-trip decimal output
for finite doubles. The parser first rounds to the **selected** width.
The compiler rejects infinity and prints the resulting double, widening
binary32 exactly. For a finite nonzero binary32 result *v*, take the
larger adjacent binary64 spacing at *v* as the unit. The binary32 spacing
in the same exponent interval is 2²⁹ units, since the significands have
53 and 24 bits. Even at a power of two the smaller adjacent gap is at
least 2²⁸ units. Subnormals have fixed binary32 spacing, which only
increases this ratio. At the largest finite value use the next power of
two as the outer endpoint. Thus a decimal rounding back to that double,
at most half a unit away, is strictly between the two binary32 midpoints
by `narrow`. The inequalities are scaled to integers by clearing the
denominators. Direct native conversion to binary32 and conversion via
binary64 therefore agree. Signed zero has its own token.

| Host | Reading the checked token |
| --- | --- |
| JavaScript and TypeScript | [JS lowering](../../../kio-rs/src/backends/js/emit.rs) uses exact `Number` integers through 32 bits and appends `n` for wider roles. Float tokens read as doubles. |
| Python and Java | The [serialized form](../../../kio-rs/src/backends/serialized_runtime_ir.rs) carries digits as text. [Python](../../../kio-rs/src/backends/python/runtime.py) uses `int` or `float`. [Java](../../../kio-rs/src/backends/java/runtime.java) uses `BigInteger` or `Double.parseDouble`. The exact declaration supplies the conversion. |
| Go | [Typed conversion](../../../kio-rs/src/backends/go/emit.rs) uses the role width, with base-ten `SetString` for 128-bit integers. The negative zero case negates a typed variable because a Go constant would discard its sign. |
| Rust | [The primitive suffix](../../../kio-rs/src/backends/rust/emit.rs) selects the checked width before calling the exact associated type's `From`. |
| Swift | [Literal context](../../../kio-rs/src/backends/swift/emit.rs) selects the exact host type through `as`. Its literal initializer must implement the role over the admitted range. |
| Haskell | [Typed literal syntax](../../../kio-rs/src/backends/haskell/native.rs) selects the exact carrier. Its numeric interpretation, including negation, must implement the role. |

A Swift role requirement on a [retained host type](../../../specs/backends/swift.md#deprecated-host-items)
still applies to the provider selected by the root. If the root `R`
selects `P = R.ApiProvider`, then `P.Root = R`. A requirement on
`P.Root.ApiProvider.Retired` therefore constrains `P.Retired`. A second
provider with the same root names that same selected type in the
requirement, leaving its own `Retired` unconstrained. This argument uses
Swift's same-type constraints. The Lean model does not check Swift protocol
conformance.

These claims assume a host implementation that realizes the declared
role, including subnormals and signed zero. A typeclass or protocol
constraint alone cannot enforce that property. The
[comparison](../native/evaluation.rs) constructs exact decimal midpoints using
integers. At each finite exponent field of each width it exercises an
even and odd lower endpoint and the carry to the next exponent, both
signs, the tie and both sides. [Rust](numbers.rs) checks the 41,436
results by bits or rejection, including the zero and infinity boundaries.
The [host case](../../../test-data/goldens/00_success/ffi_numeric_literal_values)
also checks independently compiled or loaded values.

### Preserving string values

For a string of Unicode scalar values the host must obtain the same
sequence before applying the role conversion. The issue is lexical as
well as numeric. For example, a decimal escape for a bell followed by a
digit 7 can become the escape for character 77.

Here is the argument by induction on the remaining input. Start inside
a fresh ordinary quoted token. On each iteration the renderer consumes
one scalar and appends its spelling. Reading the spelling must consume
exactly that part of the token, emit that scalar and restore the same
lexical state. The empty input leaves only the closing delimiter. This
also covers adjacent quotes and backslashes. A printed backslash is
itself escaped, so it cannot start an escape in the next iteration.

- [JavaScript](../../../kio-rs/src/backends/js/emit.rs) and TypeScript
  use `push_js_escaped` for the executable body. A hexadecimal escape
  after `\x` takes two digits. The ES2020 baseline also permits the
  literal line and paragraph separators inside the quoted string.
- [Go](../../../kio-rs/src/backends/go/emit.rs) uses four hexadecimal
  digits after `\u` for controls and the byte order mark. All these
  values fit. In particular the latter cannot occur verbatim even
  between quotes in Go source.
- [Haskell](../../../kio-rs/src/backends/haskell/native.rs) copies
  printable ASCII except for the quote and backslash. After the common
  short escapes, every remaining scalar is written in decimal followed
  by the empty escape `\&`. The slash terminates the run of digits
  and the ampersand completes the empty escape. This works independently
  of the Unicode categories recognized by the host lexer.
- [Rust](../../../kio-rs/src/backends/rust/emit.rs) and
  [Swift](../../../kio-rs/src/backends/swift/emit.rs) delimit hexadecimal
  escapes with braces. Rust also escapes the nine bidirectional controls
  forbidden in literal text. Swift's short NUL escape consumes just one
  digit.
- [Python](../../../kio-rs/src/backends/python/emit.rs) and
  [Java](../../../kio-rs/src/backends/java/emit.rs) quote serialized JSON.
  Python's two-digit escapes suffice for the control ranges. Java reads
  Unicode escapes before splitting tokens. Backslashes originating in
  JSON come in doubled pairs in the source, so a literal `u` after one
  cannot trigger translation. The renderer uses short escapes for line
  endings. Its four-digit escapes cannot create a quote or a backslash.
  Both builders split at scalar boundaries and close each token. Joining
  the decoded parts therefore gives the original JSON, even across a
  split inside a JSON escape. JSON decoding then recovers the value.

[The executable check](../native/backend.rs) extracts the rendering functions.
[Independent readers](strings.rs) consume their output for every Unicode
scalar followed by a digit, including the two ends of each control range.
They also check chunk boundaries through a supplementary character and
a literal escape spelling. This exhausts the scalar domain of the local
encoding step. The induction depends on each renderer remaining a
character loop without lookahead or dependence on the preceding output.
The check does not model a whole host parser. The
[control character golden](../../../test-data/goldens/00_success/exec_control_char_string)
compares actual output bytes on each host.

### Boolean control flow

[Verus](../../verus/either-tail-capture/argument.md#staging-boolean-operands)
checks the operand plans extracted from structural recovery.
[BackendBoolean.lean](BackendBoolean.lean) interprets a thunk as a
computation returning another computation. Calling the first produces the
thunk. Calling the second invokes it. The `order` theorem equates the
recovered conditional with the original strict call. A failure in either
factory preserves the prefix of events and prevents the remaining work.
The test sees the state after both factories have returned. Only the
selected thunk runs.

For conjunction and disjunction, `retains` proves equality for an arbitrary
carrier. Two values with the same truth can differ in every other field.
The skipping arm returns the left value itself. Its right producer has
still run, even when its thunk is never invoked. This part of the theorem
even allows a test that can emit events or fail.

The `literal` theorem for `constant_fold` uses the
[conversion contract](../../../specs/backends/README.md#literal-construction-and-truth-tests).
Constructing the condition and testing it both terminate without effects,
and the test recovers the literal's truth. Removing these two steps still
prepares both factories in order. If the first raises an exception the
second never runs. Otherwise a failure in the second prevents either
thunk from running. On success the selected thunk receives unit once.
The Python and Java carrier clients exercise both literal choices with
distinct factories. They check the calls and object identity independently
of how many conversions occur.

For a primitive Boolean, consider the value `b` of the condition after
it has been evaluated once. A bound reference to the same local still
denotes `b`. A second call, even with identical text, need not. There
are three shortcuts in [the classifier](../../../kio-rs/src/backends/boolean.rs).

- False and true branches in that order compute negation.
- A false arm that returns false or the tested local can return the
  primitive false directly. Conjunction evaluates the true arm only
  when `b` is true.
- Dually, a true arm returning true or the local gives disjunction.

The `operators` theorem covers the priority of overlapping rules and the
ordinary conditional. It allows unrelated computations in both arms.
[The comparison](../native/backend.rs) compiles the Rust classifier and
checks all 216 triples of two literals, three binding names and a call.
These realize every combination of the tests the classifier performs.
The check compares the identity of the surviving operand as well as
the operator. It would catch an exchange of two equal-looking calls.

The following arguments take the original control flow or a proved
shortcut through the emitter. Each assumes the emitted subterms realize
their computations. A native conditional evaluates its condition once
and exactly one branch. Rendering both branches into source has no
runtime effects.

- JavaScript and TypeScript share `lower_enriched_conditional`. It emits
  the condition first, followed by the retained operand for `&&` or
  `||`, or prefixes the condition with `!`. The fallback is a ternary.
  The role is a primitive Boolean, so a truthy non-Boolean cannot
  replace the required result.
- Go's `emit_conditional` narrows the erased condition to `bool`. It uses
  a binary operator only if its right operand is an inline literal or
  local. Any other right operand stays inside the appropriate `if`
  block, including the statements needed to compute it. Both branches
  write to the requested destination.
- Haskell requires `Bool` at the test. The pure path uses `not`,
  `&&`, `||` or `if`, all strict in their condition. The effectful path
  binds the condition and uses `if` to select the action. The enclosing
  effectful producer bindings precede this choice.
- Python and Java evaluate the serialized `cond` field, convert through
  the recorded host type and call `eval` on exactly one branch in the
  same environment. A saved value travels through the local lookup
  without a round trip through the Boolean adapter.
- Rust recovers the exact associated type before comparing with that
  type's `From<bool>` image of true. Swift performs the corresponding
  comparison with the typed true literal. Rust uses an `if` expression
  and Swift returns from one arm of an immediately invoked closure.
  Neither converts the selected operand to the representation of the
  condition.

See [factory order](../../../test-data/goldens/00_success/exec_handler_factory_order/),
[operand identity](../../../test-data/goldens/00_success/exec_boolean_operand_intrinsics/),
[dynamic loading](../../../test-data/goldens/00_success/exec_dyn_load_boolean_operands/)
and the [Python](../../../test-data/emissions/python/boolean_carrier/)
and [Java](../../../test-data/emissions/java/boolean_carrier/) carrier clients.

### Recovering and emitting a match

In [structural recovery](../../../kio-rs/src/pass/structural_recovery.rs),
`recover_either` first recognizes a complete intrinsic application with a
typed sum. If either producer needs staging, a computed scrutinee precedes
the staged producers. The wrapping lets run before selection. Each
`collect_either_arms` step contributes its left arm. It recurses on a
right continuation only for immediate nested handlers dispatching on the
tail parameter, with matching sum structure and no capture of that tail.
Otherwise the entire right handler is the final arm. This preserves both
the tail value and the conditional timing of any nested factory. [Verus](../../verus/either-tail-capture/argument.md#staging-the-three-operands)
checks the actual staging branches and the order of the resulting lets.
The
[Verus checks](../../verus/either-tail-capture/README.md) cover the stated
capture and ordering decisions. The [purity argument](Optimization.md#when-evaluation-can-skip-an-operand)
justifies moving a checked producer. It requires the right resolved
bindings. The argument below starts at a resolved intrinsic.

#### Recognizing the arguments

[Recovery](Recovery.lean) distinguishes a list of value arguments
from an expression that computes their product. In the latter form,
`components` peels applications of the pair constructor to an existing
pair. Such an application returns the pair unchanged. An application
to two values constructs a pair. No other expression reveals a boundary.
For three operands, read two boundaries along the right spine and stop,
even if the last operand is itself a product. `direct` and `grouped`
prove recognition for both spellings. `wrapped` permits any number of
identity applications at each exposed boundary.

`accepted` checks the number and order of type and value positions.
The shared classifier also accepts an absent type prefix. Each consumer
that needs the types must obtain them before rewriting. In particular,
`recover_either` reads all three type slots before constructing the sum
and result. The Boolean operations count their concrete role type as
an explicit input to this pass.

`complete` compares recovery with evaluating the whole argument and
reading the declared number of components from the result. With a
visible spine, `order` and `staged` give the same heap, trace, first
exception and values as evaluating the component expressions in order.
The continuation can be any consumer of those values. With a hidden
boundary, `recover_opaque_intrinsic_packet` recovers the expression
once. For a match it binds the result and projects the scrutinee at
zero. The arms call projections one and two respectively on the bound
payload. For a conditional those projections are thunks. The pair
constructor returns the original expression, and the Boolean operations
use [their own staging](#boolean-control-flow). When a visible pair
contains a computed pair under an identity application, the same boundary
test stops at that suffix. Recovery evaluates the opaque pair once in
its original position and keeps all preceding components in order. These cases rely on
the declared product representation and on each projection being local.

The [classifier comparison](../native/solver.rs) runs the production
arity, pair recognition and operand reads on all type and value orders
up to one beyond the longest intrinsic call. It also checks nested
products, redundant wrappers, malformed calls and qualified paths.
Only an unqualified intrinsic can expose a pair. The comparisons
exercise those Rust decisions. The general proof covers the model.
[Computed packets](../../../test-data/goldens/00_success/exec_match_computed_packet_once)
and [direct calls](../../../test-data/goldens/00_success/exec_control_direct_packet_once)
exercise the connection to emitted code.

#### Recognizing a continuation

A right handler can bind a tail named `rest`. Dispatch on that parameter
may let the compiler combine two matches. Dispatch on `other.rest` cannot.
Nor is it safe to pull a call that constructs an inner handler across the
outer choice. The caller might have taken the other branch.

The literal must have exactly one signature group. An extra empty group
adds no parameter, but defers entry into the body by one invocation.
For one group, [Recovery](Recovery.lean) proves that `exactly` characterizes
the continuation reaching the capture test. It has one value parameter and calls the
unqualified intrinsic. The three components come from either a direct
call or the product decomposition above. The first component names the
parameter, and both handlers must be immediate. Recognition returns those
two expressions in their original order. The remaining tests concern
the type of the tail and references to the binder inside the handlers.

Fix a live candidate and track reads of its key. `lexical` proves that
a scan observes that key exactly when a free name in the scanned body
has that key in the incoming scope. A function masks all of its value
parameters. A let masks its binder only in its body. A nested candidate
uses a different key, even if its parameter has the same spelling.
Consequently `local_capture` reduces the answer for a newly bound tail
to a free occurrence of its name. This works with an empty scope and
with an enclosing scope in which the new node is fresh.

The [comparison](../native/solver.rs) extracts the unary function test,
intrinsic and handler tests, parameter iterators, recursive scan and
memo lookup. It models literal leaves as inert and omits variants
uninhabited in Prime. The [driver](recovery.rs) queries nested nodes in
both orders and compares every cached answer after each query with the
free names computed by Lean. It exercises the production use of addresses
for live nodes. Distinct and stable addresses during a scan and clearing
the memo between definitions are justified in the
[traversal argument](../../verus/either-tail-capture/argument.md).

#### Selecting an arm

A recovered injection records its own width. A static left injection
places the payload under one left tag. A terminal right injection keeps
the complete right payload, even when a transparent type alias hides
another sum. Prepending a right tag to a recovered injection increases
both its index and its width by one. This preserves the final-slot test
that determines whether to add a left tag. Counting slots from the outer
type argument could give a different answer across an alias boundary.

The following argument applies to an `EnrichedMatch` that reaches a host
emitter. Consider a sum with `n + 1` arms and zero-based position `i ≤ n`.
An injection has `i` right links. There is a left link only if `i < n`.
Thus each right link advances to the next arm and reduces the number of
remaining tests by one. At zero remaining tests the current value **is**
the payload. Inspecting its tag again would be wrong even if it is itself
a sum. The decoder needs only the one-step equations for left and right.
`roundtrip` proves the decoder recovers the whole path. `chain` proves that
indexing by its right count selects the same computation as recursive
elimination. `dispatch_payload` gives both the exact arm and the original
payload. Arm results may themselves be computations, including callbacks
and exceptions.

[BackendDispatch.lean](BackendDispatch.lean) relates this model to two
ways of executing the recovered arms. The accumulator in `walk` starts
at zero. On each right step the index increases by one and the remaining
tag budget decreases by one. Their sum stays equal to the initial number
of tests. `walk_decode` proves equality with the recursive decoder from
any starting offset. The host must represent the arm count and indices
exactly. The one-level view must preserve the payload without running user
code, and need only be defined on values that are inspected.

`cases_original` proves that nested cases implement the original strict
calls when every handler in the flattened suffix is already a value.
`switch_original` proves the indexed lookup always succeeds and returns
that same computation. Both apply to a value supplied by a host, without
requiring Kio to have constructed it. `fused_call` then allows an effectful
scrutinee and an effectful first handler producer. The theorem preserves
the result or exception, final heap and trace. If the outer right producer
itself has effects, the chain stops there and `either_order` applies to
the two staged producers. A later effect inside the final arm still runs
only if that arm is selected.

Consider a chain that stops just before two computed handlers. There
are now `k` earlier arms and one arm for the remaining pair.
`stopped_chain` proves the result for every input position. Positions
below `k` invoke their own arm with the original payload. The final two
positions enter the remaining strict call with respectively a left or
right injection of that payload. The equality includes the trace, heap
and exceptions. In particular the two factories in that call are never
evaluated on an earlier branch. The proof reduces the indexed match to
`original` and inducts on the earlier arms. Haskell uses the same
intermediate result through `cases_original`. Any work needed to obtain
the scrutinee and first handler precedes this step by `fused_call`.

[BackendPrefix.lean](BackendPrefix.lean) handles any number of stops.
At each dispatch let `k` be the number of arms before the continuation
and `i` the zero-based position in the original sum at that point.
On a valid encoding the dispatcher examines exactly `min (i + 1) k`
tags. At a left tag it takes the payload. After `k` right tags the
continuation receives the whole remaining value, even if it is itself
a sum. In particular the last payload needs no tag. `execution` erases
the instrumentation, `reads` counts these inspections and `selected`
identifies the argument passed to the selected arm.

For each indexed implementation below, the loop starts at zero and
continues on a right tag only while another arm remains. That guard
must precede inspection of the next tag. Each Haskell case inspects
one constructor and binds its right field directly in the last branch.
The count concerns this selection alone. A handler can inspect the
tail again. `chunks` allows any partition of ready arms. For computed
handlers, `factories` keeps the next producer in the continuation that
binds its input. `complete` sequences the original scrutinee once and
allows both producers at the final pair to read the remaining value.
These equalities include effects and failures on the paths taken.

| Backend | Why the intended construct fires | One-level view and invocation |
| --- | --- | --- |
| JavaScript | [`lower_enriched_match`](../../../kio-rs/src/backends/js/emit.rs) binds one `__kioSumPayload` result and emits a `switch` case per enumerated arm. | `_0` terminates the walk, `_1` continues it. Each case returns the application to the decoded payload. |
| TypeScript | The [declaration generator](../../../kio-rs/src/backends/ts/emit.rs) accompanies the same JS runtime. | The JS argument applies to the executable file. The type of the declared alternative requires the separate representation argument below. |
| Python | [Serialized IR](../../../kio-rs/src/backends/serialized_runtime_ir.rs) carries the ordered arms. [`_PackageRuntime.eval`](../../../kio-rs/src/backends/python/runtime.py) selects the `EnrichedMatch` operation. | `_sum_payload` follows right dictionaries by tag. Only the indexed body's environment receives its parameter bound to the payload. |
| Java | The same serialization supplies [`KioRuntime`](../../../kio-rs/src/backends/java/runtime.java) with the arm list and scrutinee. | `sumPayload` recognizes `Left`, otherwise extracts `Right`. The branch evaluates the selected body in an extended environment. |
| Rust | [`emit_match`](../../../kio-rs/src/backends/rust/emit.rs) evaluates the expression into a local, emits `match` on the index and binds the payload in that arm. | [`sum_payload`](../../../kio-rs/src/backends/rust/runtime.rs) peels erased pairs with zero for left. Cloning the handle keeps the payload. |
| Go | [`emit_match`](../../../kio-rs/src/backends/go/emit.rs) binds the expression once and writes one `switch` case per arm. | [`kioSumPayload`](../../../kio-rs/src/backends/go/runtime.rs) reads the tag and payload after forcing any deferred representation. That conversion must preserve the declared value and host trace. |
| Swift | [`emit_match`](../../../kio-rs/src/backends/swift/emit.rs) uses a local and a `switch` over the recovered index. | [`kioSumPayload`](../../../kio-rs/src/backends/swift/runtime.rs) consumes the branch witness until left or the last slot. The selected case binds the returned payload. |
| Haskell | [`emit_match`](../../../kio-rs/src/backends/haskell/native.rs) emits nested `case … of` over `Either`. It binds the last value directly. | `Left` executes the current arm. `Right` enters the remaining match. This implements `nested` directly. Effectful scrutinees are sequenced before the case. |

The same stopping rule applies to the type of the bound value. The
[Verus lookup proof](../../verus/either-tail-capture/README.md#recovering-the-payload-type-at-the-emitter)
checks the production loop that projects this type from the scrutinee.
Rust, Swift and Haskell pass the arm index and the length of the recovered
arm list. For Java and Python the [serializer](../../../kio-rs/src/backends/serialized_runtime_ir.rs)
uses that length and the canonical scrutinee type to extend the arm scope.
Each recursive collector step supplies the current left type, then moves
to the right type. At the last slot both the collector and lookup take
the remaining type. This argument depends on routing and canonicalization
preserving the sum structure and the order of arms. JS, TS and Go bind
the decoded value directly in the executable match without this static
lookup. Their representation obligations still apply.

The Rust unit test
`recovered_dispatch_reaches_each_emitter_without_losing_a_captured_tail`
compiles four bodies through the [in-memory compiler](../../../kio-rs/src/api/mod.rs)
with the same public signature. A body without a match gives the number
of dispatches contributed by the runtime and facade. An eligible chain
adds one indexed dispatch or serialized match. A handler that uses its
whole tail adds two, since it must keep the outer binder. Haskell adds
two `case` expressions in either version. With four alternatives and
computed handlers in the final pair, the indexed targets emit two
dispatches and Haskell emits three cases. The test counts dispatches
on these inputs. It cannot establish the meaning of the generated
branches. The [order](../../../test-data/goldens/00_success/exec_handler_factory_order/)
and [captured tail](../../../test-data/goldens/00_success/exec_either_captured_tail/)
examples exercise the effect and binding premises through the host runners.

In the order example, `choose` evaluates its source and makes A, even
for an input that selects B. Choosing A or B skips both later factories. Both
remaining inputs first make C and then D. Each of the four inputs logs
the selected call and prints the returned string. The separate call log
matters because both C and D return their argument. Swapping their
uses in the generated code changes the trace without changing the final
string. This tests the same boundary as `stopped_chain` on each host.

In the five-way call, A and B bypass the second producer. That producer
inspects all three remaining alternatives as a sum. It creates one
handler for C and a different handler when C will be skipped. In the
latter case both D and E must then be made, even though only one will
run. Replacing the second producer by the one used for C preserves every
result and changes the trace for D and E.
The theorem quantifies over handler computations. The host test exercises
these particular computations and the actual choice of bindings.

The shape argument is by enumeration of arms for an indexed target and
induction on the remaining arm list for Haskell. Each step emits one
branch or one serialized entry, in input order, or reports an emission
failure. This is a written check of the emitter functions. Lean does not
parse their output. The argument assumes the intervening passes preserve
the recovered node, binder identity, payload types and order. A different
optimization that consumes the node needs its own argument.

### Checking the rendered branches

A switch can have the right number of cases and still send the last
payload to the first handler. Give each arm a pair of tokens, one for
its binder and one for its body. Interpret a pair as the operation of
running that body with that binder set to the selected payload. Nothing
requires the handlers to agree on their result, effects or failures.

[BackendBranches.lean](BackendBranches.lean) checks a decoded program
against the original ordered pairs. `sound` proves that acceptance implies
the same computation as `original`, the nested calls above, for **any**
interpretation of the pairs and any representation satisfying `Encoding`.

- A switch jumps to the first matching numeric label. `label` proves
  lookup at any initial offset. Acceptance checks every label and the
  bound passed to the decoder. `position` relates the chosen pair to
  the corresponding original computation, including the final arm.
- An interpreter indexes an ordered vector. The vector supplies its own
  bound. The same position proof applies without numeric labels.
- A binary case splits once per left arm. `nested_body` proves by induction
  that the terminal binding receives the whole remaining value. This is
  also true when that value is itself another sum.

[The extraction](../native/branches.rs) takes the match methods from the
compiler and supplies [symbolic children](branch_native.rs). It uses a
distinct payload type at every slot, checks the active local on entry
to each body and checks the environment after the match. The inputs use
ordinary non-keyword identifiers. The surrounding expression context,
fresh names, child text and type lookup inputs are provided by the
harness. No generated arm list is supplied to the emitter.

For JS and TS the reader consumes the complete switch with its payload
application. Rust and Swift bind the decoded payload and return the body.
Go's block operations become a sequence of lines. Haskell's reader
checks each right continuation and both forms of the strict final
binding. Python and Java share the serialized match builder. Here the
reader takes the ordered parameter and body fields before serialization.
The [Lean driver](BranchExamples.lean) rejects a missing rendering or
a failed comparison at any tested arity, from two through 33.

The proof applies to all accepted programs. The extraction exercises
these specific inputs and trusts the statement reader, the representation
of the recursive calls and preservation of the fields by serialization.
The correspondence for other arities follows the emitter loops above.
Starting with an empty output, iteration `i` emits label `i` with the
binder and body of element `i`, or appends that element to the vector.
Each successful iteration restores the enclosing scope before the next
one. The Haskell recursion instead emits the head binding and shortens
the remaining slice, preserving the original arity for the type lookup.
The native tests separately exercise real child code, host compilers,
payload decoders and runtimes.

### From nested calls to delivered dispatch

Give every variant the same type `A`. A call to the wrong handler will
typecheck. [Build a package](../hosts/branches.rs) whose three-way instance
has this body.

```kio
pub fn choose[A](input: A | A | A, h1: A -> A, h2: A -> A, h3: A -> A) -> A {
  __either__ (
    , input
    , .(p1) { h1(p1) }
    , .(r2) {
        __either__(r2, .(p2) { h2(p2) }, .(p3) { h3(p3) });
      }
    );
}
```

Only the right arm peels the tail. The last arm passes the entire
remaining value to `h3`. Repeat with the same types and payloads,
rotating just the calls to `h2`, `h3`, `h1`. The [driver](BranchExamples.lean)
requires the decoded dispatch to agree with its own order and reject
the other order. Run both versions for two, three, five, eleven and
seventeen arms. [Build each](../hosts/readers/mod.rs) with the ordinary
compiler through to the files on disk.

Read the parameter order, scrutinee, binder, callee and actual argument
in each delivered dispatch. Check the result path as well.

- JS and TS each project the arguments from their product before the
  switch. Each case applies its closure to the decoded payload.
- Rust clones the payload into the binding passed to `call_unary` in
  both ownership modes. Swift selects the callee from the product slots
  and packs the bound payload as the single argument to `invoke`.
- Go assigns the result of the indirect call to the variable returned
  after the switch. Reject an arm whose argument temporary shadows that
  variable, even if the call itself is correct.
- Haskell splits the right remainder at each step and forces the last
  binder with `seq`. Check the binding used by `kioEval` and the
  continuation's call argument.
- Python and Java store the match in the delivered module. Decode the
  embedded JSON and check the parameter list, input reference and each
  closure call in vector order.

A public method can pass the second callback twice without changing
the dispatch or its type. Start at the package entry point, as in the
projection checks. Follow each argument through the public adapter.

- For JS and TS, follow the exported property through its wrapper to
  the module definition. Check the input sum and callback types in
  the TypeScript declaration.
- For Python and Java, follow the serialized type plan from its root.
  For a sum of `n` copies of `A`, the public method takes that sum and
  `n` callbacks of type `A → A` and returns an `A`. Check the Python stub,
  export path and positional layout, and the Java method, stored
  function and invocation.
- For Rust and Swift, check the arguments passed through storage
  conversion and product construction respectively. Check the Swift
  type alias that names the sum.
- In Go, follow each callback through its deferred adapter. Compare
  each incoming sum case with the tag injected into the internal value.
- In Haskell, follow the exported name to its definition. Check that
  converting the input preserves each path of `Left` and `Right`
  constructors. Check the binding and use of each callback and the
  order of the arguments to the internal function.

A correct match can also be dead code. In JavaScript a function
expression is truthy, so a wrapper can place another function before
the correct one with `||` or after it with `&&`. In both cases the other
function wins. Read the entire expression in both JS and TS. In Rust
and Swift check the enclosing method, including the construction of
the callable. Interpret the Swift type witnesses at construction and
invocation, including each slot of the supplied product. In Go follow
the result out of each deferred callback and out of the public method.
In the serialized programs check the sequence of type and value stages
as well as the match and its arms.

The same `sound` theorem applies to the resulting tables, binary cases
and vectors. This comparison trusts the readers and the interpretation
of the enclosing function, runtime helpers and interpreter operations.
It tests these complete dispatch shapes. The symbolic comparison also
exercises other arities and distinct payload types.

## Names and references

First consider exact spelling. In a [valid source name](../../../kio-rs/src/naming.rs)
only the initial letter can be uppercase. `host_name_core` keeps that
letter, the rest of the first word and any leading or trailing underscores.
Each later word starts with a lowercase letter, which the renderer
capitalizes in place of its preceding underscore. To recover the source,
insert an underscore before each uppercase letter after the first letter
and lowercase that word initial. Digits stay in their original words.
Apply this inverse to each segment of a path. A source name cannot
contain a slash.

[BackendSpelling.lean](BackendSpelling.lean) proves this inverse for
arbitrary lengths. Reading the first letter separately preserves the
case distinction between type names and value names. The tail parser
tracks digits and requires a lowercase letter after an internal
underscore. The decoder expands just the corresponding uppercase bytes.
For a nonempty module path, no rendered segment contains a slash,
so splitting on slash and decoding each segment recovers the input
(`path`). The same argument works for underscore when each source
segment is free of underscores. Decoding either separator preserves
it, so it cannot appear inside a rendered segment in that case.

[The comparison](../native/backend.rs) compiles the Rust validators and
the component, path and module-key builders. It exercises all strings of
length zero through six over `a`, `z`, `A`, `0`, underscore and slash,
then covers every ASCII letter in longer names and paths. The Rust
validator trims affixes before walking words. The model consumes a
leading underscore first and recognizes the remaining all-underscore
suffix. The validator rejects a second leading underscore, an empty
body and empty interior words, so these choices identify the same
boundaries. The Rust renderer copies the first word and uses ASCII
capitalization on the first byte of each subsequent word, exactly the
subtraction by 32 in the proof. This correspondence concerns source
identifiers. Generated names require their own namespace argument.

For a nonempty list of these cased paths, put a distinct separator symbol
between adjacent paths. The [Verus check](../../verus/public-identity/check.rs)
reads the byte escapes and the separator from the Rust source. Underscore
becomes `_u`, slash becomes `_s` and the separator becomes `__`. Other
bytes map to their character code points. `first` shows that equal output
determines both the first input symbol and the remaining output.
`injective` repeats the argument for arbitrary finite inputs. This
distinguishes even an underscore next to a path or component boundary.

The check requires the recognized traversal in `encode_source_identity`,
`encode_host_identity` and `readable_public_identity`. The extraction,
the mapping to the Lean casing model and Rust’s string operations
remain assumptions of the Verus proof.

`modules` uses injectivity of the exact encoding to prove that
`host_module_key` distinguishes module paths. The readable form joins
segments with underscores. The exact form begins with the uppercase
`K` of `KioModule_` and encodes the slash-separated path. A direct
value or module name starts with a lowercase letter or an underscore,
so the two forms cannot coincide. `member` proves the same separation
for individual values with a disjoint tagged escape. It permits the escape
decision to depend on the signature. The comparison also checks the completed
module keys against Rust. Native name equivalence still needs a separate
check. Java keywords use the allocation argument below. The preferred key
is forbidden, so the allocator considers legal siblings before assigning
a suffix. Word casing alone cannot establish distinctness after suffixing.

For Java module classes and types, the allocator compares classfile
components in each enclosing class under ASCII case folding. The
[emitter](../../../kio-rs/src/backends/java/naming.rs) reserves enclosing
names separately from the preferred spellings. Otherwise an escape could
claim a literal sibling's spelling before allocation. The reservation
theorem takes these inputs as given. The
[Java client](../../../test-data/emissions/java/source_support_collision/host/Driver.java)
distinguishes both owners for an export namespace, a module holder and
a nested type. The history filter considers the first legal spelling
of each owner in isolation, including a suffix forced by an enclosing
name. Thus it also sees a competition with a literal sibling when the
two claims belong to different generations.

For Go, two different ordered key sequences may produce the same
capitalized words. The allocator receives a separate owner for each
combination of structural kind, ordered keys and role (value or index).
The [name plan](../../../kio-rs/src/backends/go/naming.rs) uses the
reversible encoding for identity and the words only for preference.
Changing a payload type changes a generic argument and leaves this
owner alone. Different uses of one shape therefore share an assignment.

Within a Go product the ordered keys already fix the entire field scope.
Take each slot as its own owner, with every owner visible and overlapping.
Order requests by positional, bare and qualified keys, retaining slot order
within a group. In [`lexical_names`](../../../kio-rs/src/backends/public_names.rs)
the first pass reserves only preferred spellings. The second tries trailing
underscores for displaced fields. Thus `preferred_lookup` in
[BackendAllocation.lean](BackendAllocation.lean) applies to the first
claimant of each spelling. With `n` slots, at most `n - 1` other names
can be occupied, so the first `n` distinct suffixes suffice. Mapping the
results back by slot preserves the payload order. Adding declarations outside
the product changes none of these inputs. The [Go client](../../../test-data/emissions/go/structural_sum_visibility/host/generic.go)
uses distinct payload types to check which slot owns each contested name.

The [history collector](../../../kio-rs/src/backends/go/history.rs)
must recover these owners before allocation at each sealed boundary.
A function name cannot predict its parameter or result names. Both
the live and historical collectors visit grouped parameters before
flattening loses their product, and visit row declarations even when
no function mentions them. The [argument and result client](../../../test-data/emissions/go/structural_sum_visibility/host/main.go)
and [alias client](../../../test-data/emissions/go/source_owned_row_history/host/main.go)
distinguish an earlier shape from a later source name and vice versa.
These checks exercise the construction of requests. The allocation
theorem assumes that construction is complete.

An allocation identifies an owner and the key by which the host looks it
up. The key includes the native scope. Compare spellings as the host does,
including case or filename equivalence. For overloads, restrict the argument
to an applicability class where the claims can actually compete.

[`allocate_public_names_by_claim`](../../../kio-rs/src/backends/public_names.rs)
groups claims by scope and spelling family. The direct path needs a family
containing *every* possible collision, including fallback spellings. If
preferred keys are distinct and allowed and each owner keeps its preference,
assigning each one to its owner satisfies lookup immediately. A parameter
rename can change a generated helper's preferred name without changing
its owner. Its earlier allocation can still compete with claims in the
old family. Replay the entire native scope in that case, even if the new
preferred names are distinct. For other collisions, replay the affected
families.

For example, a change from `(first: .)(second: T)()` to
`()(first: T)(second: .)` leaves the flat list of labels unchanged.
The visible argument has changed from `second` to `first`. The
[history check](../../../kio-rs/src/backends/name_candidates.rs)
compares the groups too. The parameter plan pairs labels with stages
before skipping Unit groups. Anonymous positions count only public
arguments. [Rust](../../../test-data/emissions/rust/callback_parameter_labels/)
and [Python](../../../test-data/emissions/python/stage_alias_history/)
clients still use the original helper after the change. These checks
address the inputs to the allocator. The allocation theorem assumes
that those inputs already identify all competing names.

Remove retired claims. Seed the next generation with surviving legal
assignments. Reserve the new preferred keys before trying fallbacks, in
module, source and semantic-identity priority order. Only a successful
`reserve` inserts an owner. Exhaustion must be handled by the caller.

In the model, remove illegal and reserved candidates before `claim`.
`reservation` proves that a successful insertion uses a previously free
key from the supplied list and leaves lookup on every occupied key
unchanged. `history` extends that fact through any number of successful
insertions. This covers a surviving legal assignment in the original
scope. Reintroduction after removal is a fresh claim. In particular,
do not assume unrecorded names have the stability of a sealed interface.

[BackendNames.lean](BackendNames.lean) covers the case where two
declarations can use the same spelling on different receivers. Fix one
use site and filter the assigned names to declarations that apply there.
The overlap predicate must report every pair that can apply together.
It can report more pairs, and it need not be transitive.

- `project_reservation` proves that a successful reservation either
  leaves this view unchanged or inserts a free key into it. Otherwise
  an applicable owner of that key would have blocked the reservation.
- `shared_history` projects the sequence of successful choices to
  single-key requests and uses `history` to preserve lookup at the site.
  The theorem starts from the surviving assignments. It assumes the
  same applicability rules for them throughout the extension. It makes
  no claim about candidates that failed, or the supply of fresh names.

In the [allocator](../../../kio-rs/src/backends/public_names.rs), `owners`
groups the surviving claims and accepted additions by native key. The
`any` test in `reserve` must examine every possible competitor, including
one after a disjoint claimant. Each success appends one owner. Reading
that sequence as a list in reverse insertion order gives the environment
in `record`. Reversing a key's owner list preserves the Boolean test.
The ordinary allocator and Go host methods conservatively treat all
claims in the group as overlapping.

For [Swift product fields](../../../kio-rs/src/backends/swift/rows.rs),
`fields_can_overlap` decodes a position and an optional nominal type
from each claim. At the same position, two different required nominal
types cannot both hold. At different positions, a nominal value cannot
itself be the product needed to reach a descendant. All other pairs
compete. This reasoning assumes Kio's generated product and nominal
conformances and the same paths in the getter constraints. The
[Swift client](../../../test-data/emissions/swift/named_product_row_history/)
exercises the earlier spelling, a competing addition and a disjoint
member that can reuse the spelling. The Rust test
`conditional_members_share_names_only_for_disjoint_receiver_types`
also introduces a later claim that competes with only the second owner.

A reference is correct if the renderer uses its resolved owner's allocated
key and the host looks it up in that scope. The insertion result then
returns that owner, and the history result preserves the lookup after an
addition. Uniqueness alone would allow a permutation of two references.
Trace *both* ends, including support files and references from a separate
declaration renderer.

| Target | Allocation and reference paths to check together |
| --- | --- |
| JS | [Export and provider paths](../../../kio-rs/src/backends/js/return_names.rs) feed the factory's property keys and captured provider access. |
| TS | Use the JS paths for runtime properties. Check [declaration-only identities](../../../kio-rs/src/backends/ts/catalog_names.rs) as well as uses in the public signatures. |
| Python | [History](../../../kio-rs/src/backends/python/history.rs) supplies the runtime paths and [stub](../../../kio-rs/src/backends/python/stub.rs) declarations. Check package modules and the support imports separately. |
| Java | [Nested owners](../../../kio-rs/src/backends/java/naming.rs), classfile keys, provider methods and callback interfaces have distinct constraints. Follow the facade's lookup from the Java spelling to the serialized Kio owner. |
| Rust | [History](../../../kio-rs/src/backends/rust/name_history.rs) and row names supply public modules, traits and wrappers. Check the wrapper's call to the resolved body and distinguish crate aliases from those local paths. |
| Go | [History](../../../kio-rs/src/backends/go/history.rs) supplies receiver and method names. Compare receiver scope, exported case and the method used on the provider. |
| Swift | [History](../../../kio-rs/src/backends/swift/history.rs) supplies public selectors and providers. [Rows](../../../kio-rs/src/backends/swift/rows.rs) may share a spelling only when their receivers are disjoint. |
| Haskell | [Module paths](../../../kio-rs/src/backends/haskell/path_plan.rs) and term selectors must agree with qualified references, native export lists and module exposure. |

The production test `sealed_prefixes_keep_their_owners_across_later_collisions`
checks four additions, four preferred spellings and all eight partitions
into consecutive generations. At each boundary it compares a replay in
reverse declaration order against the recorded map and resolves each use
back to its owner. The check covers 2,048 histories in one scope. It does
not establish completeness of a target's family function, legality of every
identifier, freedom from capture by a private local, or agreement of every
rendered use with the table.

### Java argument classes

For a [wide method](../../../specs/backends/java.md), the owner is the
function, including its side and module. An equal parameter layout does
not make two methods interchangeable. The class and its factory are
separate claims. The former competes with other members of `Shapes`
and the latter with methods on the receiver. If a sealed generation
removes and reintroduces a method, replay must allocate its class again
even if the set of keys is unchanged. Otherwise a later declaration
could take its spelling. The emitter test
`argument_builders_and_exported_methods_keep_their_sealed_names`
covers this case with an unsealed method that sorts first.

In [`WideArguments`](../../../kio-rs/src/backends/java/emit.rs), number
the distinct boxed declaration types in order of first occurrence.
After each prefix, the representative of each number is its first
slot. An existing type reuses its number and a new one appends its
own position. Thus the setter and accessor for slot `i` use the same
type parameter and array index. Substituting actual types at the
representative slots preserves these equalities. Doing the numbering
after substitution would instead merge independent variables that
both erase to `Object`. The builder clones the array on each build,
so later setters cannot change an earlier argument object. This
argument assumes the caller supplies the required values through the
typed API. It does not establish that every slot was initialized.

### Inherited Java methods

Allocation has to exclude a native member even if overriding it would
happen to compile. Each exported namespace class, provider implementation
and row view inherits methods from `java.lang.Object`. This affects exports,
provider methods, provider getters and row projections. Two declarations with different
generic signatures can have the same parameter types after erasure.
Return types cannot distinguish methods.

The [classifier](../../../kio-rs/src/backends/java/naming.rs) splits the
possible collisions by the number of Java parameters.

- Zero. The eight inherited names are `clone`, `finalize`, `getClass`,
  `hashCode`, `notify`, `notifyAll`, `toString` and `wait`. These are the
  only possible conflicts for getters and projections.
- One. The only reference signature is `equals(Object)`. A method or
  package type variable erases to `Object` even when its instantiation
  in a client is more specific.
- The remaining overloads of `wait` take a primitive `long` or a primitive
  `long` and `int`. All parameters of the methods considered here are
  references. No other inherited signatures remain.

This argument concerns the types at the call site too. A Java caller
passing a primitive `int` to `wait` can select the inherited `wait(long)`
before Java considers boxing. The generated adapter already has a
reference. The generic `wait(T)` accepts that reference without unboxing,
so the primitive overloads cannot win. The client passes a boxed integer
through a Kio function and requires the provider to observe that same
object.

For an export or provider method,
[`java_object_erased_parameters`](../../../kio-rs/src/backends/java/emit.rs)
puts a distinguishing token in the place of each bound type or live
nullary host parameter. These are exactly the unbounded variables in the
signature. A retained nominal has its own interface. A nominal application,
product, sum, function or universal uses a named carrier. None of those
erases to `Object`. Apply the same parameter layout as the declaration.
A type stage contributes no parameter, a unit adapter drops its slot,
an identity keeps the token, and a grouped product or wide shell hides
all enclosed tokens behind the carrier. Thus precisely the tokens left
as whole parameters denote erasures to `Object`. The live path checks
the result against the rendered parameter types in debug builds.
[History](../../../kio-rs/src/backends/java/history.rs) makes this
decision using the host declarations live in the relevant generation.

The getter and row allocators reserve the nullary names. For an export or
provider method the classifier excludes the preferred key only at a
conflicting signature. Removing trailing underscores places all possible
competitors in the same family. An underscore suffix cannot produce an
inherited name. Thus the shared allocation argument applies separately
to the methods of each namespace class and provider. The exported method
invokes the field initialized from its original Kio name. Changing the
Java spelling leaves the interpreter lookup unchanged.

[The Java client](../../../test-data/emissions/java/object_method_names/)
implements and calls all nine conflicting signatures and uses legal
overloads without a suffix. It distinguishes `wait` from siblings that
occupy the first two alternatives. In [the history case](../../../test-data/emissions/java/method_legality_history/)
a later sibling cannot take an earlier method's fallback. A change to
the parameter list can also make a formerly legal spelling unavailable.
Only the affected method moves.

### When two Swift getters can apply

A row `A & B & C` has the shape `Product<A, Product<B, C>>`. Its last
field is the entire second tail, even if `C` is another product.
[BackendReceivers.lean](BackendReceivers.lean) fixes a receiver tree
of products, nominal values indexed by their declared heads and other
types. Each claim specifies a path and may require a particular nominal
at that path.

- At equal paths, two satisfied requirements must agree whenever both
  name a nominal. A missing requirement permits either one.
- If the first path ends at a nominal, no proper extension can be
  satisfied. `outside` factors the second path at the end of the first.
  The next step would require the nominal to be a product. A left
  field and the remaining tail are siblings, so neither excludes the other.

`shared` derives the overlap premise of `shared_history`. Hence `stable`
preserves lookup for every such receiver through the allocator's
successful additions. This uses distinct nominal identities and the
conformances generated by Kio. It does not treat an arbitrary conformance
introduced by a client as evidence of a Kio type.

The [renderer](../../../kio-rs/src/backends/swift/rows.rs) emits one
direct access to the second field and names further skips by powers of
two. Each skip of width `k` is itself defined by one right edge and
skips totalling `k - 1`. Those skips are strictly smaller, so induction
from the single-edge protocol justifies the composed projection.
`span` proves the sum by subtracting the greatest power of two no larger
than the remaining distance. `projected` shows that the resulting path
selects the field at the requested index of every row of length at
least two.

[The compiler comparison](../native/backend.rs) takes the actual location,
claim builder and overlap predicate. It compares the value path, type
path and complete ordered constraints at 2,049 locations, including both
final and internal slots. It also compares all 35,721 ordered pairs of 189
claims after building and decoding their identities. It supplies simple
distinct nominal names and an opaque selector key. The spelling proof
above accounts for encoding distinct source identities. The ordinary
allocator and Go host-method allocator compare every pair in a group,
so they satisfy this overlap premise directly.

### Choosing a name and proving there is room

[BackendAllocation.lean](BackendAllocation.lean) starts one step earlier.
The input is one generation in a scope, with the surviving assignments
and the incoming requests already sorted. Treat the normalized names and
declaration identities as distinct sets of integers. Preserve equality
within each set. Flatten the owner buckets into pairs of key and identity.
A key is available exactly when it is outside the union of reserved and
locally forbidden keys and no owner of it competes with this request.

The first pass tries each preferred key. The second visits the displaced
requests in the same order, trying each fallback sequence up to the first
absent candidate. The Rust iterator is lazy. Taking a finite prefix through
the first success gives exactly the same choice, since failed attempts
leave the owner table unchanged. If the iterator is exhausted, the model
needs the entire supplied sequence.

- `pass_correct` accounts for every request and proves the count of new
  assignments plus failures equals the number of requests. At any use
  site where the owner applies, lookup of its assigned key returns that
  owner. The proof of lookup uses the same overlap premise as
  `project_reservation`.
- `preferred_lookup` fixes the owner of an available preferred key.
  If no earlier request prefers that key, its direct claimant wins
  even if an earlier request could use it as a fallback. The first
  pass only tries direct claims. The second preserves their lookups.
  A sealed owner can make the key unavailable before either pass.
  This reasoning applies wherever the two-pass allocator receives
  separate preferred keys and exclusions. A renderer that substitutes
  a fallback before allocation can violate the premise.
- `epoch_correct` composes the two passes. An exhausted request has an
  exclusion or a competing owner for **every** preferred and fallback
  key. A blocker remains present when the table grows. This concerns
  the chosen priority order, without reassigning previous winners.
- `enough_names` rules out exhaustion if each request supplies at least
  as many distinct normalized keys as there are exclusions, surviving
  assignments and incoming requests combined. A failed request would
  leave at least one fewer assignment than that count permits.
- `suffix_lookup` proves success for an individual request with that
  many fallback keys of successively increasing width, even when a
  different request cannot be satisfied.

For an underscore sequence, removing a fixed prefix or folding ASCII
case leaves each new suffix one byte longer. This applies to JavaScript
return properties, the TypeScript catalog, Python stub names, Java export
fields, Rust row names after removing the raw identifier prefix, Go
export and method names, and Swift selectors and row fields. A Go host
method starts from its own contextual base. Haskell row names append
apostrophes instead. In each case take the requested prefix only if its
ordinals and spellings fit the target and the allocator. The count uses
the full collision family, including support names.

Width need not increase for bounded [Haskell module paths](../../../kio-rs/src/backends/haskell/path_plan.rs)
or [Java classfiles](../../../kio-rs/src/backends/java/naming.rs).
A truncated stem with an ordinal can collide with a later preferred key.
Count distinct native keys after normalization or use the exhaustion
result and inspect the caller's handling of it. In particular, a proof
about suffixes alone cannot justify an assertion that a bounded namespace
has room.

[BackendBounded.lean](BackendBounded.lean) gives a sufficient count for
the [bounded stem builder](../../../kio-rs/src/backends/skin.rs). The
stem is a nonempty ASCII component. While there is room, the builder
repeats the separator. When that no longer fits, it shortens the stem
and appends one separator and the decimal count. The trailing digit
run recovers the count in the second case. In the first case the last
character is a separator, so subtract the original stem length.
This works even for stems ending in digits or a copy of the separator.
`recover` proves the width bound and the inverse. `folded` permits ASCII
case folding before truncation. Both separators and all digits survive.

Let the remaining budget be `b` bytes, after the fixed parts of the
path component. For `b ≥ 3`, all positive counts below `10^(b−2)` fit,
since the ordinal leaves room for one stem byte and a separator.
`assigned` uses this ordinal as the rank in `suffix_lookup`. Include
exclusions and all other requests in the required count. A preferred
spelling may itself equal a numbered fallback. The bound uses only the
distinct fallback keys. The iterator must supply the indicated prefix,
with representable additions and lengths.

For Haskell, a directory uses its full component budget. A leaf reserves
the longest of the module suffixes. Restoring a fixed parent preserves
the inverse. For Java, use the budget for that class after accounting
for enclosing names, storage and the classfile suffix. The compact
Java class names start after the last readable ordinal. For a nonempty
ASCII stem and budget $b$, the readable count is the larger of the
number of extra separators that fit and $10^{\max(0,b-2)}-1$, limited
to representable ordinals. If the power of ten overflows, the readable
branch already covers every representable ordinal.

In the compact sequence, width $n+1$ adds $28 \cdot 38^n$ keys.
The first character excludes digits. Both alphabets remain injective
under ASCII case folding. `enumerate` proves the digit bounds, the
inverse rank and exact exhaustion for every index below the machine
limit, even when the counts saturate. The offset into this sequence
and the preceding readable count must fit together. `assignedCompact`
uses only compact keys in the allocation bound, since some also occur
in the readable prefix. Count illegal keys such as a single underscore
among the exclusions.

[The comparison](../native/backend.rs) checks 5,016 choices of stem, budget,
separator and ordinal against Rust, including Haskell filename checks
and the Java readable prefix. It compares compact names at width and
word boundaries, and independently enumerates the entire folded set
through three bytes. It also exercises the last representable ordinal
in both branches that produce Java names. A change of alphabet, owner
or digest-based relocation needs its own collision check.

The [comparison](../native/backend.rs) compiles the production allocation
function. It checks the exact spelling for each identity and the ordered
list of failures against Lean. Three requests have independently chosen
preferred keys. All eight possible sets of competing pairs are covered,
including a third owner competing only with the second. The comparison
also varies a reserved key, a forbidden key, a surviving or newly forbidden
assignment, and the supply of fallbacks. A retired assignment must always
disappear. Uppercase and lowercase spellings compete for the same key.
Together these give 5,184 inputs. This check connects the pass to the
model independently of each backend's choice of names and scopes.

### Partitioning the allocation history

The allocator can work on smaller groups if every candidate belongs to
the same group as the preferred key. For instance, grouping by the exact
preferred spelling would separate `K` from `K_`. If two owners want `K`,
one can end up taking the other group's `K_`.

Fix a native scope and any one group. In [BackendFamilies.lean](BackendFamilies.lean),
`sameBusy` proves that projecting the table onto that group preserves
the answer to every competition query inside it. By induction over the
candidates this preserves the first successful choice. Outside requests
cannot change the projected table. Inside requests make the same choices
and fail in the same order. This proves `pass`. All losers came from the
original list, so the argument applies again to their fallbacks.
`grouped` preserves both the assigned names and the exhausted requests.

In [the production replay](../../../kio-rs/src/backends/public_names.rs),
a claim keeps its identity and native scope. A change of preferred name
puts that entire scope in a single group. In a partitioned scope the
preferred keys stay fixed. Priority matters only among new assignments
in a given generation. A label change can affect that priority without
changing which claims compete. Deleting retired owners and excluding
newly forbidden assignments commute with projection.
An owner that stays assigned is in its preferred group by the preceding
step. Consequently filtering incoming owners by group and filtering out
survivors commute. Sorting uses only each claim's module bit, source bit
and identity, so sorting a subset preserves the original relative order.
`Families.history` composes the resulting steps. A skipped untouched
group would retain all its owners and receive no requests. A group with
no live owners contributes nothing. In an unconstrained group with no
competing preferred keys or reservations, induction from the empty table
gives every owner its preferred key at every generation. This justifies
returning those keys directly.

[BackendHistory.lean](BackendHistory.lean) derives the surviving entries
and the incoming list from each complete inventory. `retained` requires
the same owner, a still legal key and no withdrawal followed by a new
claim in the same generation. `request` gives exactly the owners left
without a key. A visible lookup survives filtering as long as its own
entry stays. By `epoch_correct`, neither pass can displace that lookup.
Induction over successful generations gives `stable`. A renewed owner
must compete again. `renewal` puts the new assignment among its legal
candidates and recovers its identity at every applicable site.

`inventory` proves that the owners in the result and those reported
as failures together are exactly a permutation of the active owners.
Partition the requests by survival, then apply the permutation law for
each allocation pass. Thus even a failed allocation cannot silently
lose a request or retain an inactive owner. Given enough distinct keys,
the failure list is empty. `lawful` shows that every resulting key is
allowed and either survives from the previous table or comes from the
owner's current candidates. A key can survive a change of preference.

[Delivery.publish](BackendDelivery.lean) starts with an empty record
and a supplied history. It obtains one table for all the exports. For
each applicable receiver, assume coverage of the declarations, faithful
file layout and reading, a sound test for competing names and the local
operation rules. Every active export visible there has a legal name
that reads back its own signature and code. In particular, no separate
assumption of successful allocation or prior publication is required.
The proof uses the same pages and writes for every export in a scope.

The [Go replay](../../../kio-rs/src/backends/go/history.rs) must supply
the inventory at each version. A removed method may still be the only
use of a type. Conversely, two removed declarations may require
incompatible definitions of the same type. Counting removal records
would give the wrong owners in both cases.

[Boundary preparation](../../../kio-rs/src/backends/boundary_facade.rs)
compares declarations by qualified name. A current host type or public
newtype determines which old methods still have compatible signatures.
An alias of the same name does not supply a nominal identity. Without
a current nominal declaration, the compiler compares
the declarations needed by the old methods and any retained host type
of the same name. A conflict rules out the type and methods that need
it. A private declaration cannot settle that conflict. The same check
runs on each sealed version and on the final package. Go reserves an
index for each surviving type and requests its other names according
to its representation. A type used only by an old method therefore
keeps its index across versions, while a discarded type releases it.
This is the argument for the inputs to the history proof. Lean does
not reconstruct the inventories from Kio signatures.

The model assumes a unique request per owner, priority order, stable
native equivalence and a sound overlap test for the chosen site.
[The comparison](recorded.rs) starts the Rust recorder with complete
inventories in a different order. It checks every owner after each of
three sealed versions and after a provisional addition. The 432 histories
vary preferred names, a reservation, a newly forbidden key, renewal and
disjoint receivers. Removing an owner and restoring it later is distinct
from replacing an owner in a single version, even with an identical
signature. Comparing every prefix catches a wrong decision that a later
removal might hide.

How many keys suffice across a history? Count only the current requests
in one scope. Each owner occurs once. Give each request at least that
many distinct normalized keys plus the number it excludes. The keys
can include the preferred spelling and any fallbacks. This is a
sufficient bound. Disjoint receivers can often share a smaller set.

In [the history proof](BackendHistory.lean), `owners` shows that moving
a request to the assigned or retry list preserves the multiset of
owners. Retained and incoming owners are disjoint and active, so their
total count is bounded by the size of the current inventory. Apply
`enough_names` to the incoming requests. The new table again has no
duplicate owner (`allocated`). Induction gives `succeeds` for every
finite history meeting this bound. For example, after the only export
is withdrawn, its replacement can win the very same key even if
neither has any fallback.

A saved caller needs only the names it uses. For example, another
export may disappear and surrender its key to a new declaration.
The table as a whole no longer extends the original one. Starting
from the empty record, `coherent_run` proves that each visible entry
resolves to its own owner. Filtering cannot displace a retained entry
and allocation preserves coherence. After successful allocation,
`available_name` finds a key for each applicable request, whether
inherited or new. Thus `build` constructs a rendering for any body
scoped over those owners. By [lexical lookup](BackendReferences.lean)
and `stable`, the same text still resolves to that body after any
successful sequence in which the owners used by the body keep their
legal assignments. `generate` combines these results. Starting from an
empty record and the stated supply, it constructs the allocation and
the body, and derives successful lookup after compatible changes
without assuming either run succeeds. This argument fixes the use
site. Each host must also justify its scope and overload rules.

Check closure on the candidate prefix actually tried, including its last
element. These are the cases for the shared allocator.

- Strip trailing underscores for JavaScript, TypeScript, Python, Java
  fields and methods, Rust, Go exports and Swift. Strip Rust's raw
  identifier prefix before comparison. Each ordinary fallback adds
  underscores, so stripping the suffix gives the same key. The Swift
  lexical binder has one claim and sees all enclosing reservations.
  Go's contextual host methods use one group for the entire scope.
  Haskell row names use the same argument with apostrophes.
- For [Java owner types](../../../kio-rs/src/backends/java/emit.rs)
  and [Haskell module leaves](../../../kio-rs/src/backends/haskell/path_plan.rs),
  count the distinct owners over the whole history, including retired
  ones. Call this count `n`. The small-group test requires room for
  `n` appended characters after filename overhead. Case folding cannot
  identify two different suffix lengths. There are at most `n - 1`
  other assigned owners. A Java owner can forbid its own preferred
  spelling, and getter reservations occupy a separate scope. Haskell's
  rejected overlong leaves cannot equal any of these fitting candidates.
  Private Haskell leaves also compete with the public owners already
  included in the count. Some ordinary suffix must therefore succeed
  before shortening can occur. If the size test fails, Java groups
  all owner types together and Haskell groups the whole folded parent
  directory together. Shortening a leaf cannot change its parent.

[The replay comparison](allocation.rs) runs the grouped Rust allocator
and the same epoch operation on the entire scope for 4,000 histories.
It varies collisions, reservations, changing legality, applicability,
retirement, reintroduction and changes of preference or source priority
for a surviving owner. Separating fallback collisions must cause
a disagreement.

Even a generation with no live declarations reaches the
[observers](../../../kio-rs/src/sig/replay.rs) as a checked package.
It retires the last export while leaving retained host declarations
available to their own allocation scopes. The Go and Python clients
check a later reintroduction. The Swift client uses a retired host
method whose payload type kept its disambiguated name.

### Recovering bindings at the use site

[BackendReferences.lean](BackendReferences.lean) connects the allocator to
lexical lookup. Fix the receiver, namespace and qualifications that determine
which declarations compete. Project the table to those declarations. If
each surviving entry resolves to its owner, `coherent` proves the same for
every visible entry after both passes. This covers the case where a key
also belongs to a declaration invisible at the site.

In the source tree, a reference gives a resolved owner or the distance
to its binder. In the native tree, both use a spelling. The emission
relation chooses a key belonging to the owner or takes the key at the
given depth. Each binder uses a fresh key in the same namespace. The
independent linker first searches from the nearest binder outwards and
only then consults the declaration table.

- `generate` constructs a rendering for every scoped tree of references,
  calls and abstractions over the initial and incoming visible owners,
  given sufficient candidate supply. Local keys range over an unbounded
  enumeration of legal names. The sum of the occupied indices plus one
  witnesses freshness. A real emitter can use any free legal spelling.
- `resolves` recovers the exact tree for **every** such rendering, including
  after an extension that keeps the previous global lookups. A newly
  added global can even have the same spelling as an old local. Lookup
  still finds that local first. Old global uses had no local in the way.
  A subsequent allocation gives the required extension by `epoch_correct`
  when its initial entries include the earlier table.

At a qualified occurrence, apply the argument first to the qualifier and
then in the selected scope. Type and value namespaces require separate
projections wherever the host separates them. A target must establish
that the printed use follows the original owner or binder position.
For example, two wrong references exchanged by a renderer need not cause
a duplicate declaration. Swapping owners, losing a level of lexical depth
and allowing a binder to capture a global each break a checked theorem.

The following [emission cases](../../../test-data/emissions/) exercise
the corresponding host lookups. The host compiler, typechecker or runtime
interprets the real declarations and use sites.

| Target | What the client distinguishes |
| --- | --- |
| JavaScript | `return_name_history` selects the recorded property, then the renewed one after withdrawal. |
| TypeScript | `type_binder_hygiene` checks the caller's generic relationships under nested binders. |
| Python | `return_path_binder_hygiene` checks separate protocol identities with both typecheckers and a runtime client. |
| Rust | `module_alias_scope` reaches aliases with identical leaves through their respective module paths. |
| Java | `source_module_runtime_shadow` uses module names that also denote runtime and library types. |
| Go | `item_name_collisions` calls through distinct dotted, underscored and escaped module paths. |
| Swift | `provider_qualifier_shadow` distinguishes provider namespaces from module qualifiers and support names. |
| Haskell | `history_retained_shadow` exercises the surviving view and rejects an incompatible reference. |

### From a shadowed source name to a native reference

A source occurrence can have the same spelling as several enclosing
binders. The nearest one wins. The [lexical proof](BackendLexical.lean)
connects that rule to the distinct binder positions above. A stack pairs
each live source name with the spelling chosen for that binder. Lookup
on the source side uses the first component. Lookup after renaming uses
the second. Both must return the same lexical depth or the same global
owner, including when the original reference was unbound.

1. [NameCollector](../../../kio-rs/src/pass/alpha_normalize.rs) reserves
   the whole declaration before entering its first binder. This includes
   later unqualified paths. For a fixed base, [indexed_name](../../../kio-rs/src/naming.rs)
   inserts the decimal suffix before the trailing underscores. Removing
   the fixed prefix and trailing underscores recovers the index. Thus the
   stream from 2 has distinct keys. For an occupied set of size *n*,
   `reserve` finds a free key in the first *n* + 1 candidates. This assumes
   representable indices and strings. Retaining old reservations when a
   scope closes can change the suffix, never the owner.
2. `BinderNormalizer` pushes under the original name. It freshens an
   active name or one reserved for an inserted head. A fresh key occurs
   neither in the original inventory nor in the live stack. An unchanged
   key could equal a live spelling only if that binding originally had
   the same name. This contradicts the choice to keep it. These are the
   two cases of `push`. The anonymous discard introduces no readable name.
3. `bare` follows an ordinary value reference. At the nearest matching
   source binder the replacement is precisely the top spelling for that
   name. At a nonmatching binder the inner spelling cannot coincide with
   the desired one. For a bound use this follows from distinct live keys.
   For a free use it follows from reserving the original spelling.
   `inserted` handles a protected global call head separately. This uses
   the compiler's classification of the occurrence as a synthesized head.
   A qualified path goes through module resolution, outside this local
   substitution. Type paths have their own lookup.
4. The [visitor](../../../kio-rs/src/pass/visit_mut.rs) visits a let
   initializer before entering its binder, visits the body with the new
   entry and pops on return. Functions extend the stack for the body.
   `program` reconstructs the entire value-binding tree with the independent
   linker. The nonrecursive binding is represented as application of a
   lambda to its initializer, so only the body sees the extra slot.
   A closure keeps the environment at its definition. Reusing the
   spelling after popping cannot alter the saved reference.

A later parameter list may hide an input whose projections or initial
recursion state still need that slot. [Lowering](../../../kio-rs/src/pass/desugar/mod.rs)
gives the input and these generated reads a private key. Its separator
cannot occur in a source identifier. The pattern's node ID distinguishes
inputs in the signature. Recursive inputs without a pattern use fresh IDs
from the separate [synthesized range](../../../kio-rs/src/ast.rs).

Count the slot once in the lexical stack, under its written name.
`NameCollector` reserves both keys. `BinderNormalizer` chooses the output
spelling by the written name and pushes that spelling under both keys
until the same exit. Thus `push` and `bare` still apply to ordinary names.
For a private read, the later binder can hide the written name but has
a different key. The private lookup still returns the output spelling
of the intended slot. No extra binder changes the lexical depth.

At emission a reference to a bound slot has already been distinguished
from a reference to another module. Check that distinction at each
translation of a surviving let.

| Backend | Where the initializer ends and the new binding begins |
| --- | --- |
| JavaScript and TypeScript | [lower_statement_spine](../../../kio-rs/src/backends/js/emit.rs) computes a shadowing initializer in the enclosing block. Its temporary feeds a nested declaration. This protects a same-named module function from the temporal dead zone even when there is no enclosing local. Both targets execute this runtime. |
| Python and Java | The [serialized expression](../../../kio-rs/src/backends/serialized_runtime_ir.rs) carries the normalized key. [Python](../../../kio-rs/src/backends/python/runtime.py) and [Java](../../../kio-rs/src/backends/java/runtime.java) evaluate the initializer in the incoming map and extend a copy. A saved closure still has the old map. |
| Rust | The [block](../../../kio-rs/src/backends/rust/emit.rs) evaluates the right side before the new local enters scope. The emitted body and its bound references use the same escaped key. |
| Go | The [statement emitter](../../../kio-rs/src/backends/go/emit.rs) assigns to a fresh destination with the prior lookup table, then pushes its mapping for the body. |
| Swift | The [immediately invoked closure](../../../kio-rs/src/backends/swift/emit.rs) uses the same prefixed key for a local and its uses. The value is emitted before the push. Distinct active names prevent self-capture. |
| Haskell | The [native emitter](../../../kio-rs/src/backends/haskell/native.rs) handles a shadow separately when a recursive let could bind inside its own initializer. The monadic bind also receives its value outside the continuation. |

The Rust comparison `value_references_keep_their_owner_across_local_freshening`
checks all 256 choices of three binders and a reference over four names,
including two likely suffixes. It recomputes the owner at each initializer
and in the body from the original prefix. The
[executable case](../../../test-data/goldens/00_success/exec_captured_shadow_identity/)
uses distinct strings with identical types for the module function,
qualified call, neighboring parameter and two escaped closures. These
distinguish capture from a mere change in printed spelling.

## What a declaration proves

Interpret a type by a relation between source values and their host
representations. For a product require both component relations. A function
must map related arguments to related results. For a polymorphic function
the argument must work for every admissible choice of relations. This is
stronger than checking whether a host accepts its signature.

[BackendTyped.lean](BackendTyped.lean) makes this precise for a structural
fragment. A source interpretation assigns an arbitrary type to each
parameter. A target interpretation assigns one common carrier to all
parameters. The relation for each parameter can differ even when two
parameters have the same representation. Products keep their slots, sums
keep their tags and functions map related inputs to related outputs.

`Typed.agreement` proves by induction on expressions that related
environments yield related results. The branch case rules out unequal
tags and extends both environments with related payloads. The closure case
extends the captured environments with an arbitrary pair of related
arguments. Application uses the resulting function relation. The
`Typed.pick_payload` corollary connects the three-arm example below to a
source operation that simply removes the tag. A negative control swaps
the slots of two distinct parameters in the target environment. The swap
still has a valid erased type but fails the agreement proof.

This theorem covers pure structural expressions under an outer type
assignment. It assumes preservation of structural layouts. It excludes
internal type abstraction, nominal operations, host primitives, casts
and the parsing or execution of emitted text.

### Checking an untyped implementation

[BackendErasure.lean](BackendErasure.lean) separates three inputs. The
source expression has a type. The declaration gives the public argument
and result types. The executable body has no type indices. Its instructions
can project a nonexistent field or apply a value that cannot be called.
Such an instruction has no execution rule on that input.

`verify` compares the declaration with the source types and the body with
the lowering of the expression. This is a check on modeled instructions.
The connection to host syntax requires the emitter argument below.

- `correct` constructs an execution on every related environment. For a
  closure, the body runs with its saved environment extended by the new
  argument. A host function supplied as input must accept every related
  argument and return a related result. `unique` excludes any other
  result under the same host operations.
- `specialize` relates two ways of instantiating a signature. We can
  interpret the parameters by the representations of their actual types,
  or substitute the types first. The two agree even when a parameter is
  itself a function. At the function input the implication runs backwards.
- `published` combines these results for any substitution of structural
  types. For data results, `result` proves that a partial decoder returns
  the exact source value. It needs only a left inverse on each leaf
  encoder's image. Products and sums preserve their slots and tags.
  Function results carry the call guarantee instead of data equality.

The negative controls return the wrong slot, accept the wrong public
result type, substitute a function's argument type for its result and
swap fields when decoding. Each must first compute the wrong result.
The corresponding general proof must then fail.

The host operation in this argument is deterministic and pure. The
[ordered call argument](BackendStages.lean) tracks effects separately.
Nominal sealing, internal type abstraction and a particular host's casts
require the corresponding representation laws.

For example, `keep_left` proves that projecting the first slot implements
`(A, B) → A` when both slots use the same erased carrier. The proof takes
the first part of the input relation. Reading the second slot cannot
supply that premise for arbitrary `A` and `B`. `callback` composes the
function and argument relations for one application. Use an outcome as
the result when observable calls matter. Then the result relation must
include heap, event and exception correspondence.

To check the following fragment, save it as `src/api.kio` in a new
package. Use `bridge { api }`, one target per host,
and separate output directories. For instance, the JavaScript target
can use `target js { out "out/js/" }`. Inspect the result of `kio build`
at the call sites described below.

```text
mod api;

import __intrinsics__;

host type Text role(str);

pub fn keep_left[A][B](left: A, _right: B) -> A { left }

pub fn pick(item: Text | Text | Text) -> Text {
  __either__[Text][Text | Text][Text] (
    , item
    , .(a: Text) { a }
    , .(tail: Text | Text) {
        __either__[Text][Text][Text](tail, .(b: Text) { b }, .(c: Text) { c });
      }
    );
}
```

`pick` has two immediate inner handlers without tail captures. Hence the
recovered node has three arms, in order, and each arm returns its bound
payload. For `keep_left` follow the return value in the body as well as
the argument that fixes the public return type.

| Host | Projection in this fragment | How the result reaches the caller |
| --- | --- | --- |
| JS and TS | The named wrapper advances twice and packs the arguments in order. The body reads `_0` and returns that binding. | JS returns the value directly. The TS declaration uses the first type parameter for both the first argument and the result. |
| Python | The interpreter looks up the bound first parameter in the local environment. | The stub ties the first argument to the return type. The interpreter must implement that relationship independently. |
| Java | The serialized body looks up the first parameter. The wrapper passes arguments in order. | The cast to the first type variable is justified by the returned binding. The erased method descriptor alone gives no such guarantee. |
| Rust | The erased closure clones the first value handle. | The public wrapper unpacks with the first parameter's representation witness. Packing and unpacking must be inverse on that carrier. |
| Go | The closure copies its first input to its result temporary. | The generic method returns the first type parameter through the corresponding conversion. |
| Swift | The body selects product slot zero and returns it. | The wrapper uses the first type witness. A checked cast alone could still trap. |
| Haskell | The native body returns its first value binder. | The facade sequences both operands and returns the result in the caller's monad with the first type variable. |

The [polymorphic export case](../../../test-data/goldens/00_success/ffi_export_poly_roundtrip)
passes a string and an integer to the generated function. A control can
leave the public types intact and return the second binding in a copy of
each emitted body. JavaScript, the TypeScript runtime and Python then
print the integer. In Java the conversion to the caller's string fails.
Go, Rust and Swift reject the representation at the result boundary.
Haskell rejects the definition during typechecking because the two
universally quantified parameters are distinct. This tests the mapping
from a host binding to a projection independently of the declaration.

The derivations depend on the carrier laws at each boundary. The next
two arguments address how a domain is divided into arguments and which
operations an ordinary host can perform on a nominal value.

### Joining a public name to a body

Consider one native lookup site. Take the owners visible there and a
table of active functions indexed by origin. A name may remain reserved
after its function leaves the table. A function that remains can change
its body. Its recorded name still selects that owner.

[BackendPackage.lean](BackendPackage.lean) gives the argument in four steps.

1. `assign` uses the two allocation passes. If potentially competing
   declarations at this site compete in the allocator, the previous
   assignments are coherent and each request has enough legal candidates,
   each visible request gets a key. `retained` preserves an earlier
   key and owner even if another request runs out of candidates.
2. `render` visits the entries, omitting owners with no current definition.
   `retrieve` proves that a lookup for an active owner finds its image.
   Every visible occurrence of the key must resolve to that same owner,
   so any first hit gives that image. A permutation keeps the required
   occurrence. In particular the two traversals in `pair` can differ.
3. For a structural function, one traversal emits a declaration, the
   other an untyped body. `checked` derives the verifier's premise from
   lookup. `client` combines allocation, both traversals and execution.
   For **every** substitution and related input the body runs, produces
   a representation of the source result at the declared result type
   and cannot produce a second answer. No assumption of distinct
   representations for different parameters is needed.
4. For effectful operations, `call` instead applies the body simulation
   to the selected code. Its premises include the local implementation
   laws and related input environments. Its conclusion includes failure
   and the trace preceding it. The structural theorem alone says nothing
   about effects.

In the [boundary catalog](../../../kio-rs/src/backends/boundary_facade.rs),
the semantic index is a `BoundaryFacadeSiteId`. Equality checks the
module segments and the role with its source name or nominal and member.
An export and a host function cannot become equal through a shared
leaf spelling. A duplicate site fails preparation. Looking up the same
site returns the stored callable together with its origin. The public
name is a separate, native key. To instantiate the proof, follow it
through the wrapper or field to that same function, then read its body
and result conversion. The [file readers](../hosts/projections.rs) do this
for projections. The argument requires that both renderers enumerate
the active owners and implement their respective operations faithfully.
In particular it does not grant meaning to a cast just because its
destination type agrees with the declaration.

### Declared results of effectful calls

A relation on all values can preserve a trace while being too weak to
justify a cast at the return boundary. [BackendSignatures.lean](BackendSignatures.lean)
indexes the relation by the type at each use. It uses the same source
terms, instructions, two heaps and evaluation rules as the
[body proof](#composing-an-expression-body). A layout gives a type to
each live environment position. A packet pairs two lists of values at
the types of their corresponding slots.

`Checks` assigns a result type to a body. In particular, both arms of
a choice must return that type even when the two payloads have different
types. Every operation needs a signature at its actual argument types.
Use the interpretation fixed by the host caller. For a type parameter
this can be a different relation at every instantiation. For an arrow,
require the two functions to accept related inputs, preserve traces and
related state, and return related results or the same exception.

The three local obligations in `Rules` have separate uses.

- A call needs the operation law on a packet of the declared types.
  `collect` appends an evaluated argument and its type together. Reversing
  the accumulated native arguments at the end restores exactly this
  order. A failing prefix never invokes the operation.
- A branch needs the same tag and related payloads at the selected
  alternative's type. Extending the environments pushes that type
  before the existing slots. Both branch derivations therefore give
  the same result relation.
- A saved closure must represent the function proved for its body.
  The proof of that body runs under the captured environment extended
  by an arbitrary related input. It applies separately to each invocation.

Induction gives `sound`. Given a coherent allocation, `published` uses
separate traversals for the signature and the executable body. For every
substitution satisfying those local laws, input at the published
parameter types gives output at the **published result type** whenever
execution returns. A failure still requires the same trace, related heaps
and the same exception. A target with erased types must establish each
conversion on the relation for that position. Substituting a single
untyped carrier relation for all positions would not justify that step.

Consider [the public callback](../../../test-data/goldens/00_success/ffi_export_poly_callback).
After the two type steps, `apply_via[K][R]` passes the function and input
to `run_fn`. The helper binds those two values and applies the first to
the second. Reading the two already evaluated values introduces no
effect. This gives `via` in the proof. Its two slots have types
`K -> R` and `K`. `applyVia` derives `R`. `wrongReturn` rules out
`K` as a generic result even if a particular caller chooses the same
representation for both parameters.

| Host | How the callback receives a K and the caller gets an R |
| --- | --- |
| JavaScript | Advance twice and pack the function in field zero and the input in field one. Both the export and helper split that pair in order. The result of the callback passes through unchanged. |
| TypeScript | The declaration uses the callable at K and R, followed by K, returning R. Its JavaScript body uses the same two field selections. |
| Python | The stub's callback alias takes K to R. The facade applies the two type stages and delivers the value arguments to the serialized helper. Its call reads the function binding and the input binding. The reply uses the result variable. |
| Java | The generic method passes the callback and K to the resolved function. The helper applies the callable to the input, so its response is an R. This is the evidence for the cast in the method. |
| Rust | Store the function using the unary function witness at K and R and the input with the K witness. The wrapper reads the argument at K and stores the reply at R. The caller can therefore unpack at R in either storage mode. |
| Go | The deferred function converts its argument to the first local type alias before invoking the callback. Its result temporary has the second alias. The public method extracts this same type from the returned value. |
| Swift | Advance with the witnesses for K and R, in that order. The product has a function witness from K to R and a K witness. Invocation produces the representation requested by the R witness. |
| Haskell | The wrapper sequences the callable and the input. The helper passes the forced input to the function at the two original type parameters. Its monadic result contains R. |

[Two invocations and a returned closure](../../../test-data/goldens/00_success/ffi_export_callback_roundtrip)
exercise `applyTwice` and `makeStep`. Addition cannot distinguish
exchanging its arguments. In [the curried logger](../../../test-data/goldens/00_success/exec_effectful_curried_closure),
the inner body instead prints slot one before slot zero. `makeLogger`
types both operations. Their order follows from sequencing and the
corresponding print events. The case distinguishes the two captured
values on both direct and partially applied calls.

### Using a function returned by a package

Consider a package whose result type becomes `X → Y` after type
substitution. Reading the right file and finding the right definition
is necessary. It still matters which operation a host performs *later*
when it calls that result.

[Callbacks.related](BackendCallbacks.lean) describes an arrow by its
calls. For each pair of related arguments and each pair of related
heaps, invoke the two functions. Require equal traces, related final
heaps and either the same exception or results related at the output
type. This definition recurses on the input and output types, so a
function argument or a further function result gets the same guarantee.
For a sum it requires the same tag and relates only the selected payload.
For a product it relates the two fields at their respective types.

`rules` derives the three body rules above from the following facts.

1. The call instruction takes a function and its argument in that
   order. The relation at the function type already gives the call
   result. No separate assumption about the result of applying an
   arbitrary callback is needed.
2. The two implementations of a well-typed closure each resume their
   own body with the new argument before the saved bindings. For the
   [logger](../../../test-data/goldens/00_success/exec_effectful_curried_closure/),
   the second call sees the second argument at zero and the first at
   one. Use the [capture argument](#saving-and-resuming-a-closure)
   for these two bindings. The induction hypothesis on the body then
   gives the arrow relation.
3. Other operations, such as the two calls to the host's printer, must
   implement their own typed behavior. Nothing here requires a printer
   to leave the host state unchanged.

`returned` applies these rules to [the delivered package](#from-the-package-entry-point-to-a-call).
The retrieved declaration has the source parameters and result, and
the retrieved code is the translation of that export's body. On success
the caller can save the returned function. The pair of heaps at its
next use can differ from the original pair. Apply the guarantee again
after any intervening calls that preserve the heap relation. A failure
on either invocation retains the effects preceding it.

The logger creates two partial applications of the same function,
uses them in turn and calls the first one again. An implementation that
stores only the most recent first argument prints the wrong line.
Two other controls exchange the function with its argument and forget
the tag of a sum with identical payload types.

### Reading a declaration and its implementation

The [projection comparison](../hosts/projections.rs) builds a package and reads
the generated files. For instance, `choose211[A][B](_p0: B, _p1: A) -> A`
returns `_p1`. The first type variable describes the second value. Returning
the first one violates the signature even if both values use one runtime
representation.

The comparison also records the package signature, withdraws the
four-argument projections and adds `_choose202`. The original
`choose202` takes two arguments of the same type and returns the first.
The new function returns the second. Both prefer `Choose202` in Go.
Follow both methods to the values their bodies actually return. With
the recorded signature the original caller still gets the first input.
Building the identical source without that history exchanges the two
methods. Finally restore the withdrawn exports in reversed source order
and compare every declaration and selected slot with the first build
on all eight backends, including both Rust storage modes.

The [Lean driver](ProjectionExamples.lean) constructs the typed projection
from the source positions. It reads the declaration as an arrow between
parameter indices and the executable result as a sequence of right and
left projections. At the final slot the sequence stops on the whole tail.
`Erasure.verify` checks both inputs against the source. The `published`
theorem then applies to arbitrary substitutions for those parameters,
subject to the representation relation.

Why does this detect a wrong slot when every type is the same? Count
right projections. Each skipped argument adds one such projection, both
when constructing the source expression and when reading the body.
Equality of the lowered expressions therefore forces equality of the
indices. `selected` also recovers the declared domain and the parameter
at that index. Apply [`Packets.projection`](BackendPackets.lean) at the
original width after substitution. For any accepted row, `invoked`
proves that execution returns a representation of that very argument.
The last argument can itself be a product. No alternative execution of
the same operation on the same packet can return a different value.

The comparison covers every slot at widths two through four. Use distinct
type parameters in both orders, then a single parameter for all slots.
Build a second package in reverse declaration order, rotating the returned
binding for the single-parameter functions. All signatures must stay the
same. Each changed result must move one slot and all others must stay
fixed. Each reader follows a particular emitted form.

- For JavaScript and TypeScript, look up the wrapper by its exported name,
  follow each type application and compare the constructed product to the
  destructuring assignments. Read the return binding. Only TypeScript has
  a separate declaration to check.
- For Java and Python, read the serialized value-stage binders and resolve
  the body’s bound reference. Match the public method to the entry.
  Follow the Python facade or Java value plan from its root through
  quantifiers to the inputs and result. Check binder identities against
  the serialized signature and the public declaration. In Java the type
  argument to `boundaryValue` must be the declared result variable. The
  helper casts its input at that type and returns the same reference.
  In Python check the independent stub.
  Follow the [loaded body](../hosts/readers/mod.rs) through the entry point.
  In Python check that the result of JSON decoding goes straight to
  package construction and that the public factory uses that package.
  In Java read only the chunks of the builder that initializes the
  package constant. Both factories must pass it to the interpreter,
  whose loader parses the argument directly. For these packages the
  generated interpreter bodies must match the source templates after
  resolving the Java support names.

  The handoff matters even if the declaration and stored body are
  correct. In the two-argument example, change the return binding from
  the first argument to the second after decoding in Python or when
  returning the assembled string in Java. The embedded literals stay
  unchanged. The comparison must reject both changes. This covers the
  generated loading paths, assuming the JSON decoders and interpreter
  operations behave as specified.
- For Rust, follow the ordered representation witnesses into the erased
  closure and the result witness back to the signature. Check both local
  and shared storage. For Swift, compare the packed native arguments and
  indices used in the product reads with the returned local.
- For Go, trace argument temporaries through the conversions to their
  positions in the call and read the value copied to the result. Check the
  type alias used for decoding.
- For Haskell, follow the public binding through `Probe.Internal.Core`
  to the sequenced arguments and the returned native binder. Cabal exposes
  `Probe.Interface` and keeps both internal modules private. The core
  imports `Probe.Internal.Types`, which supplies the host instance and
  the sequencing helpers. `kioBind` uses the host monad's `(>>=)`.
  `kioEval` uses `seq` to force an argument to weak head normal form
  before passing it to the continuation. `kioPure` uses the same step
  before returning a value. Removing `seq` leaves the projected slot
  unchanged but can skip evaluation of another argument. The
  [comparison](../hosts/projections.rs) rejects that change.

A correct projection can still be unreachable. For example, with
`choose200[A][B]`, remove the step that supplies `A`. The public type
and the body can still select the first slot, but a caller can now
receive a type stage where it expects a value function.

Count the declared type parameters. To reach the value call, each must
have one corresponding application in order.

- JavaScript and TypeScript expose one `advance` per wrapper around the
  body. The outermost wrapper supplies the first stage. Reading only the
  inner function would also accept a body missing all its wrappers.
- Go and Rust use the named method as the first stage and one nullary
  closure per remaining parameter. Follow the assignments in Go and
  the nested calls and downcasts in Rust. The final value call must
  use the last result. An earlier result has the same erased carrier.

  In Rust the type stored by each closure must also be the exact
  trait object recovered at that call. Start with the erased value
  type for local or shared storage. The final closure takes one such
  value per parameter. All enclosing closures are nullary. Each returns
  one erased value. Check the declared closure types in this order from
  outside in, then check that each body erases the closure it just
  constructed. Read the downcasts from the inside out. They must use
  the same types in the same order. Adding `Unpin` at only one end can
  compile yet make the runtime downcast fail.
- Swift passes a native witness to each successive `__kioAdvance`.
  On the definition side, each stage takes the preceding binders in
  order. The final function sees the complete list.

  The wrapper packs each native argument with a witness for its
  declared type. Read the function witness used to invoke the closure
  and follow the definition used to construct it. Interpret the local
  bindings in order. Each leaf is a public type parameter or its
  corresponding captured witness. Each product and function combines
  two previously interpreted bindings. Both roots must describe the
  right-nested argument product and the declared result. Swapping only
  the packing witnesses or changing a leaf on one side must fail, even
  when the slot and the number of applications are unchanged.
- Java and Python consume the type stages of the serialized signature
  before its value group. Haskell passes the visible type arguments
  before the evaluated values in the call to the internal function.

The comparison removes or bypasses type applications independently on
each path. It also swaps captured binders in Swift and reassigns a Go
temporary to a stale callee. Each change must fail at the affected step.

The Go reader consumes the public method one statement at a time in
both the projection and the dispatch comparison. Each binding gets
a fresh temporary. Follow its value through the type applications,
the conversion of each argument and the final return. For dispatch,
check each assignment to the common sum result in its own case and
follow the deferred callback from its parameter to its return.
Otherwise an extra assignment like `h1 = h2` could change the result
while leaving every expected call in place.

The readers send the observed count to Lean with the slot and declaration.
Here every binder occurs in the argument types. Count distinct binders,
so that two positions of type `A` still require just one application.
[`ProjectionExamples.reaches`](ProjectionExamples.lean) proves that an
accepted row passes the declaration and body check and that the leading
type stages preserve the first return, host request or fault of the
value call. The two checks share the same source signature.

In [`Machine.Staging`](BackendMachine.lean), each application eliminates
one suspension before the argument runs. Induction removes equal numbers
on both sides. With a ready argument, a missing application tries to
call a suspension and an extra application tries to force a value
abstraction. Both fault in the model. This reasoning uses the pure
prefix of these projections. It does not erase the effects of arbitrary
polymorphic initializers. The slot proof handles the body separately.

These are executable checks on the files for this family. They assume the
readers identify the relevant operations and the runtime implements their
documented behavior. The readers do not parse arbitrary host programs.
Use native clients to exercise the compilers, runtime and codecs as well.

### Resuming a generic body

A generic function can call its host before it receives its first value
argument. In that case a correct result type alone tells us very little
about whether the implementation is right.

[BackendMachine.lean](BackendMachine.lean) starts from the same explicit
terms and `infer` as the [Kio′ checker](../KioPrime/Typing.lean).
The machine has slots, unit, pairs, closures, delayed type stages, calls,
stage advancement and local bindings. The machine drops type syntax but
keeps each type stage. Its next action can be a return, a local step, a
request with a continuation or a fault. The code can express invalid calls.

- `checked` requires that the declaration match the inferred type and
  independently that the supplied code match the lowering. `instantiate`
  and `apply` admit arbitrary well-kinded arguments and implementations
  of the input type. The latter include functions that can call the host.
- `bind_value` proves that entering a closure with a slot substitution
  implements source substitution. Type binders do not add value slots.
  `move` and `request` prove preservation of the next local contraction
  and of the exact host slot, argument and continuation under all strict
  evaluation contexts. No step under a delayed body is allowed.
- `advance` uses strong normalization between host calls. A typed term
  reaches a return or a request in finitely many local steps. `unique`,
  `safe` and `result` rule out a different outcome, a fault or a returned
  value lacking the declared type. `resume` proves that a response of
  the requested type restores the original result type. `protocol`
  iterates this argument for any number of calls. The host can stop at
  a request or choose a response based on the entire preceding history.

The theorem projects away type witnesses. It preserves which stage runs
and when. A renderer passing runtime type information must additionally
implement the [carrier relation](#checking-an-untyped-implementation).
The source calculus here has explicit type abstraction and application.
Sums, nominal access and representation conversion use the other arguments
in this chapter. Neither a host exception nor a diverging host has to
produce a response.

#### Following a returned type stage into each host

[The executable witness](../../../test-data/goldens/00_success/exec_type_only_returned_stage_order)
applies `staged[.][.]` before evaluating `argument()`. Inline the two
definitions, represent sequencing by an unused let and number the host
slots `observe` and `consume` in that order. `Witness.linked` checks the
signature and the separately supplied machine code. `Witness.order`
computes calls zero then one, each on Unit, followed by a Unit result.

| Generated implementation | Why the first call precedes the second |
| --- | --- |
| JavaScript and TypeScript | Two `advance` calls construct the local callee. The inner factory invokes `observe`. The following statement calls `argument` and the last expression calls the saved function. |
| Python and Java | The serialized `Let` evaluates `LowTypeApplication` on the result of the staged module call. The supplied type stage runs a `Seq` beginning with the first host call. Only the let body evaluates the call to `argument`. |
| Rust | The first stage returns an erased nullary closure. Calling it initializes the local callee before evaluation of `argument`. Both storage modes use the saved value for the final call. |
| Go | The named stage returns a deferred function. Its nullary invocation initializes the next temporary. Only after saving that result does the body evaluate `argument`. |
| Swift | Nested `__kioAdvance` calls use the unit witness. The resulting local precedes the invocation of `argument` and the final witness call. |
| Haskell | The first type application produces a polymorphic value. Instantiation at the second type supplies the action that performs `observe`. The bind and strict use of its result precede the action for `argument`. |

Moving `argument` before the last type application would preserve the
ordinary Unit result. It would reverse the two events and allow `consume`
to run even when `observe` throws. Check the events themselves. The table
relates the instructions of this witness to emitted code. Generalization
to other expressions relies on the [per-host sequencing rules](#evaluating-a-call)
and faithful implementation of the named operations.

A Haskell caller can receive a polymorphic value directly from an
export or later from a callback. During conversion the
[emitter](../../../kio-rs/src/backends/haskell/native.rs) gives the
intermediate result its internal type before lifting it to the public
representation. Otherwise inference can instantiate the universal at
the first use. The [Haskell client](../../../test-data/emissions/haskell/captured_callback/host/Main.hs)
instantiates both forms after delivery. This checks that GHC accepts the
types used in the stage argument above.

### Looking up a generic stage in Java

A Java function can return another generic function. The interpreter
has to pick the interface of the next type application before the caller
can use that result. A Java cast on the public method alone cannot check
this choice.

Start with the
[collector](../../../kio-rs/src/backends/serialized_runtime_ir.rs).
Only Java requests typed body plans. In the erased path used by Python
both lookups return before interning. The Python facade still has its
own type plan. Other backends do not dispatch through this Java table.

1. In [the storage identity](../../../kio-rs/src/backends/value_plan.rs)
   keep every use, source slot, binder name and kind, ambient binder
   and root. Drop binder spans. No factory uses a diagnostic span.
   The collector starts empty and adds only the old length as a new
   index. Thus every candidate in any bucket indexes a stored plan.
   [Lean](BackendPlans.lean) proves that even an arbitrary bucket gives
   the requested identity and leaves all previous slots intact. A
   missing match allocates an equivalent fresh slot.
2. After the last insertion, project the same vector twice. The JSON
   projection maps each use once in order. It copies the root index and
   the binder and result indices of each `Forall`. The other projection
   prepares the stage interface from the original node. Both depend only
   on fields retained in step 1. Apply `paired` to each projection with
   the suffix of later insertions. Thus the same index in both vectors
   describes the same stage even if the original sites differ.
3. [Factory emission](../../../kio-rs/src/backends/java/emit.rs) visits
   every plan and every node once. A `Forall` contributes one registration
   at that pair of indices. Factoring the [carrier](#keeping-the-same-generic-carrier)
   can share the class. A second use of a class name requires equality
   of both the stage identity and the complete class definition. It
   still contributes its own registration.
4. [The runtime](../../../kio-rs/src/backends/java/runtime.java) packs
   the plan into the high 32 bits and the unsigned node into the low
   32 bits. Both are nonnegative Java list indices, so the shifted
   value fits in a signed long and the disjoint bits make the OR equal
   to addition. `unique` proves injectivity. The slices of 128 registrations
   cover the list in order, including a final short slice. `divided`
   proves the effect of sequentially executing the blocks and `retrieve`
   proves lookup of each factory after all insertions.
5. At the root, `plan` reads the copied index. Each call of `advance`
   obtains that node's factory, invokes it once and follows the copied
   result edge in the same plan. Induction on the number of supplied
   type arguments now gives the claimed carrier at the next node. A
   thrown exception exits before any further call. No assertion about
   a forged runtime image or an arbitrary host cast is needed.

The [reader](../hosts/projections.rs) generates one and two consecutive
type stages, with distinct and shared plans. It recovers the interfaces
by their actual Java parameter and result types, follows the invoked
registration blocks and checks every key against the serialized bodies.
Missing, duplicated and misdirected registrations must be detected.
Separate Lean controls accept a hash collision, truncate a node number
or register a factory in the next plan and require the proofs to fail.

### Keeping the same generic carrier

Consider a callback with type `[B] (B & X) -> (B & Y)`. A host may
specialize `X` and `Y` to the same type. The declaration still takes two
type arguments. Merging the slots at that use changes the interface.
Likewise, substituting a partially applied constructor for `F` in `F[B]`
must leave one slot for the constructor that still expects `B`.

[BackendCarrier.lean](BackendCarrier.lean) treats the stage's own binders
as local. References to enclosing parameters are outside the stage.
The [planner](../../../kio-rs/src/backends/value_plan.rs) assigns preorder
numbers to local binders. In a well-scoped body, each free local reference
is to the current binder or to an earlier ancestor. The latter therefore
wins any minimum with the current binder. On exiting the binder we can
drop its number if it is the minimum. `minimum` proves both directions
for every cutoff. In particular `independent` proves that an empty result
means exactly that the subtree has no free local references.

Read the input arena in child-before-parent order. At a leaf the free
entry is its local order, if any. At a binary node the two child entries
combine by minimum. Folding over a flat application vector gives the same
answer as successive binary applications. The binder case above completes
the induction. Sharing a visited node is sound because references already
carry resolved binder IDs. Preorder only has to order each binder before
its descendants. These claims use the checked plan's acyclic edges and
lexical binding, including separate identities for shadowing binders.

Now keep the requested quantifier and replace maximal independent subtrees
inside it by holes. `safe` proves no hole needs a local binder. Reading the
task stack from its top, entering a dependent binary node schedules the
left child, right child and constructor in that order. Each child leaves
one result. Popping right then left recovers their roles. For applications,
an independent head absorbs exactly the independent arguments before the
first dependent one. Every longer prefix contains that dependency. If
the head itself depends on a local binder, no prefix can be captured.
These are precisely the maximal holes in the left-associated tree.
Only this dependency pass shares visits. Each visit that creates a hole
appends a fresh binder and one capture, even for the same arena index.

- `stage_restore` reconstructs the whole input and preserves an arbitrary
  unused suffix. `apply_stage` also works when fields have already been
  interpreted. Taking `kinds` as the interpretation gives the kind of the
  original stage. On well-kinded prefixes `residual` justifies dropping
  one kind arrow per argument. This uses the nominal declaration from
  the same signature snapshot as the type.
- `specialize` proves the shape stays fixed and the new fields are exactly
  the old ordered list with the substitution applied to each element.
  Use consistent local IDs on the two sides. The emitted key replaces IDs
  by distances in the lexical stack. Renaming corresponding binders or
  changing their numeric spacing preserves those distances.

To read a shaped identity, take the ambient count through the semicolon
and parse that many kinds. A star ends a kind and an arrow introduces
two more kinds. A bound index ends at a semicolon, a quantifier introduces
a kind and one child, and each product, sum or function introduces two
children. Applications in the shape have arity one and hence two children
including the head. Every independent leaf is a hole, represented by its
own ambient binder. These rules uniquely recover the ordered shape and
kinds up to binder names. They deliberately omit source spans, grouping
and private execution metadata.

| Host | Correspondence to a declaration and its uses |
| --- | --- |
| [Swift](../../../kio-rs/src/backends/swift/value.rs) | `staged_native` pairs each ambient binder with its capture by position. `forall_name` uses the shaped plan and its ambient list. Each identity byte occupies two hexadecimal digits after the fixed prefix, so equal symbols give equal identities. |
| [Python](../../../kio-rs/src/backends/python/stub.rs) | Protocol discovery and application use the same identity and byte encoding. Reverse pushes make the task stack visit capture zero first. A constructor prefix puts the constructor before its arguments. This concerns the stub. The runtime consumes a type stage separately. |
| [Java](../../../kio-rs/src/backends/java/emit.rs) | The declaration enumerates ambient binders from zero. `render_java_value_use` visits captures in that order. Public identities use the allocated callback names. For private interfaces and factories the digest alone cannot establish uniqueness. The registries compare the complete identity and declaration, rejecting a collision before reuse. |

The Java argument establishes absence of silent conflation. Successful
generation also requires distinct bounded private names. The other five
hosts do not use this planner to identify a generic stage. Their value
and type stages follow the [execution argument](#evaluating-a-call).

[The comparison](../native/backend.rs) extracts the planner, kind walk,
scope filtering, identity writer and hexadecimal encoding. It checks
[Lean inputs](CarrierExamples.lean) against flat applications, shared
leaves, nested stages and identical source binder names. The comparison
checks the projection to these operations. The correspondence from the
emitter to the native type system is a written argument.

### Closing a Rust callback one binder at a time

[Rust](../../../kio-rs/src/backends/rust/rank_n.rs) builds the descriptor
for an inner callback before closing the outer one. In `[A][B] B -> A`,
the inner family takes A as a parameter. Closing B must leave A visible
to the outer family. If the inner result is instead `B -> B`, the outer
family can capture the entire inner descriptor.

Read a variable as its binder ID. A host parameter and a closed constructor
have no free variables. Products, sums, functions, application descriptors
and partial constructors carry the union of their children's variables.
A nominal constructor stores its host and leading arguments directly.
Each remaining application binds one argument, reducing the arity by one.
For the last argument the associated type takes the place of another
partial constructor. In both cases the head precedes the argument.

Now close one binder. At a subtree independent of it, `marker` stores
the descriptor as one argument and writes a fresh capture slot. At that
binder's own variable it writes the selected parameter. Every other
dependent node keeps its constructor and visits its children in order.
Induct on the descriptor. Substitution for the slot in the first case
restores the whole subtree. Substitution for the parameter in the second
restores the selected type. In the last case each child consumes just
the consecutive slots it introduced. Putting the constructor back gives
the specialized result, including repeated occurrences of a shared child.

The emitted declaration enumerates the captured kinds in the same order
as those arguments. The associated result uses the residual expression
and the selected parameter with the original binder's kind. Collection
checks the arity, parameter kinds and residual expression on a repeated
family name, both within one plan and across plans. A digest collision
between different families stops generation.

For the induction over stages, `visible` in [BackendCarrier](BackendCarrier.lean)
proves that some captured argument mentions a variable exactly when the
original result mentions it and it differs from the binder just closed.
The theorem permits arbitrary argument vectors. Read a family as a closed
tag applied to those arguments. `outside_pack` proves the same equivalence
for that descriptor and `outside_many` extends it to a sequence of stages.
The extra wrapper around a family has one child, so it preserves this set.

[The Rust comparison](rust_stage.rs) uses the compiler's marker builder,
dependency test and renderer. The harness supplies one ternary nominal
and represents each complete family key by its bytes in hexadecimal.
It substitutes the actual arguments and the selected variable into each
associated result. The expected result comes directly from the input
arena. With one binder it also checks captures against the shared planner
and compares key equality in both directions. For nested binders the
two algorithms may group captures differently. Each inner result must
pass before its descriptor can appear in the enclosing result.
[Constructor stages](../../../test-data/emissions/rust/forall_constructor_stages)
and [residual stages](../../../test-data/emissions/rust/forall_residual_stages)
exercise the real names, nominal declarations and Rust type checker.

### How the argument slots reach the body

Consider a domain shaped like `((A, B), (C, D))`. Its semantic slots
are `[(A, B), C, D]`. A two-parameter body receives `(A, B)` and
`(C, D)`. A three-parameter body receives `(A, B)`, `C` and `D`.
Substituting a product for `D` leaves that final value intact. Splitting
the substituted type again could pass the wrong number of arguments.

[BackendPackets.lean](BackendPackets.lean) establishes the correspondence
for each structural value stage.

- `represented` splits a related domain along the right spine. Each left
  child stays one value. `frozen` applies the same result after arbitrary
  type substitution, using the original scheme to choose the cuts.
- `repack` consumes one slot per nonfinal parameter and gives the entire
  remaining packet to the last parameter. It preserves the domain.
  `noSlots` handles an empty argument list and the adapter that supplies
  a unit to a body retaining one binder. A visible unit argument still
  occupies its own slot.
- `recover` proves that taking successive heads and retaining the final
  tail inverts packing at the given width. `staging` uses this twice.
  Reading the body parameters from the domain agrees with adapting the
  slots directly, and reading the slots back recovers their exact order.
  `executable` composes the nonempty case with `published`, so the
  verified untyped body still runs and returns the declared result.

In [the planner](../../../kio-rs/src/backends/boundary_facade.rs),
`right_spine_take` stops at the body arity. Each initial parameter
consumes the singleton range starting at its index. At the last
parameter `from_canonical_source_params` takes either a singleton,
the rest of the spine or the empty range for an implicit unit.
If there are no parameters, the loop builds no ranges. The validation
checks the arity, slot count, range endpoints and product shells.
[The comparison](../native/packets.rs) compiles the Rust spine walks, slot
choice, layout constructors and validator. It checks both kinds of empty call and
every nonempty cut for product trees of depth at most three over unit
and a type variable, 5,172 layouts in total. Distinct leaf positions
expose transpositions even for equal types. Changing the count, a range
or an adapter yields 29,346 invalid layouts that the validator must reject. The harness substitutes
position labels for the separately checked nominal keys.

A semantic slot need not be a separate native parameter. To apply the
proof, trace which stage a wrapper is entering and which representation
it receives. Assume each individual slot conversion preserves its
representation relation. Then each of the following operations preserves
the same domain.

| Host | From the public type to the binding |
| --- | --- |
| JavaScript | `wrap_js_signature_stages` emits an ignored unit, a single binder, or successive reads of `_0` followed by advancement through `_1`. The final binder takes the remainder. `render_js_native_host_value` retains the grouped arguments until the native call. This is `recover` with the written group's arity. |
| TypeScript | `render_callable_value_params` uses the parameter root or folds the selected range into nested `_0` and `_1` types. The JavaScript binder above takes that whole value. Omitting an implicit unit consumes no slot. |
| Python | The stub's `render_callable_params` and the interpreter's `_public_to_source` use one native parameter per visible source parameter. A nested product already occupies one parameter there. `_source_to_public` drops the synthesized unit and preserves the rest. `_product_slots` takes the body arity when opening a domain. |
| Java | `types`, `pack` and `expand` in the callable layout renderer walk the same ranges. The product type and its packed argument use the same ordered sublist. Expansion recovers the slots in that order. The prepared interpreter calls supply any retained unit. |
| Rust | `pack_prepared_source_arguments` rebuilds the product for the final range. `KioType::unpack_value` converts that whole argument for the provider. In the other direction `unpack_prepared_public_source_arguments` visits its components in order. A retained Unit can consume a body index without taking a public input. Both ownership modes use this layout. |
| Go | `group_facade_slots` groups the range into a parameter. `expand_body_arguments` places each converted component in its original range, so disjointness and complete coverage give exactly the original order. |
| Swift | `render_prepared_source_param_type` selects unit, one type or the product over the range. `render_prepared_callable` draws the corresponding conversion roots from those same slot indices. A synthesized unit requires no root. |
| Haskell | `source_parameters` skips the implicit unit, keeps a singleton or calls `nest_tuple_value` on the selected slice. Host and export conversions retain this grouping. The final tuple is one parameter, even when the monadic wrapper must sequence its components. |

An ordinary declaration and a nominal constructor can expose different
native inputs for Unit. For example, Rust's nominal constructor retains
the explicit payload in `mk(())`. Swift's initializer takes no argument.
Both supply Unit to the same payload position. The private payload
cannot establish a public arity by itself.

These steps concern positional correspondence. Each backend also needs
the conversion laws for its carriers and the [evaluation order](#evaluating-a-call)
argument for effectful operands. Runtime witnesses include
[callable slots](../../../test-data/goldens/00_success/ffi_export_callable_slots_roundtrip),
[unit instantiation](../../../test-data/goldens/00_success/ffi_host_substituted_unit_callback)
and [a substituted product](../../../test-data/goldens/00_success/exec_fills_substituted_product_packet).

### A call with an impossible argument

A stage whose canonical domain is Unit can have no public slots even
when it binds a name in the body. Counting that name would shift the
index of every later argument. The shared [parameter plan](../../../kio-rs/src/backends/boundary_facade.rs)
counts only parameters with public slots, in stage order. A Unit in
a larger group or a parameter instantiated at Unit keeps its slot.
A product that spans several slots still counts as one parameter.

At a native entry the caller has evaluated every argument. A parameter
of type `Never` in [Swift](../../../kio-rs/src/backends/swift/emit.rs)
or `!` in [Rust](../../../kio-rs/src/backends/rust/emit.rs) rules out
such an invocation. Rust can also select a field of that type inside
the parameter's product range. Matching on the impossible value there
preserves the public signature and loses no execution of the body.
A sum with a possible alternative, a callback returning bottom and a
function with a bottom result all admit calls or values.

In the opposite direction, the program can select a provider, evaluate
earlier arguments and return a partially applied method before the
impossible input is needed. The closure must retain both the provider
and those arguments. Swift checks the conversion to `Never` with a
conditional cast and typechecks the method call with the resulting
binding. For a host signature containing bottom and taking arguments,
Rust uses a generic adapter to apply the typed method to a receiver and
converted arguments. Kio evaluates the operands before those conversions. The
adapter invokes the conversions in argument order. On the return path
a generic encoder can wrap a product or sum only after the method
returns. This also handles a sum with a possible alternative. The
presence of bottom alone never authorizes skipping the call.

The [Rust client](../../../test-data/emissions/rust/native_never_host/)
and [Swift clients](../../../test-data/emissions/swift/bottom_boundary/)
check observable effects. The [saved Swift callback](../../../test-data/emissions/swift/captured_callback/)
and the Rust client also check ownership after the package handle goes
out of scope and after the callback is released. These are native
observations. The slot proof alone cannot establish host object lifetimes.

### Discarded arguments and captured values

Consider `keep(_: A, x: B)(_: C) -> B { x }`. The first call consumes two values
and returns a function that takes one. That function must retain `x`.
Each `_` occupies a position in its own group. Neither contributes a
name that the body can read. Choosing the first group's parameters by
name would include the last argument as well.

Apply the [slot argument](#how-the-argument-slots-reach-the-body) before
dropping any bindings. The [Haskell patterns](../../../kio-rs/src/backends/haskell/native.rs)
put a wildcard at the original position. The [Swift renderer](../../../kio-rs/src/backends/swift/emit.rs)
counts discarded positions in the product width and reads each slot at
its original index. Repeated wildcards therefore leave every other
binding unchanged. The operand staging argument still applies to the
expressions that produce the ignored values.

The [Rust renderer](../../../kio-rs/src/backends/rust/emit.rs) uses
the first runtime group for the method and wraps the later ones from
the inside out. The invariant at each step is that the set of free
local names identifies the enclosing values the current expression
needs. Assume the routed references resolve to their intended binders
and escaping preserves their identities.

- A local read or a call through a local function adds its resolved
  name. Rebuilding a product from cached slots reads the source once
  and contributes that name too. Literal text contributes nothing.
- Combining children takes the union. For a let or match arm, remove
  the binder from the body's contribution only. A use of that name in
  the initializer, scrutinee or another arm survives.
- Wrapping a group removes its own parameters. Each remaining name
  refers outside the group, so cloning those handles before the move
  preserves their values and leaves the enclosing function callable.
  These same names contribute to the surrounding expression. Induction
  over the groups also covers an anonymous function, which wraps the
  first group as well.

This is a written argument about the renderers. The
[match comparison](#checking-the-rendered-branches) exercises the Rust
scope and reference helpers with symbolic children.
[Discarded operands](../../../test-data/goldens/00_success/exec_discarded_parameters)
and [successive calls](../../../test-data/goldens/00_success/exec_discarded_stages)
exercise effects, arity and captures in generated programs.

### Projecting a product

Consider a pair `(x, (y, z))`. The second of two slots is `(y, z)`.
The second of three is `y`. Both projections start by going right once.
The declared width tells the renderer whether to stop or take a left
edge. It cannot decide this by examining the next value. For example,
a type argument instantiated with another product introduces no new
edge in the original access.

The [Verus comparison](../../verus/either-tail-capture/check.rs) verifies
`nth_product_slot_ty_for_arity` from [reconstruction](../../../kio-rs/src/backends/reconstruct.rs).
It uses the same recursive specification as the [sum lookup](../../verus/either-tail-capture/README.md#recovering-the-payload-type-at-the-emitter)
with the binary constructor set to product. A successful step to the
right reduces the index and the remaining width by one. Their difference
stays positive, so the final successor fits in a machine word. A missing
required pair or an index outside the width gives no type. This operation
checks only the requested path. The typing of the original access justifies
the width of the entire packet.

In [BackendPackets.lean](BackendPackets.lean), `projection` starts with
an erased computation representing the source target. Given successful
type lookup it constructs a typed selection and an execution of the
corresponding untyped selector. The result represents the selected value
at exactly the type returned by lookup. The induction advances on the
right component and consumes the execution of the original target once.
The final case retains the entire relation, including a function's
behavior on further applications. Three negative controls change the
terminal projection, the direction of a step and the reported type.

To apply the theorem, treat a well-formed product as its two representation
components. The target expression occurs once in each rendering. At
iteration `j` the current value is the right child taken `j` times.

- JavaScript and TypeScript use `__kioProductSlot`. Python uses
  `_product_slot` and Java `productSlot`. Each advances to the requested
  index, returning the whole current value for the final slot and the
  left component otherwise. The Java and Python interpreters evaluate
  the serialized target before calling the helper.
- Rust's `product_slot`, Swift's `kioProductSlot` and Go's
  `kioProductSlot` check for the terminal position first. Reaching that
  position means the requested index is terminal, since an earlier
  requested head would already have returned. Otherwise the helper
  obtains the pair, returns the head at the requested index or continues
  on the tail. The erased downcast or product witness must expose the
  components in that order.
- Haskell's `render_projection_path` emits one pattern for consecutive
  pure selections. The selection nearest the operand supplies the outer
  pattern. Each right step places a wildcard on the left. A nonterminal
  selection puts a wildcard on the right and continues on the left.
  Thus each step inspects the same pair and leaves the other component
  alone. The last slot keeps the entire remaining value, even if its
  type parameter denotes another pair. A bound projection ends the walk.
  The effectful path binds the target before selection. For a nominal
  wrapper this binds the receiver, opens it and selects on the payload.
  When converting all slots, `tuple_slots` starts at the operand. After
  reading a head, its next operand is that pair's tail, so induction on
  the slot index gives the same path as independent selection. A shared
  tail binding is lazy. Only the existing demands on converted values
  force it, in their original order and call stage.
  The optional lazy tuple pattern at a closure parameter binds the same paths once.
  `projection_alias` can use a binding only for a local at the same
  index and width. Rebinding masks the outer aliases. The pattern does
  not force unused payloads.

For a named field, `EnrichedFieldGet` also uses the nominal projection
of the selected slot. This last operation needs the
[nominal access argument](#which-newtype-operations-a-host-can-use).
Executable witnesses exercise [a whole remaining pair](../../../test-data/goldens/00_success/exec_intrinsic_snd_subproduct/),
[an effectful target](../../../test-data/goldens/00_success/exec_tuple_projection_effect_order/)
and [a named field](../../../test-data/goldens/00_success/exec_label_project_after_tuple/).

### Passing a complete product to a call

Consider a call that takes three arguments from a local `p` of type
`A & B & C`. Reading the first field, the second field and the remaining
tail gives precisely the domain already in `p`. Even if `C` is another
product, the third argument is that **whole** product.

The [shared check](../../../kio-rs/src/backends/product_rebuild.rs)
requires at least two plain projections of the same bound local. Each
must specify the width of this argument group and the position it occupies.
A nominal getter, a computed receiver, a skipped or repeated field, or a
different order fails the check. The call plan already fixes where this
value stage begins and ends.

To see why the check suffices, start at the local. After taking the
first field of each pair, the remaining tail holds precisely the fields
still to be passed. This follows by induction on the number of fields
taken, using the [projection rule](#projecting-a-product) at each step.
Ending with the tail and putting the heads back in reverse order thus
recovers the original domain. Reading these fields has no observable
effect under the [shared data contract](../../../specs/backends/README.md#10-shared-data-stays-unchanged).
The local has already been evaluated. Selecting the callee and applying
any earlier stages still precede the value call.

- JavaScript, TypeScript and Swift can supply that domain directly. Java
  and Python evaluate a singleton argument list to its only element, so
  their interpreters also receive the same domain. Swift can bind several
  parameters by walking the domain once on entry.
- Go and Rust still need the individual arguments for callable conversions.
  Walking stored pairs once gives each conversion the same input at the
  same point. In Rust, converting a native value can call a user-defined
  `Clone`. The [reader](../../../kio-rs/src/backends/rust/runtime.rs) keeps
  that conversion at each original read.
- Haskell can share lazy bindings for intermediate tails. Each argument
  is still forced in order, even if the callee ignores it. A host
  conversion before the next demand stays in that position.

This is a written argument about the emitters. The
[generated code tests](../../../kio-rs/src/backends/mod.rs) compare an
ordered group with a reordered one. The
[Haskell tests](../../../kio-rs/src/backends/haskell/emit.rs) check the
individual demands. The Lean projection theorem alone does not establish
the behavior of a native conversion.

### Reading and rebuilding a host product

Suppose a public type contains `A & B & C`, where `C` can itself be a
product. A three-field view must keep that last value whole. The
[selection proof](#projecting-a-product) explains where a projection
stops. The following written argument covers the host operations that
read and rebuild the fields directly.

Fix a width *n* of at least two and a well-formed value with the
corresponding right-nested product type. After reading *j* heads,
the remaining value starts at field *j* + 1. A step reads the head once
and advances to its sibling. After *n* − 1 steps the entire remaining
value is field *n*. Rebuilding starts there and prepends the heads in
reverse order. Each step restores one pair with the original component
types and values. Neither direction examines the inside of a field.
The result can have fresh storage.

#### Which widths are available

[Boundary planning](../../../kio-rs/src/backends/boundary_facade.rs)
records each product value before host instantiation.
`for_each_product_view` distinguishes a single product parameter from
several arguments to a declaration. It visits grouped parameters at
the declaration head, product domains of nested function values and
explicit product nodes, including results. `product_view_widths` also
visits transparent payloads and public aliases, including products
inside type arguments. For example, an alias for `Box[A & B & C]`
contributes width three even when the target prints the underlying
`Box` type directly. This gives a view of the product, without granting
access to the contents of the box.

For the six targets that collect widths, the planner marks a width
live if any live occurrence needs it. Otherwise it records the earliest
removal version. The target decides how to expose retained widths.
For example, Python omits them and Rust provides a common conversion
for each selected width. Go and Haskell use the shape at each occurrence. The [Swift alias client](../../../test-data/emissions/swift/source_alias_ffi_scope/host/driver.swift)
exercises widths supplied only under a host type and a nominal type.
The [history client](../../../test-data/emissions/swift/retained_product_alias_history/host/driver.swift)
checks a retained view.

#### How the host operations preserve the fields

- [JavaScript and TypeScript](../../../kio-rs/src/backends/js/rows.rs)
  follow `_0` and `_1` in a loop and build those same fields in reverse.
  Packing checks the array length. The TypeScript tuple positions use
  the corresponding type arguments in that order.
- [Python](../../../kio-rs/src/backends/python/runtime.py) follows
  `left` and `right`. For wide products the [type stubs](../../../kio-rs/src/backends/python/stub.rs)
  split off a suffix and use it as the final argument of a shorter
  prefix. Both widths decrease. Expanding to pairs therefore gives the
  same field positions and types as the loop.
- [Swift](../../../kio-rs/src/backends/swift/rows.rs) constrains the
  remaining tail type at each width. The method name fixes how many
  fields to read. The tuple contains the `head` of each successive
  suffix followed by the whole final `tail`.
- [Rust](../../../kio-rs/src/backends/rust/emit.rs) uses a nested
  pattern and a tuple of the same bindings. Matching an owned product
  moves the fields. Matching a borrow gives references tied to the
  borrow. The target tuple arity selects the conversion.
- [Java](../../../kio-rs/src/backends/java/rows.rs) uses record
  accessors. Beyond the constructor limit of 254 reference arguments,
  the record holds 253 heads and a suffix. The remaining accessors
  continue through that suffix, stopping at the whole final field.
  A static factory has 255 slots. Wider calls share one erased overload
  with the suffix starting at field 255.
- [Go](../../../kio-rs/src/backends/go/facade_skin.rs) pairs each
  declared field with the corresponding converted slot. In the other
  direction it reads the fields in the same order and rebuilds from
  the last slot. This assumes the component conversions. A three-field
  struct and a two-field struct with a pair in the second field can
  have different Go types.
- [Haskell](../../../kio-rs/src/backends/haskell/emit.rs) binds one
  nested pair per nonfinal slot in a bidirectional pattern. For a
  higher-rank field at position *i*, counting from one, the view takes
  *i* − 1 applications of `snd` and applies `fst` only if a later
  field remains. Construction restores those pairs in reverse order.
  This argument makes no claim about when a lazy field is forced.

This argument assumes stable field reads and a selected width. It
does not establish inference for an unconstrained conversion or
behavior on malformed host data. The [host clients](../../../evidence/host-api-ergonomics.md#read-several-results)
exercise the generated operations. The comparisons of emitted bodies
do not verify the implementations of these adapters.

### Which newtype operations a host can use

Start with a declaration and its two member visibilities. The type must
be plain public and its module selected by the bridge. Construction and
projection then require plain public visibility on the corresponding
member, independently. In particular `pub(path)` is insufficient.
[BackendNominal.lean](BackendNominal.lean) proves this equivalence for
the four possible surfaces and the absence of a surface (`exactSurface`).
The inventory key contains the module and the declaration. Extension
preserves each old selection while retaining its bridge membership
(`stable`). A second module with the same leaf name cannot redirect it.

[The Rust comparison](../native/nominal.rs) compiles the actual bridge glob
walk, inventory insertion, export test, member selection and payload
projection. It uses one declaration per module and compares 54 rows,
including scoped members. It runs each row with literal, single-segment
and recursive selection and adds a second owner with the same leaf.
It checks the identities of the declaration, both members and the payload.

An imported alias can provide a different spelling for a constructor
or projector. The [alias index](../../../specs/formal/prime.md#72-following-aliases-to-newtype-members)
identifies its owner. For a resolved alias, `terminalSurface` gives both
directions. The lookup returns a declaration and a surface exactly when
the alias reaches that declaration and the bridge selects that surface
there. Under accepted header growth, `sameOwner` derives preservation of
the alias paths from their definitions and scopes. Retaining the original
members and bridge selections then preserves the host operation.

For example, a body can construct through two aliases and return a value
whose public type names the newtype directly. Neither intermediate module
needs to be in the bridge for that use. Writing the outer alias in the
public signature also exposes its dependencies. The package checker
then requires all three modules. [The compiler comparison](../frontends/nominal.rs)
removes each module in turn and checks which declaration is missing.
It also changes the owner to a same-named newtype with the same payload
and checks that the original result type rejects it.

The next question is whether a client can reconstruct the missing
operation by combining the public ones. Treat a nominal handle and its
content as distinct abstract types. Give each type an arbitrary set of
values a client may possess. Require closure only under the operations
actually exported. For instance, a public constructor takes permitted
content to a permitted handle. A private projector creates no obligation
to include the corresponding content.

`supports` proves that the method table respects these sets.
`client` then applies the untyped execution proof to an arbitrary
structural client expression, with the method table and any other
inputs respecting the sets. This includes nested products, sums and
higher-order functions. A separately exported function that reveals a
value must itself satisfy the premise before it can be included.

With construction private, take the handle set empty and the content
set universal. Even a public projector respects the sets. No client can
turn a supplied payload into a handle using this interface alone
(`cannotBuild`). With projection private exchange the sets to obtain
`cannotRead`. Both proofs use existence of an execution, so a stuck
client cannot justify either claim. With both operations available,
`roundTripResult` constructs the execution that returns the input when
the conversions are inverse on the image. For a hidden payload,
`sameWitness` preserves the dependent pair passed to the consumer.
[The source proof](../KioPrime/Nominal.lean) explains why its answer type
cannot capture the hidden witness.

The [host contract](../../../specs/backends/README.md#public-newtype-capabilities)
concerns ordinary public operations. Apply the argument to each carrier
by identifying the code allowed to create a valid handle, where the
payload lives and which path projects it. The examples below use
[the visibility package](../../../test-data/goldens/00_success/ffi_newtype_visibility_facade).
Each row has a constructor-only and a projector-only type. Check both
the allowed method and the absence of its converse.

| Target | How the carrier implements the restriction |
| --- | --- |
| JavaScript | An empty frozen handle indexes a private weak map for its declaration. A load checks membership before reading. The public record for each of the two types has only `mk` or only `get`. A handle from the other declaration fails the membership check. |
| TypeScript | The JavaScript check applies at runtime. The branded declaration exposes only the corresponding property. A client using the opposite property fails typechecking. |
| Python | The carrier's constructor and internal unwrap require the same private token. The public type namespace supplies only the selected member. The stub disallows direct carrier construction. |
| Java | A private field and private internal constructor retain the payload. Only the first class has a public payload constructor and only the second has a public `value()`. Check the class from another package. |
| Rust | The generated crate keeps the tuple fields crate-private. Its public inherent operations supply `mk` or `get`. Downstream code can clone an existing handle. The clone shares the stored value, so it grants no opposite operation. |
| Go | The struct's payload and declaration-specific marker are unexported. The operations object supplies `Mk` or `Get`. A zero struct does not embed a caller-chosen payload. A conversion through a public view must preserve the same nominal index. |
| Swift | The stored value and internal initializer stay inside the generated module. A public extension supplies either an initializer or the `value` property. Test from an importing module. |
| Haskell | The public module exports the abstract type. The owning internal module defines its representation. Only the selected member is exported from the member module. An explicit import of the other member fails. |

These arguments assume conforming clients, including the stated
restrictions on reflection and private implementation access. They
establish which typed operations are available. They do not require a
runtime tag where the host contract permits transparent representation.
Check any additional public route through a row, conversion, callback or
history adapter for the same restriction.

### Calling the continuation of a hidden payload

The [source opening](../../../specs/formal/normalization.md#opening-a-reply-without-changing-its-payload)
exposes a result binder and a handler binder. Can a backend replace
the application of this opening by a direct call? First evaluate the
receiver and the continuation once, in order. Take a valid packet
belonging to the projected type. No host operation may observe
unpacking that packet. The continuation is now a value.

For a receiver selected from a product, field recovery must leave this
projector intact. The shared nominal catalogue omits declarations with
hidden binders, so routing still sees the projector and its receiver.
The selected slot contains the packet. Reading the slot cannot by itself
supply the continuation that opens it.

In [BackendOpening.lean](BackendOpening.lean), `before` and `after`
transport a run in either direction across the source's local steps.
Each such step advances the machine once and cannot itself return,
ask the host or signal a fault. The two contractions of the opening
therefore preserve the whole next observation, including its resumption
function. `applied` shows that lowering the type applications adds
exactly one stage per hidden argument. Together they prove `fused`
for an arbitrary value continuation. The resulting code applies the
advanced handler to the original argument.

What happens after the handler answers? `replayOpening` keeps the
surrounding computation in both runs. In the [closure machine](BackendInteraction.lean),
`sameRun` compares two states that read back to the same code. The two
hosts may return closures with different layouts. For instance one
closure reads a provider from its first capture and the other reads
the same provider from its second capture. Substituting the captured
values into each body must give the same code. Keeping the old index
after moving the provider can silently select a different binding of
the same type.

At a request, supplying replies that read back to the same code gives
states that also read back to the same code. Induction on the remaining
instructions gives the same observations. `skipLocal`
charges the original run for the local steps contracted in advance.
This cost is independent of the replies. The two executions agree for
every finite reply list, including one that ends inside the caller.

For example, consider an opening with two hidden arguments whose
result is passed to another host. With no replies, both executions
reach the handler at stage two with the same payload. After one reply
both reach the enclosing call. Dropping the enclosing call would pass
the first comparison but would now return a value too early.

In particular a host handler may already be specialized. For a handler
at stage `n`, the next request reaches that same host slot at stage
`n + us.length` with the lowered payload. Plugging a reply resumes the
original surrounding computation. For a packet made by a checked
constructor, `fromConstructor` derives the number of stages from the
declaration. [Walking the callee](../KioPrime/Opening.lean) recovers
the hidden arguments from its type applications, excluding the public
prefix. The handler starts
at its previous stage and advances only for the hidden binders.
`prepared` carries this result through
the closure machine when the installed slots represent their supplied
terms. The argument and restart are compared by reading back their
code, so the proof allows distinct internal closure representations.

The count alone would not prove that reified types are in order.
Use the source witness order wherever the target needs that information.
For a nullary ABI the omitted value represents unit. In the one-slot
case pass the payload intact, even for a product or a function.

| Target | Where the opening goes |
| --- | --- |
| JavaScript and TypeScript | The [projector](../../../kio-rs/src/backends/js/emit.rs) specializes the nominal at its public arguments and stores the projected value. The result stage receives the handler. Its call advances that handler once per hidden parameter before passing the captured value. |
| Python and Java | The serialized `LowCpsProjectorApply` contains the continuation stage count and value arity. Both runtimes obtain the payload before evaluating the continuation. Python advances over the count and calls with zero or one argument. Java advances with the continuation plan and supplies a unit token for the nullary case. |
| Go and Rust | Both peel leading universals from the routed continuation type. Go projects through the nominal facade. Rust uses the transparent representation of the receiver. Both stage the evaluated operands, advance the second and supply the first for the unary call. The Rust storage choice leaves that order unchanged. |
| Swift | The [packet reader](../../../kio-rs/src/backends/swift/emit.rs) walks the continuation plan and uses each successive witness at the corresponding binder, checking the packet count before invocation. It invokes the resulting function witness on the packet payload. |
| Haskell | The native emitter binds the receiver and continuation in that order. The projector selected by module and type unpacks the existential constructor. The rank-polymorphic continuation is instantiated by the bound types and receives the corresponding field. |

Exercise a generic result, multiple hidden binders without public
arguments and a payload which is itself a polymorphic function. Changing
which expression advances, suppressing an advance or dropping a payload
must break the proof. The proof uses the staged machine and the source's
typed calling convention. Each host still needs the representation,
staging and evaluation-order arguments for its own native operations.

## Returning control to the loop

An iterative provider calls a step, waits for its result, then either
uses the next state or returns the answer. Why does a long chain of
pending operations avoid a long chain of native returns?

Cut a member body at each transfer of control. A segment starts at a
member entry or after a call and evaluates up to the next transfer or
return. Include the local environment and host state in the entry, and
take the trace produced by the segment as its observation. Compare
corresponding runs with the same host responses. As for an ordinary
application, a call that blocks or fails has only its prefix up to that
point. The transfer argument applies when a segment finishes.

For an ordinary call containing a suspension, the public result type
of each suspended operand takes its place in the connected call during
checking. A later value or the enclosing result can therefore constrain
an earlier application. After the goals close, [source replay](../../../kio-rs/src/pass/typecheck_full/rec_quote_source.rs)
uses the same substituted application as an uninterrupted call. Consider
each value application from the innermost callee outwards. Replay binds
the callee and its entire leading type prefix before entering the first
value operand. Each completed operand contributes one binding. A suspended
operand receives the remaining operations as its continuation, including
the later operands and the invocation. A type stage on the returned value
belongs to the next application. This gives the same trace prefix up to
each transfer by induction on the processed operands. A failure in a type
stage prevents even the first operand from running. For a quoted call the
argument applies to each execution selected by its checked recipe.
The [recursive stage example](../../../test-data/goldens/00_success/exec_rec_type_stage_order)
compares explicit, inferred and partially supplied type prefixes.

[Loop.lean](Loop.lean) describes the remaining operations in source order
of resumption as a list, with the innermost first. The generated state
holds a function instead. The empty list returns an answer. Adding an
operation wraps the previous function in a handler that returns a
suspended computation. In particular, passing a value to the handler
does **not** apply the older function. For a jump we keep the function.
For a call with more work to do we extend it. On return we either finish
or put the innermost operation and its input in a thunk for the next
turn. The result of a turn therefore contains exactly the representation
of the new list, including when the next turn is a resumption. This is
`one`. Induction on the number of turns gives `prefixSafe`, including the
suspended state at any cutoff. The model uses one carrier for each kind
of data. For heterogeneous members use a disjoint union with a tag for
the member or continuation site. Each saved function consumes the result
of the member to which it was passed.

In the [lowering](../../../kio-rs/src/pass/desugar/mod.rs),
`rec_wrapper_fn` passes the selected step and the initial member packet
to the lexically resolved provider. `rec_state_dispatch` selects the
member by its tag. A group without pending operations needs only its
member packets and the final answer injection. In a group with pending
operations, `transform_rec_call_cps_values` binds arguments in order
outside the transfer and sends the continuation with the new packet.
For a non-tail return `rec_scheduled_cont` binds the returned value and
puts the application of the pending operation **inside** the nullary
function in the resume packet. Dispatch of this last alternative invokes
it once. Thus the generated thunk and a call to the saved handler each
contribute at most one transfer invocation per step. The bound of two
counts these operations only. There can be other calls inside a segment,
and the list of pending operations can take unbounded heap space.

All eight emitters receive these ordinary injections, applications,
captures and dispatches. Their arguments above preserve the enclosure
of the pending operation in the function body. Passing a closure to a
constructor stores it without evaluating its body, including when a host
forces the function value. Each left injection returns to the provider
before another step begins. Thus the maximum of the depths of successive
turns suffices. No emitter needs native tail-call elimination.

For an [escaped call](../../../kio-rs/src/pass/desugar/escape.rs),
`rec_escape_wrapper_fn` first runs a bootstrap step that returns a
driver. The real step supplies a fresh driver obtained through the
bootstrap callback, ignoring the callback for the current answer.
An escaped function therefore need not traverse the chain of previous
drivers. If the host **waits** for a nested call, its own pending call
remains. The `nesting` theorem counts one unit per pending wait, adds
the transfer bound, and takes the maximum for successive invocations.
This explains the [limit on re-entry](../../../specs/language.md)
without assuming an unbounded host stack.

[The comparison](../frontends/loops.rs) uses four members and varies each of
the three transfers between a jump and a saved operation. Distinct
opaque functions mark entry and resumption. At each budget from zero
through seven, compare exhaustion or the ordered residual result with
Lean, both before and after emitting Kio′. A wrong result must fail in
each package. The deep host cases `exec_rec_quoted_stack`,
`exec_recur_escape_tail_depth`, `exec_recur_escape_argument_order` and
`exec_rec_loop_cont_poly` exercise the providers and generated closures.

## Delivering the emitted package

The [build dispatcher](../../../kio-rs/src/cmd/build.rs) prunes to the
bridge, shares a routed root and selects the lowering for each declared
backend. For a given target, keep the checked root, resolved baseline,
options and signature fixed. Each emitted file has a path relative to
the target root and a byte string. Include any native package manifest.
A path key here means the entry it identifies on the destination
filesystem. Distinct textual spellings alone are insufficient.

| Backend | From the render result to the files a client reads |
| --- | --- |
| JS | The factory module goes to the namespace stem with suffix `.js`. The optional npm manifest names that stem. |
| TS | The same lowering and histories supply the JS implementation. The typed skin at the same stem has the distinct suffix `.d.ts`. Both names are disjoint from `package.json`. |
| Python | The runtime is `src/<namespace>/__init__.py`. [Stub files](../../../kio-rs/src/backends/python/stub.rs) have their own suffix and share that namespace. Companion modules use the separately [reserved](../../../kio-rs/src/backends/namespace.rs) `kio_static` tree. The two typed markers occupy distinct directories. Packaging metadata lives above `src`. |
| Java | Start at `src/main/java/` for a Maven package or the output root for source mode. Split the package at dots. Inside it write the handle, the handle with suffix `Host`, `Shapes` and `KioRuntime`, each with suffix `.java`. [Handle selection](../../../kio-rs/src/backends/java/mod.rs) separates the fixed names even under ASCII case folding. Neither fixed name ends in `Host`. Truncating a long handle leaves more characters than either fixed name. The optional Maven descriptor sits at the root. |
| Rust | The [crate](../../../kio-rs/src/backends/rust/emit.rs) supplies `lib.rs`, `host.rs`, `shapes.rs`, `ffi.rs` and `__kio_runtime.rs` in `src`, plus the manifest in package mode. All fields have passed through the same storage choice. |
| Go | The stems `pkg`, `host`, `shapes`, `ffi` and `kio_runtime` each take the `.go` suffix. The optional `go.mod` has a distinct name. |
| Swift | The [source list](../../../kio-rs/src/backends/swift/emit.rs) fixes the stems `API`, `HostRequirements`, `Values`, `Implementation` and `KioRuntime` with the `.swift` suffix. These names remain distinct under ASCII case folding. Source mode writes them at the output root. Package mode keeps `Package.swift` at the root and places the five files under `Sources/<Module>/`, or directly under `Sources/` when the module name exceeds 255 bytes or names a reserved Windows device. The [SwiftPM manifest](../../../kio-rs/src/cmd/build/native_package.rs) takes its paths from the writer's list. |
| Haskell | The [module plan](../../../kio-rs/src/backends/haskell/path_plan.rs) reserves the root, support, user and interface module names together. Each dot becomes a directory boundary and the leaf receives `.hs`. Source mode prefixes the same exposure partition used for the Cabal module list with `public` or `private`. In package mode the Cabal file has its own suffix. |

Assume an admitted configuration, representable paths, a stable
filesystem and successful writes. The [output admission argument](Admission.lean)
separates the selected roots from each other and the protected inputs.
Inside a target use the distinct keys above. The in-memory collector
requires relative normal components and rejects a second write of the
same path. Disk output prepares a fresh owned root. Comparison records
the expected contents without changing the files. The root ownership
marker belongs to the disk protocol and is omitted from the API result.

[`written`](BackendFiles.lean) proves that reading any key after the writes
returns a particular string exactly when the plan contains that pair.
A write to the key establishes its value and every remaining write
preserves it by uniqueness. If no write names it, the key stays absent.
Hence `schedule` gives the same map under every permutation. In particular
writing a declaration and writing its implementation cannot change one
another. A complete pair therefore retains the relation established
before writing. This also explains why admitting two colliding paths
would invalidate the argument.

### From the package entry point to a call

A correct body on disk is of little use if the package exposes a
different declaration. [Delivery.client](BackendDelivery.lean) starts
with the requested export and the applicable naming constraints. It
obtains a legal key using `Package.assign`. Assume the request has a
typed body in the export table and the two traversals enumerate the
visible keys, possibly in different orders.

Give each occurrence one destination for the declaration and one for
the body. They may coincide. Each must occur in the list of distinct
file keys. For a given destination, extract the matching rows. The
remainder has no occurrences for that destination. Induction on the
remaining files therefore accounts for exactly the original occurrences
(`grouped`). Rendering each group and concatenating gives two complete
renderings (`partition`). Any permutation of successful writes delivers
the same pages (`restored`), provided the public reader at each path
interprets the printed bytes there as the intended page. Thus the two
lookups in `run` recover a signature and code for the same export.
For every specialization and matching arguments, the execution
relation of [Signatures.published](BackendSignatures.lean) applies,
including its hypotheses on operations, closures, heap and events.

Looking up the expected methods alone would also accept a package
containing a stale method. `Delivery.lookup` starts with any key. Both
readers resolve it through the same owner table. If there is no current
entry, both lookups fail. If the key has been reassigned, both select
the new entry. The statement concerns the public scope, which excludes
private implementation helpers.

A duplicate can hide behind the first successful lookup. Under the same
layout assumption, `Delivery.inventory` proves that each public key occurs
exactly once in each list. Distinct owners in the same scope cannot share
a key because resolving it would have to return both owners. Each owner
occurs once by the allocation argument. Rendering a present entry keeps
its key, so rendering either traversal preserves the whole list up to
permutation. For the projection and dispatch families, compare the
method lists in the emitted interfaces with all the source exports.
At the withdrawal step below, read the intermediate package before
restoring any withdrawn methods. An extra method must fail this
comparison even if every original method still works.

What if the caller uses a key it saved from a previous build?
`Delivery.recorded` starts with that build's delivered entry. Replaying
the signature history from an empty table gives coherent lookups.
Suppose the owner keeps its assignment and the current body checks at
the same signature. By `History.stable`, the key still selects that owner,
even when other entries disappear. Apply `run` to the new pages. The
caller reads exactly the earlier signature and executes the current
implementation. The results of the two builds can differ. To check
this distinction, the [projection comparison](../hosts/projections.rs)
changes the returned input under a sealed signature. It checks that
the signature still passes and that the recorded and fresh builds
now both select the new input.

The public reader premise includes manifest selection, module visibility,
typing and native interpretation. A private file opened by name cannot
establish it. The [projection comparison](../hosts/projections.rs) checks
these specific parts of publication on both builds before reading the
argument and result slots.

- JavaScript and TypeScript expose the module through `exports`. The
  reader reconstructs the factory's module record from its local
  definitions and follows each public `api` property to a wrapper.
  Each wrapper calls the corresponding module member. The factory
  grammar excludes intervening assignments, shadowing of the module
  binding by a wrapper argument and later overrides by object spread.
  This assumes the standard object operations and the generated runtime
  helpers behave as specified. TypeScript also routes both declaration
  selectors to the file whose factory returns the handle containing that
  property.
- Python packages the stub and typing marker. The public stub imports
  the part declaring the factory, its result class and its API methods.
  The runtime and both stub files expose the factory.
- Haskell exposes the API module through Cabal. Its qualified export
  list includes each probe and it imports the internal module whose
  own export list supplies the implementations.
- Maven includes the Java sources under the declared package. The
  public class exposes the namespace. The Go module and package agree
  and the API field is exported. Swift's library target includes the
  source containing its public API property. Both Rust storage modes
  publish the crate root containing the public field.

To reach those methods the caller must also be able to construct the
package. For these probes there are no host declarations to supply.
Follow the [factory](../hosts/readers/mod.rs) from its public signature to the
receiver on which the methods operate.

- Calling JavaScript’s `create()` supplies an empty host. TypeScript’s
  default binding is the empty interface. It is neither `any` nor
  `never`, so the binding error type reduces to `never`. The rest
  parameter consequently has type `[]` and the result is the handle.
- Python’s stub allows an omitted host. The implementation supplies
  `None` and delegates to the compiled package.
- Both Java overloads pass the exports record to the constructor. It
  must select the `api` entry when constructing the namespace. An
  incorrect string can pass the Java typechecker and fail at creation.
- Go’s `New` stores the host and sets the namespace’s package pointer
  before returning. Swift’s `create` passes a fresh `__KioInstance` to the
  package initializer. The package and its callable namespaces retain that
  same instance, which holds the host without a reference back to the
  package. Rust’s `create` wraps the host in `Rc` or `Arc`. Cloning that handle
  for the namespace retains the same allocation as the package.
- Haskell’s exposed root module exports `create`. The internal constructor
  installs the empty host record in the package passed to the API module.

For each backend change only a publication edge, leaving the bodies
intact. The reader must reject that change for its specific reason.
Separate Lean controls misroute a row, drop a definition and change
the path used by the printer or reader. These checks exercise the
correspondence on this family of exports. Other host syntax and
package layouts need their own reader arguments.

### Restoring the same files

For an [artifact cache](../../../kio-rs/src/cache/artifact.rs) hit assume
the compiler identity, target profile, package and signature key identify
the same computation. The manifest must also match the digest of the
stored tree. Separate this last obligation from the key and from the
assumption of no hash collision.

The tree stream starts with a framed domain tag. Process siblings in
name order. A file has tag `F`, framed name and framed contents.
A directory has tag `D`, framed name, children and terminator `E`.
Append a common `E` to compare two complete root streams. An empty
directory still contributes its terminator. Each length has exactly
eight little-endian bytes. At a field boundary equality of the next
eight bytes implies equal lengths by uniqueness of base-256 digits.
Read precisely that many bytes even if they contain tags. Thus the
proof may treat each length at its prescribed position as one natural
number. Concatenating the chunks of a file is valid because the code
checks the actual read count against the length in the stream.

`cut` separates an equal field from an equal suffix. By induction on
the first tree, `splitTree` recovers both the tree and the suffix after
its terminator. In the directory case first recover the children and
then the siblings. The two equal extended root streams therefore
describe identical names, nesting and contents. Copying creates each
directory and copies the files recursively. At the root the current
owner supplies the marker. Only material under that owned root is
replaced. A failed validation cannot certify a hit. This reasoning
assumes the cache was written by the compiler and has no concurrent
external editor. An unkeyed digest does not authenticate a writer.

The [cache test](../../../kio-rs/src/cache/artifact.rs) builds the expected
stream separately, including delimiter bytes, an empty file and a file
longer than one buffer. The [API test](../../../kio-rs/tests/compiler_api.rs)
compares a package with committed signature history in memory, on an
uncached build and on a combined build. For each target it displaces a file, checks the failure
without a write and requires the warm artifact hit to restore the full
map. The proof controls drop a length, drop the directory terminator and
send a write to another key.

## Packages and callbacks

Distinct packages need distinct native import identities, even when their
export paths coincide. The host first selects the package and instance,
then looks up the member there. Under that premise, extending another
package's export table cannot change a lookup in this one.

For an exported callback the relevant environment is the saved one.
`retained` proves by induction that forwarding through any list of wrappers
that invoke their captured function preserves the original result. The
result can be the entire state-dependent computation. In JS and TS the
factory creates the host table captured by the function. Python and Java
bind execution to the runtime object. Rust closures retain the shared
package handle. Go and Swift closures retain their package environment.
Haskell passes the package into the closure that constructs the action.
In each case the receiving method still performs *its own* calls through
its own environment. The theorem assumes correct closure construction.

For [Rust](../../../kio-rs/src/backends/rust/thread_safety.rs), `thread_safety local`
shares the allocation through `Rc`. The `send_sync` transformation must
replace the generated handles with `Arc` and add the `Send` and `Sync`
bounds without changing which binding is cloned. Neither mode should
clone the host itself. The [native client](../../../test-data/emissions/rust/shared_host_context/host/src/main.rs)
makes a host clone fail, drops both originating handles, re-enters A
through B and checks the sequence of entries and returns. It also moves
the shared call to another thread and uses handles and callbacks by
reference from two threads. The binding argument applies to each call.
It implies no particular interleaving of concurrent calls and assumes
the Rust bounds and the host's synchronization discipline.

[BackendInstances.lean](BackendInstances.lean) models the identity of
each factory invocation by a fresh slot holding the package and its host.
This is a logical index. A native pointer or closure can implement it
without a global registry. The store records the identities of live
captures, even if the original public handle has gone out of scope.
Mutable host state lives in the computation's heap. Reading a slot does
not restore old host state.

`allocation` and `distinct` prove that two creations have different slots
even with equal inputs. `stable` and `relay_after_creation` preserve every
earlier capture when another instance wraps it. The source tree for a
relay enters its own host, invokes its captured callback and observes
the return. The native path reads each saved handle and unwinds a stack
of pending returns. `execute` and `delivery` prove equality of the entire
actions, including their heap, effects and failures. A repeated handle
adds another call even when it refers to an already active host. The
binding proof assumes the native implementation keeps each reachable
handle alive and preserves the identities of its captured values.

The independently written `captured_callback` clients in the
[emission buckets](../../../test-data/emissions/) give each instance a
different `touch` operation. The relevant binding sites are as follows.

| Host | How the generated relay keeps both owners |
| --- | --- |
| JavaScript and TypeScript | Each factory builds a module with its own host binding. The returned arrow closes over that module's `deliver` and the supplied function. TypeScript runs this JavaScript through its typed interface. |
| Python | Each `create` makes a package runtime. Function construction captures its evaluator and the environment containing the incoming function. The body reads the local function and looks up the host on that evaluator. |
| Java | Each factory makes a package runtime. The module stores a bound function. The nested function layer retains the runtime and the environment extended by the argument. The facade invokes the returned function through its function interface. |
| Go | The returned function closes over both the package pointer and the incoming argument. The facade converts the returned function with that package's host. The body calls the package's method on the saved argument. |
| Rust | The returned closure moves cloned handles for the package and the argument. Cloning the public callback shares the closure. The storage argument above covers both ownership modes. |
| Swift | The escaping witness closure retains the receiver and the domain value. The call obtains the method from that receiver and passes the saved value through the function witness. |
| Haskell | The returned lambda retains the package argument and the incoming function. The two host effects use that package, and the intervening action is the supplied function applied to unit. |

The [JS factory](../../../kio-rs/src/backends/js/emit.rs) shared by TS binds
providers in the order of first use, before module initialization. The
emitter starts with `host` and a fresh table. A parent local and an allocated
property key identify a single child local. Induction on path length gives
one binding per prefix, even through a namespace with no methods. Only the
first visit emits a property read. The binding precedes every use, including
the acquisition of each declared function. Each wrapper captures the acquired
function and uses that same provider as its receiver. Creating another
instance evaluates fresh locals. The JS and TS `active_host_checks` clients
use getters at two shared depths to distinguish the resulting receivers.

Writing the sequence in groups, the original direct calls give
`BAB ABA BAB`. The clients then retain B's relay of A's callback,
create C and invoke that relay from C and A. This gives `CBABC ABABA`.
Wrapping the same relay in A and then C before calling it from B gives
`BCABABACB`. The first nine events alone cannot detect a relay replacing
its argument with a callback from its own instance. These checks exercise
the binding sites. They cannot prove that every native program captures
the intended value.

The `output source` option omits native packaging. Equivalence assumes the
host supplies the same module identities, visibility, dependencies and
runtime support as the generated package.

### Saving and resuming a closure

A callback that escapes its defining call can mention both an argument
and a host function. Using the right argument with the receiving
package's host would still be a binding error.

[BackendClosures.lean](BackendClosures.lean) executes the instructions
of the [typed machine](#resuming-a-generic-body) with saved environments.
A host value identifies an instance's slot and the number of type stages
already supplied. A function saves its body and its current environment.
Calling it installs the argument at position zero and takes the remaining
slots from the saved environment. Opening a type stage restores the
environment without adding a value. Reading a host slot identifies the
binding and does not snapshot its mutable state.

To compare the two executions, `readback` substitutes the stored values
into the code. `enter_saved` proves that extending the environment
implements substitution under a binder. In particular a value stored
outside that binder cannot become its argument.

- `step` proves agreement on the next instruction. It covers both the
  request and the pending work for **every** possible reply. Ordered
  evaluation of pairs and applications retains the already evaluated
  left side while the right side takes a step or asks the host.
- `simulate` follows the typed machine up to the next host observation.
  `unique` excludes another possible delivery. `installed` starts with
  a checked body and a typed assignment to its import slots. It derives
  the protocol for every finite number of host returns, including when
  the returned value is another closure.
- `Relay.client` instantiates the instructions with the callback
  program above. The delivery body calls its receiver, invokes the
  saved function and calls its receiver again. Induction over the
  wrappers gives the ordered receiver list, the original host and the
  reversed receiver list. The final delivery in the native clients
  visits B, C, A, B, A, B, A, C, B. Replacing the saved callback with
  one belonging to the receiver breaks `Relay.saved`.

This argument covers the machine's instructions. The host table above
identifies each implementation of the saved environment. In Python and
Java the function layer extends a copy of the captured locals. A type
layer retains those locals, and evaluation resumes in the bound runtime.
In native closures the lexical scope and retained package handle play
these roles. The proof relies on the host implementation of capture,
argument adapters and continued reachability. The storage and unwind
arguments above also apply when a call raises an exception.

### Replaying calls from a linked client

A result of the right type can still come from the wrong provider. The
[interaction proof](BackendInteraction.lean) compares each finite
observation of a linked explicit client with the saved closures that
run its code. This uses the same [typed linker](../../../specs/formal/normalization.md#resuming-a-linked-client)
as the proof of host replies. It retains the executable type stages.

1. After any finite sequence of replies, `boundary` uses strong
   normalization of the typed client to reach a return or the next
   request. The [source record](../KioPrime/Resumption.lean) pairs
   each completed call with its reply at the type of that application.
   A pending call has an entry even if the host never answers. Local
   steps leave the record unchanged. A host may return a closure.
2. `linked` shows that lowering each definition before installing it
   produces the same work as lowering the linked client. Substitution
   handles the definitions. Renaming maps the client's own import order
   to the available slots. The argument uses resolved ports.
3. `replies` constructs a saved value for each source reply. The value
   instruction and closure simulation guarantee that reading it back
   gives the lowered reply. `replay` works for **any** list of replies
   with those readings. Each request exposes the same host slot, stage
   depth and argument, and the two continuations agree on that reply.
   By induction the result and the entire ordered record agree.
4. `interaction` combines these facts. There is an instruction count
   below which the executable comparison gives no answer. Every budget
   at or above that count gives exactly the projected calls and, on
   return, the final value. An unanswered call ends the trace without
   a value. No bound is imposed on the size of the source computation.
5. `delivered` takes any position with a reply in a successful run.
   The recorded host implements the source arrow, the argument its
   domain and the reply its codomain. The witnesses come from the
   corresponding source call. The machine cannot recover a unique
   source type just by looking at a closure.

The [converse](BackendReplay.lean) starts with the running machine.
Suppose the linked client typechecks, the machine succeeds and the
host provides values of the requested types. Can we recover a source
execution without assuming which calls it made? `observed` proves
that we can. Its source record accounts for every reply, projects to
exactly the logged calls and gives the declared type to any result.

The host promise matters. A host of type unit to unit can reply with a
pair. The machine returns that pair but the reply violates `Answers`.
To check this condition, look at the call reached after each prefix
of replies. Only the next answer to that call has to match its type.
`History.accepted` shows that every checked record meets this condition.
Conversely, `consume` uses normalization between requests to reconstruct
the source record, stopping at a return or an unanswered call. If the
source returned with replies left over, `surplus` would contradict
machine success. The forward proof now identifies the events and result.

Two checks distinguish replay from a final-result comparison.
Withhold the reply at any position in a successful run. With the same
instruction budget, `withhold` gives the same events through that
request and no return value. Conversely, give an extra reply after
the client returned. `surplus` proves that no instruction budget
accepts such a replay. A variant that silently discards these extra
answers still satisfies the original comparison on matching inputs
and fails the surplus theorem. This is a property of the model's
replay operation. Native hosts supply one reply at the point of a call.

What happens to a callback if a new provider moves the old slots?
The normalization argument erases both a type abstraction and a value
abstraction to lambdas. Equality after that erasure alone cannot tell
which step the machine will perform. `reads` proves that lowering
depends only on the code at the resolved slots. A value binder fixes
its own slot and shifts the old ones. A type binder leaves those slots
alone and keeps the delayed instruction. This justifies the same
[induction over modules](../../../specs/formal/normalization.md#adding-an-export-before-a-chain-of-clients)
for executable code. Given the same bindings for the old origins,
`preserve` gives identical initial work, hence identical observations
for the same replies at every instruction budget.

In one example a wrapper captures the second of two equally typed
providers. Prepending another provider moves that binding to slot 2,
but the request must still go to host 1. A control that treats each
new slot number as its host identity calls host 2 instead.
`moreImports` combines this result with
[consumer extension](../../../specs/formal/normalization.md#assembling-independently-checked-modules).
Both the wrapper and the client import the new provider first. The
old call still reaches host 1. For a chain of such changes,
`chainExtension` gives the same assembled definitions in the expanded
provider layout. Substituting the same external bindings in those
definitions gives identical executable work.

How does a written name reach a host? `byName` starts with the
[import lookups](../../../specs/formal/normalization.md#assembling-independently-checked-modules)
in two admitted headers. Number the declarations consistently across
the two worlds and supply the same operation for each old identity.
`stable` proves that looking up a declaration in either provider layout
yields that operation. The client can use different positions in each
layout. At every instruction budget, for replies denoting the same
code, the requests and outcomes agree. In the example, the original
qualified use still reaches host 10. Keeping its stale slot would reach
host 11 and still typecheck.

Two layouts can agree on the wrong host. `importedCall` therefore
also checks a direct call against the declaration at the source use.
The host table uses the declaration's identity. Intervening modules
may move that entry but must give their own definitions distinct
identities. Each type application advances the same host operation by
one stage. If evaluating the argument makes a request, the machine
keeps that operation while waiting. Once the argument returns, it
sends the value to the identified host at the specified stage.

In the example both functions take two type arguments. The argument
calls host 13 before the outer call reaches host 10. Assigning a local
definition the identity 10 instead makes the second request disappear
even though the result still has the right type. A separate control
offsets every host number by one. Moving the import preserves this
wrong answer, but the direct comparison rejects it.

Another example reverses two imports. The client specializes a generic
provider and passes it a callback. The provider returns that callback.
Invoking it then calls the other provider. Controls lose the type
stage, substitute unit for a reply, reverse the calls or use the client's
local slot number. Another control drops the pending call and reports a
successful return of unit. Each computes the wrong observation and fails
its proof.

The eight `captured_callback` clients also distinguish the function
returned by the host from the one it received. The client passes a
function captured from A to B. B's generic `decorate` prints `B` and
returns a wrapper that prints parentheses around the call. Running the
wrapper must append `B(A)`. Calling the original function instead gives
`BA`. Binding it to B gives `B(B)`. Calling it again after the wrapper
returns gives `B(A)A`.

The comparison assumes corresponding replies up to the observation.
A host remains free to choose a reply or keep the caller waiting.
The [per-host evaluation argument](#evaluating-a-call)
and the capture and representation arguments explain when emitted
instructions implement this machine.

### Rust callback storage

Consider the same crate before and after the
[threading transform](../../../kio-rs/src/backends/rust/thread_safety.rs).
The local choice returns immediately. For shared storage, process the
library, host, shapes, FFI and embedded runtime files alike. The crate
manifest does not carry any wrapper expression.

1. Partition the generated syntax at comments and strings. A quoted
   escape consumes its following byte. A raw string closes at the quote
   followed by the opening hash count. Nested block delimiters raise
   and lower a counter until the outermost close. A line comment stops
   at the newline. The slices between protected spans start and end
   at ASCII delimiters or file boundaries, hence at UTF-8 boundaries.
   Rewriting copies each protected span unchanged, including examples
   that look like types. This argument uses the emitter's grammar.
   Generated types are contiguous code, and there are no character
   literals hiding string or comment delimiters in that grammar.
2. An absolute standard `Rc` path at a code boundary followed by
   `<` or `::` names a type application or an associated operation.
   Replace the path alone. A path extending an identifier such as
   `nominal::std::rc::Rc` fails the boundary test. The emitter never
   uses an unqualified standard wrapper. Payloads, the expressions
   passed to constructors and the receivers of clones stay in place.
3. Every generated trait object sits immediately inside the wrapper.
   In this type grammar a left angle starts a generic list or a
   qualified projection. A right angle ends one unless it belongs to
   a return arrow. The [Verus proof](../../verus/rust-callbacks/angle.rs.in)
   counts opens minus non-arrow closes from the wrapper's own opening
   byte. It proves that the [production loop](../../verus/rust-callbacks/check.rs)
   returns the first close restoring balance or reports absence exactly
   when all nonempty prefixes have positive depth. The extraction
   combines adjacent arms for the same byte into a conditional with
   their original guard. The specification computes depth independently
   over prefixes. Three controls misread an arrow, stop one level early
   and return the opener.
4. By induction on nested type arguments, each inner pair balances
   before the enclosing close. The closes selected by distinct wrappers
   are distinct. Inserting in ascending order from original byte offsets
   marks each trait object once, including returned callbacks. The last
   pass adds the same bounds before each emitted static lifetime bound.
   Only the two emitted bound separators match. Neither insertion
   introduces a new eligible lifetime separator for the other rule.
   The added constraints require the values to support sharing. They
   neither create an additional callback nor select a different method.

This proves placement under the stated syntax invariant. The native
typechecker enforces the bounds, and the [instance argument](#packages-and-callbacks)
relates cloned handles to the captured binding. The
[source tests](../../../kio-rs/src/backends/rust/thread_safety.rs) exercise
the span and boundary premises. Changing the emitted grammar requires
rechecking them, including other identifiers containing `Arc` and any
new use of `dyn`.

## Checked host calls

[The JS checker](../../../kio-rs/src/backends/js/host_checks.js) also runs
for TS. [The Python checker](../../../kio-rs/src/backends/python/host_checks.py)
uses the same site information from [the prepared facade](../../../kio-rs/src/backends/serialized_runtime_ir.rs).
A checked call walks the observable arguments and checks prior active
frames before invoking the operation. On normal return it checks active
fields and the result before returning to its caller. Invocation of a
stored callback starts a new frame. A `finally` block removes the current
frame even when validation or the host throws.

### Where the check runs

`host_check_plan` uses the same site identities and execution layouts as
the facade. It skips sites without a live execution. For each value stage
it collects the slots of each public argument, skipping implicit unit.
The result comes from the entry's return node. This requires the prepared
stages to align in number and kind and the source parameter ranges to
partition the exposed slots. It also requires the checked and ordinary
facades to agree on which sites are live.

The key for a site encodes the module segments and the owner as two
JSON arrays. The first owner element distinguishes a host function, an
export, a constructor and a projector. The remaining elements are the
name or the newtype and member names. Decoding recovers all components,
even when a name needs escaping. Given distinct prepared identities, no
insertion overwrites another site. Each instance closes over its own plan.

Looking up the payload of a visible nominal value uses a different
key. [The serializer](../../../kio-rs/src/backends/serialized_runtime_ir.rs)
writes `M` and the number of path components, then a `C` record for
each component and an `N` record for the type name. Each record gives
the length of the cased spelling in bytes before the spelling itself.
For example, the key for `api.Visible` is `M1_C3_apiN7_Visible`.

[NominalKey](NominalKey.lean) proves that equal keys recover the same
module path and type name. The first underscore ends a decimal count.
The next component consumes exactly the indicated number of bytes, so
underscores and digits inside it cannot move the next boundary. The
count of components separates the path from the leaf. The casing
inverse then gives the original spellings. The argument uses the ASCII
name grammar. It also applies to the identities in serialized bodies
that share this encoder.

[The spelling comparison](../native/backend.rs) runs the production encoder,
including its qualified name accessors. [The site comparison](../hosts/packets.rs)
also reads the factories and Python package. It checks both directions
of each exposed nominal operation against the payload reached through
the actual key. The same names in two modules have different payload
arities, so exchanging the plans leaves every key present but fails
the check. All live occurrences of a declaration must agree on its
payload. The check uses two independent operations per declaration.
Opaque storage does not expose a payload for this traversal.

[The site proof](BackendDomains.lean) treats names as interned identities
and uses the decoded arrays. Equality of keys implies equality of module,
owner kind and all name components (`identity`). For an inventory with
distinct sites, `lookupSite` proves that installing the entire inventory
leaves each inactive site absent and each live site paired with its own
argument groups and result index. `checkedSite` connects this lookup to
the actual arguments under the stage alignment condition below.

[The compiler comparison](../hosts/packets.rs) builds two modules with the
same names and different product widths. Two newtypes in each module use
the same member names. It checks all twelve plans per target. For JS and
TS it pairs the emitted key with each callee. For Python it records which
keys the running package reads, calls through both host bindings and
round-trips each payload. Swapping two site keys can leave the set of
keys unchanged, so checking just the set would miss a wrong call.

[Stage alignment](../../../kio-rs/src/backends/boundary_facade.rs)
checks equal lengths, stage kinds and slot counts before the matching
stages reach the paired iteration. The parameter cursor at the start of
each value stage is zero. Each nonfinal parameter consumes one slot. A
final product takes the remaining right spine. A sole unit binder behind
a nullary facade takes no slot and produces no public argument. Unit in
a nonempty range still requires a check.

[BackendDomains.lean](BackendDomains.lean) proves that concatenating the
nonempty groups recovers the original slots in order (`partition`).
Checking one right-nested product per group covers exactly the arguments
passed by the adapter (`nativeArgs`). The empty call with a private unit
binder is separate. Induction over the aligned stages gives both results
for the complete invocation, including intervening type stages
(`complete`). The return check uses the entry’s result node, so a
returned callback is checked as a result and acquires its own domain
when invoked.

[The packet comparison](../native/packets.rs) compiles the domain loop from
`host_check_plan` together with the layout constructor. Each trial puts
two value stages with distinct slot identities around a type stage.
Compare the grouped ids and the parameter count with the public packet.
The three `active_host_checks` clients pass a separate unit and a product,
then break each in turn. The diagnostic must identify the correct argument
and, for the product, the correct member. The Python client also calls
returned functions and type stages with the wrong number of arguments.
The wrapper checks the public call before passing it to the private
carrier, so the error identifies the operation that produced the value.

- [JS emission](../../../kio-rs/src/backends/js/emit.rs) creates one
  `__kioHostChecks` closure inside the package factory. The host table
  wraps each host function with its site key, retaining the receiver.
  Public exports and exposed constructors and projectors go through
  `emit_prepared_export_value_wrapper`. It requires an execution
  layout, consumes the public parameters and applies `__kioCheck` to the
  resulting wrapper. The TS target runs the same JS.
- [Python emission](../../../kio-rs/src/backends/python/emit.rs) constructs
  a new `_CheckedRuntime` per instance. The [interpreter](../../../kio-rs/src/backends/python/runtime.py)
  obtains public functions and the members of row views via the overridden
  `_direct_callable`. Availability checks use `_host_fn` with `required=False`
  and never call the retrieved function. Applying a host function goes
  through the required lookup and `_checked`. Role conversion is separate.
  The override of `_role_adapter` checks active observations before and
  after a conversion and checks a primitive returned to Kio.
- In both runtimes the function and universal cases of the shape traversal
  return wrappers. Invoking one checks the domain or the zero arguments of
  `advance()` and follows the result node. Thus passing a callback stores a
  recipe for a new invocation. The original argument frame is popped even
  if the callback escapes. When converting a nested function changes the
  containing product or sum, the checker observes the exposed fields of
  the copy as well as those of the input.

The public named product methods use the same call frames. Their table
contains exactly the live row views. Its key joins the allocated module
and alias selectors with dots. Selectors in these three hosts cannot
contain dots, so the key recovers the public path. Distinct paths select
distinct plans. JS uses the same path for the record and both table
operations. Python pairs the rendered path with its original alias
identity and looks it up again on that same view. The JS, TS and Python
`active_host_checks` clients give `api.Row` and `peer.Row` different widths
and payloads.

The canonical side checks the product at the root of the alias plan.
The named side walks the same ordered fields as the ordinary adapter.
Each field requires its key, including a field of erased type. Without a
direct member the check uses the corresponding canonical slot. Otherwise
the constructor's grouped domain supplies the input shape and the
projector result supplies the output shape. These two choices are
independent. A nullary constructor still requires unit at the named key.
The adapter calls it with no arguments, using the arity of its wrapper.

For each such direct member, the application nodes on the path from
the field to its nominal head give the arguments in reverse group order.
Reversing both the order within each group and the collected list recovers
the declared argument sequence. Each argument provides the check for
the corresponding member type binder, in the enclosing alias plan.
A free alias parameter stays erased. Only public members supply payload
checks, including for one-sided declarations whose canonical storage
stays sealed. The dependency traversal includes host types that occur
only in a row. As with products, a named record checks the original
fields and observes the fields of the copy passed to the adapter.
The tests exercise missing keys, generic members specialized to unit,
opaque storage and a callback used after both row calls have returned.

A callback can return through the boundary many times before it runs.
The checkers visit the accumulated wrappers from outermost to innermost,
checking each domain and recording the corresponding result check. They
invoke the underlying function once, then check results in reverse order.
After each descent the pending checks are exactly the return paths of the
wrappers already visited. Each participating instance owns one observation
frame for the call. Combining its observations preserves the condition
that every active slot must still match. This uses stable, side-effect-free
access to those fields. Cleanup removes each added frame on either exit.

[BackendWrappers.lean](BackendWrappers.lean) gives the argument for this
iteration. A layer has two actions. The first checks and converts the
arguments. The second checks and converts the result. Treat a tuple of
arguments as a single value and a type stage as a call without value
arguments. The underlying action includes verification of the active
observations after a normal return.

- `boundary_order` proves equality between nested calls and the loop
  with a list of pending result checks. The list is in execution order,
  the reverse of the JS array and Python list. The induction holds for
  any pending suffix. It preserves the trace, heap and exception even
  when a conversion fails midway. This assumes a finite chain whose
  steps resolve the correct target, receiver and arguments.
- `forwarded_call` composes this result with `retained`. The call inside
  the guards still uses the bindings of the original closure.
- `grouped_reads` proves that checking a combined observation frame for
  one instance is equivalent to checking every visit to that instance
  together with its previous stack. Visits can be interleaved with
  visits to other instances. JS keys the map by the active stack and
  Python by the runtime. The proof assumes those keys distinguish
  instances and reads are stable. It establishes acceptance or rejection,
  without choosing between multiple simultaneous violations.

The emission cases pass functions and type stages between separately
loaded modules as well as between instances of one module. JS and TS
use a weak map for local wrappers. Across module loads they recognize
a computed method before reading its own symbol and checking the
wrapper's identity. A callable proxy has [native function syntax](https://tc39.es/ecma262/2020/#sec-function.prototype.tostring).
It receives the call without a descriptor lookup, which could run a host
trap. If the host [withholds source text](https://tc39.es/ecma262/2020/#sec-hosthassourcetextavailable),
calls across module loads use ordinary nesting and can need more stack.
Python checks the exact class of the carrier from its defining module.
These tests check the assumption in the Lean proof that the wrappers
preserve the underlying call. They do not prove it for every
host value. To distinguish the order of checks, `discard` invokes a bad
callback previously returned by `bounce`. The failing return must be
identified at `bounce`, before it can reach `discard`.

An added call path must show how it acquires its site and reaches the
same checks. The `active_host_checks` emission cases exercise the public
boundary. Bypassing the wrapper on a new path could escape those examples.

### Fields of an argument containing callbacks

A call can expose two versions of an argument. Suppose a sum contains a
function. The caller still has the original sum. Passing the function
through a check gives it a wrapper, so the callee receives a sum containing
that wrapper. Replacing either function during the call must be detected,
even if the replacement has the right type.

[Observations.fields](BackendObservations.lean) relates the reads made
during conversion to the fields exposed on both sides of the call.
Follow the declared shape of an admitted argument down to each callable
or type stage. The input contributes every visible field. A wrapper
changes the immediate child of each enclosing aggregate along that path.
Exactly those ancestors contribute a second set of fields. A shared
subtree may contribute the same address several times. No disjointness
of addresses is required.

- JS and TS use the two product fields, the selected sum field and the
  absence of the other alternative, and the public field of a visible
  nominal. A slot for absence distinguishes a missing key from a present
  key with any value. The runtime records these reads again on a copy.
- Python uses the two product fields or the tag and payload. It compares
  string tags by value and other fields by identity. The nominal carrier
  supplies its payload through the generated accessor. A visible payload
  contributes its own reads and an opaque one contributes none.

The argument assumes stable access and the correct binding of each shape
and address to a host value. After conversion, encode each observable
identity as a slot value. `detects` shows that every field in this union
must still agree at re-entry. `returned` connects the same test to normal
return, including validation of the result. The three `active_host_checks`
clients change the alternative and the payload separately, first through
the input and then through the value passed to the callback. Dropping any
one of the four checks lets a call succeed.

### Lifetime and preservation

Model a visible slot by an address and its observable identity. A frame
records only those slots reached by traversing the declared visible
shape. `observation` decomposes a successful scan into equality on every
recorded slot and success on the outer stack. `reentry` rejects a stale
outer frame or an invalid argument without invoking the continuation.
`return_guard` requires both a clean stack and an accepted result even
if the caller ignores it. `cleanup`, `unwind` and `nested_unwind` give
the remaining stack and preserve a thrown exception. `preservation`
proves that a conforming transition has exactly its original trace,
result or exception and final heap. Its postcondition restricts only
the observed slots on normal return. There is no comparison of opaque
contents or of mutations undone between checks.

The proof assumes that every applicable site uses the wrapper, that the
shape plan and runtime predicates recognize the promised values, and
that wrapping a higher-order argument preserves its use by a conforming
caller. Instances have separate stacks. No theorem here establishes
completeness of the plan, purity of arbitrary host accessors or the
correctness of every adapter. Test these premises at the actual boundary
and revisit them when adding a new call path.
