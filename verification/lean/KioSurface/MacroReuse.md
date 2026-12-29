# Sharing an expansion across callers

Consider a macro that returns its argument. Two calls with the same type
can reuse a recipe saying “copy slot zero”. They cannot share the first
caller's argument. A reference to a local of the same type has a different
recipe again.

## What can be shared

Fix one immutable package revision. The [batch planner](../../verus/macro-batch/README.md)
and the singleflight table in [memo.rs](../../../kio-rs/src/pass/typecheck_core/memo.rs)
both check semantic equality before applying `reuse_matches`. An ineligible
collision needs a separate computation. For a batch this includes collisions
with the first representative, even after a different presentation has
already occurred. No uniqueness of a hash is assumed.

In [typecheck_full.rs](../../../kio-rs/src/pass/typecheck_full.rs) compare
`user_macro_template_memo_key_with_budget` with
`user_macro_eval_packet_with_capabilities`. The latter gets no fill
capabilities on the deferred template path. Both read the same ordered
`abi_inputs`. The declaration is fixed by provider and macro name.

A caller can supply a type declared after that macro in the same module.
The [evaluator artifact](../../../kio-rs/src/normalization/artifact.rs)
records the parameter arities of those later type constructors. A lookup
requires an already resolved path with the same owner. The implementation
cannot use this table to name later declarations or read their bodies.
Within the fixed revision the macro declaration determines the remainder
of its module, so equal artifact keys select the same arities.
`verify_user_macro_artifact_memo` compares that table with a fresh one.

| Evaluator input | Information establishing a match |
| --- | --- |
| Compile-time proof or natural result | Distinct constant tags, neither consumes a snapshot |
| Reflected type | Semantic type, presentation and exact reflected snapshot |
| Argument placeholder | Slot number and the same three type observations |
| Bound term | Bound name and the same three type observations |
| Captured term | Presented type and checked snapshot including the term |
| Artifact imports | Ordered pairs of provider path and alias |
| Preferred names for export | Ordered spelling and reference identity, including arity |

The comparisons of the residual shape and expected result can further
restrict a hit. A residual shape has its own final tag and cannot be
confused with an argument. An exhausted snapshot budget bypasses sharing.
The evaluator's right-associated packet is a function of the ordered
inputs. Its elements can be reconstructed even though the snapshot vector
omits the two constants. In [MacroReuse.lean](MacroReuse.lean), `split`
recovers one element and the remaining guards. Induction in `guarded`
establishes equality of the entire sequence. Import and export guards have
distinct tags after the snapshots, so neither suffix can absorb an input.
`reuse` gives equality of either the successful recipe or the diagnostic
for any deterministic computation of the resulting request.

Here the numbers in the model denote whole observations, with equality
defined by the observations they represent. This argument relies on
the concrete semantic, presentation and exact snapshot comparisons,
including binding identity. The proof concerns selection within a revision.
It assumes that resolution, staging and evaluation give the same result
for the same observations. In particular staging prepares the provider
implementation before the captured imports are added. Those imports can
add qualified providers for captured terms, never replace an existing
binding. The call applies the prepared value in the corresponding
artifact. Preferred bindings participate in `align_for_export` even
before the recipe is stored. Caller-specific validation is still required.

A reusable rejection contains the message and an optional location hint.
The hint identifies an argument slot and a sequence of product projections.
[Checked terms](../../../kio-rs/src/normalization.rs) record each projection
while walking back toward its input. A constructed pair consumes the next
projection and follows only that child. Reaching an input slot records the
remaining projections in order from the slot to the component. A local,
a capture or an unselected pair supplies no hint. Each step visits a child
of the current finite recipe and requires no observation of its type.

The same request therefore determines the same hint. Each caller resolves
it against its own argument expressions. A computed pair can have one
supplying expression where a written pair has two distinct component spans.
Neither those spans nor an invocation capability enters the shared result.
The `reuse` theorem establishes equality of rejections. The caller's source
mapping is outside the model. An outer evaluation fault carries the current
span and is propagated separately.

## Distinguishing an invalid expansion from a caller error

An expansion that succeeds can still have the wrong type. For example,
if the implementation of a macro returning `A & B` determines `A` itself
and receives `B` as an input, it must return a pair whose second member
has type `B`. A different first member may instead conflict with the
caller’s expected type.

The comparison must use the same bindings as the call. At each layer
of the function type, substitute the arguments supplied so far. A binder
introduced by a returned function takes precedence over an earlier binder
of the same name, even when expanding a type alias introduced the function.
The body must work for every choice of that parameter. Passing Unit to the
implementation in place of its type gives the implementation no way to
choose one particular type for the returned function.
For example, if `Id` is `[A] A -> A`, supplying Unit to the outer `A` of
`[A] A -> Id` leaves the parameter of `Id` free to range over all types.

After a failed result equation, keep the types passed to the implementation
as reflected types, the caller’s bound parameters and the binders of the
returned function fixed. Restore the caller’s lexical bindings when
checking a deferred expansion.

Give each consumed natural result parameter one fresh variable of its
declared kind, shared by all its occurrences. This applies even if the
caller wrote a type argument. For example, suppose the result parameter
is `R` and the expansion always produces Unit. A caller that supplies
`Token` for `R` gets a type error. The expansion is consistent with the
declaration at `R = .`.

The comparison takes place in the body of the returned function.
`disproved_result_pattern` relies on the isolated solver returning
`NoMatch` only for incompatible equations. Only that outcome proves
a violation of the declaration. A match in the body need not give a
substitution in the caller’s scope. A match or an inconclusive comparison
leaves the ordinary type error in place. The comparison publishes no
bindings and cannot make a failed call succeed.

The Lean reuse theorem does not establish the classification of result
errors.

## How a recipe gets its arguments

[Replay](../../../kio-rs/src/normalization/replay.rs) uses a pending stack
and a result vector. Read the pending stack from its top. A visit saves
the current result length. Reversing the newly scheduled work makes the
first child run first. Finishing consumes exactly the suffix after the
saved length, leaving earlier siblings intact. These are the ordered
children of the corresponding model node.

| Recipe | Prepared operands in order |
| --- | --- |
| Let, function, standalone type application | Value and body, signature and body, or function and type |
| Pair | Both types followed by both values, left first |
| Projection or injection | Left and right types followed by the value |
| Either | Left, right and result types, value and both bodies |
| Absurd | Result type and bottom value |
| Boolean operator | Left type and both operands |
| Conditional | Condition and result types, condition and both bodies |
| Call | Base callee, its type arguments from inner to outer, then the value packet |

A raw leaf is converted at the replaying call's span. A placeholder clones
the indexed value from that caller. A local uses the recorded name.
Types and signatures use the current converters. A macro error has no
children and yields the unit placeholder on this path. Node tags retain
the constructor and its fixed data. The tree records operands before
lowering the individual intrinsics into AST calls.

`prepare` and `prepareList` hold for any earlier siblings and any remaining
work. `unique` and `replay` give exactly the recursively specified tree.
For calls the worklist peels type applications before marking the end of
the type arguments. `callee_order` and `call` establish that ordering for
arbitrary depth. `caller_replay` then compares a hit with computing anew
for the current caller. It places no equality requirement on the argument
values, span or converters of the caller that supplied the recipe.

The tree proof assumes valid slot indices and correct leaf conversions.
It does not model allocation, the identity of fresh syntax nodes or
requalification after replay. The [Rust checks](../../../kio-rs/src/normalization/replay/tests.rs)
observe real slots and spans at different callers, the callee, ordered
types, packet construction and unwind behavior. The Lean controls discard
a slot number, conflate captures, consume an earlier sibling or confuse
two imports. Each computes a wrong answer and breaks the corresponding proof.

The compiler tests exercise the leaf conversions separately. They check
[captured names](../../../test-data/goldens/00_success/test_macro_capture_spellings/workdir/src/main.kio),
[shadowing at the call](../../../test-data/goldens/00_success/test_macro_capture_shadow/workdir/src/main.kio)
and [the declaring module](../../../test-data/goldens/00_success/test_macro_capture_providers/workdir/src/main.kio).
A [purity check](../../../test-data/goldens/14_type_error/pure_macro_capture_shadow/workdir/src/main.kio)
rejects an expanded host call even when the caller has a parameter with
the same name.
