# Explicit Kio′ type application

The [Kio′ typing rules](../specs/formal/prime.md#22-term-typing-rules) give every written type argument its own application step. A source bracket consumes one universal binder. Applying `poly[Y]` to a function declared as `poly[X][Y](x: X, y: Y) -> X` must distinguish the caller’s `Y` from the callee’s remaining binder. In a caller that binds `Y`, the result is `[Z] (Y & Z) -> Y`. The result `[Z] (Z & Z) -> Z` incorrectly captures the caller’s type.

## The checked model

The model represents bound type variables by their distance from the binder and free types by separate atoms. When substitution crosses a universal, it raises the argument's unbound indices by one. The substitution judgment specifies the exact structure of the result, including the order of both children of a product, sum, arrow or application. `specialize_iff` proves that successive explicit brackets return exactly the residuals admitted by that judgment. `free_replaced` also characterizes which free atoms remain. For example, swapping two product fields preserves their set of free atoms and still changes the resulting type. [Type operations and proofs](../verification/lean/KioPrime/Types.lean)

The substitution judgment operates on type trees. Type application in the term checker also requires that the argument have the binder’s declared kind. The `subst_kind` theorem proves that replacing a binder with such an argument preserves the body’s kind, under any number of remaining binders. [Kind preservation](../verification/lean/KioPrime/Kinding.lean)

The term fragment contains variables, Unit, pairs, scalar let bindings, explicitly annotated lambdas, type abstractions, one-packet value applications and explicit type applications. The executable kind and type checkers inspect raw syntax, so ill-typed inputs are representable. The declarative rules specify the permitted results by derivations. In well-formed contexts, `infer_iff` gives soundness and completeness of the modeled synthesis procedure for those rules. The contexts contain resolved types, and equality is structural modulo binder names. Alias expansion, nominal declaration checking, omitted lambda annotations and other local inference, macros, operational type safety and proofs about all of either Rust checker lie outside this theorem. [Kind and term judgments](../verification/lean/KioPrime/Typing.lean)

The model assigns proper kind to a universal when its body has proper kind
under the binder. Kio separately requires a higher-kinded universal in an
embedded type to bind a scheme ending in a function, after any further
universals. For example, `[*F] .` has proper kind and fails scheme
admissibility. The executable scheme check visits each universal and both
children of a binary type. `admissibleSchemes_iff` proves that this check
implements the recursive judgment on resolved type trees. It shares the
function-tail check with the
[surface type-only lambda rule](../verification/lean/KioSurface/Ordinary.md#type-only-lambda-expressions).

The correspondence oracle checks scheme admissibility on the declared
parameter and return types, each written type argument and the expected
residual type. Staged declaration headers have their own rules. For example, a
type-only ordinary declaration with a higher-kinded binder must end in a
function, while `fn keep(_u: .)[*F] -> . { () }` declares the binder after a
value group and both front ends accept it. The model's scheme theorem covers
resolved type trees. Declaration staging, temporary holes, alias resolution and
the Rust checks themselves are outside that theorem.

## Correspondence with the compilers

The [shared Rust call planner](../kio-rs/src/pass/typecheck_core/apply.rs) selects the public type below a forall prefix. A partial application of a polymorphic function reconstructs the whole arrow under the remaining binders. A partial application of a polymorphic value keeps its whole body under those binders. Both branches apply [capture-avoiding substitution](../kio-rs/src/pass/typecheck_core/types.rs) to that residual. Substituting separately in a domain and result before restoring their enclosing binders hides potential capture from the substitution operation.

The check renders the same modeled inputs as Kio′ packages and asks the full and standalone compilers to check them. It compares both exit statuses with the independent model. Its cases include a function and a product result, caller and callee binders sharing a spelling, a higher-kinded argument, a wrong kind, a written prefix of two brackets, and a type application that leaves a Unit-domain arrow. Correct and incorrect result types distinguish capture from a harmless spelling change. The wrong-kind case specializes a phantom higher-kinded binder, so its residual remains well-kinded even when the argument check is skipped. Two scheme cases distinguish `[*F] .` from `[T] .` in a declared return type. The rejection also checks for the complete-function-scheme diagnostic. The two compiler front ends share the substitution mechanism. The executable comparisons test correspondence at these cases. A general refinement proof for the production Rust would also have to relate resolved qualified names, simultaneous named substitution, fresh-name choice, applied constructor heads and caller scopes to the model. [Shared inputs and oracle](../verification/lean/Correspondence.lean)

The fourteen current source cases produced the model's expected answer on each front end. In the original twelve-case binder-repair comparison, the earlier compilers disagreed with the model nine times. Each rejected the three well-typed arrow, higher-kinded and product cases. The standalone compiler also accepted the corresponding three incorrectly captured results. The model and the inputs were identical on both sides of that comparison.

## Head-reduction preservation

`ValueHeadStep.preserves` checks two head-reduction rules in the explicit term fragment: applying a value lambda to its argument and eliminating a scalar let binding. Given a typing derivation for the unreduced term, the theorem gives a derivation with the same type in the same kind and value contexts for the actual substituted term. It applies under open lexical contexts and in particular covers value-ready instances of these rules. [Substitution and preservation](../verification/lean/KioPrime/ValueReduction.lean)

Value and type binders affect different indices. Passing under a value binder preserves its own reference and shifts free value references in the inserted term. A let binder scopes over its body. Passing under a type abstraction shifts the inserted term’s free type references, including those in lambda annotations and written type applications. The type-context weakening lemma checks the latter operation on both terms and types. For example, putting the caller’s identity function of type `X -> X` beneath a new type binder `Y` yields `[Y] X -> X`. Omitting the shift instead yields `[Y] Y -> Y`. Omitting value-index renaming can similarly replace a reference to an outer value with a new lambda parameter. Two mutation checks compute these incorrect answers and require Lean to reject the affected general proof.

The [source controls](../verification/lean/KioPrime/HeadReductionExamples.lean) check the redexes and capture-avoiding contracta in both compilers. Deliberately captured contracta fail with the original result annotations. These checks connect particular model terms to compiler typing.

`TypeHeadStep.preserves` checks a separate head rule. It substitutes the type argument through the body of a type abstraction, including lambda annotations and written arguments of nested type applications. The result type and caller context agree with those of the redex. Instantiating a binder in the result type alone would establish the typing rule for application without proving that the body has that type after reduction. The nested-application case uses the law that substitution into a type application result agrees with substituting into the function body and its argument before contracting. [Type head reduction](../verification/lean/KioPrime/TypeReduction.lean)

An ambient-type example retains the caller’s `X` under a surviving binder `Y`. The Unit example changes an actual written argument in a nested type application. Omitting either operation produces a wrong result that is distinguished by the source checks and the corresponding Lean mutation.

[`CompatibleStep.preserves`](../verification/lean/KioPrime/CompatibleReduction.lean) extends those three head rules to every term position of the explicit fragment. A step under a binder preserves the child’s type in the binder’s local context, so the same typing rule reconstructs the enclosing term. This is the pure compatible reduction of [Kio′ § 3.1](../specs/formal/prime.md#31-reduction-relation), including abstraction bodies. The model checks a let contraction under both a type abstraction and a value lambda. A mutation that reverses a pair’s fields during a step in its right child produces a different product type and breaks preservation.

[`HasType.progress`](../verification/lean/KioPrime/CompatibleReduction.lean) checks the pure fragment of [Kio′ § 4](../specs/formal/prime.md#4-type-safety). With an empty value context, a well-typed term is a pure value or admits a compatible step. Unit and abstractions are values, and a pair is a value when both fields are values. An abstraction can also have a compatible step inside its body. A mutation requiring the body of a lambda to be a value makes the closed identity function neither a value nor reducible and breaks progress. The typing context for type variables and atoms can remain arbitrary. Host-neutral terms, other head rules, execution order and the production evaluator are outside these results.

## Waiting for the host

In the [host model](../verification/lean/KioPrime/Host.lean), the free value
slots name items supplied by the host. A type argument can specialize a
reference. A call with its value argument ready has no internal contraction.
For example, in `let p = __pair__[.][.]((), h[.](x)); body` the second field waits for
the response to `h[.](x)`. The body cannot see a binding for `p` yet.

`Host.safety` decomposes a typed expression into a value, a local redex at
the next call-by-value position, or a call at that position. It proves
preservation for the local step. For the call, `Context.extract` recovers
the type of the hole from the typing derivation for the entire expression.
If the callee has type `A -> B`, `Host.resume` shows that plugging any
reply typed at `B` into that hole preserves the original result type.
The reply and the suspended term use the same typing environment. The proof
makes no prediction about whether a reply arrives. With only function
schemes in the host slots, even after specialization there is no value
of type `!` (`Host.noBottomReply`).

These theorems use the explicit term fragment above. They do not require
a host implementation or execute its effects. They leave marshalling and
the behavior of a particular host runtime outside the model. The mutation
test moves the hole into the body of a let. A free variable then becomes
bound, and the type of the original hole can no longer be recovered.

## Opening a nominal value

Take a declaration `N[A] <U>: A & U` and fix its public argument `A`.
The constructor accepts a witness `U` and a payload of type `A & U`.
The projector returns a function that accepts an answer type `R` and a
handler of type `∀U. (A & U) → R`. The handler can return the first field
at `R = A`. Returning the second at that type would require knowing that
the hidden witness equals `A`.

The [nominal proof](../verification/lean/KioPrime/Nominal.lean) allows
any finite sequence of hidden binders. It assumes the constructor and
projector have been resolved to the same declaration at the same public
arguments. `construction` characterizes an accepted application in both
directions. `Opens.specialize` follows the supplied witnesses to the
instantiated payload type. Conversely, `Opens.ofApplied` inverts each
type application. Uniqueness of typing fixes the next binder and its
kind. Reaching the value argument requires exactly as many witnesses
as the declaration has hidden binders. The result type stays fixed.

The [compiler comparison](../verification/lean/frontends/nominal.rs)
uses two declarations whose payloads mention their hidden variables in
different orders. Each repeats one variable. The explicit checker tries
all nine assignments of three rigid caller types to the two binders.
A source call may omit a suffix. Among assignments consistent with the
written prefix, six of the 28 calls have a unique solution and the other
22 have none. Both compilers must reject the latter and write the whole
ordered argument list for each accepted call. The comparison reads that
list and rechecks the output. Rechecking alone could infer an omitted
witness a second time.

Under the fresh answer binder, `Opens.underAnswer` shifts
both the payload and its witnesses. `projectPreserves` recovers the payload's
typing from the original application and proves that the generated
continuation has the projector's result type. `directPreserves` covers
the direct projector when there are no hidden binders.

The [Rust normalizer](../kio-rs/src/normalization/nominal.rs) checks the
constructor identity and retains the evaluated payload in a separate
capture slot. The Lean proof uses binder indices. A mutation that leaves
the payload in the new handler's slot breaks the proof. This checks
the reduction rule after resolution. The proof does not verify Rust's
slot allocation or resolve declarations.

## Sum construction and elimination

The explicit fragment uses the declared schemes of `__left__`, `__right__` and `__either__` with ordinary type and value application. For example, supplying only `[X]` to `__either__` retains two universal binders and keeps the caller’s `X` free under both. The `elimination_iff` theorem characterizes a typed call exactly. With arguments `[A][B][C]`, it requires a scrutinee of type `A | B` and handlers of types `A -> C` and `B -> C`, independently of which side was constructed. At dispatch, `dispatch_preserves` proves that applying the selected handler to the original payload retains `C` in the same lexical context. The typing premises assume resolved primitives with the declared types and well-kinded type arguments. Evaluation imposes an additional requirement: the three sources have already been evaluated when dispatch selects a handler. The theorem covers typing at that step. Runtime effects and the optimizer’s recovery of nested matches have separate semantics. [Sum proofs](../verification/lean/KioPrime/Sums.lean)

Both compilers check a partially applied eliminator under an ambient binder, a heterogeneous pair of payload types, both injections, and rejected variants that capture the outer binder or give the inactive handler the wrong input or result. With equal payload types and distinguishable captures, both possible handler calls typecheck. The symbolic equivalence test accepts the selected call and rejects the opposite one for each injection. A separate mutation changes the eliminator’s declared right-handler result. The mutant accepts an ill-typed packet and the general elimination proof fails. [Compiler inputs](../verification/lean/KioPrime/SumExamples.lean) · [Branch comparison](../verification/lean/frontends/prime.rs)

## Exhaustive binder-reuse fragment

The check also enumerates a finite family. The callee binds `X` then `Y`, both at kind `*`, and returns a product `X & Y` or exposes the arrow `X -> Y`. The caller binds either a fresh `Q` or the reused spelling `Y` and applies one explicit bracket containing either Unit or that caller binder. The return annotation retains one binder `Z`. Its binary constructor matches the callee's, and its two leaves independently choose Unit, the caller's binder, or `Z`. This yields `2 × 2 × 2 × 3 × 3 = 72` rows, including 8 accepted and 64 rejected. Name reuse across declarations is a source axis even where the resolved types agree.

`rows_complete` proves that every combination in this domain is enumerated. `rows_unique` proves each row occurs once. The direct expected rule substitutes the written argument in the first position and retains `Z` in the second. The arrow case starts at `poly[Y]` and has type `[Z] (Y -> Z)`. The product case first calls a Unit-domain function and then applies the bracket, so `poly()[Y]` has type `[Z] (Y & Z)`. The annotation `[Z] (Z & Z)` describes an incorrectly captured result, and `[Z] (Z & Y)` reverses the two slots. `oracle_matches` checks the direct prediction against the modeled type and kind synthesis for every row. The emitter rejects byte-identical bounded inputs. This guard can catch collapsed rows that render to the same bytes. Distinct bytes can still parse to the same declarations, for example when they differ only in comments. Lean's coverage and oracle theorems range over the modeled rows. Correspondence with the rendered Kio′ source is checked by running both front ends on every emitted package with caches disabled and comparing exit statuses. The seeded [Kio generator](../ci/infra/kio-gen-rs/README.md) continues to exercise broader syntax, diagnostic categories, and runtime behavior on real hosts.

Both front ends agreed with the oracle on all 72 bounded rows after the binder repair. The earlier full and standalone compilers rejected the correct reused-name product and arrow. The earlier standalone compiler also accepted the two captured annotations. Replacing the spelling choice in the renderer with a constant made the bounded emission check reject a duplicate. This control exercised the duplicate-byte guard.

## Running and challenging the proof

Install the version named in [lean-toolchain](../verification/lean/lean-toolchain), put its `lean` executable on `PATH`, and supply the full and standalone compilers from the revision being checked. For example, from the repository root:

```sh
KIO=/path/to/kio KIO_PRIME=/path/to/kio-prime sh verification/lean/check.sh
```

The Rust driver uses Lean's bundled core. It invokes Python 3 to inspect and run Python output. It builds in temporary storage, verifies the transitive axiom lists and checks deliberate mistakes. Omitting the index lift captures a caller under a remaining binder. Reversing binary children produces the wrong product even though its free atoms are unchanged. Ignoring the second child accepts an incomplete higher-kinded scheme inside a product. Skipping the argument kind comparison admits the phantom specialization and fails the typing correspondence theorem. Each mutation must compute the predicted wrong result and fail its unchanged correspondence theorem. The expected kernel dependency lists record which theorems use Lean's standard propositional extensionality and quotient soundness. The axiom check excludes admitted lemmas. Running `sh verification/lean/check.sh --model-only` leaves out the compiler comparisons. [Validation script](../verification/lean/check.sh) · [Expected axioms](../verification/lean/axioms.expected)
