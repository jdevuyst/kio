# Surface elaboration

The [recursive call and let judgment](Ordinary.md) handles ordinary
applications and marked macros with one Unit callback. These rules and
the separate linked-goal judgment share the explicit Kio′ kinding,
substitution and typing rules. The
[coverage map](#coverage-of-the-formal-elaboration-rules) gives their bounds.

## One callback and its result goal

Consider an ordinary, resolved macro with public type `[T] (. -> T) -> T`.
Its marked implementation receives a reflected `T`, a quoted Unit callback
and a fresh fill context. The caller can supply `T` explicitly or through
an expected result. The callback body can still be waiting for `T`.

For example, the implementation below constructs an application of the
callback and relates its own result to `. -> .`.

```kio
import __comptime__;

pure fn build(
, ct: __Comptime__
, fills: __Fill_ctx__
, _target: __Type__
, callback: __Checked_term__
) -> (__Checked_term__ & __Fill_ctx__) {
  let unary = __type_arrow__(ct, __type_unit__(ct), __type_unit__(ct));
  let term = __term_call__(ct, __term_type__(ct, callback), callback, __term_unit__(ct));
  (term, __fill_result__(ct, fills, unary))
}

macro choose : [T] (. -> T) -> T { impl(fills) build }

fn identity() -> (. -> .) {
  let result = choose(.{ .(x) { x } });
  result
}
```

The equality supplies the type of `x` during elaboration of the callback.
Without it, the initializer lacks a type for `x`. If the implementation
instead calls `__type_view__(ct, target)` after recording the equality, the
call still fails on the unresolved head. A type argument on the call, such as
`choose[. -> .](...)`, makes that same observation possible. The compiler
can check a callback even when the returned quotation discards it.

### Judgments and proof

[Macros.lean](Macros.lean) starts after resolving the declaration and preparing
the public call header. It takes the implementation as input. Adding an
unrelated declaration or an accepted import preserves the meaning of this
call when it preserves its resolved dependencies. The model performs no
lookup or candidate search and assumes ordinary resolution and the pure
implementation ABI have been checked.

- `Executes h p x` evaluates the represented operations of implementation
  `p` under the header `h`, yielding a quotation and an ordered transcript
  `x`. An observation can select different code for a Unit head and another
  known head. Both alternatives require a determined head.
  `execute_characterization` proves that the executable evaluator implements
  this judgment. `read_after_relations` proves that any number of preceding
  equations still leaves a missing head unobservable.
- `adopt_iff` characterizes all solutions to the resulting one-goal
  equations. The goal can occur as its own candidate. Every independent
  candidate is already closed with respect to inference. Conflicting
  candidates have no solution in either order. An independent callback result can
  already supply a closed type in the header.
- `Body.independentResult_iff` characterizes when a direct body under its
  lexical Unit parameter supplies its own whole result with no expectation.
  `complete` checks a retained callback body under the adopted expectation.
  Explicit terms use the [Kio′ checker](../KioPrime/Typing.lean). A lambda
  without a parameter annotation requires an expected arrow. The
  implementation may return Unit, an invocation of the quoted callback, or
  a pair of quoted results.
- `elaborate_sound` proves two conclusions about a successful call. The
  materialized term has its reported type in the caller's Kio′ context, and
  that type satisfies every anchor in the transcript of the implementation
  that executed. The proof constructs a typing derivation from the callback
  and quotation constructors. It does not assume the answer from a final
  recheck of the materialized term.

The [language rules](../../../specs/formal/elaboration.md#74-macro-calls)
also cover partially known structure, several linked inference goals, result
focus paths, lexical authentication, natural result slots, residual type
binders and general retained producers. The one-goal theorem assumes
well-formed, authenticated type inputs in the caller's context. It covers
one callback header, a linear returned fill context and the listed reflection
and quotation operations. It establishes neither completeness for arbitrary
surface programs nor equivalence of arbitrary macro implementations.

### Evaluating a resolved implementation body

Consider the body of `expand` that builds a call to a quoted callback. It
computes `child = __fill_result__(ct, fills, candidate)` in a `let` and
returns `(quotedCall, child)`. Returning `(quotedCall, fills)` instead drops
the equation. Both versions executed the append. By contrast, evaluating
`let _view = __type_view__(ct, target)` with an unknown target head fails
even if the implementation discards `_view`. One rule concerns the context
value returned to the caller. The other concerns an observation demanded
while evaluating the implementation.

[Implementation.lean](Implementation.lean) starts with the existing explicit
Kio′ `Term` and an environment binding the four invocation inputs and seven
resolved primitives. Adding a declaration that leaves those bindings intact
preserves the judgment. Its big-step judgment evaluates variables, Unit,
products, scalar lets and applications of those primitives. `termType` can
return the checked callback's `. -> T` handle while `T` is opaque.
`termCall` uses its known arrow head to build the checked quotation for
`callback(())`. Evaluation of the macro does not execute that callback.

`evaluates_iff` proves that a structural analysis of a body records its
lexical result and whether evaluation demands a known target head. For a
recognized returned pair, `returned_pair` connects this evaluation to the
`Program` consumed by the one-goal elaborator. `select_context` distinguishes
the descendant from its parent for any initial transcript and candidate.
`discarded_observation` covers an arbitrary continuation after an initializer
that demands an unavailable head.

All reflected values and capabilities originate in the same authenticated
invocation. The target is either unresolved or a supplied semantic type.
The callback handle separately carries its known function head. The
primitive interpretations cover the operand shapes in this example. The analysis treats the returned view as opaque. Elimination of its payload,
helper-function application, type application and recursion are outside its
grammar. An unsupported operand or term falls outside the theorem.
Within the recognized fragment, an unavailable required head precludes a
successful evaluation. Multiple such reads have the same verdict; their
number and the order of distinguishable diagnostics are outside this result.
Pure helper lookup, the implementation ABI, Rust's
formal relationship to these primitive interpretations and the scheduler that
supplied the header are separate premises.

### Compiler correspondence

In the [Rust evaluator](../../../kio-rs/src/normalization.rs),
`__fill_result__` returns the descendant from `append_result`. The
[typechecker](../../../kio-rs/src/pass/typecheck_core/apply/fills.rs)
authenticates the returned relations and prepares their adoption.
[Focused compiler cases](../../../kio-rs/src/pass/typecheck_full/result_split_tests.rs)
also cover producer and residual-binder behavior outside this model.

[Fixed Lean examples](MacroExamples.lean) and
[paired Kio implementations](../frontends/macros.rs) cover explicit and contextual
headers, a header determined by a callback returning Unit, a missing head, a known head selecting a different quotation,
reversed equations, discarded callback bodies, and incorrectly typed
quotations. For each accepted source example, the standalone compiler checks
the actual emitted package. A symbolic `equiv` test then compares its result
with the ordinary term computed by Lean. Removing an invocation of an opaque
caller-supplied action makes this comparison fail. The examples establish
agreement on these inputs. They do not prove general preservation of effects
or correspondence of the production compiler with every modeled program.

For the two context choices and the two view outcomes, the compiler takes
the implementation body rendered from the very `Term` analyzed by Lean. The
source goes through ordinary macro validation and expansion. Its emitted
runtime Kio′ is checked separately. Compile-time helpers with a bottom
argument can have an absurd body there, so reading that body cannot recover
the implementation used during expansion.

The single-goal and implementation checks track exact axiom dependencies.
One mutation supplies Unit for a context-dependent body and fails
`Body.independentResult_iff`. Another ignores a discarded observation. A third returns the parent
from an append. Two further mutations test adoption and observation. One lets a just-recorded equality satisfy an observation during
execution. The other discards the transcript before checking an otherwise
well-typed result.

## Linked result and input goals

For a resolved call of type `[A][B] (. -> A) -> (. -> B) -> (A & B)`,
the result components are also the result types of the two supplied
callbacks. Consider a call in a `let` initializer where both callbacks
return an unannotated identity. Neither identity has enough information to
synthesize its parameter type. An implementation can use two returned
equations, `A = B` and `B = . -> .`, to type both callbacks. Swapping the
equations or putting the closed type on the other side gives the same answer.

[Equations.lean](Equations.lean) describes this inference using numbered
goals local to the resolved call. It admits two equation forms.

- A whole-slot equality links any two goals. A finite set of such links
  divides the goals into equivalence classes.
- An equation between a result shape and an independently determined type
  decomposes known binary product structure into equations on its leaves.
  Result shapes may contain repeated goals, closed types and nested
  products. A closed type may itself be any type of the explicit Kio′
  model. Here “closed” means free of local inference holes. The compiler
  supplies an authenticated, well-kinded type. This solver compares it as a
  whole and does not kind-check arbitrary supplied types.

`solvable_iff` proves that the executable decision accepts exactly those
finite equation sets for which an assignment satisfies every equation. A
conflict rejects the set even if its class lies outside the two requested
result fields. A consistent but unanchored class stays open.
`viewAt_agrees` proves that successful observation along a product path
returns the same component as the completed type for every compatible
assignment. Looking at the product head does not require either component.

For two callbacks, `finishPair_iff` applies when the equations are
satisfiable and each requested class has a closed anchor. It characterizes
acceptance and the exact materialized pair in terms of the two declarative
callback judgments `ElaboratesBody`. `finishPair_typed` derives the Kio′
typing judgment for every successfully computed pair. The generic equation
theorem has no bound on the number of slots, links or product depth. The
call-elaboration theorem has exactly two selected callback goals.

### Where independently determined types come from

With two unannotated identity bodies, returning `__fill__(ct, fills, a, b)`
links two slots that still need a type. If the second callback returns
`.(x: .) -> . { x }`, its body independently determines `. -> .` for `b`
before the private action. A strict read of `b` succeeds at that point.
Reading `a` still fails, even after the implementation has recorded the link.
Returning the fill context makes the equality available. Once adopted,
the link determines the first callback's result. Omitting it leaves `a` open.
Submitting the type of the quoted invocation of the second callback also
succeeds on this source.

[PairExamples.lean](PairExamples.lean) computes each independent header
from the body checker and can also accept the type of a quoted invocation
as a candidate. The generic solver takes the
resulting grounded equation as an input. It does not prove which production
handles carry that producer or when an arbitrary retained producer is ready.
[The paired Kio examples](../frontends/macros.rs) exercise the independent and linked slots and the
actual package emitted by the compiler. With an explicitly known first slot
and an open second slot, the implementations also extract the first or the
second child from the real product view. Viewing the first succeeds. Viewing
the second gives macro error 15 despite a previously recorded whole-result
equality. The correspondence checks use the standalone compiler and the same
symbolic residual comparison as the single-callback examples. Insufficient
anchors and conflicting anchors both have diagnostic exit code 14. The
isolated cases also check their distinct reported meanings: inability to
infer the named type argument, or a mismatch between Unit and its unary
function type. An unavailable reflection head has macro-error exit code 15.

## Coverage of the formal elaboration rules

The first evidence column describes kernel-checked statements about the
models. The second describes selected compiler runs. The last distinguishes
inputs supplied by other phases from rules outside these models. An empty
compiler column records no targeted comparison in these suites. Section
numbers refer to the [elaboration specification](../../../specs/formal/elaboration.md).

| Rules | Proved in Lean | Compiler comparisons | Premises and outstanding scope |
| --- | --- | --- | --- |
| §1. Checking and synthesis | `elab_iff` determines the accepted term and type for the combined call/let fragment in both modes. `Elaborates.prime` gives its core typing. | Expected type from the enclosing result, an annotated binder, or the operand alone. | Resolved lexical contexts with well-kinded binder types are supplied. Goal ownership and escape across connected applications have no general judgment. |
| §§2–3. Polytypes, paths and kinds | The explicit core checks kinds, performs capture-avoiding substitution and retains the whole residual type through successive brackets. Variables use lexical lookup. | Reused binder names, explicit partial specialization, higher kinds and wrong kinds. | Type atoms and their kinds, expanded aliases, and declaration types are inputs. Shallow skolemization, source name resolution, named intrinsic schemes and transparent alias admission are outside the model. |
| §§4.1–4.2. Lambda checking and synthesis | `complete_iff` fills an unwritten parameter from an expected arrow. Type-only groups open one matching universal, weaken captured value types and rebind the elaborated body. Higher-kinded binders require a complete function scheme. | Bare identity lambdas with and without context, nested type-only groups, written results, incomplete schemes and a captured outer type under a reused binder name. | Resolved binders and already-admitted complete result annotations are inputs. The separate [annotation route judgment](Ordinary.md#admitting-a-written-annotation-before-checking-it) checks admissibility of written holes after resolved alias substitution. Mixed written type/value groups, matching admitted partial annotations, and destructuring parameters are outside the lambda judgment. |
| §§4.3, 6, 6.1. Binding | A scalar let uses the initializer's exact type, extends the body context once, and sends no body expectation into the initializer. A separate theorem covers eligibility for a two-leaf product pattern. | Direct call, unannotated let and annotated let contrasted. All 36 modeled pattern/parameter-annotation combinations are exercised. | The ordinary theorem starts after binder classification. Arbitrary patterns and their projection into core remain outside it. |
| §§5, 5.2. Application and instantiation | The ordinary rule selects the single binder of a resolved scheme with a product-shaped domain and result. A matching component of the expected result or independently synthesized operand can supply a complete scheme. All occurrences must agree. The resulting core term applies the type to the callee before its value operand. Exact core specialization also covers multiple explicit brackets. | Nested calls, repeated slots, result-only and operand-only evidence, and conflicting candidates. | Public value-packet grouping and type names have been resolved. General stage selection, type-only `_`, result-binder completion, UFCS and assembling a polytype from partial operands are outside the ordinary rule. |
| §§5.1, 5.3. Retained inference and polytype slots | An enclosing ordinary or marked call can check a nested call. A known Unit callback parameter can be used while its result is synthesized. The equations model proves consistency for whole-slot links and nested product-to-ground constraints. | An independently typed callback or its quoted invocation supplies a whole type. Linking two open slots leaves both open. With a context-dependent callback, strict reflection distinguishes a result fixed by a product from a whole result goal under a monomorphic expectation. The polymorphic expected-result control checks that the complete tree is available to the strict read. | The evidence and owner are supplied to the solver. The [whole-result counterexample](Ordinary.md#when-a-result-type-reaches-a-nested-macro) distinguishes the simple model from the [strict macro schedule](Ordinary.md#when-a-strict-macro-can-see-the-result-type), which predicts this rejection and three specialization sites. General retained sibling scheduling, partial expected types, direct-literal completion, rank-N slots and skolem escape are outside it. |
| §§7.1, 7.7. Unit, literals and absurd | Unit terms synthesize their type. Bottom occurs in the type grammar. | Unit arguments and results occur in all three suites. | Role resolution, contextual literals, proof-bearing compile-time literals, capability erasure and `__absurd__` term typing are outside the model. |
| §§7.2–7.3. Blocks and structural values | The core types binary pairs and scalar lets. Nested let bodies receive the outer expectation. | Pairs in call packets and results, lets inside function bodies. | Statement sequencing and its Unit check, tuple desugaring to `__pair__`, and the sum injection/elimination and product projection primitives are outside the model. |
| §7.4. Public macro header and evaluation | `execute_characterization` specifies the one-callback implementation language. `read_after_relations` and `missing_header` reject a strict observation after an arbitrary prefix of relations. `viewAt_agrees` characterizes a successful product-path view. | Observing an open head fails. Known heads can select different terms. A partly known product admits inspection of its known child. | Resolved public scheme, purity, ABI and permitted captures are inputs. For seven primitive identities a separate strict evaluation judgment derives the quotation and selected fill context from a body. Other implementations supply a program directly. The combined rule derives and kind-checks the header from written, contextual or independently checked leaf evidence before execution. Arbitrary Kio implementations, generic residual functions and evaluation of the full reflection API are outside the model. |
| §7.4. Adoption and materialization | `adopt_iff` and `solvable_iff` characterize their equations. `Elaborates.prime` types nested call/let results, `elaborate_sound` types a single marked call, and `finishPair_typed` types the two-callback result. `finishPair_iff` characterizes the two-callback result when both selected classes have closed anchors. | Returned equalities in both orders, independent callback results and slot links, discarded callback, and ordinary calls inside marked callbacks and around their results. | Authenticating handles and descendants, general producer discovery, comparisons of opened binders, equations between two open structures and publication of a complete retained derivation are outside the model. |
| §7.4. Specialization | [Strict reads](Ordinary.md#when-a-strict-macro-can-see-the-result-type) distinguish a type application inside the callback, between calls or after the outer call. | [Several binders](Ordinary.md#several-returned-binders) travel together. Paired macros distinguish the whole universal from an arrow. Compare bracket order and placement in the emitted term. | The call shape and callback body type are resolved. The placement proof covers any successful list of brackets. Argument inference is exact for the stated one-binder fragment and two-binder selector. |
| §7.4. Folds and structural recursion | [Fold](Fold.lean) and [structural recursion](StructuralRecursion.lean) cover the consumed prefix, measured descent and first-fault propagation. [Typed programs](StructuralPrograms.lean) can save callbacks and call them from nested helpers. | [Termination checks](../../../specs/formal/macro-termination.md) connect the Rust walks and arithmetic to the measure. | The typed model uses products, functions and interpreted atoms. The extension to polymorphism and nominal recursion uses the written candidate argument. |
| §§7.5–7.6. Existential projection and block calls | [Receiver insertion and block projection](Ordinary.md#placing-a-receiver-and-projecting-blocks) preserve occurrences and the order of actions. The [hidden payload proof](../../../specs/formal/normalization.md#opening-a-reply-without-changing-its-payload) covers the core operation. | All four splice operators, product and thunk blocks, and sequences that skip or repeat a continuation. | The descriptor is resolved and generated binders are fresh. The core opening theorem starts after the surface rewrite. |
| §§8–9. Erasure and preservation | Accepted modeled ordinary calls, scalar lets and macro calls in the represented fragments construct terms in the explicit core grammar, with the corresponding typing derivations. | The ordinary call, marked macro and destructuring `let` suites recheck emitted text with the standalone Kio′ compiler. Selected results are compared symbolically. The block and alias comparisons exercise the full compiler. | There is no derivation for Rust's substitution records, every surface form, downstream IR or native execution here. A well-typed output alone does not establish operational equivalence. |
| §10. Decidability | The modeled algorithms terminate. `elab_iff` gives a decision procedure for the ordinary fragment's declarative relation. | — | Termination of a complete retained domain with macro evaluation, generated terms and scope-sensitive constraints, and completeness for full Kio remain separate claims. |
| §11. Other phases | — | Fixed examples use the actual parser, resolver and package loader. | Visibility and import graphs, early rewrites, invalid block contents, reference macro libraries and backend contracts have their own owners. §12 provides references. |

[Explicit Kio′ development](../../../evidence/prime-type-application.md) ·
[Ordinary judgment and witnesses](Ordinary.md) · [Product-pattern generation](../surface-let/README.md)

### Two actions sharing an unresolved result

Two ordinary macro implementations can have the same public type while one
inspects the callback result and the other returns an equation that fixes it.
The model runs each selected action once, adopts its returned equations,
and passes that result to the second action. With no starting evidence, the
reader must run second for the combined run to succeed. Exchanging only the
private bodies therefore exchanges the outcome for any first-action choice
that receives the same public input. When the type already equals the
supplier’s candidate, both orders succeed. The checked rule uses the same
strict evaluator and equation adoption as the one-call model.

This result applies to two actions sharing one whole type. It assumes there
is no independent evidence between them and an unresolved read returns an
error immediately. It does not choose an order for the surface compiler or
cover suspended reads, action replay, or unrelated result occurrences.

### From surface grammar to a resolved input

The [grammar](../../../specs/grammar.md#kio-surface-extensions) admits more
source forms than appear in these judgments. The distinction matters when
using a certificate for a subexpression as evidence about a source file.

| Phase | Interface to the proofs |
| --- | --- |
| Lexing, parsing and file admission | The models consume syntax trees. Token boundaries, operator scope and association, normalized separators, and the choice of module, package, dependency, lock or signature grammar are outside them. A parsed package in a comparison is a finite exercise of this phase. |
| Declaration and scope construction | Imports, visibility, declaration ordering, signatures, nominal and recursive type groups, literal aliases, host roles, user macro declarations, recursion capabilities, and equivalence items belong to declaration checking and resolution. A model receives the resulting types, lexical context and, where needed, resolved macro implementation. |
| Early expression and pattern rewrites | Tuple and thunk sugar, fixed and variadic operators, placeholder lambdas, recursive calls, and existential-opening syntax contribute already normalized inputs. Parameter and statement patterns also carry source-annotation information. Only the separate product-let study varies raw pattern spellings systematically. |
| Type-directed forms | An expected type can complete a lambda or call. The [splice and block proofs](Ordinary.md#placing-a-receiver-and-projecting-blocks) start with the parsed stages and the resolved descriptor. They establish the position of the receiver and the order of actions. They assume correct label resolution and pattern extension. |
| Materialized package | Core results contain explicit binders, instantiations and terms. Standalone validation checks the emitted package and its dependencies. Rendered examples provide no general proof of the lowering functions, the serializer or package-context validation. |

Adding unrelated declarations leaves the model inputs unchanged when ordinary
resolution preserves the selected bindings, captures and types. Establishing
those resolution premises for arbitrary source and proving the downstream
open-world property are distinct obligations.
