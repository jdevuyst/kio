# Kio' formal semantics

Companion to the prose page [`../prime.md`](../prime.md). This page pins down the typing rules, reduction relation, and meta-theorem statements that the prose claims, in inference-rule notation. The level of detail is "a careful PLT reader can reconstruct every step." Proof sketches are inlined; full machine-checked development is out of scope.

This page formalizes **Kio'** — the small core and the input to its standalone
checker. Surface forms are not formalized here. The full Kio front-end removes
them before codegen through:

- Early surface-language passes for forms that do not need completed typing:
  operator folding; desugaring of tuple literals, recursive-call
  syntax, literal aliases, and `.stem. { ... }` placeholder lambdas; and label elaboration.
- Full-Kio typing plus Lowered → Prime substitution for inferred
  annotations and call arguments, UFCS normalization, and imported
  macro calls, including their generic trailing-block projections. An `equiv` item survives through Lowered but substitution drops
  it, so it does not enter the Prime package used for code generation. The
  reference source-to-target coercion palettes, `if`, `scope`, `do`,
  `match`, and `derive` are
  user-defined Kio libraries whose
  implementations execute at compile time. Their per-form semantics live with
  the executable POC they ship in (see [`../../docs/poc/macros.md`](../../docs/poc/macros.md)
  and [`../../docs/poc/optics.md`](../../docs/poc/optics.md)); the common call
  mechanism is in [`../language.md` § Macros are imported, not ambient](../language.md#macros-are-imported-not-ambient).

`kio test` is a separate consumer of the checked Lowered package. It retains
`equiv` items and first validates the ordinary substituted Prime package. From
the same checked package and completion records it also builds an independently
resolved Kio'-shaped evaluator artifact, substitutes each checked `equiv` arm
into that evaluator phase, and compares the resulting normal forms with the
partial evaluator specified in [`equiv.md`](equiv.md). This test-only route does
not make `equiv` part of the frontend-to-codegen Prime artifact.

Substitution produces a Kio'-shaped package, and the standalone Kio' checker
validates it before codegen. The term grammar below is the abstract,
post-completion core used by the typing judgments. Raw Kio' source may omit a
whole lambda value-parameter annotation: an expected function type, or the
independently synthesized arguments when the literal is a direct callee,
complete it before T-Lam. Kio' has no `_` type-placeholder spelling, and a
checked or emitted artifact contains the concrete annotation.

A macro declaration's `impl` or `impl(fills)` mode belongs entirely to
that surface-to-core bridge. So do the compile-time carriers `__Comptime__`,
`__Type__`, `__Checked_term__`, and, for `impl(fills)`, `__Fill_ctx__`, along
with fill transcripts, provisional checked recipes, and the `__comptime__`
helper environment. The bridge consumes them and substitutes one completed
checked term before this grammar applies. No syntax, typing premise, reduction
rule, or phase privilege is added to Kio'; the completed term must
independently satisfy the judgments below.

## 1. Syntax

### 1.1. Types

```text
Type ::=
    α                          (type variable)
  | .                         (unit type)
  | !                          (bottom type)
  | T → U                      (function type)
  | T & U                      (anonymous product)
  | T | U                      (anonymous sum)
  | ∀α. T                      (universal quantifier; the surface
                                  type-expression spelling is `[α] T`)
  | ∃α. T                      (existential quantifier; surface
                                  newtype declarations introduce it
                                  with trailing `<α>` binders)
  | H[T₁]...[Tₙ]             (type application: H is a named type head N
                                  or a higher-kinded variable α)
```

Every binary type connective (`→`, `&`, `|`) is binary in Kio'; n-ary surface sugar (`A & B & C`, `A | B | C`) right-associates and has been desugared.

Type variables carry their declared kinds; applications obey
[`../grammar.md` § Kind grammar](../grammar.md#kind-grammar). The displayed
`∃` is notation for a newtype's existential payload, not a standalone source
type expression. Concrete declarations introduce those witnesses with `<U>`
binders, and values cross the nominal boundary through its constructor and
CPS projector (§ 2.4).

A **named type** `N` is one of:

- A nominal `type` declaration head, parameterized over zero or more `α`s, with a payload `Payload[α₁]...[αₙ]`. Its payload may refer to its own head only when the declaration is written `rec type { N: ... }`, or to sibling heads when it is a member of a written `rec { ... }` type group. The head carries two members: a constructor `N.mk` and a projector `N.get` (see § 3).
- A transparent `type` alias head, parameterized over zero or more `α`s. A reference supplies exactly one argument per declared parameter; a bare or undersaturated parametric alias is ill-formed and cannot retain residual alias binders. Exact-arity references substitute their arguments and unfold the body structurally for type formation and equality. An alias introduces neither a nominal boundary nor a term-level constructor or reduction rule. When every edge of an alias chain is instead the fully saturated positional application of its next head, with the same binder kinds, the alias may qualify the terminal `newtype`'s existing constructor and projector; it does not mint members of its own. A singleton recursive alias is not admitted; an alias may participate in a mutual group only when every cycle reaches a sibling nominal head and the alias-only subgraph is acyclic.
- A `host type` declaration head. A roleless host type may have zero or more kind-`*` parameters; a role-bearing host type is nullary. It is an opaque nominal identity: neither typing nor reduction introspects a host representation (see § 1.2).

### 1.2. Terms

```text
e ::=
    x                          (variable)
  | ()                        (unit value)
  | .t[B] | .f[B]             (Bool literals; the annotation B must
                                  be a role(bool) type in scope)
  | n[N_k]                     (integer literal at type N_k;
                                  N_k must carry role(k) for some
                                  k ∈ {i8, ..., u128})
  | r[N_k]                     (float literal at type N_k; N_k
                                  must carry role(k) for some
                                  k ∈ {f32, f64})
  | s[S]                       (string literal at type S; S
                                  must carry role(str))
  | λ(x₁: T₁, ..., xₙ: Tₙ). e  (value abstraction — a written value group)
  | Λα. e                      (one-binder type abstraction — a written
                                  type-parameter binder)
  | e[T]                      (one explicit type instantiation)
  | e(e₁, ..., eₙ)            (one product-domain value application)
  | { stmt ; ... ; stmt ; e }  (block — zero or more statements
                                  followed by a final expression;
                                  block's value is e, block's type
                                  is e's type)
  | let x = e₁ ; e₂            (statement-form local binding; `let`
                                  has no annotation slot. `e₂` is
                                  the rest of the enclosing block.
                                  Notation here desugars to the
                                  nested-binding shape used in T-Let.)
  | e₁ ; e₂                    (statement-form expression statement;
                                  e₁ must have type ., and e₂ is
                                  the rest of the enclosing block)
  | N.mk | N.get                  (constructor / projector member of
                                  a terminal `newtype`, optionally
                                  qualified through an identity alias)
  | __left__ | __right__ | __either__
  | __pair__ | __fst__ | __snd__
  | __if_then_else__ | __and__ | __or__ | __absurd__
                                (the reserved intrinsic identifiers,
                                  brought into source scope by
                                  `import __intrinsics__;`)
  | h                          (host item — opaque)
```

The grammar elides the `mod` / `import` boilerplate and the public-private contour. From the typer's perspective, a Kio' module is a sequence of top-level `fn` / `type` / `rec type` / `rec { ... }` / `host type` / `host fn` declarations processed top-to-bottom under [order-sensitive visibility](../prime.md#order-sensitive-visibility). A `host type` / `host fn` is an opaque, signature-only declaration: it adds a name to scope (a `host type` as an opaque nominal type, a `host fn` as a value of its declared type — the `h` term above) but has no body to type-check. The typer checks that its signature types are well-formed, that every `host type` parameter has kind `*`, and that a role-bearing `host type` has arity zero; type parameters are admitted only on a roleless host type.

### 1.3. Top-level declarations

This is a schematic declaration inventory, not a second concrete grammar.
`[ᾱ]` abbreviates the declared universal binder groups (with their kinds),
and `<β̄>` abbreviates a possibly empty run of existential binders; neither
abbreviation changes the source spellings in [`../grammar.md`](../grammar.md).
The visibility notation `pub?` also stands for the admitted scoped form.
Host declarations use the signature-only forms described in § 1.2.

```text
SigGroup ::=
    [α]                        (one type-binder group)
  | (x₁: T₁, ...)             (value-parameter group)

TopDecl ::=
    pub? pure? fn x SigGroup+ (-> R)? { e }
  | pub? type N[ᾱ] = T;
  | pub? type { N[ᾱ] <β̄> : Payload { pub? mk; pub? get; }; }
  | pub? rec type { N[ᾱ] <β̄> : Payload { pub? mk; pub? get; }; }
  | rec { RecTypeDecl RecTypeDecl+ }

RecTypeDecl ::=
    pub? type N[ᾱ] = T;
  | pub? type { N[ᾱ] <β̄> : Payload { pub? mk; pub? get; }; }
```

Every newtype has both members; their order is immaterial. Only their
visibility markers are optional. Universal binders parameterize the nominal
type; existential binders scope over the payload without adding nominal
parameters.

Within one value-parameter group, require distinct names for its
bindings. A discard `_` introduces no binding. Check each group
independently, so later groups may shadow earlier ones.

Elaborating the ordered signature groups is a right fold: each type binder
contributes one nested `Λ`, and each value-parameter group contributes one
product-domain `λ`. Hence `[A][B](x: P)` denotes `ΛA. ΛB. λ(x: P). e`,
while `[A](x: P)[B](y: Q)` denotes
`ΛA. λ(x: P). ΛB. λ(y: Q). e`. Type binders are neither aggregated nor
hoisted across a value group, and value groups are not flattened across an
intervening type binder.

The sequence need not contain a value group: `[A][B]` denotes
`ΛA. ΛB. e`, with type `∀A. ∀B. R` when the body has type `R`.
A written `[A]()` instead denotes `ΛA. λ(u: .). e`, with type
`∀A. . → R`; the empty value group is not omitted, nor synthesized for the
type-only form. Both named declarations and dot-led lambdas use this fold,
and their complete types must satisfy the same kind rules. The ordinary
term rules for `Λ` and type application govern evaluation: constructing or
referring to the abstraction does not evaluate its body. A declaration or
dot-led lambda with no signature group is not a source form.

The `(-> R)?` annotation on `fn` is the one optional type position; an absent annotation defaults to `R = .`. Every other position is mandatory or grammatically disallowed.

The presentation puts `pub` before `pure`; concrete syntax accepts either order and formats as `pub pure fn`. `pure` is admitted only on the ordinary `fn` alternative. It is not a modifier on either type alternative, a host declaration, or a surface declaration that later elaborates to Kio'.

`fn` has no recursion: by order-sensitive visibility, the name `x` is not in scope inside its own body, and forward references to later declarations are equally out of scope. Recursive type references exist only in the two written recursive-data scopes below.

### 1.4. Explicit recursive scopes and the newtype boundary

A `rec type { N: ... }` declaration checks its payload under the incoming context extended by exactly `N`'s head. A `rec { D₁ ... Dₙ }` group first extends the incoming context with every member head, then checks every member body in that shared context. When the scope closes, its heads extend the ordinary source-ordered context for following declarations. An unmarked nominal or alias declaration is checked before its own head extends the context and sees no later head.

Let `G(D̄)` be the directed graph whose vertices are the heads written in a type group and whose edges are exact type references between those heads, after transparent-alias paths are followed. A group is well formed only when it has at least two members and `G(D̄)` is one cyclic strongly connected component. The alias-induced subgraph is acyclic, so every cycle crosses a `newtype` head. A one-member, acyclic, multi-component, helper-containing, or alias-only group is rejected. For `rec type { N: ... }`, the payload must contain a path back to `N`; otherwise the marker is redundant.

Each nominal declaration is an **iso-recursive boundary** — from the typing rules' perspective, `N[α]` is **not** equal to its one-step unfold `Payload[α]`. Crossing the boundary in values uses the newtype's declared constructor and projector explicitly. Transparent group-member aliases only provide finite paths to those nominal knots.

**Recursive-component positivity.** The check called strict positivity in the prose contract uses the composed-variance rule of § 2.5: every recursive use site must have variance `+` or `0` from the payload root. An arrow domain reverses variance, so two reversals compose to `+`; the rule is not a blanket prohibition on occurrences beneath an arrow domain. The check includes paths through transparent group-member aliases and composes through nested newtype parameters over the complete written component.

## 2. Typing

### 2.1. Judgments

```text
Γ ⊢ e : T              term e has type T under context Γ
Γ ⊢ T type             T is a well-formed type under Γ
⊢ M ok                 module M is well-formed
```

Contexts `Γ` carry both type and value bindings:

```text
Γ ::= · | Γ, α | Γ, x : T | Γ, N[α₁]...[αₙ] := …
```

Module checking additionally carries a finite declaration map `Π` from each resolved top-level value identity in scope to one of `pure-fn`, `ordinary-fn`, `host-fn`, `intrinsic`, or `newtype-member`. Local term binders are deliberately absent from `Π`: the function-purity rule constrains declaration references, not values received through parameters or `let` bindings.

The newtype-binding form `N[α₁]...[αₙ] := { payload: Payload, constructor: mk, projector: get }` records the `newtype`'s shape so the constructor / projector typing rules can reach it. An ordinary declaration adds it after its payload is checked; a recursive singleton or group predeclares the applicable head set as described in § 1.4 and completes each binding after checking the bodies.

### 2.2. Term typing rules

Variables, units, and literals:

```text
─────────────────  T-Var
Γ, x : T ⊢ x : T

──────────────  T-Unit
Γ ⊢ () : .

(B is a role(bool) type in Γ)
───────────────────────────────────  T-True
Γ ⊢ .t[B] : B

(B is a role(bool) type in Γ)
───────────────────────────────────  T-False
Γ ⊢ .f[B] : B

(N_k is a role(k) type in Γ; k ∈ {i8, ..., u128}; n fits k)
─────────────────────────────────────────────────────────────────  T-Int
Γ ⊢ n[N_k] : N_k

(N_k is a role(k) type in Γ; k ∈ {f32, f64}; round_k(r) is finite)
───────────────────────────────────────────────────  T-Float
Γ ⊢ r[N_k] : N_k

(S is a role(str) type in Γ)
──────────────────────────────────  T-Str
Γ ⊢ s[S] : S
```

Each literal carries its host-type annotation as a syntactic slot of the term — Kio' admits no unannotated-literal form (see [`../grammar.md` § Kio' grammar](../grammar.md#kio-grammar)). Its annotation must match the literal's lexical shape via the role-admission relation in [`../language.md` § Literals](../language.md#literals). Integer values must lie in the role's signed or unsigned range; integer negative zero denotes zero. `round_k` rounds the exact decimal directly to IEEE binary32 or binary64 using round to nearest, ties to even, preserving subnormals and signed zero, including underflow to signed zero. Type-checking is local: there is no context-driven resolution, no candidate pool, no unification. The surface language's concrete contextual inference rule (see [`../language.md` § Literals](../language.md#literals)) elaborates every unannotated literal to one of the annotated forms above before the program reaches Kio'; that elaboration is part of the surface→Kio' bridge described in [`elaboration.md` § 7.1](elaboration.md#71-unit-literals-and-absurd), not part of the Kio' core. Standalone Kio' checking independently validates the numeric premises.

`let` and functions:

```text
Γ ⊢ e₁ : T₁    Γ, x : T₁ ⊢ e₂ : T₂
────────────────────────────────────  T-Let
Γ ⊢ let x = e₁ ; e₂ : T₂

Γ ⊢ e₁ : .    Γ ⊢ e₂ : T₂
──────────────────────────  T-Seq
Γ ⊢ e₁ ; e₂ : T₂

Γ ⊢ T₁ type    ...    Γ ⊢ Tₙ type
Γ, x₁ : T₁, ..., xₙ : Tₙ ⊢ e : R
─────────────────────────────────────────────────  T-Lam
Γ ⊢ λ(x₁: T₁, ..., xₙ: Tₙ). e : (T₁, ..., Tₙ) → R

Γ, α ⊢ e : T
──────────────────  T-TLam
Γ ⊢ Λα. e : ∀α. T
```

Type instantiation and value application have separate written stages.
The rules use one-binder instantiation and one product-domain application:

```text
Γ ⊢ e : ∀α. T    Γ ⊢ U type
─────────────────────────────  T-TApp
Γ ⊢ e[U] : T[α := U]

Γ ⊢ e : (T₁, ..., Tₙ) → R    Γ ⊢ aᵢ : Tᵢ  (1 ≤ i ≤ n)
───────────────────────────────────────────────────────  T-App
Γ ⊢ e(a₁, ..., aₙ) : R
```

Each source bracket supplies one type and invokes T-TApp once.
`e[U₁]...[Uₘ](a₁, ..., aₙ)` preserves those explicit stages in the core.
A bracketed vector such as `[Ū]` or `[T̄]` in the rules below abbreviates
that sequence, never one comma-separated source bracket.
Each written type or binder group contains one entry. Comma lists and empty
groups are rejected, rather than silently split during formatting.
Each value group invokes T-App exactly once. Products use the ordinary
right-associated structure, so `e(a,b)` and `e((a,b))` agree; neither can
consume a returned Function without another written group.

T-TApp never implies T-App. For `nil : ∀α. Unit → List[α]`,
`nil[A]` has type `Unit → List[A]`; saturation writes `nil[A](())` or
`nil[A]()`. The written term and its explicit type are the whole authority.
Declaration grouping, provenance and private ABI metadata cannot add an
application, and structural equality cannot move T-App across T-TApp.

For the explicit fragment, the Lean theorem `specialize_iff` checks the complete
residual type after any sequence of type arguments. For example, in a caller
that binds `Y`, specializing `[X][Y] (X & Y) -> X` at the caller's `Y` gives
`[Z] (Y & Z) -> Y`. Renaming the remaining binder makes the two scopes visible.
[Checked substitution rules](../../verification/lean/KioPrime/Types.lean)

T-Lam requires concrete parameter types at the point where it checks the
lambda body. Ordinary bidirectional checking may recover an absent annotation
from an expected function type at the lambda's position, in both Kio and Kio'.
One application-local route is distinct: when a lambda literal is the direct
callee, an absent value-parameter annotation may take the independently
synthesized type of its corresponding argument at that same node. The
application follows Kio''s ordinary slot and product-packing rules, completes
the lambda, and then applies T-Lam and T-App to that concrete term. A Kio' value
application likewise consumes only its one Function layer.

Neither route inspects the lambda body to infer a parameter, crosses a `let` or
another application node, or infers an omitted universal call argument.
Surface `_` syntax does not belong to Kio'; a Surface `_` resolved by either
route is emitted as its concrete annotation. The complete elaboration rule is
in [`elaboration.md` § Function application](elaboration.md#5-function-application).

### 2.3. `newtype` constructor and projector

Given an explicit nominal declaration:

```text
type { N[α₁]...[αₘ]: Payload[α] { mk; get; }; };
```

the constructor `N.mk` and projector `N.get` are typed by:

```text
(N[α₁]...[αₘ] := { payload: Payload, constructor: mk, projector: get } in Γ)
─────────────────────────────────────────────────────────────────────────  T-NewtypeC
Γ ⊢ N.mk : ∀α₁ ... αₘ. (Payload[α]) → N[α₁]...[αₘ]

(N[α₁]...[αₘ] := { payload: Payload, constructor: mk, projector: get } in Γ)
─────────────────────────────────────────────────────────────────────────  T-NewtypeP
Γ ⊢ N.get : ∀α₁ ... αₘ. (N[α₁]...[αₘ]) → Payload[α]
```

These displayed schemes are for a newtype without existential binders. With
existential payload binders `β̄`, its constructor instead has scheme
`∀ᾱ. ∀β̄. Payload[ᾱ][β̄] → N[ᾱ]`: construction supplies the witnesses,
but they do not appear in the result nominal. Its projector has the CPS
scheme in § 2.4, not the direct-return T-NewtypeP scheme above.

The `Payload[α]` may mention only type heads in its lexical context: earlier declarations and imports, plus the exact head set of an enclosing explicit recursive singleton or group. Each newtype's nominal name is itself an iso-recursive boundary, so `N[α]` ↔ `Payload[α]` is **not** equated by the typing rules. To cross the boundary in values, apply the constructor / projector explicitly (T-App on `N.mk` or `N.get`). The reduction relation (§ 3) makes wrap-then-unwrap reduce, formalizing the iso-recursive law at the value level.

Write `A ⇝id N` when an in-scope alias `A` reaches nominal `N` through a
finite chain in which every declaration has the same binder kinds and every
body is the fully saturated positional application of the next head:
`A[α₁]…[αₘ] = B[α₁]…[αₘ]`. Cycles, missing targets, partial applications,
reordered arguments, and structural or otherwise transformed bodies do not
establish this relation. If `A ⇝id N`, `A.mk` and `A.get` are alternate qualified
paths to the exact terms `N.mk` and `N.get`, with the schemes above. The alias
head must be visible at the written source position and the terminal member
must independently be visible from that use site. The head occurrence retains
`A`'s declaration identity while the member occurrence retains the terminal
member's identity. No constructor, projector, nominal boundary, or reduction
rule belongs to `A`; reduction remains the terminal newtype's rule.

### 2.4. Intrinsic typing

The intrinsics are typed by their schemes (the same schemes that appear in [`../prime.md`](../prime.md) § Value construction and elimination):

```text
__left__       : ∀α. ∀β. α → (α | β)
__right__      : ∀α. ∀β. β → (α | β)
__either__        : ∀α. ∀β. ∀γ. (α | β, α → γ, β → γ) → γ
__pair__       : ∀α. ∀β. (α, β) → α & β
__fst__           : ∀α. ∀β. (α & β) → α
__snd__           : ∀α. ∀β. (α & β) → β
__if_then_else__[B] : ∀α. (B, . → α, . → α) → α   (B concrete; role(B) = bool)
__and__[B]        : (B, . → B) → B               (B concrete; role(B) = bool)
__or__[B]         : (B, . → B) → B               (B concrete; role(B) = bool)
__absurd__        : ∀α. ! → α
```

`__if_then_else__`, `__and__`, and `__or__` first check a Boolean specialization `B`. The type must
normalize to one concrete `role(bool)` host identity written in the explicit
Boolean type argument. Surface
inference must materialize that argument before this boundary. A rigid generic
binder does not prove that role and is rejected. This is a checked intrinsic
prefix, not an inferred role constraint. After specialization, each is an
ordinary value. The conditional retains its `∀α` result binder; AND and OR
return the specialized Boolean carrier itself. Unresolved
Boolean specialization is a type error; no visible-role search supplies it.
The literal rules T-True / T-False independently validate their concrete
annotations. The same rules hold on freshly parsed artifacts.

`__absurd__` is well-typed at every `α`; it is sound because the bottom type `!` has no introduction form (see § 4 — Type safety), so its precondition can never be discharged at runtime.

After each Boolean intrinsic's checked prefix, each remaining
intrinsic scheme is an ordinary System F polymorphic constant: its `∀α`
binders range over arbitrary types, and calls use the standard `apply_scheme`
with positional substitution. The concrete Boolean role check precedes that
ordinary scheme; it does not constrain a generic `α`.

**Existentials live inside nominal declarations.** Kio' has no separate existential introduction or elimination intrinsic. The nominal declaration’s existential binder run (see § 1.3 and [`../prime.md` § Existential introduction and elimination](../prime.md#existential-introduction-and-elimination)) is the only existential-introducing construct; the newtype's CPS projector

```text
N.get : ∀α₁ … αₘ. (N[α₁]…[αₘ]) → ∀ρ. (∀β₁ … βₙ. (Payload[α][β]) → ρ) → ρ
```

is the only elimination form. The continuation's `∀β₁ … βₙ.` binders are System F universals scoping the existential witnesses — the body type cannot leak into `ρ` by ordinary scope rules, so no separate skolemization machinery is needed.

### 2.5. Strict positivity

The [variance and positivity proofs](variance-positivity.md) check the finite parameter analysis, the recursive-occurrence test and its semantic monotonicity conclusion on resolved payloads.

Strict positivity is stated as a side condition on nominal declarations. Let `αᵢ` be the i-th type-parameter of a parametric nominal `N[α₁]...[αₘ]`. The **variance** of `αᵢ` in `N`'s payload is computed by mutual fixpoint over the finite set of nominal declarations reachable through written type references:

```text
Variance v ::=  0       (parameter is unused / phantom)
             |  +       (covariant)
             |  −       (contravariant)
             |  *       (invariant)

Composition (descending into nested positions, sign-multiplication-style):
  0 ∘ v = v ∘ 0 = 0
  * ∘ v = v ∘ * = *    when v ≠ 0
  + ∘ + = +
  + ∘ − = − ∘ + = −
  − ∘ − = +

Join (combining variances when a parameter appears in multiple positions):
  0 ∨ v     = v
  v ∨ v     = v
  + ∨ −     = *
  * ∨ v     = *
```

The **variance environment** `V` maps each reachable parametric `newtype` plus the slot index to a variance. `V` is computed by the monotone fixpoint:

1. Initialize every parameter to `0`.
2. For each parametric `newtype` `N[α₁]...[αₘ] : Payload[α]`, walk `Payload[α]` computing the join over all occurrences of each `αᵢ`, composing with the variance of each enclosing position:
   - sum / product preserve (composition with `+`),
   - arrow LHS flips (composition with `−`) on the parameter side,
   - arrow RHS preserves (composition with `+`),
   - entering a nested newtype application `M[...]` composes via `V(M, j)` for the j-th argument slot.
3. Repeat until `V` reaches a fixed point. (Monotone over the four-element lattice; finitely many parameters; terminates.)

**Roleless host types** have unknown variance: every parameter slot of a
parameterized `host type` is conservatively `*` (invariant). Such a slot
cannot justify a positive recursive occurrence; the occurrence is rejected
unless a phantom position on its enclosing path makes the total composed
variance `0`. Role-bearing host types have no parameter slots.

A type variable of higher kind has no declared variance for its argument
slots. Each slot is therefore conservatively invariant (`*`) when composing
recursive occurrences through an application headed by that variable. Knowing
the kind alone does not establish covariance. For example, in a declaration
parameterized by `F: * -> *`, a recursive occurrence in `F[N[F]]` cannot be
accepted by assuming that `F` is covariant. Known nominal heads use their
established variances, and transparent aliases are unfolded before applying
these rules.

Zero is absorbing on either side of composition because an unused parameter
cannot acquire an occurrence through nesting. Invariance applies only when
both composed positions are nonzero.

Strict positivity is a property of one **explicit recursive component**, not of an unrelated declaration in the module. The singleton component for `rec type { N: ... }` contains `N`. A bare group already denotes exactly one SCC under the written-head reference graph from § 1.4; transparent aliases contribute finite paths but no alias-only cycle. The strict-positivity side condition on a nominal declaration `N` in that component is then:

> For every occurrence in `N`'s payload that reaches a nominal member `M` of the explicit component (including through a transparent member alias), the **total variance obtained by composing all enclosing positions**, from the occurrence to the payload root, is `+` or `0`.

Checking only `N`'s direct self-occurrences and treating a sibling nominal or
alias as opaque would miss negative occurrences in a mutually recursive
payload. For example, `P : Q → .; Q : P`, with `P` nominal and `Q` a
transparent member alias, hides the negative self-reference until the alias
is unfolded. The check ranges over the whole explicit component. It checks
the composed position within each payload, not the product of signs around
a cycle of declarations: `N₁ : N₂ → .; N₂ : N₁ → .` fails because each
payload has a negative occurrence of a component member. A negative occurrence
of a newtype outside the component (a one-directional reference to a previously
declared nominal) stays admissible — that nominal is fixed, not part of this
recursion.

A declaration whose body fails this check is rejected at declaration time.

### 2.6. Function purity

Function purity is a second, declaration-reference judgment over an already well-typed body:

```text
Γ ; Π ⊢ e pure            every executable declaration reference in e is
                           admitted by the function-purity contract
```

Let `ExecRefs(e)` be the resolved top-level value identities appearing in term positions anywhere in `e`, including callee paths, values passed or returned without being called, and bodies of nested lambdas. Type syntax is not a term position: function signatures, literal annotations, local binder annotations, reflected type arguments, and every other `Type` subtree contribute nothing to `ExecRefs`.

```text
Γ ⊢ e : R
∀d ∈ ExecRefs(e).
  Π(d) ∈ {pure-fn, intrinsic, newtype-member}
────────────────────────────────────────────────  T-PureBody
Γ ; Π ⊢ e pure
```

References resolved to local parameters or `let` binders are admitted independently of `Π`. A `host-fn` or `ordinary-fn` entry is not admitted. Because every referenced `pure-fn` declaration is itself checked by T-PureFn below, the property is transitive without inspecting or inferring another declaration's body at the use site.

```text
Γ, ᾱ ⊢ T₁ type  ...  Γ, ᾱ ⊢ R type
Γ, ᾱ, x₁ : T₁, ..., xₙ : Tₙ ⊢ e : R
Γ, ᾱ, x₁ : T₁, ..., xₙ : Tₙ ; Π ⊢ e pure
─────────────────────────────────────────────────────  T-PureFn
Γ ; Π ⊢ pure fn x[ᾱ](x₁ : T₁, ..., xₙ : Tₙ) -> R { e } ok
```

An ordinary unmarked function has the same type premises without T-PureBody. Notice that T-PureFn checks every signature and annotation with the ordinary `Γ ⊢ T type` judgment: a host type, alias, or newtype is admissible there. Only executable body references are restricted.

The `pure` marker is retained in Kio' source and package contracts. A fresh parse therefore reconstructs `Π`, and direct compilation, dump-and-reparse, and validated cache reload validate the same judgment without producer provenance. The runtime loader recognizes the grammar but trusts the precompiled function bodies and does not reconstruct or check `Π`; successful loading is not a derivation of T-PureBody.

### 2.7. Module well-formedness

```text
M = TopDecl₁; TopDecl₂; ...; TopDeclₖ

Introductions(M, x) = [ each explicit ordinary import occurrence or
                       ordinary post-lowering local declaration in M
                       whose visible name is x ]
                     ++ [ each distinct fixed __intrinsics__ entry named x ]
For every x: length(Introductions(M, x)) ≤ 1

For each i: ⊢ TopDeclᵢ ok in (Γᵢ₋₁, Πᵢ₋₁),
            Γᵢ = Γᵢ₋₁ ∪ binding(TopDeclᵢ),
            Πᵢ = Πᵢ₋₁ ∪ declaration-class(TopDeclᵢ)

(Γ₀ and Π₀ come from the module's `import` imports — including any imported `host type` /
`host fn`. Ordinary imports contribute only declarations visible from the importing
module. A module's own `host` items are ordinary `TopDecl`s in the sequence above;
see ../language.md § Module system.)

──────────────────────  T-Module
⊢ M ok
```

Order-sensitive visibility falls out of the `Γᵢ₋₁` premise: each declaration is checked under a context that contains *only* prior declarations.

A named import `import P {fn s as d}` contributes the binding under local name `d`
while selecting declaration `s` in explicit provider `P`. Omitting `as d` uses
`s` as the local name. The binding retains the selected declaration's nominal
identity, kind, public type, declaration class, and direct host-role status;
renaming is not a transparent type alias or a function wrapper. `Introductions`
counts the local name, so distinct destinations for one source are admitted
and repeated destinations are rejected.

For a function declaration, `declaration-class` records `pure-fn` exactly when the declaration carries `pure`, and `ordinary-fn` otherwise. It records the corresponding fixed classes for host functions, intrinsics, and newtype members. Type declarations extend `Γ` but not `Π`; types have no purity class.

`Introductions` counts written occurrences, not distinct terminal identities. Repeated selective imports within or across clauses, repeated qualified aliases, and an import sharing a name with a local alias violate the premise even when they resolve to the same declaration. An ordinary alias's nominal identity and member namespace do not exempt its introduction. The fixed `__intrinsics__` block set is idempotent. Surface-only declaration registries and `__comptime__` imports have already been consumed at this Kio' boundary and are not members of `Introductions`. The premise consumes imports whose validity and cycles have been checked; this dependency does not establish diagnostic precedence when independent errors coexist.

## 3. Reduction

### 3.1. Reduction relation

The small-step relation `e → e'` closes the pure contractions below under
all term contexts. It has a unique normal form up to binder renaming for each
closed, well-typed term in a well-formed module (§§ 3.4 and 5). Observable
execution uses the call-by-value order specified in
[`../prime.md` § Kio' semantics](../prime.md#kio-semantics): both `λ` and `Λ`
are values, and execution does not enter either body until the matching
application. We give the redexes below in the standard context + redex
presentation.

Redexes:

```text
(λ(x₁: T₁, ..., xₙ: Tₙ). e)(a₁, ..., aₙ)  →  e[xᵢ := aᵢ]                     (β-Lam)

(Λα. e)[U]                                →  e[α := U]                       (β-TLam)

let x = a ; e                             →  e[x := a]                       (β-Let)

() ; e                                    →  e                                (β-SeqUnit)

__either__[A][B][C](__left__[A][B](a), fl, fr)   →  fl(a)                 (ι-LeftEither)
__either__[A][B][C](__right__[A][B](b), fl, fr)  →  fr(b)                 (ι-RightEither)

__fst__[A][B](__pair__[A][B](a, b))    →  a                               (ι-Fst)
__snd__[A][B](__pair__[A][B](a, b))    →  b                               (ι-Snd)

N.get[T̄](N.mk[T̄](v))                          →  v                               (ι-Newtype)
                                              (where N has no existentials and
                                              T̄ matches both sides)

N.get[T̄](N.mk[T̄][Ū](v)) → Λρ. λ(k: ∀β̄. Payload[T̄][β̄] → ρ). k[Ū](v)   (ι-NewtypeExists)
                       (where Ū are N's existential witnesses and both ρ and k are fresh)

__if_then_else__[B][A](.t[B], t, e)       →  t(())                              (ι-IfTrue)
__if_then_else__[B][A](.f[B], t, e)       →  e(())                              (ι-IfFalse)

__and__[B](.t[B], r)                    →  r(())                              (ι-AndTrue)
__and__[B](.f[B], r)                    →  .f[B]                               (ι-AndFalse)
__or__[B](.t[B], r)                     →  .t[B]                               (ι-OrTrue)
__or__[B](.f[B], r)                     →  r(())                              (ι-OrFalse)
```

During observable execution, the Boolean rules apply after left-to-right operand evaluation,
including evaluation of the expression producing `r`. The skipped case
returns its original left operand; the literal on the right of each rule
denotes that same value. At the host boundary a Boolean carrier can contain
additional information, which must likewise be preserved. A neutral left
operand leaves the operation stuck, as for the conditional intrinsic.

AND and OR are definable using the existing conditional: bind both operands
once in their ordinary order, then select between the bound left value and
one invocation of the bound right thunk. This expansion preserves typing and
evaluation without introducing recursion or another source of reductions;
their safety and normalization arguments therefore reduce to those for
ordinary binding, application and the conditional.

`__absurd__` has no head-reduction rule: `!` has no introduction value to
eliminate. Its operand subterms may still reduce. When the operand remains
neutral at an opaque host operation, the elimination remains stuck as well
(see § 4).

**Stuck redexes.** A reduction sequence may end at a normal form that contains:

- A host call applied to fully-evaluated arguments (host calls are opaque — see § 3.3).
- An expression statement whose left side is stuck on a host call. The statement waits on that opaque action and is itself a residual sequence; it does not reduce to the rest of the block.
- An `__if_then_else__` whose condition is a stuck host call (the condition is not a literal `.t[B]` / `.f[B]`, so neither ι rule applies).
- An `__absurd__` whose argument is a stuck host call (a host function declared `-> !`, applied but not reduced).

When all their subterms are normal, these are core normal forms. [`equiv.md`](equiv.md) also specifies how the partial evaluator represents residuals and splits an opaque sum.

`β-TLam` consumes exactly one abstraction. Thus
`(Λα. Λβ. e)[U][V]` takes two ordered steps; evaluation exposed by the
first step completes before the second application proceeds. In the
call-by-value operational strategy, a type application first evaluates its
callee to a `Λ`, performs that one substitution, and then evaluates the
exposed term. If a later value application follows, this type-application
stage completes before the later value arguments are evaluated. The type
argument has no runtime representation, but the stage remains observable when
the exposed term reaches a host call.

**Reduction contexts** for pure normalization are the standard congruence
contexts: every subterm position is admissible. This full compatible closure
is what permits normalization under abstractions. It does not override the
call-by-value operational order for observable execution described above. The
uniqueness result concerns reductions continued until no compatible step
remains. For example, observable execution can return a lambda whose body
still contains a redex.

### 3.2. Substitution

Substitution `e[x := a]` is capture-avoiding term substitution; `T[α := U]` is capture-avoiding type substitution; `e[α := U]` lifts type substitution into the term. All three are standard.

### 3.3. Host calls are opaque

Host items `h : T` from `host fn` declarations participate in typing (T-App, T-TApp) but have no head-reduction rule. Their argument subterms still reduce under the compatible closure in § 3.1. Once those arguments are normal, an application headed by `h` is a neutral normal form: computation cannot select a result from the opaque host operation. Applying or eliminating that residual may likewise remain neutral. The partial evaluator in [`equiv.md`](equiv.md) compares such residuals structurally (same head, same recursively-equivalent arguments).

This is by design: the host boundary is opaque ([`../language.md`](../language.md#the-host-boundary)), so the language commits to nothing about what host calls compute. The opacity is what lets a host implement, e.g., a `loop` primitive without compromising Kio's SN guarantee on the language-level core (the host is free to diverge; the package can't observe that within the language-level reduction relation).

### 3.4. Confluence of pure core reduction

**Theorem.** Fix the resolved declarations of a well-formed module. If a
closed, well-typed term reduces in zero or more § 3.1 steps to both `u` and
`v`, they have a common reduct up to renaming bound variables.

First consider two single steps. At the same position, the outer forms of
the β rules are distinct. Each ι rule has a fixed eliminator head. The two
sum injections and the two Boolean literals are distinct, and the resolved
nominal declaration determines whether its projector is direct or
existential. Thus at most one rule matches, up to the choice of fresh
binders. Term steps do not rewrite type arguments. Matching type arguments
on a nominal or intrinsic remain equal under a common type substitution.
Disjoint steps commute because each leaves the other's subterm intact.

For nested steps, there is no redex inside the fixed part of an outer
pattern. A constructor, a literal tag, and `()` each have no head step. The
inner contraction therefore occurs in a body or an operand. For β-Lam and
β-Let, a step in the body survives capture-avoiding substitution. A step
inside a substituted argument has one residual for each free use of its
parameter in the body. Contract all those copies, possibly none, to join
the two orders. For example, substituting a reducible argument into
`__pair__(x, x)` creates two residuals of its step. For β-TLam the analogous body step survives type
substitution. These substitution facts follow by induction on the inner
step's context and inspection of its head rule, renaming binders fresh for
the substitution. For the other rules, take the inner step in each
retained operand of the contractum. A discarded operand requires no step.
This includes an unused sum handler and an unselected Boolean thunk. The
existential projector moves its payload beneath new term and type binders.
For example, the continuation binder must be fresh for a payload closure
that already refers to a caller's variable `k`. Freshness preserves that
reference in both orders. These cases join every local peak.

Strong normalization (§ 5) now gives confluence by well-founded induction
on proper reducts. Given two nonempty paths from the same term, join their
first steps at `d` by local confluence. Induction at each first reduct joins
its path endpoint with `d`; induction at `d` joins those two results. An
empty path joins at the other endpoint. At normal endpoints this entails
equality up to binder renaming. Host effects follow the separate execution
order. Symbolic splitting and comparison of residuals in
[`equiv`](equiv.md#2-reduction-rules) have additional rules outside this
theorem.

## 4. Type safety

**Theorem (Type safety).** If `· ⊢ e : T` (closed, well-typed) then either:

1. `e` is a value (an introduction form, a closure, or a `Λ`-form); or
2. `e` reduces (`e → e'` for some `e'`); or
3. `e` is neutral at an opaque host item, possibly underneath applications,
   eliminations, or an expression statement waiting on that item (see § 3.3).

Furthermore, if `· ⊢ e : T` and `e → e'`, then `· ⊢ e' : T` (preservation).

For ι-LeftEither and ι-RightEither, inverting the typing of the primitive applications recovers the payload type and both handler types. Applying the selected handler to its payload therefore preserves the result type in the same lexical context. The [Lean proof](../../verification/lean/KioPrime/Sums.lean) checks these two preservation cases for the explicit fragment.

The Lean model checks head-step preservation for [β-Lam and scalar β-Let](../../verification/lean/KioPrime/ValueReduction.lean) and [β-TLam](../../verification/lean/KioPrime/TypeReduction.lean) in the explicit fragment, using capture-avoiding substitution into the term.

For the explicit fragment with host references, [Lean checks the next evaluation position](../../evidence/prime-type-application.md#waiting-for-the-host) and proves that a reply of the declared result type preserves the type of the enclosing expression. [Nominal projection](../../evidence/prime-type-application.md#opening-a-nominal-value) has separate preservation proofs for both rules, assuming the resolved declaration and its public arguments agree.

**Proof sketch.** Standard progress + preservation by induction on the typing derivation. The two non-standard pieces:

- **Iso-recursive `newtype` boundary.** An introduction value of type
  `N[T̄]` arises from its constructor, with a payload and any existential
  witnesses. For a nonexistential declaration, ι-Newtype preserves the type
  by composing T-NewtypeC and T-NewtypeP. For an existential declaration,
  ι-NewtypeExists passes the same witnesses and payload to the universally
  quantified continuation; its result type cannot mention those witnesses.
- **Bottom elimination.** There is no introduction form for `!`. A well-typed closed term of that type may nevertheless be stuck on an opaque host operation, directly or through other eliminations. Applying `__absurd__` to such a term remains stuck; it does not produce an introduction value or require a new reduction rule. Host argument subterms may reduce, but the host operation itself has no language-level reduction. This distinguishes the absence of bottom values from the existence of well-typed bottom computations.

The remaining cases use the corresponding substitution and canonical-form
lemmas for functions, universals, products, sums, literals, and unit sequencing.
This is a syntactic proof sketch in the Wright–Felleisen style, not a
machine-checked development.

## 5. Strong normalization

**Theorem (Strong normalization).** If `· ⊢ e : T` (closed, well-typed, in a module satisfying the strict-positivity check of § 2.5), then every reduction sequence starting from `e` is finite.

[Lean checks strong normalization](normalization.md) for the explicit fragment and for a model of resolved operations. The proof below gives the correspondence with the full language. The Lean proof uses a strict simulation, so several of its candidate interpretations differ from the direct ones below.

**Proof sketch.** Reducibility interprets computations, including open and
host-stuck terms, rather than only introduction values. Let `SN_T` be the
terms of type `T` with no infinite sequence of the compatible reductions in
§ 3. A **candidate** at `T` is a subset of `SN_T`, closed under reduction
and under neutral expansion: a neutral term belongs when all its immediate
reducts belong. In particular, every neutral normal form belongs. Here
neutral terms include variables, opaque host-headed applications, ordinary
application redexes, and stuck eliminations. Introduction-headed terms and
partially applied primitives that can acquire a head redex from another
argument are not neutral; their computability is established by their own
introduction or elimination rules. Merely naming a constructor is not a
neutral-expansion proof that it maps arbitrary candidates to one another.

This is the candidate method for System F (see Girard, Lafont and Taylor,
[*Proofs and Types*, chapter 14](https://www.paultaylor.eu/stable/Proofs%2BTypes.html)).
The interpretation uses an environment `η`: a kind-`*` variable receives
both a type and a candidate at that type. A constructor variable receives a
well-kinded type constructor together with its candidate-valued interpretation
on arguments. Kind arity by itself supplies no variance assumption.
Write `⟦T⟧η` for the resulting candidate, with transparent aliases unfolded.
The following clauses all retain the requirement that their terms are in
`SN`. Here **reachable** means reachable by zero or more compatible reduction
steps (`→*`), so the term itself is included:

- At `.` and an opaque host type, use the candidate of all strongly
  normalizing terms at that type. At `!`, use that same computation
  interpretation, not the empty set. There is no introduction value for
  bottom, but an opaque host computation or a variable may have that type.
- At `T → U`, require `e(a) ∈ ⟦U⟧η` for every
  `a ∈ ⟦T⟧η`. At `T & U`, require its two projections to belong to
  the corresponding candidates.
- At `T | U`, require every reachable left injection to have its payload in
  `⟦T⟧η`, and every reachable right injection to have its payload in
  `⟦U⟧η`. A term need not reduce to an injection: an opaque sum is a
  neutral normal form and is included.
- At `∀α. T`, quantify over every admissible type argument **and candidate
  interpretation** at α's declared kind, and require the corresponding type
  application of `e` to belong to the body interpretation in the extended
  environment. Quantifying over written types alone is not the System F
  candidate construction.

For recursive newtypes, the fixed-point variables range over **families** of
candidates indexed by the declared type parameters and their interpretations.
All well-kinded instantiations are included, not just one fixed `N[T̄]`;
this matters when a payload recurs at different type arguments. Given such
a family assignment `X`, interpret a newtype `N` by the constructor-aware
operator

```text
Φ_N(X)(Ū, C̄) =
  { e ∈ SN at N[Ū] |
    whenever e →* N.mk[Ū](payload),
    payload belongs to ⟦Payload_N⟧ with parameters (Ū, C̄)
    and recursive heads interpreted by X }
```

This is not an equation identifying the nominal type with its payload.
The `N.mk` boundary is part of `Φ_N`; opaque inhabitants of `N[Ū]` remain
admissible neutrals. For an existential payload, each reachable constructor
additionally has witness types. Its payload condition requires that **there
exist** candidate interpretations at those witness types under which the
payload is computable. These candidates belong to the mathematical
interpretation, not to the runtime value. A CPS projector is computable because
its continuation is universally computable at any such witness interpretations
and its result type is independent of them. A stuck projector over an opaque
nominal remains neutral instead of inventing witnesses.

Candidate families are ordered pointwise by inclusion, respecting the
parameter variances in § 2.5. Intersections and candidate closure give their
complete lattice. The variance lemma follows the type interpretation: arrow
domains reverse inclusion, codomains and sum/product components preserve it,
and nominal parameters compose their established variances. Abstract
constructor slots have no such monotonicity premise, so § 2.5 treats them as
invariant rather than using them to justify a positive recursive occurrence.
Thus the `+`/`0`
recursive-occurrence condition makes the simultaneous operator
`(Φ_N₁, …, Φ_Nₖ)` monotone. Two arrow-domain reversals preserve inclusion;
they are not excluded by a stronger syntactic rule. Its least fixed point
supplies the recursive family interpretation. Lean checks the
[simultaneous least-fixed-point implication](variance-positivity.md#semantic-consequence)
under the stated hypotheses on the candidate order and interpreted constructors. The general positive
fixed-point candidate construction is the subject of
[Mendler 1991](https://doi.org/10.1016/0168-0072(91)90069-X); the nominal
constructor condition above is the iso-recursive boundary needed here.

The remaining obligations are the candidate closure and substitution lemmas.
For sums and newtypes, closure follows by tracking reachable introduction
forms: reduction preserves their payload condition, and a neutral term reaches
an introduction only through one of its reducts. Constructor computability
uses that condition in the forward direction. Projector computability uses
it in the reverse direction at each unwrap-of-wrap reduction. Existential
projection uses the universally quantified continuation as described above.
The function and universal cases use the usual term- and type-substitution
lemmas, with the latter substituting candidate interpretations as well as
types. These give the fundamental induction: substituting computable terms
for the free term variables of a well-typed expression yields a member of
its type interpretation.

Opaque host constants satisfy this induction at any declared type, including
function, polymorphic, sum, nominal, and bottom results. A host application has
no head step; with computable arguments, induction on their finite reduction
lengths and neutral expansion establishes its computability. Arguments are
not frozen or erased by this reasoning. The same argument covers stuck
`__absurd__` applications after their bottom operand is computable. Unit
expression statements use both premises: their left computation and their
continuation must each be computable, whether the left side reduces to unit
or remains stuck.

The fundamental induction and the inclusion of every candidate in `SN`
yield the theorem. It is **SN relative to an opaque host boundary**: it
normalizes Kio's reductions and host argument subterms, but neither executes
nor proves termination of a host implementation.

## 6. Decidability of typechecking

**Theorem (Decidability).** Given a closed expression `e` and a type `T`, deciding whether `· ⊢ e : T` is decidable. Given a closed expression `e`, computing a `T` such that `· ⊢ e : T` (or rejecting `e`) is decidable.

**Proof sketch.** Typechecking is a finite, syntax-directed bidirectional
recursion:

- Variables and units synthesize by direct lookup. A literal's written
  annotation is its type, subject only to the finite role-admission check.
- A `let` synthesizes its RHS, extends `Γ`, and recurses on its body. A
  top-level function body is checked against its declared result.
- A lambda synthesizes after its parameter annotations are concrete. In a
  checking position, an expected function type may supply whole absent
  parameter annotations. When the lambda literal is the direct callee of one
  application, the independently synthesized arguments at that node may
  supply those whole annotations before T-Lam and T-App are applied. Neither
  route inspects the body to discover a parameter type.
- `Λα. e` extends `Γ` with the written binder and recurses. Every universal
  application argument is written explicitly, so T-TApp performs a finite
  structural substitution. Each value application consumes one function
  layer and checks its finite argument packet against that layer.
- A newtype constructor may infer only its finite existential-witness suffix
  from the immediate value argument. Its universal prefix remains explicit.
  Constructor/projector and intrinsic schemes otherwise come from finite
  lookup.
- A `pure fn` performs the ordinary body check, then walks its finite resolved
  term tree once and checks each `ExecRefs` entry against the finite `Π` map
  (§ 2.6). Type subtrees are skipped.

Standalone Kio' completion is confined to one syntax node at a time. At a
direct lambda-callee node, a fixed finite set of omitted parameter annotations
may be filled from that node's written parameters and independently synthesized
immediate value arguments; a constructor may similarly infer its local finite
existential-witness suffix. The checker allocates no full-front-end goal store
and shares no equation across nodes. A retained source continuation is confined
to its current node and consumed before that node completes. Each node-local
unification fills one of its fixed slots or rejects.

**Type equality** is purely structural — recursive descent on the structure, with `newtype` / `host type` identity by declaration site (compare names plus the type arguments). This is decidable in linear time in the size of the compared expansions: type expressions are finite trees, the transparent-alias subgraph of every recursive group is acyclic, and every cyclic path reaches a nominal `newtype` boundary whose identity stops unfolding. There is no anonymous recursive type binder, and crossing a nominal boundary is an explicit operator at the value level.

The strict-positivity check (§ 2.5) is decidable because the variance lattice is finite (4 elements), the parameter set per module is finite, and the fixpoint iteration converges in at most O(parameters × lattice height) steps.

The function-purity check (§ 2.6) is decidable because `ExecRefs` is a finite structural walk over the body and each declaration-class lookup in `Π` is finite. It performs no body inference or candidate search.

Therefore standalone Kio' synthesis and checking terminate on every
well-formed module. Each recursive premise visits a finite subterm or type, and
each bounded local completion step fills one of the current node's fixed slots,
so the algorithm decides Kio' typechecking. Full-Kio elaboration has its own
finite connected-domain argument in [`elaboration.md`](elaboration.md) § 10;
this theorem does not collapse that earlier phase into the Kio' checker.

## 7. Open-world

**Theorem (Open-world preservation).** Adding a new top-level declaration to a *module body* never breaks a previously-typechecking dependent module. Equivalently: if `M` extends `M_0` by adding declarations after every existing one, and `M_0`-using-`P` was well-typed, then `M`-using-`P` remains well-typed without modification.

**Scope.** `M` and `M_0` here are `*.kio` module bodies. The theorem says nothing about a package's *contract surface* — the transitive closure of `host` items, exports, and the types they reach, as selected by the package file's `bridge { … }` glob block. Adding or removing a `host` item, or changing a type a bridged signature reaches, is a versioning event, not an open-world violation; see [`../package.md` § The bridge block](../package.md#the-bridge-block). (Adding an ordinary `pub fn` / `type` to a bridged module is covariant — it grows the export surface additively — and stays within the theorem.)

**Proof sketch.** Type-checking each declaration in `P` is local to its own context, which sees only the names brought in by `import`. Adding declarations to `M` either adds new exports `P` could `import` (which is an `import`-line edit, not an `M`-edit — `P`'s `import` graph is unchanged) or adds non-exported items (irrelevant to `P`). Within `M`, the candidate heads of a recursive singleton or group are exactly the declarations written inside that lexical boundary; adding another declaration outside it cannot add an edge, change its SCC, or retarget a reference. Function-purity validation reads only the already-resolved identities in `ExecRefs(e)` and their written declaration classes in `Π`; adding an unrelated declaration changes neither set.

Application is likewise structural. Whether a term contains only T-TApp or
continues with T-App follows from the written term and its explicit,
artifact-visible types. Alias unfolding may check that a written value has the
function's domain, but declaration grouping, callee provenance, and private ABI
metadata never add an application. Extending a module body changes none of
those inputs for an already-resolved call.

There is no candidate-pool / implicit-dispatch mechanism that could change a bridge type by inserting a different choice. Kio has no typeclasses; every macro call — source-to-target coercion, `match`, or `derive` — resolves through an **explicit import** and runs only at a written macro call site. Adding declarations to some other module body cannot alter the scoped macro binding an existing call has already imported. A macro's rule set, structural pre-conditions, and (for `derive`) candidate set are purely syntactic over the source / target types `P` wrote down and the candidates the call site literally lists — there is no implicit candidate pool to grow, so adding a new declaration cannot change the source / target types or candidates `P` already wrote, hence cannot change the elaboration `P` gets. (This is the open-world property of macro-call resolution; the per-library proofs that each coercion's rule subset is genuinely syntactic are in the POC case studies, [`../../docs/poc/macros.md`](../../docs/poc/macros.md) and [`../../docs/poc/optics.md`](../../docs/poc/optics.md).)

For a fills-marked implementation, the schedule is fixed on that already
resolved macro declaration and its staged operands come only from the
already-fixed public call plan. The one transparent direct-call shell is
recognized from compiler-owned resolved-intrinsic kind plus the unique exact
canonical product-constructor scheme; an ordinary declaration with the same
name or an equivalent product-shaped type remains opaque. Adding an unrelated
module declaration changes none of those inputs and cannot alter the produced
Kio' term.

Therefore `P`-against-`M` typechecks identically before and after. □

This is the "open-world by structural construction" claim from the prose pages, made formal. The proof is genuinely short because Kio takes deliberate care to avoid every mechanism that would make the property fragile.

**Consumer import extension contract.** In addition to provider extension,
an accepted addition to a consumer's imports preserves the validity and meaning
of its existing function bodies. Header admission checks names, alias edges,
and operator syntax against that module's declarations,
without inspecting bodies to see which conflicts are used. Preservation
includes grouping, resolved identities and inferred types, modulo hygienic
renaming; it does not fix diagnostic text, generated bytes or package contracts.
Literal inference consults only written annotations and concrete constraints
from the finite local call tree, never an ambient role-bearing declaration
pool. Accepted imports therefore cannot replace an inferred carrier. This is
one part of the argument: namespace disjointness, lexical ownership,
source-order visibility and syntax-local operator compatibility must also
preserve the existing body.

### 7.1. Binding preservation for ordinary names

[The Lean model](../../verification/lean/KioPrime/Header.lean) takes
resolved paths and declarations. It represents a local declaration,
a selective import, a module qualifier and a builtin by distinct origins.
Header admission is exactly pairwise compatibility, allowing identical
builtin imports to repeat (`admission`). In an admitted header, lookup
succeeds with an origin exactly when the corresponding entry occurs
(`member`). Hence an accepted extension may reorder old entries and
insert new ones anywhere without changing an existing lookup (`keep`).

For a restricted export, visibility means that the restricting path is
a prefix of the consumer path. Two such prefixes of the same path are
comparable. Their longer prefix describes the intersection. Incomparable
paths have no common consumers (`intersects`). If a declaration may expose
a type, every consumer with access to the declaration has access to the
type (`exposure`). This includes access by the declaring module itself
to a private declaration. Import lookup excludes private names (`imported`).

Let provider growth preserve each old entry, including its signature,
visibility and purity. A bare use first looks for a lexical binder. If
there is none, its header origin determines its declaration. A qualified
use looks up just its qualifier in that header, then looks up the leaf
in the named provider. Both paths preserve the same resolved declaration
after growth (`selected`). Induction over uses with their lexical contexts
gives unchanged observations for the entire body (`observations`).
The [host identity rule](equiv.md#43-atom-equality) applies this result
across two separately extended consumers.

The model starts after syntax and import elaboration, with distinct
identifiers and fixed declaration identities. The earlier typing argument
still supplies the connection from resolved names to inferred types.
[The comparison](../../verification/lean/frontends/headers.rs)
runs the three Rust visibility operations on segmented paths. Both
compilers check generated packages with different import positions,
provider additions, used and unused names, and conflicting entries.
Full Kio also evaluates a claim in every accepted package. When the
body calls an import, the claim reaches the same function through
the other spelling. Redirecting every qualified use to a second host
function with the same type must break the claim. This detects a
comparison that relies on the same lookup on both sides.

### 7.2. Following aliases to newtype members

For `Alias.mk`, preserving the lookup of `Alias` is only the first step.
A sequence of identity aliases may lead to a newtype in another module.
The newtype supplies the constructor, its visibility and the order of any
hidden type arguments. The alias has its own visibility.

The [scope proof](../../verification/lean/KioPrime/AliasScope.lean)
starts with each definition's header, locally available type names,
effective parameter kinds and path-shaped alias bodies. In an admitted
header, lookup selects exactly the local declaration, selective import
or qualified provider named by the corresponding entry (`lookup`).
Even a self-qualified local target must already be in scope (`localTarget`).
A forwarding edge requires exactly one bare argument per parameter,
in order (`exactEdge`). Extending the headers and the set of available
local types while retaining definitions preserves every edge (`extend`).

In the [resolver](../../kio-rs/src/pass/resolve.rs),
`identity_alias_binding_target_in_scope` checks the count before zipping
the arguments with the parameters. A bare argument has one path
segment and no type arguments. The imported prefix and source name
identify a renamed type. A qualified path appends its remaining
segments to the imported prefix. Building the headers in source order,
supplying effective kinds and classifying these syntax shapes are the
premises connecting Rust to the model.

An alias reaches a newtype exactly when a finite path ends there with
the same ordered list of parameter kinds throughout (`Reaches`). To rule
out cycles, first forget the kinds. Each step on any terminating path
must strictly decrease the remaining distance to its end. Revisiting
a key would give that key two different distances. On the way back,
check kinds at each edge and save the answer for that suffix. A mismatch
invalidates earlier steps but leaves a valid suffix usable.

[The index proof](../../verification/lean/KioPrime/AliasMembers.lean)
shows that a walk preserves the correctness of all saved answers
(`resolve`). Visiting every alias in any order gives exactly the relation
above (`indexed`). Induction on a successful path preserves its terminal
under extension. Combined with `selected`, this preserves the member
owner of an imported alias (`survives`). A failed lookup can become
successful after growth. The memo belongs to a single analysis.

[The comparison](../../verification/lean/native/nominal.rs)
checks the Rust index against Lean on 1,000 three-declaration graphs.
It compares the memo in all six traversal orders, including misses,
cycles and equal arities with different kinds. Both compilers accept
64 alias definitions before checking which of them provide a constructor.
A separate comparison checks member visibility, hidden witnesses and
[bridge selection](../../verification/lean/KioSurface/Backend.md#which-newtype-operations-a-host-can-use).

## 8. References

- **Girard 1972** — *Interprétation fonctionnelle et élimination des coupures*. The reducibility-candidates technique used in § 5.
- **Mendler 1991** — *Inductive Types and Type Constraints in the Second-Order Lambda Calculus*. The iso-recursive presentation of recursive types and the SN proof for that fragment.
- **Wright & Felleisen 1994** — *A Syntactic Approach to Type Soundness*. The progress + preservation framing used in § 4.
- **Pierce 2002** — *Types and Programming Languages*. Standard reference for System F, recursive types, and structural type equality.

These references supply the underlying methods. The sketches above state
their application to Kio's explicit nominal boundaries, existential CPS
projection, higher-kinded parameters, and opaque host operations.
