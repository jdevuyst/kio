# Strong normalization in Lean

For a reduction relation `step`, `Acc (fun u v => step v u) e` says that
every chain of steps starting at `e` is finite. A bound on the number of
steps taken by one evaluator would leave open what happens if, for example,
we reduce inside a lambda before applying it.

## Explicit terms

[`strongNormalization`](../../verification/lean/KioPrime/Fundamental.lean)
has the following statement, with arbitrary atom kinds, kind environment
and value context.

```lean
theorem strongNormalization (typed : HasType kinds ks Γ e t) :
    Acc (fun u v => CompatibleStep v u) e
```

[`CompatibleStep`](../../verification/lean/KioPrime/CompatibleReduction.lean)
allows term beta, type beta and let substitution in **any** term position.
The syntax includes unit, pairs and both kinds of abstraction and application.
For an empty value context, `closedEvaluation` now gives a finite call-by-value
path to a value of the original type. `noClosedBottom` rules out a closed term
of type `!` in this fragment. Both use the existing
[execution proof](../../verification/lean/KioPrime/Execution.lean).

### Why type application takes a step

If we simply erased type abstractions and type applications, both sides
of `(ΛA. e)[T] → e[A := T]` would have the same image. An infinite
sequence of such steps would be invisible to the termination proof.
[`erase`](../../verification/lean/KioPrime/Simulation.lean) instead places
the body under a fresh lambda and applies that lambda to a fixed identity
term. The body ignores the fresh argument. One beta step removes the
lambda. The proof checks weakening, substitution in both namespaces and
the simulation of every compatible step. A scalar let becomes an application.
A pair passes its two components to a continuation.

### The induction on typing

[Candidates](../../verification/lean/KioPrime/Candidates.lean) contain only
strongly normalizing untyped terms. They are closed under reduction and
contain a non-lambda whenever they contain all its immediate reducts.
This includes every variable. In particular, an opaque host item can
satisfy a declared type without any assumption that the host terminates.

The arrow case must allow a reduction in either child of an application.
For a neutral callee the proof inducts on accessibility of the argument.
For a lambda it first recovers accessibility of the body by substituting a
variable and reflecting its steps. It then inducts on the body and the
argument. The beta case uses the hypothesis for the substituted body.
A step inside the body commutes with [substitution](../../verification/lean/KioPrime/Erasure.lean).

[A type interpretation](../../verification/lean/KioPrime/Meaning.lean)
takes a list of argument candidates. A proper type uses the empty list.
A constructor application supplies one more argument. At a universal
type the proof quantifies over every candidate family, so it includes
every valid instantiation of the declared arity. `interp_subst` commutes
type substitution with this interpretation. `fundamental` proves that
replacing all free variables by members of their candidates yields a member
of the result candidate. The identity substitution gives the theorem.

## Resolved operations and recursive types

The [resolved model](../../verification/lean/KioPrime/ResolvedCore.lean)
checks a second judgment. Its inputs are expressions after encoding the
resolved operations, with a candidate for each free slot and result.

```lean
theorem Checked.normalizes (h : Checked Γ e t) :
    Acc (fun u v => CoreStep v u) e
```

`Checked.explicit` embeds explicit terms with matching context entries.
`Checked.substitution` proves computability for the additional typing rules.
`CoreStep.contracts` maps each rule to **one or more** untyped beta steps.
`CoreStep.preserves` proves that every such step preserves membership.
The rules also permit reduction under a binder and in either child of an
application.

- [Products, sums and conditionals](../../verification/lean/KioPrime/Primitives.lean)
  pass their components to typed selectors. Applying an injection to both
  handlers reduces to the selected handler applied to the payload.
  A Boolean literal selects a thunk and supplies unit. The skipped arm of
  AND or OR returns the original left operand. This is a proof of finiteness.
  The encoding need not preserve host effects or their order.
- Sequencing applies a function which ignores the first result. An absurd
  elimination retains the operand and has no head step. The encoding uses
  the intersection of all candidates at bottom. It still contains every
  variable. This stronger interpretation lets the operand inhabit the result
  candidate. The [written argument](prime.md#5-strong-normalization) keeps
  the stuck elimination and uses all terminating computations at bottom.
- Direct wrapping and projection use identity applications. An
  [existential package](../../verification/lean/KioPrime/Hidden.lean) delays
  the continuation until the answer type is supplied. `erase_expose` proves
  equality with the encoding of the [typed projection result](../../verification/lean/KioPrime/Nominal.lean)
  for any number of witnesses. `hidden_mono` checks the two changes of
  direction through the handler and the outer function.
- [`Indexed.solve`](../../verification/lean/KioPrime/RecursiveCandidates.lean)
  supplies the candidate order and arbitrary meets to the
  [simultaneous fixed-point proof](variance-positivity.md#semantic-consequence).
  An index may change at a recursive use. The meet preserves the required
  relations between indices. `positiveComponent` obtains the equations for
  every member and index together and derives the introduction, projection
  and termination rules. Equality here relates **candidates**. It grants
  no equality between a nominal type and its payload in Kio.

## Deriving the recursive equations

[Component.lean](../../verification/lean/KioPrime/Component.lean) starts
with resolved payload trees. Each recursive use identifies a member and
supplies an argument for every parameter of that member. The same tree
determines the variance rows, the occurrence check and the candidate of
the payload. A parameter denotes a family, so it can itself be applied
to an argument. Unknown argument positions are invariant.

`inferred` shows that the computed table includes every sign of every
parameter occurrence. It requires the row numbering to point back to the
corresponding member and parameter. `ordered` proves that interpretation
respects the signs, reversing the order at function inputs. At a recursive
application, both the family and its arguments can change. The argument
relation comes from the referenced member's row. In particular a phantom
argument can change arbitrarily.

The Rust traversal can also encounter a member with arguments still
to come. For example, a unary `Tree` in `Drop[Tree]` denotes a family
indexed by the missing argument. Its order is pointwise. A phantom
parameter of `Drop` ignores the entire family. The occurrence check
marks `Tree` at the position of that parameter. The translation from
such a prefix to a family of fully applied members is part of the
written correspondence. `Tree.member` in Lean takes all arguments.

If all recursive occurrences pass the positive-position check,
`equations_hold` takes the intersection of all families closed under the
payload operation. Monotonicity proves that applying the operation to this
intersection gives back the same family. This solves every member at
every argument together. The nested example derives covariance and the
equation for `Nest[Nest[A]]` from its tree.

`instantiate` reads a saturated spine of proper type arguments from an
explicit term's type. It identifies each argument by its position, then
derives the constructor and projection rules for that instance. A hidden
constructor must supply the right number of witnesses and a value checked
at those witnesses. The projector yields the continuation encoding and
keeps the witnesses hidden. The same atom interpretation can be used
throughout a list of explicit declarations.

### Passing a constructor through recursion

A constructor argument can still expect more arguments. Consider
`N[*F]: F[. & .] | N[F]`. If we pass `Pair[A]` as `F`, the left arm
uses `Pair[A][. & .]`. Following the right arm must preserve that same
choice for a later left arm. Reading `F` only at the empty argument list
would lose the ability to supply the second argument.

In the [resolved component](../../verification/lean/KioPrime/Component.lean),
`specialized` shows that the arguments already supplied precede those
provided later. `forward` proves this at every argument position of a
recursive call. The order proof compares the resulting families at
**every** remaining argument list, reversing direction at a negative slot.
A proper argument needs only the empty list. `proper` makes that
restriction explicit in the [first-order link](../../verification/lean/KioPrime/Linkage.lean).
It leaves variance unchanged.

`atFamilies` gives the constructor and projector rules for arbitrary
resolved argument families. The [dictionary example](../../verification/lean/KioPrime/NormalizationExamples.lean)
derives the equation for `N` from its positive tree and proves strong
normalization of a client that builds the left arm, wraps it in the right
arm and projects the result. Its pair argument can inhabit any candidate
for `A`. The example starts with resolved constructor arguments. The
explicit typechecker in Lean accepts proper arguments in type applications.
The higher-kinded slot of a named declaration uses the resolved argument
proof and the compiler's kind check.

Both compilers check that client and reject swapping the arguments of
`Pair` or dropping the captured `A` at the recursive call. The proof
check also reverses a prefix and discards the remaining arguments
independently. Each wrong interpretation computes its expected witness
before its proof fails.

### Substitution under hidden types

Consider `N[*F] <X>: F[X] | N[F]`. At `N[Pair[A]]`, the handler
that opens the value receives a fresh `X` and a value of type
`Pair[A][X] | N[Pair[A]]`. The handler cannot choose `X`. In both
arms the `A` is still the caller's type.

[Instantiation.lean](../../verification/lean/KioPrime/Instantiation.lean)
connects substitution in the resolved tree to the simultaneous equations.
A payload can use its public parameter slots and the locals introduced
inside it. `withinScope` checks the latter condition at each depth.

1. To insert an argument under several binders, shift each reference to
   the caller past those binders. Keep references bound inside the argument
   unchanged. `lifted` proves that lookup has the same meaning at every
   remaining list of type arguments.
2. Replace each public parameter by its shifted argument. `applied`
   proves the same interpretation as assigning each slot its argument
   family in the caller's environment. At a hidden binder the two
   interpretations need agree only for lists with exactly the declared
   number of witnesses.
3. `instance_eq` now identifies the candidate of the nominal application
   with that of the substituted payload. `pack` uses the actual witnesses.
   `project` returns the encoding with those witnesses still hidden.
4. `meaning` reads the caller's explicit type as a tree. The resulting
   family agrees with the interpretation of the type at every list of
   later arguments. In particular, `Pair[A]` can still accept `X`.
   `explicitArgs` connects that interpretation to the recursive equation
   after substitution. For declarations with proper slots, `closedRow`
   derives the scope check from the resolved fields and `rowView`
   identifies the substituted payload with the accessor's result type.

`Dictionary.readCaptured` starts with the explicit application of the
two-argument atom to the caller's bound variable. The projection after
two introductions has the interpretation of that same partial application
in the recursive equation. The proof check reverses the application,
captures the outer variable under a quantifier and evaluates a constructor
too early. Each change breaks `meaning`.

`Dictionary.captured` constructs the first arm with a product witness,
wraps it recursively with a unit witness and projects the result. The
proof gives strong normalization for that expression. Both compilers also
check a client with a handler and reject replacing `A` by `X` separately
in either arm. These comparisons exercise the mapping from source names
to the slots used by the proof.

## Linking explicit declarations

[Declarations.lean](../../verification/lean/KioPrime/Declarations.lean)
starts with a finite list of signatures and explicit term bodies. A slot
refers to an imported value or an earlier declaration. The latest binding
has index zero. `accepts` checks each signature at kind `*` and compares
it with the type inferred for the body **before** adding the new slot.
This checks unused bodies too.

The linker substitutes the earlier expressions into the next body. A
reference under a binder uses the lifted substitution. `explicit` derives
the corresponding `Checked` judgment from successful inference. By
induction over the list, `linked` then shows that every linked expression
belongs to the candidate of its signature. The base case can use opaque
variables for imports, or any previously verified environment with the
declared types. `entry_normalizes` gives termination at each occupied slot.
`use_checked` permits a resolved operation to consume the linked values.

For an extension by `n` declarations, `stable` proves that reading slot
`i+n` gives exactly the earlier signature and linked expression at `i`.
Termination alone would also hold if an old value were silently replaced
by a fresh neutral of the same type. The equality checks rule that out.
This argument starts with resolved identities and explicit instantiations.
It requires resolution to retain each earlier binding when assigning slots.
The substitution describes unfolding for the normalization argument. It
does not evaluate a host action when binding a function.

## Linking constructors and accessors

Suppose a module imports `Box.mk` and `Box.get` for the declaration
`Box[A] <X> <Y>: A & X & Y`. At a use of `Box[.]` the constructor
takes two more type arguments. The accessor keeps both types hidden.
It accepts the box and returns a function that takes a result type and
a handler polymorphic in `X` and `Y`. Swapping the two witnesses in
only one signature would break the connection between the operations.

[Linkage.lean](../../verification/lean/KioPrime/Linkage.lean) derives the
interpretation of each imported operation. The argument has three parts.

1. `Fits` matches the explicit payload to the tree checked for positivity.
   Under `n` binders an outer parameter is lifted `n` times. A local
   binder must be one of those `n`. At a recursive use each argument
   supplies a proper type, read at the empty spine just as in the
   interpretation of type application. `corresponds` proves agreement
   by induction on this match. `layout` uses the simultaneous equations
   to identify the resulting candidate at the nominal instance.
2. `scheme_eq` interprets the constructor at every choice of witnesses.
   `answer_eq` interprets the accessor result as the same hidden package.
   Its fresh answer binder shifts the outer parameters without capturing
   a witness. Quantifying over every answer family at the empty spine
   covers every answer candidate because each admits a constant family.
   `direct` and `expose` prove nonempty reduction to the direct payload
   or the erasure of the typed continuation, respectively.
3. `Bindings` adds each operation independently at its full signature.
   `realizes` handles the public type parameters before any caller selects
   an instance. `package` derives validity of the linked environment and
   termination for every entry of an accepted declaration list. Neither
   a constructor nor an accessor has to be assumed computable.

This is a proof about resolved slots. It assumes the correct set of
visible members, atom identities, kinds and declaration order. Other
opaque imports are neutral. The equality of candidates is internal to
the proof and supplies no coercion to a program.

### Deriving the signature and the recursive equation together

A resolved component gives each declaration a slot, a list of hidden
binders in declaration order and a payload. In
[Payloads.lean](../../verification/lean/KioPrime/Payloads.lean), each
occurrence in the payload refers to an outer parameter, a local binder,
an earlier type or an application of a member of the current component.
The row records the member occupying its slot. A recursive reference
must supply one argument for each public parameter of that member.

Two computations read the same row. `code` builds the explicit type
at the caller's arguments. `equation` builds the tree used for positivity
and the simultaneous equations. The proof of `agrees` is by induction
on occurrences. For an outer argument the explicit path lifts it past
the local binders, while the equation uses its original slot. A local
index always refers to one of those binders. At a recursive occurrence
the explicit path applies the atom to an ordered list. For every member
parameter, looking up its position in that list gives the argument
translated for the same position of the equation.

`signature` shows that wrapping the body quantifies the hidden kinds
in order and lifts the public result once per binder. Both computations
therefore agree on the hidden part, including the direct case with no
hidden binders. `exports` derives the constructor and projector entries
without requiring a separate correspondence proof for each declaration.
It gives the meaning of either operation when visible. It grants no
access to an inaccessible member.

The linked examples use this derivation for the two-witness box and for
two successive components. Both compilers check the complete calls,
the exchanged constructor arguments, the exchanged handler parameters
and the missing inner constructor. The proof gate also changes the slot
of a recursive occurrence, captures an outer parameter, exchanges the
sides of an arrow and erases a hidden binder's kind. Each change must
compute its witness and break the respective theorem.

## Unfolding one reference at a time

The linked argument substitutes earlier definitions before computation.
It would be unsound to conclude from that fact alone that interleaving
unfolding and reduction must also terminate. Replacing a reference with
its definition would look like equality after substitution. Equality
cannot rule out an infinite sequence of lookups.

[Unfolding.lean](../../verification/lean/KioPrime/Unfolding.lean) uses a
table of optional bodies. Bindings for locals and opaque host operations
have no body. A constructor, accessor or intrinsic supplies its closed
implementation.

An intrinsic can reach a call through a saved value. For example, a
program may bind `__either__[A]` and supply the other two types later.
[Intrinsic.Binding](../../verification/lean/KioPrime/IntrinsicValues.lean)
links each of the ten [intrinsic schemes](prime.md#24-intrinsic-typing)
before the first ordinary type application. For a Boolean operation,
the caller of the theorem must first supply the concrete Boolean role.
`Binding.typed` shows membership at the whole scheme, including the
remaining type binders. `Binding.closed` shows why lookup beneath a
local binder cannot capture that binder.

`either_call` consumes three type stages and one product. It contracts
to the selected handler applied to its payload. The other call proofs
cover the two injections, pair construction and projections, branching,
and both outcomes of each short-circuit operation. Absurd elimination
has no source head step. Its encoding retains the operand at bottom.
`Saved.terminates` applies the package theorem to the saved dispatch.
Both compilers check the same client and reject a swap of the two
distinct payload types.

An ordinary declaration can refer to earlier entries. Inserting a slot
shifts the free references of every body, including the new one.

1. Interpret each use of a definition by applying a lambda that ignores
   its argument to unit. The lambda body is the interpretation of the
   definition shifted under the new binder. This term is in the same
   candidate as the interpreted definition. One beta step recovers it.
2. `Models` requires just such a step for each entry with a body.
   `enter` proves this after inserting a local. `declare` proves it after
   adding an ordinary definition. `initial` uses the fact that the
   constructor and accessor implementations are closed even for
   existential payloads and several public type parameters.
3. `simulate` takes **every** allowed reduction, including unfolding
   below a binder or inside either operand of an application, to one
   or more beta steps. `expansion_ok` supplies both the table invariant
   and the computability of the interpretation by induction on the
   accepted declarations.
4. `use` transfers accessibility to the original expression, with its
   references still present, for any resolved `Checked` derivation.
   `package` derives it directly from an accepted explicit client and
   the checked positive component. `Vault.unfoldClient` applies this
   result to a call that opens a box with two hidden witnesses.

The extra lambda is part of the termination proof. It changes neither
generated code nor the order in which a host is called. The reduction
relation permits pure computation in more places than the evaluator.
An opaque host call has no unfolding step.

## Assembling independently checked modules

Consider modules in dependency order. Number the resolved declarations
by origin, with distinct numbers for different declarations even when
their signatures coincide. Each module checks its bodies against its own
ordered list of imports and its preceding definitions. The package has a
different list. It includes definitions the module never imported.

[Modules.lean](../../verification/lean/KioPrime/Modules.lean) takes these
resolved lists as input. A port pairs the number and signature. The next
module can join the package if every requested port occurs in the current
list and its local check succeeds. The header checks supply visibility
and distinct origins. Membership alone says nothing about visibility.

1. `origin` locates the **same port** in the package. Projecting to types
   gives the lookup needed for weakening. Two generic functions with
   identical types can still return different arguments.
2. After each definition, extend the renaming by leaving slot zero fixed
   and shifting the old range by one. `shift_local` and `shift_import`
   give its action after any number of definitions. The term renaming
   lifts again at each local binder. `accepted` preserves the local check.
3. `sameBody` compares fully linked, erased expressions. Linking after
   renaming gives exactly the expression obtained by linking against the
   projection of the package environment onto the requested imports.
   The proof commutes substitution with renaming, then extends both
   environments with the same expression. This includes references to
   earlier definitions in the same module.
4. `assembled` concatenates the checks and computes the final layout.
   `normalizes` applies the unfolding theorem to a separately checked
   client that uses any subset of this layout. It retains the hypotheses
   on recursive components and the initial bindings. No reduction order
   or eager expansion of the client is required.

An accepted import addition may also shift the consumer's own slots.
[Header admission](prime.md#71-binding-preservation-for-ordinary-names)
preserves the origins of existing references.
[Imports.lean](../../verification/lean/KioPrime/Imports.lean) constructs
the layout from a list of import references in their lexical scopes.
`slotAt` identifies the declaration and its decoded type at each
position. Local bindings and failed lookups cannot fill import slots.
The input supplies distinct declaration identities and a fixed
interpretation of signature numbers. Two aliases can name the same
declaration.

Provider growth preserves each earlier declaration. Header admission
checks name conflicts independently of the body. When both headers
are admitted and the old entries and references remain, each earlier
lookup selects the same declaration. For the original list of uses,
`preservedImports` proves the second lookup pass succeeds and returns
the identical ordered layout. This includes repeated names and aliases.
When the consumer also adds or reorders uses, `importedSubset` proves
that the new layout still contains every old port.

[Providers.lean](../../verification/lean/KioPrime/Providers.lean) derives
the lookup table and the installed definitions from a single block of
resolved declarations. A row gives the defining module and name, the
declaration (including its identity and signature) and the body.

- With distinct qualified names, each row supplies its declaration to
  lookup (`published`). Keeping the rows and adding more at fresh names
  therefore supplies the world extension used above (`grows`).
- Check the block against the empty external context. At each definition
  the renaming fixes all earlier slots. Typing ensures there is no other
  free reference to change. Crossing a binder fixes the new slot and
  shifts the others, so installation keeps the entire body.
- For an imported occurrence, `delivered` recovers the row selected by
  resolution and finds its checked definition at the relocated slot.
  Distinct declaration identities exclude selecting another definition
  with the same type. The comparison swaps two such bodies while leaving
  the layout unchanged. The swapped block still typechecks.

This result identifies a definition in its block. When earlier definitions
are inserted, references in a later body can move. The block and chain
arguments below address those relocations.

In [Growth.lean](../../verification/lean/KioPrime/Growth.lean),
`consumerExtension` uses this inclusion. Locating an old import in
the enlarged list and then in the package finds the same port as going
straight to the package. At a value binder, both routes fix the new
local and shift the old slots. A type binder leaves the slots unchanged.
The relocated terms are equal before erasure and the type is preserved.

The consumer may itself supply definitions to another module.
`reindex` attaches each relocated body to its original declaration key.
`relocateBlock` advances past earlier definitions in the module as it
would past local binders. Thus adding a new import beside an old one
cannot redirect a reference to either a local or an earlier provider.
`chainExtension` applies this argument at every module whose imports
change. Each added port must be available at that point. The new plans
are admitted, the exported layouts agree and the assembled lists of
typed definitions are identical.

The compiler comparison varies import order, qualified and item imports
and unrelated exports in two providers. Each of eight pairs differs only
by an import from a third provider. Both compilers must accept all
sixteen packages. A surface equivalence claim observes which argument
the selected function returns through a closure. Redirecting the call
to either alternative in scope must break that claim. The proof controls
select by type alone, move a local as though it were an import or reuse
a stale slot after inserting an import.

### Resuming a linked client

The [resumption proof](../../verification/lean/KioPrime/Resumption.lean)
keeps the types of the definition bodies. Start with the supplied
operations as variables. Substitute earlier definitions simultaneously
into the next body and assign the result slot zero. This describes the
meaning of an occurrence without running any unused definition. By
induction over the assembled list, `installAll` gives each new slot its
declared type and retains all earlier typings one slot farther out.
`loaded` uses the port renaming above and substitutes the definitions
into a separately checked client. Its remaining free slots have exactly
the original external context.

This typing alone cannot tell two external operations of the same
type apart. `eraseLinked` connects the typed client to the expression
used in the [linking argument](#assembling-independently-checked-modules).
Install one definition at a time. At slot zero, erasure commutes with
substituting the preceding definitions. Composing that substitution with
an arbitrary assignment of external operations gives exactly the new
body in the erased environment. Each older slot retains its meaning one
position farther out. The same equation applies to the client's final
substitution. Consequently `freshClient` transfers the
[fresh export result](#adding-an-export-before-a-chain-of-clients)
to the erasure of the typed client, with the same operations assigned
to the old ports.

In the [example](../../verification/lean/KioPrime/BoundaryExamples.lean)
the first definition refers to the second host operation. The second
definition refers to the first definition. Installing the definitions
in reverse order gives a call to the first host operation instead. The
call still typechecks. The erasure equation fails.

A local step contracts the next strict redex. Induction on the surrounding
context lifts that contraction to a compatible step on the whole term.
A reply replaces a call in the same kind of context. The callee's actual
function type fixes the expected result. This need not be the result of
the whole expression. In `outer(inner(()))`, for example, the first
reply has to provide the input to the outer call. The second supplies
the result. If a reply packages a hidden payload, `hiddenReply` derives
the typing of the exposed answer from the witness list and payload typing.

`maintained` preserves the linked client's type through every finite
sequence of local steps and such replies. Apply strong normalization to
the current term. Every local step decreases accessibility, so a sequence
of local evaluation steps must end. At each endpoint, safety gives either
a value or a host request with a typed argument and a continuation that
accepts every correctly typed reply. `client` proves this after any
finite interaction. It gives no deadline for a host operation and puts
no bound on the number of interactions initiated by a host.

The type of the whole expression cannot tell us whether two replies
were exchanged. `record` pairs the calls and replies of the preceding
steps in order. `Responses` requires the typechecker to produce the
same list of **successful** results for the applications and for the
replies. Each call has exactly one reply in this part of the record.
`Responses.pair` recovers the two typing derivations at any position.
The nested call above accepts a pair followed by unit. Reversing those
answers fails, as does pairing two expressions that both fail to typecheck.

`boundary` accounts separately for the final observation. A returned
value has the client's result type. Otherwise there is exactly one
unanswered request, with a typed application. Withholding an earlier
reply keeps the calls through its own request and removes every later
observation. This [same record drives the closure machine](../../verification/lean/KioSurface/Backend.md#replaying-calls-from-a-linked-client).

Two requests may have the same type. For a pair of calls to different
unit operations, checking the replies alone would also accept the calls
in reverse order. [Request order](../../verification/lean/KioPrime/RequestOrder.lean)
rules that out. Inspecting the expression identifies the next local
step or the request and its continuation. Induction on the recorded
execution then proves that the same replies give exactly the same calls
and outcome (`History.determined`). Two histories that agree on their
first `j` replies agree through request `j + 1` whenever both reach it,
even if one stops there (`History.prefix`).

Conversely, start with a well-typed expression and a history admitted
by the evaluation rules. Check the types of just the answered calls
and their replies. `History.checked` reconstructs a typed execution
that ends at the recorded value or the one outstanding request. At
each answered call it obtains the result type from the application
and plugs the checked reply into that call's context.

This is the explicit term judgment. A reference must resolve to its
declared port, and a native response must actually represent its result
type. The [backend argument](../../verification/lean/KioSurface/Backend.md#declared-results-of-effectful-calls)
checks the latter obligation at the representation boundary. The model's
external replies do not perform silent unfolding of definitions.

### Returning a callback without invoking it

A client can return a function that calls the host without needing a
reply during evaluation. In the [linked evaluation proof](../../verification/lean/KioSurface/LocalEvaluation.lean),
`certify` checks each marked function against its predecessors, starting
with no trusted external ports. A marked function can invoke its own
argument. It cannot capture a host operation, even under a type binder.
Installing a function shifts older bindings. The strong purity test
therefore implies that substitution leaves no free host references.

`inspect` resolves the client's imports before applying the weak test.
This test permits a reference to a host operation in a returned function.
At an application it requires both the callee and the argument to pass
the strong test. Specialization also counts as an application. After
linking, each invocation typechecks in the empty term context. A local
step preserves this property, including substitution for a let binding.
Consequently the next redex can never be a host call. By normalization
the client returns a value of its inferred type. `delivered` transfers
that empty history and the lowered result to the closure machine.

### Opening a reply without changing its payload

A typing result alone would allow two variables of the same type to
trade places. [Opening](../../verification/lean/KioPrime/Opening.lean)
also proves an equality of terms. A caller waiting for the exposed
answer supplies a result type and a continuation. Once the continuation
is a value, two local steps pass it precisely the hidden type arguments
in declaration order and the original payload. This holds inside any
strict evaluation context.

The first step removes the fresh result binder. Each lifted witness
recovers its original type. The second substitutes the continuation.
To see why the payload survives, generalize its shift and the later
substitution to any pair of maps that send each original variable to a
slot and that slot back to the same variable. Crossing a value binder
fixes zero and shifts both sides of each older correspondence. Crossing
a type binder lifts both maps and increments the type substitution
depth. Induction on the payload restores every variable and annotation,
even inside closures. The handler slot cannot capture any of them.

`receive` starts one step earlier, when a typed host call is waiting.
It combines that reply with both contractions, preserves the caller's
type and reaches a value or the next typed request in finitely many
local steps. It assumes the host supplies witnesses and a payload of
the declared types. It does not require the host to return.

In the [Rust evaluator](../../kio-rs/src/normalization/nominal.rs)
a partial constructor retains its type applications. At full arity
the outermost application is the last hidden operand. Walk back by
the hidden arity and reverse the collected list. `witnesses` proves
this strips exactly the public prefix when given the suffix length.
For a checked application at the declared public arguments,
`constructorSuffix` derives that length. Each hidden binder consumes
one type application, substitution preserves the number of remaining
binders and the payload must check at the resulting domain. This uses
the explicit application after inference. A host supplying an opaque
reply still has to supply a valid representation independently.
`peelApplied` proves that walking a saved constructor after supplying
more arguments visits the new ones first, in reverse order, then the
saved ones. `reassemble` reconstructs the original term from this walk.
`collectAt` counts both sets of arguments. A partially applied member
remains available for the next call. With `constructorSuffix`,
`collected` proves that a checked
application passes the arity test and supplies exactly the hidden
arguments in declaration order. Projection checks constructor identity
before recovering the stored payload. The generated closure
captures that value in slot zero, takes the result type and handler in
the next two slots and applies the handler to the recovered types in
order, then to slot zero. This realizes the two substitutions above
with lexical slots. The result type never becomes a hidden operand.

The [compiler comparison](../../verification/lean/native/comparison.rs)
uses a partially applied constructor and an opaque observer with two
through four hidden types and zero through two public parameters. It
compares each opening to a direct call. Reversing the type and value
pairs together remains well typed. So does substituting a different
variable at the first type. Both must fail equivalence in every case.
A second observer always takes unit. Reversing only its type arguments
must also fail, even though every value argument is identical.

### Adding an export before a chain of clients

[Growth.lean](../../verification/lean/KioPrime/Growth.lean) compares two
layouts by the linked expression at each existing origin. The slots can
differ. Inserting a fresh key preserves this relation because every old
slot moves one position and still holds its prior expression. The inserted
expression can be arbitrary. This step concerns references to existing
declarations and grants no permission to use an ill-typed new definition.

The same insertion argument proves `external`. If the definitions in
each intervening module use identities distinct from the external
ones, the final layout still supplies each original operation. This
requires no restriction on the order or types of those definitions.
The [direct call proof](../../verification/lean/KioSurface/Backend.md#replaying-calls-from-a-linked-client)
uses this result to identify the host that receives the argument.

Project each layout onto a module's resolved imports. The projected
environments agree up to the end of its context. `confined` proves that
a typed term can observe no other position, including below either kind
of binder. Thus the first definition links to equal expressions on the
two sides. Prepending these equal expressions preserves the relation,
and lifting both renamings fixes the new local. Induction handles the
rest of the block and then the remaining modules.

The induction over blocks and modules takes one premise about the
representation of a body. `ReadsWithin` requires that a checked body
give the same result under two relocations whenever the corresponding
entries of its context agree. For erased expressions this follows from
`confined` and composition of renaming with substitution. The
[executable projection](../../verification/lean/KioSurface/Backend.md#replaying-calls-from-a-linked-client)
proves the premise separately, preserving type stages and calls.

`extension` concludes both admission of the original suffix and equality
of the fully linked client expressions. It needs no equality of the
numerical slots or of unrelated providers. The premise is that the
existing consumers retain their resolved imports. Header admission and
origin assignment justify this premise separately. The result concerns
the meaning of a linked expression under substitution, without asserting
that two arbitrary interactions with an external host get equal replies.

[Typed growth](../../verification/lean/KioPrime/LinkedGrowth.lean)
compares the actual terms before erasure. First link the shared prefix.
Insert a block of checked declarations whose identities are fresh for
that prefix. The new definitions can refer to earlier bindings. Old
references still select the earlier definitions. `typedSlots` proves this
under both kinds of binder. A term binder shifts the selected value.
A type binder lifts the annotations on that value. These operations
preserve equality of the installed terms. The proof keeps annotations
even inside a function that the client returns without applying it.

Now let the downstream modules add imports from the enlarged layout.
`inserted` uses the import relocation result at each module and proves
that the same client links to the same typed term. `sameRequests` also
allows the client to add imports. For any history of the original client,
supply exactly its replies, stopping at the same point. The enlarged
client makes the same requests in order, including any final unanswered
one, and returns the same value if the original client returned.

In the [forwarding example](../../verification/lean/KioPrime/BoundaryExamples.lean),
two host functions have the same type. A new function forwards to the
first. The old provider forwards to the second. Both the provider and
the client import the new function. Retaining a slot number can change
the selected operation without changing its type. Both compilers check
the two packages. A surface equivalence claim compares the qualified
call against a separate selective import. Redirecting either reference
or calling the new function instead must break the comparison.

## Linking several recursive components

A later group of type declarations can mention an earlier one in its
payload. Computing equations for just the later group does not explain
why an accessor imported from the first group retains its meaning.
[Components.lean](../../verification/lean/KioPrime/Components.lean)
proves the required invariant for a sequence of groups. A group can have
any number of mutually recursive members and uses the simultaneous
[equations](#deriving-the-recursive-equations).

Keep the set of atom slots whose interpretation has been fixed. Say an
environment is ready if its values are computable at their declared types
under **every** interpretation agreeing on those slots and its reducible
imports are closed under substitution. Initially every external entry is
a neutral reference. No equation for an opaque host operation is assumed.

Process the components in dependency order. A new component may occupy
only fresh slots. Resolve a mention of a previous component using its
existing interpretation. A recursive occurrence inside this group uses
a member of the simultaneous equation. Solve the equation from the
inferred variances and positivity checks. The resulting interpretation
agrees on the old slots, so all earlier entries retain their validity.

For each newly supplied constructor or projector, check that all atom
references in its type belong to the enlarged set. This includes both
sides of type application and the body under every type binder. Induction
on the type proves its interpretation cannot change in a subsequent
extension. The [capability argument](#linking-constructors-and-accessors)
therefore supplies computability under every such extension. The new
lookup is closed under substitution, and earlier lookups remain closed
when their indices shift. This last fact matters when a reference is
unfolded under a binder.

[Installation](../../verification/lean/KioPrime/Installation.lean)
derives the starting environment for `client` by induction on the
resolved groups. The initial slots are opaque. Each new group specifies
which operations are visible and the public type arguments at each use.
For every request, `port` and `operation` read the same member of the
same payload table. A constructor gets a type abstraction for each
hidden witness. A projector gets the type of the payload or its
eliminator. The theorem `block` puts the types and operations in the
same order and shifts all earlier slots by the same amount.

There is no need to know the interpretation of earlier groups when
checking positivity. An external reference contributes a fixed leaf to
the variance tree. Theorem `shapeIndependent` preserves this fact
under binders, type applications and arguments of recursive members.
Consequently the entire table of inferred variances and the positivity
decision stay the same when the real external bindings are installed.

Each application of `step` now has a positive component and a proved
list of operations. The result is again a ready environment. After the
last group, `normalizes` combines module assembly with stepwise unfolding.
This argument assumes resolved membership, fresh numbering, permission
to use the requested operations and well-scoped signatures. The typechecker
continues to distinguish a nominal type from its payload.

[The example](../../verification/lean/KioPrime/ModulesExamples.lean)
wraps a function in an inner type and that value in an outer type.
Each belongs to a different component. Lean proves normalization with
just the constructors and with both projections followed by a call.
The reduction `originalCall` recovers the original function and argument.
For the identity function applied to unit, the result is unit.

Both compilers must accept the nested application and reject bypassing
the inner constructor. A second example uses an opaque type to distinguish
two functions of the same type and two possible arguments. The surface
comparison must fail if either one changes. The proof controls also
reverse the installed slots, omit a witness stage and drop the handler
that opens a hidden payload.

## Correspondence and checks

The [driver](../../verification/lean/KioPrime/NormalizationExamples.lean)
specializes a polymorphic identity at its own type under a lambda. It also
checks the equation `Nest[A] = A | Nest[Nest[A]]` for a covariant family.
Both compilers check this declaration, a mutually recursive pair with
contravariant parameters and two rejected occurrences, one in a function
input and one under an abstract constructor.
The declaration examples render the same entries checked in Lean as
source for both compilers. They apply a polymorphic identity to a pair,
add a caller and try an incorrect specialization at unit.
The linked box example instantiates the two hidden arguments with unit
and a pair. Both compilers check the client and reject separate swaps
of the constructor arguments and the handler's payload fields.

The first theorem starts with the existing `HasType` derivation. The second
starts after resolution and interpretation. For the recursive trees above,
Lean derives the interpretation. An additional operator in the abstract
model needs its own variance argument. Mapping an arbitrary source module to
these inputs still requires the written arguments for declaration order,
alias expansion, grouped arguments, intrinsic specialization, Boolean roles
and the correspondence of the slot table to the resolved declarations.
Neither theorem verifies Rust or executes foreign code.

Run `kio-ci test run verify-proofs` with the [proof tools](../../verification/README.md).
The Lean-only command is `sh verification/lean/check.sh --model-only`.
The gate checks the [axiom lists](../../verification/lean/KioPrime/normalization-axioms.expected)
and rejects a missing type-application stage, exchanged injection handlers,
a covariant function input and a covariant abstract argument.
For linked members it also detects a missing witness stage, an unwrapped
payload, disclosure of the hidden type, capture of a public parameter
and a divergent import substituted for the linked value.
