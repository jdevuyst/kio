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
