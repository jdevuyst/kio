# Ordinary calls, marked macro calls and scalar `let` bindings

These three expressions use the same declaration, `fn keep[T](a: T) -> T { a }`,
inside a function with return type `. -> .`.

| Function body | Type information at the call |
| --- | --- |
| `keep(.(x) { x })` | The return type determines `T`. The emitted call is `keep[. -> .](.(x: .) { x })`. |
| `let f = keep(.(x) { x }); f` | The initializer must synthesize its own type. Both `T` and the lambda parameter remain unknown. |
| `let .(f: . -> .) = keep(.(x) { x }); f` | The binding annotation supplies `T`. The emitted Kio′ has the same explicit call as the first case, inside an ordinary `let`. |

An operand can also determine `T`. In `let f = keep(action); f(())`, the
known type of `action` suffices to specialize `keep` before checking the
body of the `let`. The same rule handles a repeated occurrence of `T` in
the domain or result. A function of type `[T] T -> (T & T)` accepts a bare
identity lambda when both expected result components are `. -> .`. Distinct
expected component types conflict. [Function application](../../../specs/formal/elaboration.md#5-function-application) · [Let bindings](../../../specs/formal/elaboration.md#6-let-bindings)

## What the proof checks

[Ordinary.lean](Ordinary.lean) starts from resolved lexical contexts. For
correspondence with Kio, each value binder's type has kind `*` under the
live type binders and declared atom kinds. Variable lookup in the model
reads that type directly. Given that lexical premise, the Kio′ theorem
`HasType.result_kind` establishes that the elaborated result has kind `*`.
The executable `elaborate` takes an optional expected type. It synthesizes
in its absence and checks against it when supplied. The separate judgment
`Elaborates` specifies the direction of each premise and the explicit Kio′
term it produces.

| Construct | Covered by the judgment |
| --- | --- |
| Scalar `let` | The initializer receives only the written binding annotation. The tail has the initializer's type in its lexical context and receives the outer expected type. The Kio′ `let` retains the initializer and tail and erases the binding annotation. |
| Resolved generic call | The callee's inferred Kio′ type supplies a single proper universal followed by one function layer. Domain and result may contain Unit, bottom, resolved type atoms, lexical type variables, the bound parameter, and nested products of those forms. The binder may occur zero, one or several times. |
| Type-argument inference | A written type argument and an expected result constrain the same binder. If they determine it, the operand is checked under its substituted domain. Otherwise its synthesized type must determine the binder uniquely. The chosen type has kind `*`. A monotype can itself be an arrow or product. A complete universal can come from a written argument, the enclosing expectation on a whole result parameter, or an independently synthesized operand occupying the whole domain parameter. Its embedded binders must form admissible schemes. |
| Recursion into expressions | An argument, initializer, tail or Unit-callback body can itself contain a call or a let. Leaves reuse the existing `ElaboratesBody` judgment for explicit Kio′ expressions and lambdas checked from an expected arrow. |

`selects_iff` proves that comparing the structural equations classifies
all their solutions for this one binder. `elab_iff` proves both directions
of the correspondence between `elaborate` and `Elaborates`, including the
returned term and type, for every expression in this grammar. From a
derivation, `Elaborates.prime` constructs a Kio′ typing derivation and
proves agreement with the expected type. Its call case uses capture-avoiding
substitution to connect the selected type to both the argument and result.
[Explicit Kio′ typing](../KioPrime/Typing.lean) · [Structural equations](Equations.lean)

Source names, aliases, annotation admissibility and argument grouping are
resolved before this model starts. Extending an unrelated module leaves
the judgments unchanged when the same resolved declarations and lexical
context remain visible. The model omits multi-binder or higher-kinded call
inference, polymorphic solutions assembled from partial operands, partial expected types, retained
sibling operands, and inferred calls inside bare lambda bodies. Destructuring
bindings have a separate finite [two-leaf study](../surface-let/README.md).
Combining arbitrary surface forms, or proving that the Rust elaborator
implements all the judgments, requires a broader correspondence argument.

## Type-only lambda expressions

A written `.[A] { body }` introduces one type binder. In a checking
position its kind must match the next universal in the expected type,
and the body receives exactly the remaining type. For example,
`.[Outer] { .[Inner] { .(x) { x } } }` can check against
`[A][B] A -> A`. The two type abstractions introduce no Unit argument.
In a synthesizing position a concrete result annotation can direct the
body. Without it, the body must synthesize on its own. The rule calls the
same recursive elaborator used for ordinary calls, lets and marked calls.

When the binder takes type arguments, Kio requires the resulting scheme to
end in a function, possibly after further universal binders. The check
applies even inside an unused, unannotated binding. `.[*F] { .[A] { () } }`
fails that requirement, whereas `.[*F] { .[A](x: A) { x } }` meets it.
The surface rule's `FunctionTail` states this separate admissibility
condition. The [core kind judgment](../KioPrime/Kinding.lean) checks that the
body has proper kind under its binder. Kio’s additional scheme-shape
restriction is not entailed by that judgment alone.

Entering a type binder lifts the types of lexical values already in scope.
In a function with a parameter `value: Outer`, the expression
`.[Outer] { value }` retains the *outer* parameter's type. A mutation
that reuses the lexical types unchanged gives it the type of the inner
binder and fails `elab_sound`. The [native check](check_ordinary.py) also
rechecks the model's emitted expression against a deliberately incorrect
promise that it can return any type chosen by its caller. The two binders
have the same kind, and standalone Kio′ rejects the wrong promise.

This rule assumes resolved binders and materialized, complete result
annotations. An omitted annotation and a whole result placeholder induce
the same checking choice after admissibility. Alias provenance, nested
annotation holes, mixed written type/value groups and arbitrary parameter
patterns remain separate. [Lambda checking and synthesis](../../../specs/formal/elaboration.md#4-functions-and-lambdas)

## Calls across a macro boundary

The recursive judgment also covers a written Unit thunk supplied to a
resolved declaration of type `[T] (. -> T) -> T`. An ordinary function and
a marked macro use the same public layer. The ordinary declaration supplies
a callable Kio′ value. The macro declaration instead supplies its checked
public type and a program from the [reflection fragment](README.md#one-callback-and-its-result-goal).
A macro has no first-class value in the resulting Kio′. Declaration
resolution, capture authorization and implementation admission are premises.

For both kinds of head the written type argument and the expected result
must agree. Before the implementation can inspect a determined header, the
checker requires kind `*` and an admitted type. An already supplied complete
universal retains its binders. An ordinary call can check the thunk
body under that expectation or synthesize its result. A marked implementation executes once with its
initial header. When the call has no written or contextual result, an explicit
leaf in the thunk body can independently supply its whole type. Its inference
uses the lexical Unit parameter and caller context. The model leaves readiness
of nested surface computations outside this preparation step. The macro can supply additional evidence for checking the body by
returning equations. The same recursive `Elaborates` judgment now checks the
thunk body in its lexical context, including calls and lets inside it. The
ordinary completion retains an appropriately specialized value application.
The macro completion materializes its recipe with the checked callback.
Strictly inspecting an unresolved head produces an observation failure that
propagates through enclosing ordinary calls and lets.

Suppose `choose` relates its result to `. -> .` and returns an invocation
of its callback. In an unannotated binding, `keep(choose(.{ .(x) { x } }))`
can use the type the nested macro establishes. In the other direction,
`choose(.{ keep(.(x) { x }) })` can use the equation to check the ordinary
call inside the callback. Moving that inner call into an unannotated
`let g = keep(.(x) { x }); g` makes its initializer synthesize on its own.
Giving `g` a concrete binder annotation restores the checking position.

This rule covers one written Unit thunk with no independent result annotation,
one proper type binder, and an implementation from the checked fragment.
The known callback parameter belongs to the thunk's lexical context even
when its result is unknown. A callback value passed through a variable,
multi-input macro signatures, and unfinished siblings exchanging evidence
across owners require additional rules. For those cases the ability to type
a *completed* callback does not establish when the callback may be completed.

## Compiler correspondence

The compiler's [call planner](../../../kio-rs/src/pass/typecheck_core/apply.rs)
starts from the callee's type. Its [binding code](../../../kio-rs/src/pass/typecheck_core/annotation_plan.rs)
distinguishes checking the initializer from checking the remaining body.
For marked calls, `seal_declared_headers` finishes the operand headers and
`prepare_adoption` authenticates the returned context and its producer edges
before publishing equations. The model's linear `Program` and immutable
header represent the admitted protocol. They do not prove that these Rust
checks establish the assumptions for every input. [Marked call implementation](../../../kio-rs/src/pass/typecheck_core/apply/fills.rs)

The [compiler comparison](check_ordinary.py) pairs source expressions with
[model inputs](OrdinaryExamples.lean). It exercises nested calls, input-only
and result-only inference, annotated and unannotated lets, and repeated
binder occurrences that agree or conflict. Rejected programs must report
the applicable conflict or missing type argument. For each accepted source,
the standalone compiler checks the emitted Kio′. A symbolic `equiv` then
compares its result with the model's explicit term. These finite checks give
agreement on the selected source programs.

Removing the materialized `keep[. -> .]` bracket makes the standalone
check fail in the typed-let example and in both directions of the mixed
call. In a mixed callback the model predicts that the result
of the opaque call `step(())` is passed to the caller's `action`. Dropping the
calls or swapping the nesting to `step(action(()))` preserves the result
type and fails the symbolic comparison. These checks cover dependencies in
that residual term. Host effects and the general run-time order or number of
independent operations have no operational theorem here.

Three executable Lean mutations leak the surrounding type into an unannotated
initializer, omit the materialized type application, or discard a returned
macro equation before elaborating the callback body. Each computes its wrong
outcome and breaks `elab_sound`.

### When a result type reaches a nested macro

A separate [result-head characterization](Ordinary.lean) starts with
equations already admitted about the immediate value result. In the
one-binder product model, a result has no leading universal for every
assignment satisfying those equations exactly when
`resultHasNoReturnedForall` holds. If the equations fix the binder, the
test substitutes that type and inspects the result head. If they leave
the binder free, a product keeps its head, a closed result keeps its
head, and a bare result slot can still return a universal. Treating the
bare slot as fixed fails the proof because it can take `[A] A -> A`.
That counterexample uses a possible assignment in the model. In an
elaboration, inferring that complete universal still requires evidence
that supplies the whole type tree.

The test rules out a competing returned type-only stage. Availability of
the settled operand type and readiness for strict observation are separate
premises. In particular, assuming equality with the final expectation as
an equation about the immediate result would prejudge the placement under
discussion.

A complete expected result can determine a final type without establishing
when the Rust elaborator makes that type available for strict reflection.
For example, consider the following three expressions, where `choose` first
calls `__type_view__(ct, T)` and returns an invocation of its callback.

| Expression | Declared result | Compiler observation |
| --- | --- | --- |
| `keep[. -> .](choose(.{ .(x) { x } }))` | `. -> .` | The written type reaches the nested observation. |
| `twice(choose(.{ .(x) { x } }))` | `(. -> .) & (. -> .)` | Matching the expected product determines its repeated component before observation. |
| `keep(choose(.{ .(x) { x } }))` | `. -> .` | The nested observation reports unresolved type information. The model predicts success. |

The last row is a counterexample to identifying the model’s monomorphic
schedule with every Rust call in this syntax. Its successful model prediction
is retained in [OrdinaryExamples.lean](OrdinaryExamples.lean). The finite
native agreement count covers the first two rows. In the third,
`poll_selecting_call` has a whole inference goal for the outer result. It
probes the nested value before applying the enclosing result equation. In
`keep(choose(.{ () }))` at Unit, the callback body determines Unit before
the private observation. The same read succeeds when the implementation
discards the callback and returns Unit.

A more general rule must also account for a returned universal. With
`poly[A](a: A) -> A`, checking `(.(x) { x })(poly)` against `. -> .` can
give the lambda parameter the full polymorphic type and specialize the
returned value after the call. Giving its parameter the monomorphic result
type at the outset would reject the bare `poly`. The two examples together
distinguish final result typing, the moment a macro inspects its argument,
and the placement of an implicit type application. Their general
relationship is outside the correspondence proved here.

A complete **polymorphic expectation** isolates a different case. Suppose
`Poly = [A] A -> A`, `value : Poly`, and the enclosing function returns
`Poly`. In `keep(choose(.{ value }))` the expected type supplies the entire
solution of `keep`'s result parameter. This time there is no competing
implicit specialization after the value call: that rule requires a
monomorphic expectation. The callback has a complete Unit parameter, and
its body can remain pending while the macro observes its target. The
resulting explicit expression can use `keep[Poly]` and return the original
polymorphic value. A typed local binding supplies the same expectation.
An unannotated binding must synthesize its initializer before a later use
can provide one. These distinctions follow from the
[application, binding and macro rules](../../../specs/formal/elaboration.md#51-application-local-retained-inference).
The model admits this case through its existing recursive judgment.
`Elaborates.whole_result` proves that any accepted check of a resolved
callee of type `[T] D -> T` at an exact expected `P` yields a value
application whose callee is specialized at `P` and whose result is `P`.
The argument can itself contain a marked call. The rule takes a supplied
universal as a complete type. `supportedArgument_iff` requires the
actual supplied tree and the admissibility of every embedded scheme. A
mutation that invents this argument when there is no evidence fails the
theorem. The native examples check both a direct use and an unannotated
`let result = keep(choose(.{ .[A](x: A) { x } })); result`. In the latter,
the callback supplies its complete polymorphic result before observation.
The binding can therefore synthesize its initializer without borrowing the
type of its later use.

### One type-only stage after a determined value call

[`Elaborates.finish_value_call`](ReturnedStage.lean) starts with a completed
ordinary call and its existing `Elaborates` derivation. It keeps the original
callee and completed operand in place. If that application has a concrete
monomorphic target that uniquely fixes the binder of its returned universal,
the additional type application wraps the whole value call. The theorem types
the original operand at the original domain and the new term at the final
result. With no expectation or the same complete expected type, the returned
type and term are unchanged.

The adapter descends matching binary type trees and the atomic shapes from the
ordinary call model. It uses the existing equation solver for one returned
binder and stops at another universal. It requires a unique solution with the
binder's kind. The phantom binder in `[A] .` gives no unique specialization
at Unit. The control that defaults that binder to Unit computes an admitted
stage and fails the unchanged preservation proof.

For `Poly = [A] A -> A`, `supply() : Poly`, and the same strictly inspecting
`choose`, a written `keep[. -> .]` specializes `supply()` inside the operand.
A written `keep[Poly]` leaves the operand polymorphic and adds `[.]` after the
completed `keep` application. The source checks distinguish these placements
in emitted Prime and confirm that moving the latter bracket before the value
argument makes standalone checking fail. The model takes the already selected
operand and its type as evidence. The following proof also models how the operand is selected.

### When a strict macro can see the result type

Let `supply()` return `Poly = [A] A -> A`. The function `keep[T]` takes a
value of type `T` and returns it. The macro `choose[T]` takes a thunk whose
result has type `T`. It inspects `T` before constructing the invocation of
that thunk. Suppose the enclosing function must return `. -> .`.

| Source | Type seen by the macro | Where the compiler applies `[.]` |
| --- | --- | --- |
| `keep[. -> .](choose(.{ supply() }))` | `. -> .` | On `supply()` inside the callback |
| `keep[. -> .](choose[Poly](.{ supply() }))` | `Poly` | On the expanded macro call, before passing its result to `keep` |
| `keep(choose(.{ supply() }))` | `Poly` | On the completed call to `keep` |

[Visibility.lean](Visibility.lean) models this family of calls after
resolution. The outer function has type `[T] T -> T`. Its implementation
can be arbitrary. The callback is a Unit thunk with an independently
typed body. The macro quotes its invocation. The [compiler](../../../kio-rs/src/pass/typecheck_core/apply.rs)
makes this scheduling decision in `poll_selecting_call`. With a goal for
the immediate result, a complete universal expectation fixes the entire
type before operand selection. A monomorphic result could instead require
a later type application, so that expectation waits. A type argument
written on the macro itself takes precedence at the observation.

`delay` and `whole` characterize those two expectations. `blocked` covers
a strict read without independent evidence, as in the bare lambda in
the [earlier counterexample](#when-a-result-type-reaches-a-nested-macro).
The new schedule predicts the compiler's rejection there. `sound` gives
the observation, a typed intermediate application and the placements
for the callback, its invocation and the outer call. For an independently
typed universal and a monomorphic final expectation, `in_callback`,
`between_calls` and `after_call` prove the three rows above for every
successful run. Each identifies the unique argument satisfying the
returned binder. Reversing the written types in the middle row would
require turning a monomorphic result back into a universal. That fails.

The [driver](VisibilityExamples.lean) starts every accepted example with
the same unspecialized term. The [compiler comparison](check_visibility.py)
runs each of eight examples twice. The macro uses `__type_equal__` to
test for an arrow in one version and the complete universal in the other.
On a mismatch it returns Unit, so exactly one version can typecheck.
The driver checks the location of the type application in emitted Kio′,
checks the prediction with the standalone compiler and compares both
terms with `equiv`. It also expects errors for a missing observation,
reversed arguments and inconsistent constraints on the returned binder.

Run `kio-ci test run verify-proofs`. Two negative controls expose the
final result too early and override the macro's written argument. The
quotation proof assumes resolved types except for the one result slot.
The decision to offer a result context has a separate proof.

### Offering a result before the first operand

Consider an expected type of the form `[A] A -> ?t`. Knowing the outer
binder does not tell the macro the result of the arrow. Filling `?t`
with Unit or Bottom gives two different answers. In contrast, the whole
of `[A] A -> A` is available at once.

[Selecting.lean](Selecting.lean) starts after qualification and head
unfolding. A view records both solver goals and source placeholders.
All occurrences of a given slot share a filling. `independent` and
`distinguish` characterize when the tree is the same under every
structural filling. The two constant fillings witness uncertainty
without claiming that both satisfy the live solver constraints.

`eligible` characterizes the first opportunity to install the equation.
The call must have an ordinary value layer with room for all candidates,
at least one candidate and only value arguments. No earlier selection,
probe, immediate lambda, pending macro stage or existing result context
may intervene. For an unsolved result, `unresolved` proves the exact
condition on the supplied view. Every filling must give the same
universal. `header` then gives the observation in the quotation proof
for closed inputs. `rigid` separates an already universal result from
other resolved heads. `retry` excludes a second installation.

[The comparison](check_selecting.py) extracts the Rust eligibility
guard, decision on the result head, final universal filter and both
tree walks. [The inputs](SelectingExamples.lean) combine 1,024 call
states, three result heads and sixteen expectations. The harness checks
absent and exhausted macro stages separately. It supplies the results of
alias unfolding and goal resolution. The eight paired programs above
exercise those operations through the compiler. The proof concerns
offering the first equation. Its unification, later scheduling among
pending operands and arbitrary macro bodies require their own arguments.

## Admitting a written annotation before checking it

Suppose a provider defines `type Inner[A][B] = ([X] A -> X) & ([Y] B -> Y)`
and `type Outer[A][B] = Inner[B][A]`. In the annotation `Outer[_][_]`,
the *first written* hole ends up in the right branch, under `Y`. The
diagnostic points at that first hole in the caller and at `Y` in the
provider. Walking the expanded type from left to right and stopping at
the first hole would select the second written hole and `X` instead.

[Annotation.lean](Annotation.lean) models the information used for this
decision. A resolved alias body describes formal argument occurrences,
binary branches, quantifiers and parts containing no hole. Substituting
actual argument trees may drop, duplicate or move an occurrence. The
`routes_plug` theorem proves that each resulting path is the enclosing binder sequence at its formal followed by the
enclosing binders inside the argument, preserving source identity and
materialized order. Binary-child positions are reflected in traversal order. It applies repeatedly to composed alias bodies.

Given distinct source identities and the complete ordered list of written occurrences, `admitted_iff`
characterizes success: every retained copy of each written hole has no
enclosing quantifier in the materialized annotation. `diagnose_iff` also
characterizes the returned pair on rejection. It takes the first offending
*source* occurrence, that occurrence's first offending *materialized* copy,
and the outermost binder enclosing that copy. A declaration's header binders
are outside the materialized annotation. The rule starts after resolution,
kind checking and capture-avoiding identification of formals. Registration
of exact source spans, the compiler's compact path representation, subsequent
sharing of inference goals and matching the admitted annotation to a known
type remain distinct obligations.

A [finite source family](AnnotationCases.lean) places two written holes
through a two-argument alias that reverses its inputs. Each of two output
branches can drop both arguments, use either one, or use either one under
two nested binders. The 25 combinations include erasure, duplication and
conflicting traversal orders. The [compiler comparison](check_annotations.py)
places the alias definitions in a separate module, checks both source
locations on rejection. For each admitted case it also applies the alias to
two distinct types and checks the expanded product predicted by the model.
All nine admitted cases pass standalone checking. All 16 rejected cases
identify the predicted pair of locations. Swapping the two types in one
admitted product fails native type checking. Reversing the source-priority
scan computes a different diagnostic and breaks `diagnose_iff`. [Annotation planning](../../../kio-rs/src/pass/typecheck_core/annotation_plan.rs) ·
[Alias occurrence tracking](../../../kio-rs/src/pass/typecheck_core/aliases.rs)
