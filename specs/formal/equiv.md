# Formal semantics of `equiv` discharge

Companion to the prose pages [`../language.md`](../language.md) § Equivalence claims and [`../cli.md`](../cli.md) § kio test. This page pins down the reduction strategy and equivalence relation that `kio test` uses to discharge `equiv` items, as inference rules and meta-statements.

The reduction relation is borrowed from [`prime.md`](prime.md) § 3 — the small-step rules apply uniformly. This page restricts attention to `equiv`-discharge specifics: the residual normal form, host-call atomicity, the literal-token recognition rules for Boolean intrinsics, and the equivalence relation on residual NFs.

## 1. What `kio test` discharges

An `equiv` declaration carries `N ≥ 2` arms:

```text
equiv name[A](x: A) {
  e₁;
  e₂;
  ...
  e_N
}
```

The runner, conceptually:

1. Parses, type-checks, and substitutes the module to `Lowered` and finally to `Prime`-shaped terms. Every block and blockless macro call, including the library's `if`, `scope`, `do`, `match`, and `derive`, has its ordinary Kio' expansion substituted at the Lowered → Prime boundary.
2. For each `equiv` item: treats each type parameter as an arbitrary type shared across the arms, binds each value parameter `pᵢ : Tᵢ` to a **fresh opaque atom** `aᵢ` shared across every arm, and partial-evaluates each arm body to a residual normal form `vᵢ`. Known type abstractions reduce by substitution; type applications to an opaque callee retain their type arguments in the residual.
3. Compares the `N` residual NFs pairwise. If every pair is equivalent under the relation in § 4, the `equiv` passes; otherwise it fails with the partition into NF-equivalence groups (see [`../cli.md`](../cli.md) § kio test for the diagnostic shape).

Termination: every body is a closed well-typed Kio' term (parameters substituted with opaque atoms, which the partial evaluator treats as values that don't reduce). Strong normalization (per [`prime.md`](prime.md) § 5) holds for the substituted bodies, so the partial evaluator terminates.

## 2. Reduction rules

The partial evaluator applies the small-step rules from [`prime.md`](prime.md) § 3 (β / ι), the Boolean literal-recognition rules (§ 2.2), and the symbolic case-split over an opaque sum (§ 2.6). **No other rules fire**; in particular, host calls are opaque (§ 2.4) — the evaluator commits to nothing about what a host item computes.

In the rules and residual grammar, a bracketed type vector such as `[T̄]` abbreviates successive singleton type applications, as in the [core notation](prime.md#22-term-typing-rules).

### 2.1. Inherited rules

```text
β-Lam, β-TLam, β-Let           (function / type / let reduction)
β-SeqUnit                      (`(); rest` expression-statement collapse)
ι-LeftEither, ι-RightEither    (sum eliminator with known injection)
ι-Fst, ι-Snd                   (product projection with known pair)
ι-Newtype, ι-NewtypeExists      (direct and existential-CPS newtype projection)
```

(See [`prime.md`](prime.md) § 3 for full rule statements.)

A type application to a known type abstraction reduces by β-TLam, substituting
the actual type argument in the body. A known type-insensitive primitive or member may
consume a type stage according to its reduction rule. When the callee is
opaque or otherwise unknown, retain the type application and its argument:
there is no body whose behavior justifies erasing that stage. Later value and
type stages remain ordered.

β-Lam consumes one λ-layer per application — curry layers are distinct ([`../language.md`](../language.md#type-parameters)) — so an application that saturates a group-boundary prefix of a multi-group function reduces to a closure over the remaining groups, with the prefix's bindings captured in its environment; that closure is an ordinary closure residual (§ 3).

### 2.2. `__if_then_else__` literal recognition

```text
__if_then_else__[B][A](.t[B], t, e)   →  t(())     (ι-IfTrue)
__if_then_else__[B][A](.f[B], t, e)   →  e(())     (ι-IfFalse)
```

The two ι rules fire **only** when the condition slot is the parser-recognized bool literal `.t` or `.f` (carrying its mandatory `[B]` role(bool) annotation per [`prime.md`](prime.md) § 2.2). An `__if_then_else__` whose condition is a stuck host call (or any other residual) is itself a residual — no implementation knowledge of "what the host returns" is allowed to leak in.

These reduction rules recognize Boolean literal syntax. They work because `.t` / `.f` are specific literal AST nodes, not host-supplied values: the partial evaluator can recognize them syntactically without consulting any `role(bool)` host type.

The Boolean operand intrinsics use the same literal recognition:

```text
__and__[B](.f[B], r)  →  .f[B]   (ι-AndFalse)
__and__[B](.t[B], r)  →  r(())   (ι-AndTrue)
__or__[B](.t[B], r)   →  .t[B]   (ι-OrTrue)
__or__[B](.f[B], r)   →  r(())   (ι-OrFalse)
```

Both operand values are evaluated before these rules apply. The right thunk's
body runs only on the selected route. An opaque left operand leaves the call
residual; neither operation executes host code to discover its truth value.
The skipped route retains the original left value, as specified in
[`prime.md`](prime.md#31-reduction-relation).

### 2.3. `__absurd__`

`__absurd__` has no head-reduction rule because `!` has no introduction
value to eliminate. Its operand may still reduce under the compatible
closure. A bottom-typed atom or opaque host computation remains neutral,
and `__absurd__` applied to that residual remains stuck. The evaluator does
not execute a host operation to obtain a bottom value; it compares the
remaining structure under § 4.

### 2.4. Host calls are opaque atoms

A host item `h` from a `host fn` participates in typing but has no reduction
rule for the host operation itself. Its arguments are still partially
evaluated. The result is a structural residual application whose head is the
host item's identity and whose arguments are residual terms, not a leaf that
forgets or prevents reduction of those arguments.

Concretely:

- `print("hi")` reduces no further; it remains as a structural residual `Stuck(host:print, ["hi"])`.
- Two different `equiv` arms that mention `print("hi")` produce structurally identical residuals and compare equal.
- Two `equiv` arms that mention `print("hi")` and `print("bye")` produce different residuals and compare unequal.
- An expression statement whose left side is a stuck host call remains as a residual sequence until comparison. With the reference `scope` imported, `scope { print("hi"); print("hi") }` and `scope { print("hi") }` are not equivalent: the first normal form still contains the extra `print("hi")` action.

This is by design: the host boundary is opaque ([`../language.md`](../language.md#the-host-boundary)), so the test runner commits to nothing about what host calls compute. The opacity is what makes the reduction relation total under SN — a host that internally diverges is outside the scope.

### 2.5. Reduction strategy

**The normal-form strategy doesn't matter after totality observation succeeds.** Kio' is strongly normalizing (per [`prime.md`](prime.md) § 5) and confluent under its compatible β + ι reduction relation. For an arm whose evaluation observes no § 2.7 fault, every reduction strategy reaches the same residual normal form.

Totality observation is an error effect around that pure reduction relation, not another residual or rewrite rule. It follows strict call-by-value evaluation contexts: a binding initializer is evaluated before its body; the left side of a sequence before its continuation; and a computed callee and its value arguments, from left to right, before application. After their handler values have been evaluated, a known conditional or sum elimination applies only the selected closure. Constructing the unselected closure does not enter its body. An opaque sum applies both handlers under § 2.6; an opaque conditional retains both closures, which a later α- or η-equivalence probe in § 4 may apply. The first structural-recursion fault reached by those contexts is the absorbing outcome of the enclosing public evaluation or equality operation, even if a later β- or ι-step could discard the value that exposed it.

Implementations may use call-by-value, normal-order, weak-head, or a hybrid to construct a residual normal form, but a lazier normalizer must preserve the same totality observations. The Rust implementation uses one CBV-flavored walk for both jobs.

### 2.6. Symbolic case-split over an opaque sum

`__either__` carries one rule beyond the two inherited ι-rules (§ 2.1), for a scrutinee closed-term reduction never decides: an **opaque sum** — an `equiv` sum-typed parameter (§ 4.4), or any other residual that is not a known injection. The branch cannot be picked, but the result is still fully determined by each handler's action on its own branch, so instead of going stuck the evaluator residualizes symbolically:

```text
__either__(s, f_l, f_r)  →  case s { left(l) → f_l(l), right(r) → f_r(r) }   (ι-CaseSplit)

  (s an opaque residual — a free atom or a stuck term, not a __left__ /
   __right__ injection; l / r fresh opaque payload atoms, one per branch)
```

Each handler is applied to a **fresh opaque payload atom** and partial-evaluated under it; the result is the § 3 residual grammar's `case` form, carrying the scrutinee and the two branch residuals. Soundness is § 4.4's universal-parameter discipline at the value level: a well-typed handler is a total function of its payload, and a sum value is exactly one of its two injections, so each branch residual over a fresh atom characterizes the handler's action on every payload the opaque sum could carry — "for all `l`, for all `r`."

**Distributivity.** When the scrutinee is itself a symbolic case-split, `__either__` distributes into its branches rather than nesting: the outer scrutinee and payload binders are preserved, and each branch residual is re-eliminated with the same handlers — which may then fire ι-LeftEither / ι-RightEither on a branch that reduced to a known injection, or split / distribute again:

```text
__either__(case s { left(l) → v_l, right(r) → v_r }, f_l, f_r)
  →  case s { left(l)  → __either__(v_l, f_l, f_r),
              right(r) → __either__(v_r, f_l, f_r) }                      (ι-CaseDistrib)
```

Distributivity is what discharges composed eliminations over one opaque sum: in `swap ∘ swap`, the inner `swap` splits `s`, the outer `swap` distributes into the two branches, each doubly-flipped payload reduces back to its original injection by ι-LeftEither / ι-RightEither, and the resulting identity case-split collapses to `s` by sum-η (§ 4.6).

**Only `__either__` splits.** The other eliminators gain no symbolic rule. A stuck `__fst__` / `__snd__` or newtype projection loses nothing by staying stuck — projection has no branches to decide, and the stuck-projection residual is already structurally comparable (product-η in § 4.2 reads it directly). `__if_then_else__` has no analogous split either: a sum's inhabitants are closed by the language — exactly `__left__` and `__right__`, which is what makes the two-branch split exhaustive — but a `role(bool)` condition is a host-typed value whose inhabitants belong to the opaque host boundary (§ 2.2, § 2.4); the evaluator recognizes the literal tokens `.t` / `.f` and commits to nothing else.

ι-CaseSplit and ι-CaseDistrib extend the `equiv`-discharge evaluator only. The core reduction relation of [`prime.md`](prime.md) § 3 is unchanged — there, `__either__` over anything other than a known injection is simply stuck. The extension is conservative over the shared rules: where the scrutinee is a known injection, § 2.1's ι-LeftEither / ι-RightEither fire and a case-split never arises.

### 2.7. Structural-recursion totality faults

An `__structural_recur__` entry or callback edge executed by § 2.5's totality
observation contexts that cannot measure
its fuel or does not strictly descend is a totality fault, not a residual
normal form. The runner aborts that `equiv` discharge before grouping normal
forms and reports the Totality category (exit `16`). This applies equally when
the fault occurs in an evaluated value that an enclosing term discards and
when α- or η-equivalence probes a closure by applying it. A fault outcome is
never stored as an ordinary passing or failing `equiv` cache entry. The
structural descent law and diagnostics are specified in
[`elaboration.md` § 7.4](elaboration.md#74-macro-calls).

## 3. Residual normal forms

A term `e` is in **residual normal form** when no rule from § 2 applies. After reduction, the term is one of:

```text
v ::=
    ()                              (unit)
  | .t[B] | .f[B]                  (bool literal at role(bool) type B)
  | n(N_k) | r(N_k) | s(S)          (numeric / string literal at its role-bearing type)
  | λ(x₁: T₁, …, xₙ: Tₙ). e         (closure, with body residualized)
  | Λα. v                           (type abstraction over a residual)
  | __left__[T̄](v)               (sum injection with residual payload)
  | __right__[T̄](v)
  | __pair__[T̄](v₁, v₂)          (product with residual components)
  | N.mk[T̄](v)                       (newtype constructor with residual payload)
  | a                               (free atom — equiv parameter, unbound name,
                                     or host item)
  | case v_s { left(l) → v_l,       (symbolic case-split over an opaque sum
              right(r) → v_r }       v_s; l / r are fresh per-branch payload
                                     atoms — see § 2.6)
  | v_unit ; v_body                  (residual expression statement; v_unit
                                     is stuck at type .)
  | Stuck(v_callee, [v_arg₁, …])    (residual value application)
  | StuckType(v_callee, T)          (residual type application to an opaque
                                     or otherwise unknown callee)
```

A **stuck residual** carries through composition: applying a stuck callee to
further value or type arguments retains each successive stage. `StuckType` is
notation for the semantic residual, not a source-language construct.

**Stuck shapes the runner expects:** host calls applied to fully-evaluated arguments; `__if_then_else__`, `__and__`, or `__or__` whose condition is a stuck host call; `__absurd__` whose argument is a stuck host call; newtype member access against an opaque atom. These are valid residuals — the equivalence relation in § 4 compares them structurally.

## 4. Equivalence relation

Two residual normal forms `v₁` and `v₂` are **equivalent**, written `v₁ ≃ v₂`, iff they coincide up to **α + η + structural atom equality**:

### 4.1. α-equivalence (binder renaming)

`λ(x). e ≃ λ(y). e[x := y]` — closures are equal up to consistent renaming of bound parameters (and the same for `Λα. e`). The implementation uses fresh-name normalization on closure bodies before comparing.

### 4.2. η-equivalence (function pointwise equality)

```text
λ(x). f(x)  ≃  f                              (when x ∉ FV(f))
__pair__(__fst__(p), __snd__(p))  ≃  p     (η for products)
__either__(s, __left__, __right__)  ≃  s   (η for sums)
```

Any of these can be applied in either direction during NF comparison; the implementation may β/η-normalize before comparing. These η laws are part of the residual-equivalence relation, in addition to the reduction rules in § 2.

Function comparison is pointwise over the semantic domain of one value group,
not over the source binder partition used to spell that group. For a product
domain, the comparison therefore supplies one fresh opaque right-associated
product packet to both closures. A unary binder receives the packet whole,
while positional binders receive its components. This consumes exactly one
value group; later curry groups remain distinct and are compared in turn.

### 4.3. Atom equality

Numeric literal atoms compare their exact resolved host-type identities and
their checked values, independently of source spelling. Integer `010[I]`
equals `10[I]`, and integer `-0[I]` equals `0[I]`. Float atoms compare the
selected role's IEEE value, including its zero sign: decimal spellings that
round to the same value are equal, while `-0.0[F]` and `0.0[F]` differ.
See [literal admission and rounding](../language.md#literals).

Two `Atom(name)` residuals are equal iff their names are byte-identical.
Parameters and unbound identifiers have plain names. A resolved host
function has the path of its declaring module and its original name.
For example, importing `lib/io` as `q` and selecting its `read` as
`fetch` gives both `q.read` and `fetch` the identity `lib/io.read`.
Another module's `read` has a different identity.

The [evaluator](../../kio-rs/src/normalization.rs) resolves direct calls
and function values in the module that contains the expression. Inlining
changes that lookup scope to the owner of the body. The caller's lookup
tables cannot supply a missing definition in the callee. A reference in
the declaring module uses the same owner and leaf as an imported
reference. Module segments exclude both `/` and `.`, and the last dot
separates the function name. Splitting there and then at the slashes
therefore recovers every component uniquely. A binder cannot have this
qualified form. [Lean](../../verification/lean/KioPrime/Header.lean)
proves equality of component keys exactly when the path and leaf agree
(`sameHost`), preservation for two imported references under extension
(`aliases`), and local binder precedence (`shadow`).
The diagnostic and REPL renderers may use shorter local spellings after
comparison.

Two `Stuck(callee, args)` residuals are equal iff `callee₁ ≃ callee₂` and
their argument packets are pairwise equivalent. For this comparison only, a
final right-spined `__pair__` argument is the semantic packet spelling of its
flat final components: `[a, __pair__(b, c)] ≃ [a, b, c]`. A non-final pair,
an opaque argument, and a nested `Stuck` application remain structural
boundaries; in particular `[__pair__(a, b), c] ≄ [a, b, c]` and
`Stuck(Stuck(f, [a]), [b]) ≄ Stuck(f, [a, b])`.

Two `StuckType(callee, T)` residuals are equal iff their callees are equivalent
and their type arguments are definitionally equivalent, including consistent
renaming of bound type variables, kind, and exact nominal and used free-variable
identities in the lexical environment.
A residual type stage is distinct from a value stage. Thus for opaque `f`,
`f[TypeA](())` and `f[TypeB](())` do not compare equal solely by erasing the
distinct type arguments. A known body may instead reduce both applications to
the same result.

Two residual expression statements `v₁ ; body₁` and `v₂ ; body₂` are equal iff `v₁ ≃ v₂` and `body₁ ≃ body₂`. A residual expression statement is not equal to its body alone; the discarded unit result does not imply the action that produced it can be erased.

### 4.4. `equiv` parameters as fresh opaque atoms

When an `equiv` block carries value parameters `(p₁: T₁, …, pₙ: Tₙ)`, the runner binds each `pᵢ` to a fresh opaque atom `aᵢ` **shared across every arm**. Reduction in arm `j` may produce residuals containing `aᵢ`; comparison across arms (§ 4.3) then equates references to the same parameter from different arms.

Type parameters also denote arbitrary types consistently across the arms.
When comparing polymorphic functions, the shared generic probe represents an
arbitrary instantiation; it is not a genuine rigid type variable supplied by a
particular caller, nor a concrete type selected for observation. A comparison
must not assume a type-sensitive observation has the outcome for one chosen
instantiation. An observation whose result requires choosing that arbitrary
type remains residual; operations needing only determined outer structure may
still reduce. An observation that needs an unresolved inference goal still
raises the existing uncatchable missing-information error. Explicit concrete
instantiations of known bodies substitute their actual types before evaluation.

The "shared across arms" rule is what makes parametric `equiv` express a universal claim: the arms are claimed equal *for every instantiation* of the parameters. The runner discharges the universal quantification by reasoning about the bound names symbolically — the same atom in different arms compares equal, which is the symbolic-evaluation reading of "for all `aᵢ`."

### 4.5. Inequivalence cases

The relation rejects the following:

- Different head atoms: `Atom("foo") ≄ Atom("bar")`.
- Different application skeletons after final product-packet canonicalization:
  `Stuck(f, [p]) ≄ Stuck(f, [a, b])` for opaque `p`;
  `Stuck(f, [a]) ≄ Stuck(g, [a])` (different head).
- Different retained type arguments: `StuckType(f, TypeA) ≄ StuckType(f, TypeB)` when the types are not definitionally equivalent.
- Different sequence skeletons: `Stuck(f, []) ; Stuck(g, []) ≄ Stuck(g, [])` (extra stuck action).
- Different injected branches: `__left__(v) ≄ __right__(w)`; `__left__(v) ≄ __left__(w)` when `v ≄ w`.
- Different nominal heads: `N.mk(v) ≄ M.mk(w)` when `N ≠ M`. Each nominal identity has one constructor, `mk`.
- Literals that disagree: `.t ≄ .f`; `42[I32] ≄ 7[I32]`; `42[I32] ≄ 42[I64]` (same digits, distinct exact host-type annotations).

### 4.6. Symbolic case-split equivalence

A symbolic case-split (§ 2.6) is compared **structurally up to consistent renaming of its fresh payload atoms** — the same fresh-binder discipline α-equivalence (§ 4.1) uses for closures:

```text
case s₁ { left(l₁) → b_l₁, right(r₁) → b_r₁ }  ≃  case s₂ { left(l₂) → b_l₂, right(r₂) → b_r₂ }
  iff   s₁ ≃ s₂
   and  b_l₁ ≃ b_l₂[l₂ := l₁]      (left branches, payload atoms identified)
   and  b_r₁ ≃ b_r₂[r₂ := r₁]      (right branches, payload atoms identified)
```

Two case-splits over the same opaque sum are equal iff they act identically on each branch — the value-level reading of "for all `l`, for all `r`." This is what discharges parametric `equiv` laws over opaque sums.

**Interaction with sum-η (§ 4.2).** The sum-η law generalizes to a case-split: an **identity case-split** — one that re-injects each branch's payload unchanged — collapses back to its scrutinee:

```text
case s { left(l) → __left__(l), right(r) → __right__(r) }  ≃  s
```

This is the η for sums in its residual-form guise: `__either__(s, __left__, __right__) ≃ s` (§ 4.2) is exactly the case-split that does nothing. Combined with the distributivity rule of § 2.6, it discharges involution-style laws (`swap ∘ swap ≃ id`): the nested eliminations distribute into the branches, each branch double-flips to its original injection, and the resulting identity case-split collapses to `s`.

**Inequivalence.** A non-identity case-split is *not* equal to its scrutinee: `case s { left(l) → __right__(l), right(r) → __left__(r) }` (a single `swap`, on a sum `A | A` where the result type-checks) keeps the branches flipped and so `≄ s`. The branch-by-branch comparison is what distinguishes it.

## 5. Worked examples

### 5.1. Pass — same NF

```kio
equiv id_unit_eq {
  (.(x) { x })(());
  ()
}
```

Both arms reduce to `()`. NF-equivalent. ✓

### 5.2. Pass — η-equivalence

```kio
equiv eta[A][B](f: A -> B) {
  .(x: A) { f(x) };
  f
}
```

The parameter `f` denotes the same fresh opaque atom in both arms. Each arm
synthesizes `A -> B`; the lambda's written `x: A` annotation supplies its
parameter type without relying on the other arm. Pointwise comparison applies
both functions to the same fresh argument atom, yielding `Stuck(f, [x])` on
each side. Thus `λx. f(x) ≃ f`; a bare `f` is not an empty application
`Stuck(f, [])`. ✓

### 5.3. Fail — different stuck shapes

```kio
equiv neq_stuck[A](f: . -> A, g: . -> A) {
  f(());
  g(())
}
```

Both arms are stuck residuals; the heads differ (`f` vs `g`). Inequivalent. ✗

### 5.4. Pass — parametric equiv with shared atoms

```kio
equiv id_with_arg[A](v: A) {
  v;
  (.(x) { x })(v)
}
```

The runner binds `v` to a fresh atom `a₀` (shared across both arms). Arm 1 reduces to `Atom(a₀)`; arm 2 reduces to `(.(x). x)(a₀)` → `a₀` by β. NF-equivalent. ✓

### 5.5. Fail — parametric equiv that distinguishes positions

```kio
equiv distinct[A](v: A, w: A) {
  v;
  w
}
```

`v` binds to atom `a₀`; `w` binds to atom `a₁`. Arm 1 = `a₀`, arm 2 = `a₁`. Different atoms, inequivalent. ✗ — the equiv claim is that *every* `(v, w)` pair makes the arms equal, so a counterexample with `v ≠ w` defeats it.

### 5.6. Stuck `__if_then_else__` on an opaque condition

```kio
import macros/control {macro if}
import macros/types {type Bool}

equiv stuck_if_eq(c: Bool) {
  if(c) { foo() } else { bar() };
  if(c) { foo() } else { bar() }
}
```

The condition `c` binds to an atom `a₀`, so `__if_then_else__` cannot choose a branch. Both arms have the same normal form. The calls to `foo` and `bar` each take Unit, even though their argument lists look empty.

```text
Stuck(__if_then_else__, [a₀, λ_. Stuck(foo, [()]), λ_. Stuck(bar, [()])])
```

By contrast:

```kio
equiv stuck_if_ne(c: Bool) {
  if(c) { foo() } else { bar() };
  if(c) { foo() } else { baz() }
}
```

The else arms differ. One calls `bar` with Unit and the other calls `baz` with Unit, so the two expressions are inequivalent.

### 5.7. Checking the partition and packet rules

[Lean](../../verification/lean/KioSurface/Equiv.lean) models the
representative loop in [the test command](../../kio-rs/src/cmd/test.rs).
Suppose comparison always returns a Boolean, true exactly when the keys agree.
The key names an equivalence class and need never be computed. On inserting
an arm, the loop extends the first matching class or appends a new class.
Induction over the arms gives the classes in order of first occurrence
(`groups`). Their keys are distinct and each member list is the original
input filtered by that key, including the original indices (`partition`).
For nonempty input, a single class is equivalent to agreement of every arm
with the first (`pass`).

Comparison may evaluate a closure. When all earlier representatives give
a mismatch and the next comparison raises a fault, the loop returns that
fault without consulting later representatives or arms (`first_error`).
This result requires no assumption about keys.

[Discharge](../../verification/lean/KioSurface/Discharge.lean) takes an
evaluation result for each arm. The first error in source order determines
both the fault and the arm to report, even if comparing earlier values
would itself have failed (`fault_first`). If every arm evaluates, the
grouping loop receives those values with their original indices. After
any successful prefix, its first comparison fault belongs to the whole
claim (`comparison`). A successful discharge gives exactly the groups of
that loop (`success`).

The compiler comparison forces a failing recursive call either while
evaluating an arm or inside a closure during comparison. Unit and pair
arguments give distinct measures. For all pairs and triples drawn from
these four failures and a successful closure, it checks the verdict or
the precise error site and measures against Lean.

For stuck applications, `read` expresses the unread packet at every state
of the [argument cursor](../../kio-rs/src/normalization/execution/comparison.rs).
A step consumes exactly one component. The length of the unread packet
proves termination. Every complete walk therefore gives precisely the
sequence in §4.3, even when an earlier argument or a left component is
itself a pair. Component comparison is a separate operation.

[The comparison driver](../../verification/lean/frontends/equiv.rs)
compiles the extracted Rust loop and cursor against test values. It checks
the exact source indices, injected comparison faults and argument streams
against Lean. The model takes residual values as given. Its grouping
theorem depends on the equivalence relation provided to the loop.

There is one more step when comparing functions. A fresh input from §4.2
can stand for a whole product. One closure might forward that input to
`f`, while another passes its two projections to `f`. The second cursor
then has a component left when the first reaches the end. If the shorter
cursor ended with the fresh input or a projection of it, compare its
first projection now and leave the second for the next step. Product η
justifies this split. Each step consumes a component of the longer
packet, so the maximum remaining length decreases. Only the fresh input
and its projections can stand for these components. An opaque argument
supplied by the claim stays opaque under §4.3.

This argument concerns how the compiler uses the two cursors together.
The Lean cursor theorem covers each stream separately. The compiler
comparison checks every ordering of three equivalent functions and
includes controls with exchanged arguments and opaque products.

### 5.8. Symbolic branches and payload identity

[Lean](../../verification/lean/KioSurface/Residual.lean) gives two arguments.
In the first, each possible interpretation of the opaque inputs determines
a world. A split records the scrutinee as a function of that world and
its two branches as functions of their respective payloads. Interpret
a split by following the selected branch. Structural induction shows
that distributing an elimination into both branches gives the same
observation in every world as eliminating the interpreted result
(`eliminated`). This includes any number of nested splits.

Reinjecting the original payload on each side returns the original
scrutinee (`sum_eta`). Swapping twice reconstructs the entire decision
tree. Swapping just once changes the tag for every interpretation,
even with a shared payload type. For products, agreement of the two
projection bases in every world suffices to reconstruct the first base.
This explains why the Rust evaluator checks the bases in a separate
comparison scope before contracting the pair.

A closure can capture the opaque argument supplied to an enclosing
closure. Every type or value probe advances one counter for the whole
comparison, including probes while checking a contraction inside one
operand. Thus extending a scope preserves all earlier probe identities.
Branch maps in such a comparison start empty because both bases come
from the same operand. A fresh branch name still denotes itself until a
nested comparison binds it. Removing the maps leaves the counter advanced.

For a product, the evaluator first checks for two projections of equivalent
bases. If a component is itself expanded, it can hide its projection.
When a pair remains opposite a neutral value, §4.2 permits expanding the
neutral side into its projections. The next comparisons are on the two
components, so this expansion cannot immediately undo itself. For a sum,
both tags must match and comparison must identify each payload with its
own branch atom. By congruence these two checks give the premises of
`sum_eta` even for expanded payloads. They descend into the branch payloads.
Neither operation changes where §4.3 splits a final argument packet.

The second argument concerns residual syntax after reduction. Represent
a case by a tagged combination of its scrutinee and its two independently
bound branch bodies. Retain the constructor and side tags. Give free
atoms and bound names disjoint identities. Canonicalization numbers a
binder by its nesting depth. The comparison algorithm instead allocates
a new shared number for each pair of binders visited. The right sibling
inherits the counter reached by the left sibling and the original maps.

The invariant relates the two pairs of maps by the atom equalities they
induce, with all allocated levels below the respective counters. It
survives shadowing, extension and restoration, including when a comparison
stops at the first mismatch. The comparison therefore succeeds exactly
when the canonical trees agree (`alpha`, `canonical`). Using these trees
as keys in §5.7 proves the one-class criterion for this representation
(`alpha_classes`). Equal interpretations alone do not imply equal trees.

[The executable comparison](../../verification/lean/native/comparison.rs)
extracts the Rust operations for entering and restoring a branch, orienting
the maps and comparing atom names. A driver supplies the tree traversal
and checks both the result and remaining state, including exchanges of the
operands under a binder. The full compiler independently checks the two
swap laws, products with equal and different bases, and nested binders
with renamed or captured payloads. It also compares closure captures
before and after adding an unused binder, nested reconstructions of
products and sums, and an opaque packet against its separate fields.
The syntactic argument assumes the
correct residual tags, fresh private names and prior reduction of closure
probes. It does not equate arbitrary host functions by executing them.

## 6. References

- [`prime.md`](prime.md) — Kio' typing rules, reduction, type safety, SN, decidability. The reduction rules in § 3 of this page reuse the rules from `prime.md` § 3.
- The `equiv` discharge sees the **elaborated** calls — the typer substitutes every macro call (the reference coercion palettes, `match`, `derive`) at the `Lowered → Prime` boundary, so only the ordinary intrinsic glue they expand to reaches the partial evaluator. The per-library soundness arguments for those expansions live with the executable POC ([`../../docs/poc/macros.md`](../../docs/poc/macros.md), [`../../docs/poc/optics.md`](../../docs/poc/optics.md)), not in this formal directory.
- Pierce 2002, *Types and Programming Languages*, chapters 11, 20, and 23 — background on products and sums, iso-recursive types, and System F, respectively. The Kio-specific reduction and residual-equivalence rules are stated on this page and in `prime.md`; the textbook is not a proof of their combined implementation.
