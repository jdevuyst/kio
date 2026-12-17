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
| Go | [`emit_erased_type_applications`](../../../kio-rs/src/backends/go/emit.rs) emits a statement for each type step. `emit_apply_adapting` calls `emit_value` on successive arguments in the same block before applying the saved callee. |
| Rust | [`emit_erased_type_applications`](../../../kio-rs/src/backends/rust/emit.rs) recovers and invokes one nullary closure at each step. `rust_value_call` places that expression before the rendered operands. Closure storage does not change their order. |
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
(`path`).

[The comparison](check_spelling.py) compiles the Rust validators and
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
between adjacent paths. The [Verus check](../../verus/public-identity/check.py)
reads the byte escapes and the separator from the Rust source. Underscore
becomes `_u`, slash becomes `_s` and the separator becomes `__`. Other
bytes map to their character code points. `first` shows that equal output
determines both the first input symbol and the remaining output.
`injective` repeats the argument for arbitrary finite inputs. This
distinguishes even an underscore next to a path or component boundary.

The check requires the recognized traversal in `encode_source_identity`,
`encode_host_identity` and `readable_public_identity`. The extraction,
the mapping to the Lean casing model and Rust’s string operations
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
Java alphabet beyond the readable prefix is a separate source of keys.
[The comparison](check_bounded.py) checks both separators, 5,016 choices
of stem, budget and ordinal, the Haskell filename check and Java's
readable prefix. For budgets through three bytes it also enumerates the
entire compact Java alphabet independently and compares folded sets
through exhaustion. The caller must still exclude illegal spellings
such as the single underscore. A larger compact alphabet, a change of
owner or a digest-based relocation needs its own collision check.

The [comparison](check_allocation.py) compiles the production allocation
function. It checks the exact spelling for each identity and the ordered
list of failures against Lean. Three requests have independently chosen
preferred keys. All eight possible sets of competing pairs are covered,
including a third owner competing only with the second. The comparison
also varies a reserved key, a forbidden key, a surviving or newly forbidden
assignment, and the supply of fallbacks. A retired assignment must always
disappear. Uppercase and lowercase spellings compete for the same key.
Together these give 5,184 inputs. This check connects the pass to the
model independently of each backend's choice of names and scopes.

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
[The comparison](check_packets.py) compiles the Rust spine walks, slot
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
| Rust | `pack_prepared_source_arguments` and the public packer assemble the product for the final range. `unpack_prepared_public_source_arguments` visits those components in order. A retained unit consumes a body index without taking an input. Both ownership modes use this layout. |
| Go | `group_facade_slots` groups the range into a parameter. `expand_body_arguments` places each converted component in its original range, so disjointness and complete coverage give exactly the original order. |
| Swift | `render_prepared_source_param_type` selects unit, one type or the product over the range. `render_prepared_callable` draws the corresponding conversion roots from those same slot indices. A synthesized unit requires no root. |
| Haskell | `source_parameters` skips the implicit unit, keeps a singleton or calls `nest_tuple_value` on the selected slice. Host and export conversions retain this grouping. The final tuple is one parameter, even when the monadic wrapper must sequence its components. |

These steps concern positional correspondence. Each backend also needs
the conversion laws for its carriers and the [evaluation order](#evaluating-a-call)
argument for effectful operands. Runtime witnesses include
[callable slots](../../../test-data/goldens/00_success/ffi_export_callable_slots_roundtrip),
[unit instantiation](../../../test-data/goldens/00_success/ffi_host_substituted_unit_callback)
and [a substituted product](../../../test-data/goldens/00_success/exec_fills_substituted_product_packet).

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

[The Rust comparison](check_nominal.py) compiles the actual bridge glob
walk, inventory insertion, export test, member selection and payload
projection. It uses one declaration per module and compares 54 rows,
including scoped members. It runs each row with literal, single-segment
and recursive selection and adds a second owner with the same leaf.
It checks the identities of the declaration, both members and the payload.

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

[The packet comparison](check_packets.py) compiles the domain loop from
`host_check_plan` together with the layout constructor. Each trial puts
two value stages with distinct slot identities around a type stage.
Compare the grouped ids and the parameter count with the public packet.
The three `active_host_checks` clients pass a separate unit and a product,
then break each in turn. The diagnostic must identify the correct argument
and, for the product, the correct member.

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
share a symbol for the next step and check the wrapper's identity
before following it. Python checks the exact class of the carrier from
its defining module. A host proxy that forwards properties still receives
the call. These tests check the assumption in the Lean proof that the
wrappers preserve the underlying call. They do not prove it for every
host value. To distinguish the order of checks, `discard` invokes a bad
callback previously returned by `bounce`. The failing return must be
identified at `bounce`, before it can reach `discard`.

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
