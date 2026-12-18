# Host-free evaluation in Kio′

**Theorem.** Let a linked, well-formed Kio′ module environment give a closed expression `e` type `T`. If `e` is host-free, its specified left-to-right call-by-value execution takes finitely many steps and returns a value of type `T`. Returning a value includes returning a function or type abstraction with an unevaluated body.

## Executable dependencies

Start at every resolved declaration reference in a term position of `e`. Follow the same references in each reachable definition. For a closure also follow its body and the captured values for its free term variables. For products, sums and nominal values follow their payloads, including stored callbacks. Equivalently one can close the expression by capture-avoiding substitution before collecting references. A term is **host-free** if none of these paths reaches a `host fn`. This sufficient condition also checks code in an unselected branch. Type annotations, type arguments and existential witness types contribute no executable references. A Boolean literal at a host type with the Boolean role contributes a value directly.

For a closed body satisfying T-PureBody, the initial references can name checked pure functions, intrinsics and newtype members. Each reachable pure definition satisfies the same check. The core intrinsics and nominal members execute just the core rules. Induction on the length of a dependency path excludes a host function. For an open pure body, closing substitutions must supply host-free values for this conclusion. For example, a pure function can call its parameter of type `. → .`. Supplying a host function to it introduces an executable host dependency at the call. An ordinary function whose entire dependency closure is host-free also meets the theorem's premise. [Function purity](prime.md#26-function-purity)

## Proof

1. **A step preserves host-freedom.** At a value application or let, substitution only uses references already in the body or the arguments. Moving an argument beneath a binder renames locals and keeps every declaration identity. Type substitution leaves the executable references intact. Unit sequencing and projections select existing subterms. Sum elimination builds an application from the selected handler and payload. A Boolean operation keeps its left value or invokes a supplied thunk on unit. At an existential projection the new type and continuation binders are fresh, and the continuation is applied to the original witnesses and payload. Thus a callback in the payload retains its dependencies. Ordinary lookup takes one edge in the transitive definition above. Replacing a subterm in an evaluation context preserves the property for the whole term. [Core contractions](prime.md#31-reduction-relation)
2. **Execution is finite.** Take the core strong-normalization result for the closed typed term under the well-formed declaration environment. Ordinary function references can be expanded in their dependency order with their parameter abstractions intact. Each CBV contraction is a permitted compatible reduction. The resulting execution cannot contain an infinite sequence. This uses the release's actual recursive-type premise. Nominal singletons and mutually recursive groups can change type arguments on a recursive path. Transparent aliases have an acyclic subgraph. Across each component, composed variance admits positive and phantom uses, including two arrow-domain reversals, and treats an abstract constructor's undeclared argument variance as invariant. The simultaneous candidate construction is indexed by the nominal parameters and their interpretations. It handles existential payloads through their witness interpretations. Host-freedom demands no further restriction on these types. [Recursive nominal types](prime.md#25-strict-positivity) · [Strong normalization](prime.md#5-strong-normalization)
3. **The final term is a typed value.** Preservation gives type `T` after each step. For weak CBV progress, take the first operand in evaluation order that is still to be evaluated. If all required operands are values, inversion gives the applicable head rule or an introduction, including a function awaiting its next stage. An elimination stuck at an opaque host operation would have an executable path to that operation. Step 1 excludes this third progress case throughout execution. In particular, a closed host-free Boolean value used by a Boolean eliminator is a Boolean literal of the specified carrier. [Type safety](prime.md#4-type-safety)

**Bottom.** There is no closed host-free term of type `!`. Its returned value would need an introduction form for bottom. The reducibility candidate at bottom still contains neutral computations, including variables and opaque host applications.

**Iteration.** There is no closed host-free implementation of
`∀S. ∀R. (((S → (S | R)) & S) → R)`. Suppose `L` had this type. Instantiate `L[.][!]` and supply the pair consisting of `λ(s : .). __left__[.][!](s)` and `()`. The step always returns the left injection with the current unit state. The whole application is closed, is host-free, and has type `!`, contradicting the bottom corollary. This argument uses only the signature. It requires no assumption that `L` obeys a particular iteration equation. [Kio loop signatures](../language.md#recursive-functions)

## What Lean checks

A linked package can have host imports even when the selected expression
uses none of them. For the explicit fragment, [`Host.localResult`](../../verification/lean/KioPrime/Resumption.lean)
starts with separately checked modules and a typed client. After linking,
`localOnly` checks every term variable against the number of enclosing
term binders. It descends into closures, counts the binder of a let only
in its body and ignores type binders. A successful check means that
`Host.trim` can remove the unused host slots from the typing context.
The closed result then follows by strong normalization and progress.
This is a test on the linked term, independent of whether an execution
would have invoked a captured function.

The [example](../../verification/lean/KioPrime/BoundaryExamples.lean)
chooses between two definitions of the same type in one module.
Applying the local identity returns a typed value without a host.
Selecting the other definition, an alias for an imported function,
fails the host-free check.

In the explicit fragment, `Execution.progress` selects left-to-right CBV steps and `CBV.compatible` embeds them in compatible reduction. [`Normalization.strongNormalization`](normalization.md#explicit-terms) now supplies the finiteness premise of `Execution.returnsValue`. The resulting `Normalization.closedEvaluation` and `Normalization.noClosedBottom` require no separate normalization hypothesis. `loopTrialBottom` checks both type applications and the full product-domain trial against the existing left-intrinsic scheme. The left intrinsic is supplied as a resolved reference in the typing context. [Typed model](../../verification/lean/KioPrime/Execution.lean)

For all core head-rule families, `RefTree.Contracts.derives` checks the operations on executable references listed in step 1. The projection drops static types and fixed primitive heads, groups executable siblings in pairs and retains local binders. `RefTree.Move.hostFree` proves preservation, including transitive definition lookup. `pureHostFree` checks closure of the purity argument. `closedHostFreeReturns` composes these results with explicit hypotheses for typed CBV progress, preservation, strong normalization and the mapping of real steps to projected steps. The correspondence of full Kio′ terms, recursive nominal typing, and the Rust checkers to those hypotheses has the written argument above. The [positivity development](variance-positivity.md) checks the path condition and the monotonicity step for resolved payloads. Lean also checks [termination for resolved operations](normalization.md#resolved-operations-and-recursive-types). Connecting a full module to that model still uses the written argument. [Executable references and theorem](../../verification/lean/KioPrime/ExecutableReferences.lean)

From the repository root with the [pinned Lean version](../../verification/lean/lean-toolchain) on `PATH`, run `sh verification/lean/check.sh --model-only`. The driver checks theorem axioms and the suite exercises an incorrect existential projector that introduces a fresh executable reference. [Proof driver](../../verification/lean/KioPrime/ExecutionExamples.lean)
