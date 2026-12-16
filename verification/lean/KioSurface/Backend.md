# From a Kio′ call to its host

[Backend.lean](Backend.lean) proves properties of operations shared by
the eight emitters. The arguments below identify the corresponding code
and the assumptions each target needs. These results apply to a call
through a well-formed, successfully generated interface. They do not
establish that generation always succeeds or that every generated function
has its declared type.

Run `ci/target/debug/kio-ci test run verify-proofs` from the repository
root. The [driver](BackendExamples.lean) prints the transitive axioms of
each result. The [negative controls](../check_mutations.py) first compute
a wrong outcome, then require the indicated theorem to reject the change.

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

For a strict `__either__` call, `either_order` proves equality of the two
outcomes, including the order of the scrutinee, left producer, right
producer and selected invocation. A ready operand is already a value.
Treating a computation as ready requires it to terminate without effects
and yield the same value in either position. Purity of the returned
function alone says nothing about the producer.

### Recovering and emitting a match

In [structural recovery](../../../kio-rs/src/pass/structural_recovery.rs),
`recover_either` first recognizes a complete intrinsic application with a
typed sum. If either producer needs staging, a computed scrutinee precedes
the staged producers. The wrapping lets run before selection. Each
`collect_either_arms` step contributes its left arm. It recurses on a
right continuation only for immediate nested handlers dispatching on the
tail parameter, with matching sum structure and no capture of that tail.
Otherwise the entire right handler is the final arm. This preserves both
the tail value and the conditional timing of any nested factory. The
[Verus checks](../../verus/either-tail-capture/README.md) cover the stated
capture and ordering decisions. The classification of purity and recognition
of the intrinsic remain premises.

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

The Rust unit test
`recovered_dispatch_reaches_each_emitter_without_losing_a_captured_tail`
compiles three bodies through the [in-memory compiler](../../../kio-rs/src/api/mod.rs)
with the same public signature. A body without a match gives the number
of dispatches contributed by the runtime and facade. An eligible chain
adds one indexed dispatch or serialized match. A handler that uses its
whole tail adds two, since it must keep the outer binder. Haskell adds
two `case` expressions in either version. The test checks a rendering
choice on these inputs. It cannot establish the meaning of the generated
branches. The [order](../../../test-data/goldens/00_success/exec_handler_factory_order/)
and [captured tail](../../../test-data/goldens/00_success/exec_either_captured_tail/)
examples exercise the effect and binding premises through the host runners.

The shape argument is by enumeration of arms for an indexed target and
induction on the remaining arm list for Haskell. Each step emits one
branch or one serialized entry, in input order, or reports an emission
failure. This is a written check of the emitter functions. Lean does not
parse their output. The argument assumes the intervening passes preserve
the recovered node, binder identity, payload types and order. A different
optimization that consumes the node needs its own argument.

For application order, JS and TS evaluate the call expression in JS order.
Python and Java evaluate each operand in the interpreter before applying
the group. Rust and Swift evaluate the generated callee and operands in
order. Go sequences computed expressions into statements before the call.
In Haskell, `emit_effectful` and `emit_effectful_staged_apply` sequence
effects through the monad. Moving a pure result into a lazy binding also
requires the [strictness argument](../../../specs/backends/haskell.md).
The call theorem applies at these sequencing points. It does not justify
an earlier rewrite that deletes an operand.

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

For a nonempty list of these cased paths, put a distinct separator symbol
between adjacent paths. The [Verus check](../../verus/public-identity/check.py)
reads the byte escapes and the separator from the Rust source. Underscore
becomes `_u`, slash becomes `_s` and the separator becomes `__`. Other
bytes map to their character code points. `first` shows that equal output
determines both the first input symbol and the remaining output.
`injective` repeats the argument for arbitrary finite inputs. This
distinguishes even an underscore next to a path or component boundary.

The check requires the recognized traversal in `encode_source_identity`,
`encode_host_identity` and `readable_public_identity`. The extraction,
the casing argument above and the behavior of Rust's string operations
remain assumptions of the Verus proof. For `host_module_key`, a lowercase
module path without underscores can also use underscores for slashes
unambiguously. Paths containing underscores use the exact encoding with
the disjoint `KioModule_` prefix. Native name equivalence still needs a
separate check.

An allocation identifies an owner and the key by which the host looks it
up. The key includes the native scope. Compare spellings as the host does,
including case or filename equivalence. For overloads, restrict the argument
to an applicability class where the claims can actually compete.

[`allocate_public_names_by_claim`](../../../kio-rs/src/backends/public_names.rs)
groups claims by scope and spelling family. The direct path needs a family
containing *every* possible collision, including fallback spellings. If
preferred keys are distinct and allowed, assigning each one to its owner
satisfies lookup immediately. Otherwise, replay the recorded generations.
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

For example, `keep_left` proves that projecting the first slot implements
`(A, B) → A` when both slots use the same erased carrier. The proof takes
the first part of the input relation. Reading the second slot cannot
supply that premise for arbitrary `A` and `B`. `callback` composes the
function and argument relations for one application. Use an outcome as
the result when observable calls matter. Then the result relation must
include heap, event and exception correspondence.

To check the following fragment, save it as `api.kio` in an empty
directory. Build a package with `bridge { api }`, one target per host,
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

These are written derivations for the fragment, subject to the stated
representation laws. Generalizing them needs a relation for every type
constructor, calling stage, conversion and emitted operation. In
particular hidden newtypes require the actual [capability boundary](../../../specs/backends/README.md#public-newtype-capabilities).
The argument grants no new access to private payloads.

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

The independently written `captured_callback` client in each
[emission bucket](../../../test-data/emissions/) saves a callback from A,
creates B, passes the saved callback to B, passes B's callback to A, and
reuses the first callback in B. Each method calls the host before and after
invoking the callback. The entire trace must be `BABABABAB`. This checks
a different property from importing two packages into one process.
The `output source` option omits native packaging. Equivalence assumes the
host supplies the same module identities, visibility, dependencies and
runtime support as the generated package.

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

- [JS emission](../../../kio-rs/src/backends/js/emit.rs) creates one
  `__kioHostChecks` closure inside the package factory. The host table
  wraps each host function with its site key, retaining the receiver.
  Public exports and exposed constructors and projectors go through
  `maybe_emit_prepared_export_value_wrapper`. It requires an execution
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

A callback can return through the boundary many times before it runs.
The checkers visit the accumulated wrappers from outermost to innermost,
checking each domain and recording the corresponding result check. They
invoke the underlying function once, then check results in reverse order.
After each descent the pending checks are exactly the return paths of the
wrappers already visited. Each participating instance owns one observation
frame for the call. Combining its observations preserves the condition
that every active slot must still match. This uses stable, side-effect-free
access to those fields. Cleanup removes each added frame on either exit.
The emission cases pass functions and type stages between separately
loaded modules as well as between instances of one module. JS and TS
share a symbol for the next step and check the wrapper's identity
before following it. Python checks the exact class of the carrier from
its defining module. A host proxy that forwards properties still receives
the call. These tests check the assumption in the Lean proof that the
wrappers preserve the underlying call. They do not prove it for every
host value.

An added call path must show how it acquires its site and reaches the
same checks. The `active_host_checks` emission cases exercise the public
boundary. Bypassing the wrapper on a new path could escape those examples.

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
