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
| Type-argument inference | A written type argument and an expected result constrain the same binder. If they determine it, the operand is checked under its substituted domain. Otherwise its synthesized type must determine the binder uniquely. The chosen type has kind `*`. A monotype can itself be an arrow or product. A written argument, the expected result or a matching part of an independently synthesized operand can supply a complete universal. Its embedded binders must form admissible schemes. |
| Recursion into expressions | An argument, initializer, tail or Unit-callback body can itself contain a call or a let. Leaves reuse the existing `ElaboratesBody` judgment for explicit Kio′ expressions and lambdas checked from an expected arrow. |

`selects_iff` proves that comparing the structural equations classifies
all their solutions for this one binder. `elab_iff` proves both directions
of the correspondence between `elaborate` and `Elaborates`, including the
returned term and type, for every expression in this grammar. From a
derivation, `Elaborates.prime` constructs a Kio′ typing derivation and
proves agreement with the expected type. Its call case uses capture-avoiding
substitution to connect the selected type to both the argument and result.
[Explicit Kio′ typing](../KioPrime/Typing.lean) · [Structural equations](Equations.lean)

One boundary matters even for products. Suppose `Poly` is `[X] X -> X`.
When a parameter has type `T & T` and its argument has type `Poly & Poly`,
the compiler can infer `T = Poly` from the two matching components.
[`selection_origin`](Ordinary.lean) identifies the written argument or
the path in an expected result or independently synthesized operand
that supplies the complete type. A path follows product components and
never opens a universal. The initial selection alone can still conflict
with another occurrence. For a successful call, `selection_agreement`
proves that every occurrence in the parameter and result agrees with
the selected type and that the operand has the substituted type.

The distinction is between selecting one component and selecting the
entire pair. For a parameter of type `T`, the same argument would give
`T = Poly & Poly`. Rust accepts this complete type. The ordinary call
model covers monotypes and types with a leading universal, so its
`argumentShape` check excludes this second case.

The compiler comparisons cover omitted, placeholder and written arguments,
a binder on the right of a product, evidence from the expected result and
a conflicting pair. Removing the emitted type argument from each accepted
case makes standalone Kio′ checking fail.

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
binder and fails `elab_sound`. The [native check](../frontends/ordinary.rs) also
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
If that recipe gives a different type from the established result, the
macro implementation has supplied an invalid result (exit 15). A conflict
between anchors or a callback that fails to check is a type error (exit 14).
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

The [compiler comparison](../frontends/ordinary.rs) pairs source expressions with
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
For the ordinary call to `keep`, `argumentShape_iff` checks the form of
the chosen type and `selection_origin` identifies its source. The argument
can itself contain a marked call. For that callback, `supportedArgument_iff`
requires the supplied universal to match the complete tree and every
embedded scheme to be admissible. A mutation that invents the callback
argument without evidence fails this theorem. The native examples check both a direct use and an unannotated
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

### Where a nested call specializes its result

Suppose `make()` returns `Poly = [A] F[A]`, `copy` has type
`[T] T -> T`, and `other` has type `F[.]`. In
`pair(copy(make(())), other)`, both arguments of `pair` must have the
same type. Two different calls to `copy` can produce that type.

| Call | Value passed to `copy` |
| --- | --- |
| `copy[Poly](make(()))[.]` | The whole polymorphic value |
| `copy[F[.]](make(())[.])` | Its specialization at Unit |

The first follows from the independently determined type of `make(())`.
Writing the inner type argument `copy[F[.]]` explicitly selects the second.
In particular, spelling out the type argument of **`pair`** must not
silently change which value `copy` receives.

[`Nested.placement`](Nested.lean) proves the first term and its typing
for either operand order, with the outer argument written or inferred.
`Nested.enclosing_result` covers an expected pair result. The model
distinguishes a bare path from a value call, rejects conflicting evidence
and requires a unique specialization. It covers one independently typed
source, a monomorphic sibling and one returned binder. It does not prove
progress of the compiler's inference scheduler or execution of host code.

The [compiler comparison](../frontends/ordinary.rs) uses opaque function
parameters. Kio′ accepts both placements. For each operand order,
`equiv` agrees with Lean's first term and distinguishes the second.
Forcing the model to link two unknowns immediately breaks the proof
that visiting the operands preserves the inner call's independent choice.

The [call checker](../../../kio-rs/src/pass/typecheck_core/apply.rs)
can reach the returned binder before a sibling fixes the target.
It retains the outstanding constraints until the target is determined.
A completed monomorphic expectation can then select the type application.
A pending callback can also need an equation from a later application
before the checker can finish the earlier one.

For a residual [macro call](../../../kio-rs/src/pass/typecheck_core/apply/fills.rs)
whose expansion determines its result type, the checker first contributes
that result equation. If an enclosing call still has to determine the
domain, it waits with the equation in place. Resuming this wait checks
the output without invoking a producer again. The theorem above starts
with the completed operand. It does not prove progress of the scheduler
that obtains it.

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

### Several returned binders

Consider a callback that supplies a function of type `[A][B] A -> B -> A`.
If the caller needs `. -> (. & .) -> .`, which brackets can it insert?
The first argument tells us that A is Unit. The second tells us that B
is a pair. The result checks A a second time. A pair there would make
the requirements inconsistent.

[ReturnedBinders](ReturnedBinders.lean) uses the same observation rule
as the single-binder proof. A left-to-right walk proposes a type for
each leading binder from its first occurrence. The innermost binder is
numbered zero, so the outermost argument is read at the highest index.
Replay each proposed bracket in declaration order, checking its kind and
substituting under the remaining binders. Compare the entire result with
the required type. `valid` proves that replay of any length preserves
typing and realizes the explicit Kio′ specialization judgment.

For the two-binder function above, `unique` characterizes **all** lists
of arguments yielding an arrow of that shape. Given well-kinded
monotypes for the two inputs, `solve` computes that list exactly when the
result agrees with the first input. This includes inputs referring to
type variables of the caller. The more general walk can decline an
argument it cannot determine. An unused binder supplies no occurrence.

At each of the three possible sites, either the whole type survives
or a universal becomes a monotype. Therefore at most one site can
consume brackets. `location` gives all the placements for a successful
run. `stages` gives the type read by the macro and the one supplied to
the enclosing call. `sound` proves that the quotation and completed term
have the required types. A request for a universal must match the whole
scheme. Implicitly applying a prefix to obtain a different universal
would fail that check.

The [driver](VisibilityExamples.lean) starts each family with an
unspecialized term. The [compiler comparison](../frontends/visibility.rs)
runs each of twelve examples twice. The macro uses `__type_equal__` to
test for an arrow in one version and the complete universal in the other.
On a mismatch it returns Unit, so exactly one version can typecheck.
The driver checks the location of the type application in emitted Kio′,
checks the prediction with the standalone compiler and compares both
terms with `equiv`. The rejected examples include missing information,
a request for a different universal and inconsistent occurrences of A.

Run `kio-ci test run verify-proofs`. Two negative controls expose the
final result too early and override the macro's written argument. Four
more substitute at the wrong depth, reverse the type arguments, ignore
an occurrence and move the brackets into the callback. The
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
condition on the supplied view. Every filling must give the same type,
and that type must contain a universal. For example, `. & ([X] X -> X)`
qualifies even though the universal occurs inside the pair. Replacing
the first component with an unresolved goal makes the offer premature.
This decision concerns the whole expected type. A later check decides
which argument a particular binder can accept. `header` gives the
observation in the quotation proof for closed inputs. `rigid` separates an already universal result from
other resolved heads. `retry` excludes a second installation.

[The comparison](../native/solver.rs) extracts the Rust eligibility
guard, decision on the result head and searches for goals, placeholders
and universals. [The inputs](SelectingExamples.lean) combine 1,024 call
states, three result heads and twenty expectations. The harness checks
absent and exhausted macro stages separately. It supplies the results of
alias unfolding and goal resolution. The eight paired programs above
exercise those operations through the compiler. The proof concerns
offering the first equation. Its unification, later scheduling among
pending operands and arbitrary macro bodies require their own arguments.

### Joining unsolved goals

The [solver](../../../kio-rs/src/pass/typecheck_core/goals.rs) may
encounter two open slots with no type arguments. A caller requiring a
monotype must retain this restriction even if the slot ends up identified
with one that allows an entire universal. A universal **inside** a product
or arrow is a different case.

[GoalUnion.lean](GoalUnion.lean) numbers live goals along the current
chain of owners by depth and then by slot. Let `root` follow existing
aliases to the representative. A solution assigns a type to every slot,
agrees at its representative and respects the representative's policy.
Only the representative's policy matters for an open class.

- `orient_goal_pair` makes the deeper goal point to the shallower one,
  or the larger slot point to the smaller one for the same owner.
  Thus redirecting the larger root to the smaller one cannot create
  a cycle. Looking up the new representative redirects exactly the
  old class of the larger root. The model records this lookup function
  directly. No change to a peer scope is allowed.
- `meet_goal_policies` writes the stronger restriction at both roots.
  In the class that survives, the new restriction holds exactly when
  both old ones do. Rechecking the current solutions also rejects a
  conflicting whole scheme. The `equation` theorem proves that the new
  solutions are exactly the old solutions satisfying this equality.
  `exactSolutions` and `permutation` extend this to any list of such
  equalities, regardless of order. This concerns the solution set,
  not the order of diagnostics.
- Each equation saves the first previous entry for each changed key,
  including an absent entry. `transaction` proves restoration after
  any number of writes to one key. Writes to other keys preserve it.
  Applying this argument separately to bindings and policy meets
  proves rollback of both maps in `finish_equation`.

[The executable comparison](../native/solver.rs) extracts the orientation,
policy combination, binding writes and undo operations. Two slots in
each of two nested scopes give 16 ordered pairs. For each of 16 initial
policy assignments and all three-pair sequences, commit the first
equality, try the rest, roll back and retry. Compare representatives
and restrictions with Lean and compare the two restored maps with the
originals, including spans. The adapter supplies validated open slots,
ancestor tests and lookup. The same solver's Rust tests exercise whole
scheme rejection, nested universals, owner closure and rollback after a
failed structural equation.

This argument starts at open representatives. It does not authorize a
new constraint to escape its scope or delay a macro observation. The
kind, scope and occurrence checks on a proposed concrete solution are
separate conditions.

## Placing a receiver and projecting blocks

Start at the [written stages](../../../specs/formal/elaboration.md#5-function-application).
An occurrence is a position in the source. Equal types or repeated text
do not merge positions. In [Splice.lean](Splice.lean), tag every ordinary
occurrence with `some` and use `none` for the inserted receiver. Reverse
the **order of packets** for a reverse splice, process the nearest one
and put them back in source order. No argument list is reversed.

- `forward` and `reverse` identify the selected packet. `positions` gives
  the four placements. A missing packet gets just the receiver. An
  explicit empty packet at the selected end fails.
- `only` splits the original occurrence stream into two lists. The
  result is exactly the first list, one receiver, then the second list.
  The order is the argument order of the corresponding ordinary call.
  For example `r.>>f(a)` evaluates the arguments as `a` then `r`.
- An ordinary reverse splice takes at most the outermost value packet.
  `outside` rules out crossing a type application or reopening a previous
  splice. For a block call the eligible list is the whole written prefix.
  `separate` proves that the last packet is combined with the projected
  blocks while the blocks themselves remain separate and in order.

In [the parser](../../../kio-rs/src/pass/parser/core.rs), a forward call
consumes the callee path and type brackets before selecting its optional
parenthesized list. Later lists are parsed by further iterations. In
`split_left_call_splice` the guard accepts only an outer call without a
type argument at its head. Every other left operand remains the callee.
`splice_block_call` selects the first or last prefix before insertion.
An absent prefix creates an empty stage for insertion. The rejection
for an already written empty stage precedes insertion. Both paths use
[`UfcsFlavor`](../../../kio-rs/src/ast.rs) to determine the side.

[Block projection](../../../kio-rs/src/pass/block_projection.rs) normalizes
the callee first, inserts the receiver and replaces the splice node by
one ordinary application. The occurrence moves into the argument vector.
It does not survive as a separate operand. For a block call the resolved
descriptors determine the ordered labels and exposures. After checking
arity and labels, `take_block_prefix` packs the last value stage, when
present, before any projected block is added.

### What runs inside a projected block

[Blocks.lean](Blocks.lean) relates the neutral items to the projected
instructions. `independent` characterizes product acceptance in both
directions. Zero, one and multiple expressions give unit, the expression
or a tuple in order. A binding cannot enter this packet. For a thunk or
sequence, pop the final expression. Only a thunk admits an empty body.
A binding cannot stand for the final expression. An action using `<-`
requires a sequence.

The compiler visits the earlier items backwards, wrapping the current
body each time. `trailing` identifies this loop with a right fold.
`correct` equates execution of the accepted body with interpretation of
the source list from the front. The induction holds for every environment
and answer type. An answer can carry a trace or a failure. For an ordinary
let, pass the initializer's value to the pattern once per execution.
For an inferred action, the fresh source let saves the value before
calling the step. For an annotated action the step takes it directly.
The rest of the computation is a function of the payload in either case.
Induction gives equality for **each** payload. Thus the supplied step can
invoke the continuation zero, one or several times. Existential opening
uses the same argument with the supplied opener. A bare expression in a
sequence uses a unit step. A thunk simply discards the intermediate result.

This argument starts with the parsed structure, the resolved descriptor,
fresh generated binders, and well-typed actions. It assumes ordinary
evaluation, pattern extension and the indicated application of the bind
function. It describes invocation of the projected function. The macro
decides whether to emit an invocation at all.

[Compiler comparisons](../frontends/splice.rs) exercise all four operators,
earlier and later applications, a type boundary, nested splices, products,
thunks, and sequence implementations that skip or repeat the continuation.
The extracted Rust methods also consume receiver and argument identities
at every width from zero through 128. The zero-width row means omission.
The parser checks explicit empty lists separately.

## Binding a goal without introducing a cycle

The [occurrence proof](GoalOccurs.lean) takes the effective bindings
visible in the current equation, including pending writes. Give every
goal a vertex. An open goal has no outgoing edges. For a solved goal
use every goal reference in its solution, including goals in arguments
of another goal and under binders. A vertex is the whole goal identity,
so slots at different owners are distinct even when their numbers agree.

Start with a rank strictly decreasing on every edge. A finite acyclic
store has such a rank by taking longest path lengths. In `path`, every
member of the active recursion path outranks the current vertex. Hence
the visited guard cannot suppress the first path to the sought goal.
The depth parameter bounds the mathematical recursion. Rust uses the
binding graph directly. On a negative return Rust removes each newly
visited vertex before the next sibling. A positive return propagates
straight out and the caller discards its fresh set.

For an open goal, the [solver](../../../kio-rs/src/pass/typecheck_core/goals.rs)
calls `occurs` before writing its solution. The candidate references are
the roots of the search. If any reaches the goal, adding the new edge
would force a strict rank decrease back to the same vertex. Conversely,
raise the ranks of all vertices reaching the goal, including the goal,
by one more than the greatest rank among the roots (use zero as the
bound on an empty list). Every old edge into the raised set comes from
another raised vertex. The new edges all go to unraised vertices below
the new rank. Thus `safe` proves both directions. This decides cyclicity
alone. Kind, scope and scheme checks can still reject a cycle-free type.

[The comparison](../native/solver.rs) compiles the actual occurrence
method, reference collector and type walk against a finite binding table.
[Lean](GoalOccursExamples.lean) ranges over all 1,024 graphs with edges
strictly descending in a fixed five-slot order, all 32 subsets of roots
and all five needles. Rust varies the enclosing constructors and repeats
references. This checks the traversal independently of lookup in an
active transaction. The compiler test
`direct_and_indirect_occurs_checks_are_atomic` also checks the store.

## Following solved goals before a macro runs

An expected result can refer to a solved goal whose solution mentions
other goals. Reading just the first solution can hide a known scheme.
Guessing a type for the last open slot can expose a scheme too soon.

[Zonk.lean](Zonk.lean) uses a snapshot of the same effective bindings as
the occurrence check. Give each goal its own number and use a rank that
decreases along every edge. A scheme binds indices locally. Identify
ambient rigid variables by their resolved identities, represented here
as atoms. Where a solution enters a deeper scope, first check that its
free variables keep those identities. The statements concern these type
equations. Kind, scope and monotype restrictions can further restrict the
solutions an elaborator accepts.

1. Expand a slot by following its binding and rebuilding the children.
   Keep an open slot unchanged. A depth strictly above the slot's rank
   suffices by induction, since every child has smaller rank. Thus
   `unfoldSlot` gives the recursive equation without any remaining depth
   test. After expansion, only unbound slots can remain. A second
   traversal has no effect.
2. An assignment satisfying the snapshot interprets a binding exactly
   as it interprets the bound slot. Induction gives the same equality
   for full expansion. Conversely, give arbitrary types to residual
   slots and source placeholders. Interpreting the expansion of each
   slot under those choices satisfies every binding. These two maps
   prove `results` in both directions, for repeated slots as well.
3. The [selection theorem](Selecting.lean) says when a scheme is
   independent of all remaining choices. Applying it to the expanded
   tree proves `universal`. The result must be the same universal type
   under every solution of the snapshot equations. An unresolved slot
   that vanishes when its binding is expanded cannot prevent selection.

In [the solver](../../../kio-rs/src/pass/typecheck_core/goals.rs),
`binding` reads the pending delta, producer view and committed state in
that order. Keep this view fixed during one traversal. `zonk_raw` visits
type arguments and solutions, including the bodies of quantified types.
A goal on the visiting stack cannot occur below its own solution by
strict rank descent. Popping it allows a later sibling to mention the
same goal again. For an applied goal, write a path or goal with arguments
as left-associated applications. Appending arguments to a resolved head
then gives exactly the tree reconstructed by `rebuild`. A rejected scope
merge or a head that cannot accept the arguments is a separate failure.

[The comparison](../native/solver.rs) compiles the production traversal, argument
append and open-goal search. For each of 7,203 snapshots, check a bare
goal, a product with an applied goal and a scheme. Test unbound heads,
resolved paths and heads with an existing argument. Compare the whole
tree, the second traversal and whether a closed scheme is available.
Two additional inputs require the cycle and invalid-head errors.
The harness supplies compatible scopes and fixed bindings. Its types
carry no source locations. Rust tests cover the separate
[diagnostic argument](#which-type-supplied-an-argument-requirement).
The comparison exercises
the raw operations independently of whether a planner would construct
each input. In particular, the compiler separately tests that a lexical
binder can retain an ancestor goal while a planner cannot introduce an
open goal under an arbitrary structural binder.

### Which equations a macro can observe

A partially solved callback can mention the same open type more than
once. A successful binding must constrain all those occurrences. A
failed attempt must leave them exactly as they were, even if it solved
several goals before finding the contradiction.

[GoalCommits.lean](GoalCommits.lean) follows a sequence of bindings.
The state is an acyclic table together with a ranking witnessing
acyclicity. Record each assignment as the original equation between
an unbound slot and a type expression. Keep that equation even though
[bind_goal](../../../kio-rs/src/pass/typecheck_core/goals.rs) stores
the result of following the current bindings on the right.

1. The outgoing edges of the assigned slot are the references in that
   expanded type. No other outgoing edges change. The
   [occurrence test](#binding-a-goal-without-introducing-a-cycle)
   succeeds exactly when a ranking exists for the next table. Under the
   other admission checks this gives a valid next state (`progress`).
2. In any solution of the old equations, expanding the right side makes
   no difference. Conversely, every solution of the new table satisfies
   the old equations since the written slot was free. Therefore adding
   the original equality characterizes the new solutions in both
   directions. Induction gives the statement for a sequence (`all`).
3. Apply the previous section's characterization of a known universal to
   those solutions. Once every solution gives the same universal, further
   accepted equations cannot change it. Two accepted orders of the same
   assignments give the same observation, including absence. Their
   intermediate observations can differ. This concerns the information
   available at an observation point. It gives no permission to let an
   earlier macro observe the eventual answer.
4. On rejection, project the actual first-write undo log onto any slot.
   The [rollback proof](GoalUnion.lean) restores its prior binding,
   including absence. Function extensionality gives the entire previous
   snapshot. By the characterization in terms of solutions, `retry`
   gives the same observation even if the witness of acyclicity differs.

The assignments here are effective writes to free slots after resolving
the applicable owner and aliases. The argument assumes the same ambient
rigids and admitted kind, scope and whole-scheme policy. An equation on
an occupied slot must first be decomposed or checked against that slot.
The theorem does not assert that every order passes those separate
checks or exposes the same intermediate information.

The Rust test `whole_scheme_visibility_tracks_only_committed_equations`
uses three slots with permission to hold a whole scheme. It links the
first two, links the last two and fixes the last at the polymorphic
identity type. In all six orders and both orientations of each equation
it asks the production solver for the first slot at each prefix. A trial
supplies the missing equations followed by an incompatible unit type.
After rejection the probe must still see an open slot. A successful
retry completes the result and a later contradiction must leave that
exact scheme available.

### Solving the same equations in different orders

Two runs can start with the same constraints and write very different
bindings. For instance, linking two open slots in opposite directions
changes which slot gets written. Decomposing a product can expose a
contradiction only after one of its components has been bound.

[GoalWork.lean](GoalWork.lean) keeps the pending equations with the
table. A solution satisfies both. Each step preserves precisely that
set of solutions (`exactSolutions`). The proof uses injectivity of the
type constructors for decomposition and the preceding binding result
when moving an equation into the table. Binders of matching schemes
share a common numbering and kind.

Consequently two successful runs give the same answer to a query about
a universal type even if the input equations were permuted and their
sides reversed independently (`independent`). A proper occurrence of a
slot inside its own proposed value would make a finite type strictly
larger than itself. A disagreement between fixed outer constructors
survives every assignment. Either conflict rules out success in every
ordering (`exclusive`), since an acyclic final table always has a
solution. A slot equated with itself imposes no constraint.

This argument concerns structural equations after scope alignment.
It leaves kind checking, escape checks and permission to bind a whole
scheme with the solver. It compares observations at completion. In
particular, a macro observing an earlier prefix can have less information.

The production test `decomposed_constraints_detect_conflicts_in_either_order`
equates a product containing a repeated slot with a product of two
other slots. In all eight orders and orientations it forces a cycle,
then a constructor clash, then a valid binding. Each failed attempt
must leave no writes. Both sides of the final equation must resolve
to the same expected closed type.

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
conflicting traversal orders. The [compiler comparison](../frontends/annotations.rs)
places the alias definitions in a separate module and checks both source
locations on rejection. For each admitted case it also applies the alias to
two distinct types and checks the expanded product predicted by the model.

The compiler comparison also exercises applications introduced by alias
expansion. For example, substituting a placeholder in `type Use[*F] = F[.]`
gives a head with an argument. Its route visits the head before the argument,
as in a binary node. The compiler keeps the arguments of each copy until it
can assign one goal to the written placeholder. Tests check partial type
constructors, nested and repeated uses, conflicting solutions, quantifiers
and invalid alias declarations. These are implementation checks beyond the
route theorem.

Of the original 25 examples, all nine admitted cases pass standalone
checking. All 16 rejected cases identify the predicted pair of locations.
Swapping the two types in one admitted product fails native type checking.
Reversing the source-priority scan computes a different diagnostic and breaks `diagnose_iff`. [Annotation planning](../../../kio-rs/src/pass/typecheck_core/annotation_plan.rs) ·
[Alias occurrence tracking](../../../kio-rs/src/pass/typecheck_core/aliases.rs)

## Which type supplied an argument requirement

Suppose a library expects `T & (. -> .)`. If the caller supplies a type for `T`, a mismatch in the first component can point to the caller’s type argument. The second component still comes from the library.

Kio follows each component before substitution. An alias can use the same argument more than once. Within one traversal, two visits can share a result if they have the same type, bindings, remaining arguments and incoming source location tree. The last condition matters because an earlier substitution may have assigned different locations to two uses of the same type.

At a leaf, those conditions select the same written requirement. For a compound type they select the same children in the same order. An alias resolves to the same declaration with the same arguments. Induction over the finite expansion therefore gives the same location for every component.

This is a written argument. Rust tests check sharing and the locations reported across files. The Lean proofs about inference do not establish which file and range the compiler displays.
