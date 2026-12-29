<!-- markdownlint-disable-next-line MD033 -->
<a id="case-study-the-macro-library-macros"></a>

# Case study: the macro library (`macros`)

This case study follows the
[`macros` package](../../test-data/poc/macros/): a library of compile-time helpers
for control flow, structural adaptation, and dispatch. The source quotations
and `equiv` laws below come from the library and its runnable demo.

The `macros` package is a **worked example of the macro mechanism itself**.
Its modules are reusable library code; the demo is a worked application. The
package defines, in plain Kio, the control,
coercion, and dispatch macros used throughout the documentation —
`if`, `scope`, `and`, `or`, `do`, the algebraic and spine source-to-target palettes,
`match`, `derive`, and the
reflected-type vocabulary they share. The demo exercises the coercion and
dispatch forms end to end.
Because the macros are ordinary imported `macro` declarations resolved
through scoped imports (see
[`specs/language.md` § macros are imported, not ambient](../../specs/language.md#macros-are-imported-not-ambient)),
nothing here is a language primitive: the whole vocabulary is a library you
can read, copy, and replace.

The companion guides go deeper on the surrounding pieces and link here for the
per-form rules:

- [`macros.md`](../guides/macros.md) is the
  authoring reference — the compile-time `import __comptime__;` API (`__Type__`,
  `__Checked_term__`, the `__Comptime__` proof argument, and the marked-only
  `__Fill_ctx__`) a macro implementation programs against.
- [Building and testing macros](../guides/macro-authoring.md) works
  through complete small generators, their callers, and positive and negative
  checks without requiring this package's source.
- [`using-libraries.md`](../guides/using-libraries.md) is
  the module map of this same POC package.
- [`docs/poc/optics.md`](optics.md) reads through a *library built on* the
  spine palette and `match`; this page reads through the palettes themselves.

## How the package is laid out

The package name is `macros`. Its
[`workdir/`](../../test-data/poc/macros/workdir/) follows the standard POC
layout:

- [`macros.pkg.kio`](../../test-data/poc/macros/workdir/macros.pkg.kio) — the
  package file: a `build { ... }` block targeting `js`, `ts`, `python`,
  `java`, `rust`, `go`, `swift`, and `haskell`, and a `bridge { ... }` block
  exposing the root `testapi` host boundary plus every macro module.
- [`demo/macros_demo.pkg.kio`](../../test-data/poc/macros/workdir/demo/macros_demo.pkg.kio)
  and [`demo/library.dep.kio`](../../test-data/poc/macros/workdir/demo/library.dep.kio)
  — the nested runnable package. It imports the root macro package as
  `library` and supplies the runner-facing host modules.
- [`demo/src/macros/main.kio`](../../test-data/poc/macros/workdir/demo/src/macros/main.kio)
  — the demo imports most of the library’s macros. Its `_case` functions
  show how to call them, and its `equiv` laws check the results.
- The reusable macro modules under `src/` include
  [`types.kio`](../../test-data/poc/macros/workdir/src/types.kio) (`Bool`),
  [`control.kio`](../../test-data/poc/macros/workdir/src/control.kio)
  (`if`, `and`, `or`, `not`, `&&`, and `||`),
  [`sequence.kio`](../../test-data/poc/macros/workdir/src/sequence.kio)
  (`scope`, `Bind`, `Sequence`, and `do`),
  [`spine_macros.kio`](../../test-data/poc/macros/workdir/src/spine_macros.kio)
  (the twelve spine operation families),
  [`algebraic_macros.kio`](../../test-data/poc/macros/workdir/src/algebraic_macros.kio)
  (the six algebraic forms),
  [`match.kio`](../../test-data/poc/macros/workdir/src/match.kio) (`match`),
  [`derive.kio`](../../test-data/poc/macros/workdir/src/derive.kio) (`derive`),
  [`lookup.kio`](../../test-data/poc/macros/workdir/src/lookup.kio) (`lookup` /
  `contains`),
  [`tuple_macros.kio`](../../test-data/poc/macros/workdir/src/tuple_macros.kio),
  [`row_macros.kio`](../../test-data/poc/macros/workdir/src/row_macros.kio),
  [`type_of.kio`](../../test-data/poc/macros/workdir/src/type_of.kio),
  [`show.kio`](../../test-data/poc/macros/workdir/src/show.kio), and the shared
  [`macro_util.kio`](../../test-data/poc/macros/workdir/src/macro_util.kio).
- `src/testapi.kio` in the root package and `demo/src/testapi{.kio,/**}` in the demo
  package — host-boundary scaffolding (`host type` / `host fn` declarations)
  standing in for `String`, `I32`, `Bool`, `print`, `string_concat`, and the
  integer/bool stringifiers. A user replaces these with their own host.

The source-to-target coercion macros are all declared with the same call
type — `[Source] Source -> [Target] Target`: a single value parameter (the
source) and a target type-argument after that value stage, as in
`fit(value)[Target]`, exactly
the source-to-target shape the language mechanism specifies. Not every
macro shares that shape — `match`, `zip` / `map`, and `with` / `select`
have different public types, and `type_of` takes a type argument and a
Unit value. In `match (value) { clauses }`, the prefix and projected product
block form one product argument. The direct named call (`iso`, `fit`, `match`, …)
runs the declared `impl` over reflected source inputs. A required-result
implementation also receives the determined target type; a natural-result
implementation derives its result from the source. In both cases,
what the implementation returns is the Kio' glue the substitute pass swaps in
at the Lowered → Prime boundary. None of these forms survives into Kio'.

Paired operations use a trailing underscore for the natural result:
`record_`, `with_`, `narrow_sum_`, `one_prod_`, and `one_sum_`. The names
without that suffix require a target supplied explicitly or by ordinary
context. A natural call can still carry a faithful explicit type argument;
that argument validates its result and cannot redirect the operation. Operations
with only one useful mode keep one name: for example, `head` derives its
result, while `fit` requires a target. There are no identity-only natural
variants of `narrow_prod` or `widen_sum`; use the original value for identity.

Read each law as a comparison. The first line calls the macro. The
second spells out the corresponding `__intrinsics__` term. A few inputs
also use core syntax to exercise a particular branch of the macro.

The `text` blocks quote the package's `equiv` declarations. Run `kio test`
in `workdir/demo/` to check them. It simplifies both sides with opaque values
standing in for the parameters and compares what remains. For a sum, this
can leave a [symbolic case split](../../specs/formal/equiv.md).

These core expressions explain the expansion.
When modeling domain data, use nominal types, tuple syntax, `widen_sum`,
and `match` at the source level.

## Library-defined control and sequencing

The [`control`](../../test-data/poc/macros/workdir/src/control.kio) and
[`sequence`](../../test-data/poc/macros/workdir/src/sequence.kio) modules use the same
macro mechanism as the coercion palettes. Their block descriptors say
how the written body becomes an ordinary value argument:

| Export | Block and behavior |
| --- | --- |
| `control.if` | `if (condition) { yes } else { no }` has two `thunk` blocks. Generated code evaluates the condition once and invokes only the selected branch. |
| `sequence.scope` | `scope { body }` has one `thunk` block. Generated code invokes that body once and returns its result. |
| `control.and`, `control.or` | `and (left) { right }` invokes the right thunk only if left is true; `or (left) { right }` invokes it only if left is false. The skipped result is the original left value. |
| `control.&&`, `control.\|\|` | The operators `_ && .__` and `_ \|\| .__` give these macros right-chaining spellings with a delayed right operand. |
| `control.not` | `not(value)` negates a `Bool` and can be used in a `pure fn`. |
| `sequence.do` | `do (bind) { body }` has one `sequence` block. Its implementation applies that sequence to the supplied bind value. |

The `if` and `scope` macros use `impl(fills)`. `if_checked` constructs a
branching term with `__intrinsic_if_then_else__`; its operands come from the
checked condition and projected thunks. The generated `if` evaluates its
input product once in order: the condition and both thunk-producing expressions.
It invokes only the selected thunk body. In the block spelling the thunk
expressions are lambdas, so only the selected block body runs. `scope_checked`
builds an ordinary call to its thunk. Each returns its generated term paired with a fill context.
The public types connect their body results to the overall result.
They use ordinary reflected constructors, so neither declaration needs a
compiler hook keyed to its name.

`and` and `or` each take one product containing a `Bool` and a thunk. The
product is evaluated once in order, including a thunk-producing expression;
the body of the thunk is conditional. The symbolic forms wrap their entire
right operand in a thunk. The [operator guide](../guides/operators.md#delay-an-operand)
shows imports, chaining, and equivalent direct calls.
For macro authors, [`checked_sum_dispatch`](../../test-data/poc/macros/workdir/src/macro_util.kio)
is a public pure compile-time helper used by the option, result, and dictionary
fallback implementations. It takes a checked input packet, result type, fill
context, and callbacks that construct the sum subject, its two branches, and
fallback term. It returns the checked dispatch term and updated fill context;
the generated dispatch evaluates the packet once. This is an authoring helper,
not an application-level runtime function.

`sequence` exports the transparent aliases
`Bind[*F] = [A][B] (F[A] & (A -> F[B])) -> F[B]` and
`Sequence[*F][Result] = Bind[F] -> F[Result]`. `do` has public type
`[Receiver][Result] (Receiver & (Receiver -> Result)) -> Result`.
Its `do_checked` implementation constructs an ordinary application of the
projected sequence to the supplied bind function and returns an explicit fill
relating that application's type to the declared result. The receiver is
evaluated exactly once, including for a block with no bind steps. Ordinary
public-call and header constraints determine the receiver's carrier; the
block does not infer a missing carrier argument of a receiver factory. The
sequence contains ordinary local lets and bind continuations, and ends with an explicit
`F[R]` expression for the same carrier. It never inserts an implicit `pure` call.

Import these names from the module you need, as with any other macro.
The [macro guide](../guides/macros.md) explains all three descriptor
kinds, including the `product` block used by `match`; the
[higher-kinded-types case study](hkt.md#one-do-block-for-both-wrappers)
shows `do` over two concrete type constructors through one generic function.

## Two source-to-target palettes

Both palettes answer the same question — *given a value of one structural
shape and a target of another, generate the value-level glue that bridges
them* — but with different engines and different mental models. They are
independent: learning one does not require the other.

- The **spine palette** walks the right spine of source and target types
  **positionally**, slot by slot, with no normalization. A slot matches a
  slot by type and position; `(A & B) & C` and `A & B & C` are *different*
  shapes (2 slots vs 3), and a spine form that expects one rejects the other.
  This is the everyday palette: a reader can mechanically compute a spine
  form's result by walking the two spines.
- The **algebraic palette** first normalizes source and target to **DNF** (a
  sum of products), then matches branch-to-branch using associativity,
  distributivity, and commutativity as rewrites. It accepts shape differences
  the spine palette rejects (distributivity is the headline) at the cost of a
  less mechanical mental model and worst-case exponential DNF blow-up.

The right-spine walk both engines lean on is defined in
[`specs/backends/README.md` § The right-spine walk](../../specs/backends/README.md#the-right-spine-walk).
Three slot rules hold for every form in both palettes: a nominal type is a single opaque slot — the walk never enters
its payload; a `Forall` is a single opaque slot compared by structural
equality; and a `host type` is a single slot keyed on its declaration site.
Crossing into or out of a nominal or host type is never a macro's job —
use the generated `mk` / `get` members or a host conversion.

## The spine palette

Twelve operation families: ten **axis-specific** primitives (each operating on one axis —
sum or product — treating slot types as opaque), the identity form
`spine_identity`, and the recursive composer `fit`. The 2×5 grid of the
axis-specific forms, by axis and operation:

| | Sum | Product |
|---|---|---|
| **Reorder** (permutation) | `reorder_sum` | `reorder_prod` |
| **Capacity** (extend / truncate) | `widen_sum` | `narrow_prod` |
| **Multiplicity** (codiagonal / diagonal) | `narrow_sum` | `widen_prod` |
| **Flatten** (associativity) | `flatten_sum` | `flatten_prod` |
| **Pick** | `one_sum` | `one_prod` |

A shared property: **same-type-order-preserving commutativity** (R-Comm).
Within a like-typed group, the *k*th source slot of type `T` maps to the *k*th
target slot of type `T`; across distinct types, slots may reorder freely. This
is what keeps a spine form deterministic even when several slots share a type.
R-Identity (`A ↔ A & .`, `A ↔ A | !`) lives only in the widen and narrow
forms, never in reorder.

### `reorder_prod` / `reorder_sum` — pure permutation

Same spine length required; identical type multiset; no `()` / `!` insertion
or removal. `reorder_prod` rebuilds the product with `__pair__` placing each
factor at its new slot; `reorder_sum` rebuilds the sum with
`__left__` / `__right__` threaded through `__either__`.

```text
equiv reorder_prod_law[A][B](a: A, b: B) {
  reorder_prod((a, b))[B & A];
  (b, a);
}

equiv reorder_sum_left_law[A][B](a: A) {
  reorder_sum(__left__[A][B](a))[B | A];
  __right__[B][A](a);
}
```

The smoke-test cases (`reorder_prod_case`, `reorder_sum_case` in `main`)
exercise the same forms against the host `String` type.

<!-- markdownlint-disable-next-line MD033 -->
<a id="narrow_prod--truncation"></a>

### `narrow_prod` — truncation

Drops product factors whose type is not in the target's multiset; the target
multiset must be a sub-multiset of the source's. Glue is a `__fst__` /
`__snd__` chain picking the kept slots. R-Identity-Prod-elim (dropping a `()`)
falls out as a sub-multiset projection.

```text
equiv narrow_prod_law[A][B](a: A, b: B) {
  narrow_prod((a, b))[A];
  a;
}
```

`narrow_prod` requires a target. Requesting the original type preserves every
slot:

```text
equiv narrow_prod_identity_target_law[A][B](a: A, b: B) {
  narrow_prod((a, b))[A & B];
  (a, b);
}
```

### `narrow_sum` — codiagonal collapse

Consolidates same-typed source arms onto fewer target arms, with **type-set
equality on non-`!` types** (every non-`!` source type must appear in the
target). A source `!` arm drops freely — the explicit `!`-arm carve-out —
because no value inhabits it. Glue is `__either__` routing each source arm to
the target arm sharing its type. Dropping a *distinct* non-`!` arm (`A | B → A`)
is **rejected**: that is partial sum narrowing, which is `match`'s territory.

```text
equiv narrow_sum_left_law[A](a: A) {
  narrow_sum(__left__[A][A](a))[A];
  a;
}

equiv narrow_sum_drops_bottom_law[A](a: A) {
  narrow_sum(__left__[A][!](a))[A];
  a;
}
```

`narrow_sum_` derives the maximal narrowing: the source's non-`!` arms
deduplicated by type in first-occurrence order. An all-`!` source yields `!`:

```text
equiv narrow_sum_default_law[A][B](a: A) {
  narrow_sum_(__left__[A][B](a));
  __left__[A][B](a);
}
```

### `widen_sum` — capacity extension

Injects the source into a wider sum target whose extra arms are unreachable;
the source multiset must be a sub-multiset of the target's. Glue is a
`__left__` / `__right__` chain placing the source value at its target slot.
Adding a `!` arm (R-Identity-Sum-intro) is a degenerate widening.

```text
equiv widen_sum_law[A][B](a: A) {
  widen_sum(a)[B | A];
  __right__[B][A](a);
}

equiv widen_sum_identity_target_law[A](a: A) {
  widen_sum(a)[A];
  a;
}
```

`widen_sum` requires a target. It is the single most-used spine form in adopter code: it is how a
value enters a sum at all (the optics library builds every `(A | .)` "hit"
and "miss" arm with it).

### `widen_prod` — diagonal

Extends the source to a wider product target by **duplicating source slots**
(the diagonal) and synthesizing the Unit value `()` at `.`-typed target slots; the
source multiset must be a sub-multiset of the target's. The source-order
duplication rule: target slot *k* of type `T` reads source slot *k* of type
`T` if it exists, else source slot 0 of that type. This is the one spine form
that uses a source value more than once.

```text
equiv widen_prod_law[A](a: A) {
  widen_prod(a)[A & . & A];
  (a, ((), a));
}
```

### `flatten_prod` / `flatten_sum` — iterative associativity

Un-nest left-leaning structure at the outer axis, applying
`Prod(Prod(L1, L2), R) → Prod(L1, Prod(L2, R))` (and its sum dual) repeatedly
until the source's shape equals the target's. The arm/factor multiset is
preserved at every step — flatten never adds, drops, or reorders across types.
The target is **required** (un-nesting depth is genuinely target-directed);
the form identity-short-circuits when the source already matches.

```text
equiv flatten_prod_law[A][B][C](a: A, b: B, c: C) {
  flatten_prod(((a, b), c))[A & B & C];
  (a, (b, c));
}

equiv flatten_prod_multistep_law[A][B][C][D](a: A, b: B, c: C, d: D) {
  flatten_prod((((a, b), c), d))[A & B & C & D];
  (a, (b, (c, d)));
}

equiv flatten_sum_law[A][B][C](b: B) {
  flatten_sum(__left__[A | B][C](__right__[A][B](b)))[A | B | C];
  __right__[A][B | C](__left__[B][C](b));
}
```

### `one_prod` / `one_sum` — focused pickers

`one_prod` picks the **first** source product slot whose type equals the
target (first-wins). `one_sum` requires a target whose reflected outer type
is not a sum. Every non-`!` source spine arm must have that type; `!` arms
are eliminated by absurdity. A single non-sum source is returned unchanged
when requested at its own type. `one_prod_` selects
the first right-spine slot; a product nested in that slot stays intact.
For example, `(A & B) & C` yields `A & B`, while tuple `head` recursively
flattens that source and yields `A`. Unit is a single spine slot, so
`one_prod_(())` yields Unit. A faithful explicit target checks that selected
result without choosing another slot.

`one_sum_` chooses the first non-`!` arm on the right sum spine and checks
that every other non-`!` arm has the same non-sum type. Thus `! | A` and
`A | !` both yield `A` when the reflected `A` is a non-sum slot. If all
arms are `!`, including a plain `!` source, the natural result is `!`;
`one_sum` can instead eliminate that source to any determined non-sum
target. An explicit result argument on `one_sum_` checks its natural result
without changing the choice.

These rules inspect the reflected spine, without flattening nested sums.
`(A | A) | A` is rejected because its first slot is itself a sum. Products,
functions, nominal types, and forall types remain opaque slots even when
they contain sums. Rigid generic variables and saturated higher-kinded
applications are known slots; distinct variables do not count as equal.
Unit is also a single slot. Only actual `!` slots receive Bottom handling;
the macros do not search for other uninhabited types.

```text
equiv one_prod_law[A][B](a: A, b: B) {
  one_prod((b, a))[A];
  a;
}

equiv one_prod_default_law[A][B](a: A, b: B) {
  one_prod_((a, b));
  a;
}

equiv one_sum_left_law[A](a: A) {
  one_sum(__left__[A][A](a))[A];
  a;
}

equiv one_sum_ignores_bottom_law[A](a: A) {
  one_sum(__left__[A][!](a))[A];
  a;
}

equiv one_sum_natural_leading_bottom_law[A](a: A) {
  one_sum_(__right__[!][A](a));
  a;
}
```

`one_prod` is the spine palette's workhorse for projecting a component out of
a product by its type — the operation the optics library uses to pull a getter
or setter out of the pair an optic *is*.

### `fit` — the recursive composer

`fit` is the form a user reaches for when they do not want to name the axis.
It composes `narrow_sum`, `narrow_prod`, and `widen_sum` per a
**narrow-before-widen** discipline, recursing on **spine slots** (the
structural axis at each level) and on **function arrows** (the variance axis
through `->`). It deliberately **excludes `widen_prod`** — the no-duplication
guarantee is `fit`'s: every source factor's value flows to at most one target
slot. Users who want duplication reach for `widen_prod` by name.

```text
equiv fit_widen_sum_law[A][B](a: A) {
  fit(a)[A | B];
  __left__[A][B](a);
}

equiv fit_recursive_product_law[A][B][C](a: A, b: B, c: C) {
  fit(((a, b), c))[A & C];
  (a, c);
}

equiv fit_recursive_sum_law[A][B][C](a: A, b: B) {
  fit(__left__[A & B][C]((a, b)))[A | C];
  __left__[A][C](a);
}
```

**Function-arrow variance.** When source and target are both function types,
`fit` recurses through `->` with variance — **contravariant** on the
parameter (target's param flows into the source's), **covariant** on the
return. The synthesized adapter is a wrapping lambda whose call shape matches
the target. The two function laws pin both polarities:

```text
equiv fit_function_param_law[A][B](f: (A | B) -> ., a: A) {
  fit(f)[A -> .](a);
  f(__left__[A][B](a));
}

equiv fit_function_return_law[A][B](f: A -> (A & B), a: A) {
  fit(f)[A -> A](a);
  __fst__[A][B](f(a));
}
```

**Bottom source — R-Strict-Initial.** When the source type is `!`, `fit`
emits `__absurd__` at any walk depth, encoding the initial-object law (`!` has
no inhabitants, so the unique morphism `! → T` is trivial). The load-bearing
case is the covariant function-arrow return position when a source function
returns `!`: a wrapper around `panic_fn : String -> !` coerced to
`String -> Int` composes cleanly because the never-reached return
absurd-coerces.

```text
equiv fit_bottom_law[A](impossible: !) {
  fit(impossible)[A];
  __absurd__[A](impossible);
}
```

`fit` rejects polymorphic source / target at the top-level function-arrow
walk (coercing under a `[A]`-binder needs instantiation machinery the engine
does not have), and short-circuits to the receiver when source and target are
already `equiv`-equal. The framing is not "use `fit` for everything": it is
the safe starting point, and the axis-specifics read better when the operation
is simple enough to name.

## The algebraic palette

Six forms over the DNF engine. All six share a common core —
associativity / distributivity / commutativity-where-forced, plus identity
absorption (`A & . ↔ A`, `A | ! ↔ A`) — and the name chosen at the call site
gates which length-changing rules the engine may additionally apply:

| Rule | `iso` | `into` | `onto` | `align` | `ease` | `atom` |
|---|:-:|:-:|:-:|:-:|:-:|:-:|
| Associativity, distributivity, identity absorption | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Commutativity (source-order pinned) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Sum widening (`A → A \| B`) | ✗ | ✓ | ✗ | ✓ | ✓ | ✗ |
| Product duplication (`A → A & A`) | ✗ | ✓ | ✗ | ✗ | ✗ | ✗ |
| Product projection (`A & B → A`) | ✗ | ✗ | ✓ | ✗ | ✓ | ✓ |
| Sum collapse (`A \| A → A`) | ✗ | ✗ | ✓ | ✓ | ✓ | ✓ |

A branch has an ordered list of factors and a path of sum choices. Products
append the lists from both children, including a product on the left. A sum
prefixes the choice of arm. Unit contributes no factors and Bottom contributes
no branches. Reading the choices back in the same order reconstructs each sum
tag. For example, the two arms of `A | A` have the same list of factors but
different paths. The laws `iso_repeated_arm_law` and `into_repeated_arm_law`
check the right tag.

Within each branch, matching takes the first remaining factor of the requested
type. A permutation uses every factor once. A projection can leave factors
unused. Duplication uses all the original factors first within each type,
then copies its first occurrence for extra positions.

Across branches, `into` needs a distinct destination for every source.
`onto` needs a distinct source for every destination and somewhere to send
each additional source. A bijection needs both. Exact ordered factor lists
pair in occurrence order. If another branch needed that partner, it can take
the displaced partner instead because the factor relation is transitive.
For the remaining branches the library follows compatible alternatives until
a free partner is reached, then shifts each assignment along the path. It
marks a candidate before following its existing assignment so each recursive
step considers a new partner. If none is free, every reachable candidate
already serves a reachable branch. Including the new branch leaves too few
places for these branches. The requested assignment is impossible.

For instance, to project `(A & B) | (B & C) | (C & D)` onto `A | B | C`,
only the first branch can provide `A`. That leaves the second branch to supply
`B` and the third to supply `C`, as checked by `onto_forced_projection_law`.
Coverage here concerns structural branches. Projecting away a factor of an
abstract type cannot prove that the host supplies an inhabitant of that type.

### `iso` — bijection

Rearrangement (associativity, distributivity, commutativity-where-forced)
plus identity absorption — source and target have the same value-set,
reshuffled. The distributivity round-trip `A & (B | C) ↔ (A & B) | (A & C)` is
the headline thing the spine palette cannot do.

```text
equiv iso_reorder_law[A][B](a: A, b: B) {
  iso((a, b))[B & A];
  (b, a);
}

equiv iso_distribute_law[A][B][C](a: A, b: B) {
  iso((a, __left__[B][C](b)))[(A & B) | (A & C)];
  __left__[A & B][A & C]((a, b));
}

equiv iso_undistribute_law[A][B][C](a: A, b: B) {
  iso(__left__[A & B][A & C]((a, b)))[A & (B | C)];
  (a, __left__[B][C](b));
}
```

### `into` — injection

Strict superset of `iso`: adds sum widening (`A → A | B`) and product
duplication (`A → A & A`, the diagonal). Type widens; no information lost. Use
`into` when you want the compiler to reject data loss. Like-typed widening
pins source order — the *k*th source branch of type `T` maps to the *k*th
target slot of type `T`.

```text
equiv into_duplicate_law[A](a: A) {
  into(a)[A & A];
  (a, a);
}

equiv into_like_typed_source_order_law[A][B](first: A, b: B, second: A) {
  into((first, (b, second)))[A & A & B];
  (first, (second, b));
}
```

`into(e : !)` is realizable through the existing rules (widen to `! | B`,
absorb the identity) and reduces operationally to `__absurd__(e)` — so `into`
and `__absurd__` are the same operation with two surface entry points, the
"Kio' primitive + surface convenience" pattern.

### `onto` — surjection

Strict superset of `iso`: adds product projection (`A & B → A`) and sum
collapse (`A | A → A`). Type narrows; values may identify. Sum *narrowing*
(`A | B → A`) is **not** included — it is partial, so it belongs to `match`.

```text
equiv onto_project_law[A][B](a: A, b: B) {
  onto((a, b))[A];
  a;
}
```

### `align` — payload-preserving

Strict superset of `iso`: adds sum widening and sum collapse, but **not**
product projection (it would lose payload data) and **not** product
duplication. The call-site guarantee: no factor data is dropped.

```text
equiv align_sum_law[A][B](a: A) {
  align(a)[A | B];
  __left__[A][B](a);
}
```

### `ease` — no-duplication coercion

Strict superset of `iso`: adds sum widening, sum collapse, **and** product
projection in a single form, but **excludes** product duplication — every
source factor flows to at most one target slot. `ease` fills the gap where a
coercion mixes sum widening with product projection, which neither `align`
(no projection) nor `onto` (no widening) covers alone.

```text
equiv ease_project_law[A][B](a: A, b: B) {
  ease((a, b))[A];
  a;
}
```

`ease` also recognizes function-typed source and target with the same
variance walk over `->` that `fit` uses (contravariant parameter, covariant
return), running its own DNF rule set at each leaf — the algebraic-palette
entry for higher-order function adaptation. It rejects polymorphic source /
target and short-circuits to the receiver when the two function types are
already `equiv`-equal.

When `fit` or `ease` adapts a function whose result is a product, the
projections of one returned product share one call. For a provider that reads
two fields together, reversing the fields therefore preserves the pair from
the same read.

### `atom` — focused single-value picker

Same rule set as `onto` (projection plus collapse), restricted so the target
`T` must DNF-normalize to a **single arm** — atom, nominal, or product. A
multi-arm sum target is rejected. Within an arm, like-typed components resolve
by source order (first-wins). The target can be written explicitly, as in
`atom((a, b))[A]`, or inferred from the expected result type. A call needs
enough context to determine its target even when the source has only one
component.

```text
equiv atom_project_law[A][B](a: A, b: B) {
  atom((a, b))[A];
  a;
}
```

## `match` — dispatch

`match` is the dispatch macro: its direct call `match (value) { clauses }`
projects a `product` block into the clause value, then builds explicit
structural dispatch over the scrutinee. A single product-valued entry may
supply a preassembled clause tuple. Each clause is an expression
of function type whose parameter type is the **dispatch pattern**; `match`
deliberately supplies no expected parameter shape from the scrutinee or common
result: the written parameter type determines which branches it accepts.
The [sums guide](../guides/sums.md#matching-a-sum) explains catch-all clauses and
the requirement that each clause add coverage.
Dispatch is **per DNF branch**, first clause that fits wins, and the chosen
clause is *called* with its argument reconstructed from the matched scrutinee
components. If no clause accepts a branch, the diagnostic names the first
uncovered branch.

When a clause lacks a function type, `match` reports its position and uses
`__macro_error_at__` with the quoted clause. For a preassembled tuple the
compiler can mark the expression supplying the tuple. The clause number
then tells you which component to inspect.

Every clause must return the same type. A surrounding return annotation can
select that type; otherwise an independently known clause result can determine
it. The other results must agree, even for a clause that an earlier clause
shadows. Reordering clauses can change which handler runs, but cannot resolve
a disagreement between their result types. To return different alternatives
of one sum, construct that sum explicitly in each clause with `widen_sum`.

Polymorphic clauses declare their own type binders and parameter types.
`match` specializes those binders against each compatible source branch.
The package's `match_polymorphic_clause_case` uses a clause
`.[A](_value: A) { "match polymorphic: ok\n" }` whose result is `String`,
independent of `A`. A body that independently determines its result can
return a value of a clause's own type parameter. See the
[marked-implementation guide](../guides/macros.md#marked-fills-implementations).

For a polymorphic clause the library first tries the entire source branch.
It checks exact alternatives before trying individual factors in source
order. To specialize a projected product it considers distinct source
positions for the slots from left to right. A structural mismatch rules out
that prefix. A type parameter still unknown in a prefix may be determined
by a later slot. For instance, a slot of type `U` can take two factors
if a `Box[U]` elsewhere in the same alternative determines `U` to be a
product. It can also take no factors if `U` is Unit.

The alternative used to infer the binders must itself fit after
specialization. The generated call can then use any fitting alternative
of the specialized parameter. It first tries to consume the entire source
spine in order. If that fails, an exact match for the whole branch still
takes precedence over projections and rearrangements. For example, given
`((A & B) & C)` and a parameter of type `A | ((A & B) & C)`, it keeps
all three values in the second arm. The laws `match_left_grouped_law`
and `match_right_grouped_law` check both groupings.

A single slot can also supply a whole argument. Consider `((f, x), c)`
with `f: A -> (A & B)`, `x: A` and `c: C`. A clause `.(g: A -> A, a: A)`
can use the pair `(f, x)` by projecting the first component of `f`’s
result. The coverage check remembers which slot fit. If the whole branch
cannot supply the argument, dispatch takes the first slot of that type.
Equal slots give the same answer to the type check, so the first one is
also the first that fit. The law `match_first_fitting_slot_law` uses two
such slots with different values.

When a function needs adapting, the adapted value is bound once. The
same reconstruction step then puts the result into the selected product
and sum structure. `match_adapt_grouped_alternative_law` checks the sum
tag inside a nested pair. `match_alternative_order_law` checks the tag
when two alternatives differ only in their product grouping.

The clause result can still be unknown while the library examines the
parameter. See `match_exact_result_law` for an example with a known
parameter and an inferred result.

The generated decision tree uses the same DNF branches as the coverage
check. At a product, both child values supply factors to the branch. At a
sum, dispatch continues with the selected child. The reconstruction uses
each selected factor once and inserts the chosen parameter's sum tags.
`match_left_nested_order_law` checks the order of two occurrences of the
same type across a nested product.

The implementation uses `impl(fills)` to connect these clause results to the
call's terminal result. Its private natural entry visits clauses in written
order, specializes polymorphic clauses against compatible source branches,
and records every result type with `__fill_result__`. A source-derived result
handle supplies the dispatch recipe; the relations are adopted together.
It returns the generated dispatch term with that fill context. The public
`match_checked` helper retains its explicit target argument and shares the
same traversal using `__fill__`. These compile-time checks consider all clause results;
the generated runtime dispatch calls only the first fitting handler for the
active branch. [Defining macros](../guides/macros.md) explains the
fill API for readers who want to follow or adapt the implementation.

```text
equiv match_left_law[A][B](a: A) {
  match (__left__[A][B](a)) {
    (.(x: A) { x }, .(_y: B) { a });
  };
  a;
}

equiv match_right_law[A][B](b: B) {
  match (__right__[A][B](b)) {
    (.(_x: A) { b }, .(y: B) { y });
  };
  b;
}
```

A clause slot may be a compound product or a reordered packet, not only an
atom — the same structural fit that handles any slot reconstructs it:

```text
equiv match_product_packet_law[A][B](a: A, b: B) {
  match ((a, b)) {
    .(x: A, _y: B) { x };
  };
  a;
}

equiv match_reordered_packet_law[A][B](a: A, b: B) {
  match ((a, b)) {
    .(_y: B, x: A) { x };
  };
  a;
}

equiv match_recursive_packet_law[A][B][C](a: A, b: B, c: C) {
  match (((a, b), c)) {
    .(_x: A, z: C) { z };
  };
  c;
}
```

`match` desugars to a `let`-bound lambda per clause plus nested `__either__`
calls for sum discrimination and the projection intrinsics for product
destructure — no `match` form survives into Kio'. The surface contract is in
[`specs/language.md` § Pattern matching](../../specs/language.md#pattern-matching);
the optics case study [`docs/poc/optics.md`](optics.md) shows `match` used in
anger to eliminate option arms and destructure pairs.

<!-- markdownlint-disable-next-line MD033 -->
<a id="derive--instance-deriving"></a>

## `derive` — instance deriving

`derive(<candidates>)[<TargetType>]` constructs a value of a requested target
type by composing caller-supplied candidate `fn`s, threading each candidate's
semantic domain components as sub-goals to discharge from the same set,
until the target is produced. The candidate argument is `()` for no candidates, one
function expression for a singleton, or a product tuple for multiple
functions; every candidate must be function-typed. `derive` finds the
**unique** composition — two distinct derivations is an error, none is an
error — with kind-aware unification and a static termination guarantee from
the candidates' shapes alone. The target type is the trailing slot; it may be
omitted, or written `_`, when a check-mode position pins it.

To report a non-function candidate, `derive` counts the candidates already
checked. It projects past that many components of the original quotation
and passes the offending candidate to `__macro_error_at__`. The generated
code uses a separate local binding to evaluate the candidates once.
Keeping the original quotation for the diagnostic preserves the caller’s
location without adding another runtime use.

The simplest cases pick one target from a candidate argument:

```text
equiv derive_explicit_law() {
  derive((derive_unit_rule, derive_string_rule))[String];
  derive_string_rule();
}

equiv derive_expected_law() {
  derive((derive_unit_rule, derive_expected_rule))[String];
  derive_expected_rule();
}

equiv derive_explicit_unit_law() {
  derive(derive_unit_rule)[.];
  derive_unit_rule();
}

equiv derive_unit_parameter_law() {
  derive(derive_unit_parameter_rule)[String];
  derive_unit_parameter_rule(());
}
```

Only candidate rules produce values. Consequently `derive(())[T]` reports
that no candidate rule derives `T` for every target `T`, including `.`,
structurally inhabited product or sum types, and opaque nominal types. A candidate
with no source parameters and one whose sole source parameter is `.` both have
the logical zero-slot shape `. -> R`, so each is an ordinary base rule. Such a
rule can explicitly produce any `R`, including `.`, a host type, a product, a
sum, or a Unit-payload nominal type. A Unit parameter within a multi-slot value
group remains an ordinary precondition. Every non-Unit domain is traversed
using the right product spine: each left component is one prerequisite and
the traversal continues through the right component. Declaration parameter
grouping does not affect these prerequisites. Thus split parameters, one
product parameter, and a grouped final product tail obey the same rule.

Every candidate's prerequisites must be structurally smaller than its result
for every specialization of that candidate's declared type parameters.
Transparent aliases are unfolded, and each prerequisite is checked separately.
A type parameter may occur no more often in a prerequisite than in the
result. This includes occurrences as the head of a type application.
A product exposed by specialization may split the final slot into smaller
prerequisites. Validation checks the whole explicit candidate set before
searching for the target. An explicitly specialized candidate such as
`rule[Base]` is checked at its own type.

A rule's result can begin with a type constructor supplied by one of its
binders. In `derive_produce_rule`, the result `F[Box[.]]` matches
`Box[Box[.]]` with `F` bound to `Box`. The candidate index retains this rule
for specialization. A universal result can also contain a binder that needs
specialization, as in `derive_universal_result_law`.

Count complete derivations recursively. A rule with no prerequisites supplies
one choice. For each other rule, combine one choice from each prerequisite.
A missing prerequisite rules out the entire candidate, even if another
prerequisite has several derivations. If all are available, two choices for
one prerequisite already give two compositions. Counts from different rules
add. Once one complete composition is known, finding any other is enough to
report ambiguity. Strict decrease of each prerequisite makes this argument
an induction on the goal's structural size.

The paired laws exercise both product grouping and a grouped final tail:

```text
equiv derive_product_domain_law() {
  derive((derive_split_domain_rule, derive_base_rule))[Derived_wrap[Derived_base]];
  derive((derive_tuple_domain_rule, derive_base_rule))[Derived_wrap[Derived_base]];
  derive_split_domain_rule(derive_base_rule(), derive_base_rule());
}

equiv derive_grouped_tail_law() {
  derive((derive_tail_domain_rule, derive_base_rule))[Derived_wrap[Derived_base]];
  derive_tail_domain_rule(derive_base_rule(), (derive_base_rule(), derive_base_rule()));
}
```

A candidate with a precondition makes resolution **recursive** — the
precondition is a sub-goal discharged from the same candidate set:

```text
equiv derive_recursive_law() {
  Derived_wrap.get[Derived_base](derive((derive_wrap_rule, derive_base_rule))[Derived_wrap[Derived_base]]);
  ();
}
```

with the candidates (verbatim from `main`):

```text
fn derive_base_rule() -> Derived_base { Derived_base.mk(()) }

fn derive_wrap_rule(_base: Derived_base) -> Derived_wrap[Derived_base] {
  Derived_wrap.mk[Derived_base](());
}
```

`derive_wrap_rule`'s value parameter `Derived_base` is a precondition: the
resolver discharges it via the explicit zero-slot `derive_base_rule`, then
applies `derive_wrap_rule` to the result. This is the same recursion that,
scaled up, composes a monad-transformer stack — each transformer rule's
precondition is the inner instance, one type-constructor-wrap smaller, so
resolution terminates. The package also exercises **polymorphic** derivation
(a candidate with a `[A]` binder bound from the goal) and the **derived
`Functor[Identity]`** pick the
[`hkt` case study](hkt.md) uses:

```text
equiv derive_polymorphic_law() {
  Witness.get[String](derive((derive_unit_rule, derive_witness_rule))[Witness[String]]);
  ();
}

equiv derive_functor_law() {
  Identity.get[String] (
    , Functor.get(derive((box_functor, identity_functor))[Functor[Identity]])[String][String] (
        , (.(value) { value }, Identity.mk("derive functor: ok\n"))
        )
    );
  "derive functor: ok\n"[String];
}
```

**Open-world.** The candidate set is exactly the function expressions the
candidate argument literally supplies — `derive` reaches no implicit pool,
so adding a `fn` anywhere in the package cannot change resolution at an
existing site. A "module handle"
candidate is rejected for the same reason. The synthesized derivation is a
nested call tree of ordinary `fn` applications — no `derive` form survives,
and no runtime machinery is added. The surface contract is in
[`specs/language.md` § The `derive` macro](../../specs/language.md#the-derive-macro).

## The rest of the vocabulary

The package ships more imported macros, each `equiv`-pinned in `main` and
mapped in [`using-libraries.md`](../guides/using-libraries.md):

- **`lookup` / `contains`** ([`lookup.kio`](../../test-data/poc/macros/workdir/src/lookup.kio))
  — look up a requested type in a sum, returning the value with that
  type or absence (`lookup`) or a structural yes/no result
  (`contains`). For a requested `Foo`, `lookup` returns `Foo | .`,
  preserving the `Foo` wrapper; use `Foo.get` after matching the present arm
  to read its payload. `contains` returns `Lookup_bool = . | .`: the left
  arm means present and the right arm absent. The module's `true()` and
  `false()` functions construct those arms. Use the positional
  [`__either__`](../guides/builtin-modules.md) eliminator, brought into scope
  with `import __intrinsics__;`, to give the left and right arms separate
  handlers: both carry Unit, so type-directed
  `match` cannot distinguish them. This is not a host `Bool` condition:

  ```text
  equiv lookup_present_label_law(a: I32) {
    lookup(widen_sum(Foo.mk(a))[Foo | (Bar & Flag)])[Foo];
    __left__[Foo][.](Foo.mk(a));
  }
  ```

- **Tuple macros** ([`tuple_macros.kio`](../../test-data/poc/macros/workdir/src/tuple_macros.kio))
  — `head`, `tail`, `last`, `concat`, `flatten`, `group`, `split`,
  `zip`, `map`, `distinct` over product spines. `head` and `last`
  select the first and last slots; `tail` removes the first slot.
  `concat` joins two product spines, while `flatten` removes left nesting
  and `group` introduces the requested grouping. `split` divides a product
  into the requested prefix and suffix. `map` applies a product of functions
  slot by slot, and `distinct` keeps the first slot of each reflected type.
  `zip` pairs corresponding slots, as this law shows:

  ```text
  equiv tuple_zip_law[A][B][C][D](a: A, b: B, c: C, d: D) {
    zip((a, b))((c, d))[(A & C) & B & D];
    ((a, c), (b, d));
  }
  ```

- **Row macros** ([`row_macros.kio`](../../test-data/poc/macros/workdir/src/row_macros.kio))
  — `record` / `record_`, `with` / `with_`, and `select` construct, update, and select ordinary
  product slots. Selectors are functions, such as nominal projectors:

  ```text
  equiv row_with_single_update_law(old: I32, new: I32, b: String) {
    (Foo.mk(old), Bar.mk(b)).>with_ { Foo.mk(new) };
    (Foo.mk(new), Bar.mk(b));
  }

  equiv row_select_multi_law(a: I32, b: String) {
    (Foo.mk(a), Bar.mk(b)).>select { Foo.get; Bar.get };
    (a, b);
  }
  ```

  `with_` matches exact field types and puts updates first; `record_` keeps
  written field order. `record` and `with` require a target and can permute
  their results to that product type. `select` returns its
  results in selector order. See the [row guide](../guides/products.md) for a
  complete example and the rules for repeated slots and evaluation order.
  The same module exports the ordinary `row_pair[A][B]` function, which
  constructs `A & B` from its two arguments. Its right-associative
  `op _ * __` calls that function; select the operator explicitly in an import
  when using that spelling.

- **`type_of`** ([`type_of.kio`](../../test-data/poc/macros/workdir/src/type_of.kio))
  — reflects a type argument into the library's `Type_rep` tree. Its nodes
  distinguish unit (`Rep_unit`), bottom (`Rep_bottom`), products
  (`Rep_product`), sums (`Rep_sum`), functions (`Rep_function`), and opaque
  leaves (`Rep_opaque`). Products and sums carry two child trees; functions
  carry parameter and result trees. The `rep_unit`, `rep_bottom`,
  `rep_product`, `rep_sum`, `rep_function`, and `rep_opaque` builders construct
  these values, and `Type_rep.get` opens a tree for inspection:

  ```text
  equiv type_of_product_law() {
    type_of[. & .](());
    rep_product(rep_unit(), rep_unit());
  }
  ```

- **`show`** ([`show.kio`](../../test-data/poc/macros/workdir/src/show.kio)) —
  evaluates and saves the supplied value once, then builds a renderer for it.
  This happens even for unit or when the renderer is never called. If producing
  the value fails, renderer construction fails. Calling that renderer takes two
  arguments: a string-concatenation function and a tuple of converters for
  the value's host types. Each call evaluates those arguments normally and
  renders the saved value. In the demo, `show(("show", (42, .t)))` uses
  converters of type `(String -> String) & (I32 -> String) & (Bool -> String)`;
  applying its renderer to `string_concat` and those converters produces
  `"(show, 42, true)"`. The supported shapes are host leaves, unit, products,
  sums, and bottom. Products render as tuples and sums as `left(...)` or
  `right(...)`; opaque nominal values and function values are rejected.

These five show the breadth of what an imported macro can express
once it has the reflected-type API: structural search (`lookup`), spine
arithmetic (`tuple_*`), type-directed row manipulation (`row_*`), type
reflection (`type_of`), and code generation (`show`) — all ordinary library
code, all removed before Kio'.

## What `main` prints

`main` chains every `_case` function and prints one line per family. Running
the package chains `kio check`, `kio test`, the per-backend build, and the
runner; the output is:

```text
macros: ok
match right: ok
match infer left: ok
match right: ok
match polymorphic: ok
contains macro: ok
tuple macros: ok
row macros: ok
derive explicit: ok
derive expected: ok
derive polymorphic: ok
derive recursive: ok
derive polymorphic recursive: ok
derive functor: ok
type reflection: ok
(show, 42, true)
boolean operators: false, true, true, true
```

<!-- markdownlint-disable-next-line MD033 -->
<a id="adopting-the-macros"></a>

## Adopting the macros

To use these macros in your own package, **depend on `macros`** rather than
copying its modules — declare it as a dependency and import the macro
modules under the dependency's local name. The dependency mechanism (the
`<local>.dep.kio` form, local-path vs. git sources, and the lock file) is
documented once in
[`pkg.md` § Dependency files](../guides/pkg.md#dependency-files);
this page only notes what is macro-specific.

Create `macros.dep.kio` at the root of the consuming package:

```kio {variant=dependency}
dep macros;

source {
  git "https://github.com/jdevuyst/kio/";
  ref "main";
  path "test-data/poc/macros/workdir/macros.pkg.kio";
}
```

Run `kio dep fetch` from that package root. It records the selected path
and commit in `macros.lock.kio`, saves the originals in `deps/orig/macros/`
and prepares the modules in `deps/remapped/macros/`. A consumer of `if`
uses the concrete Boolean type declared by `macros/types`.

<!--kio {harness=imports_check placeholder="__INSERT_CODE_HERE__"}
bridge { kiodoc; }
mod kiodoc;
__INSERT_CODE_HERE__
-->

```kio {@imports_check}
import macros/control { macro if }
import macros/types { type Bool }
```

Use `Bool` for conditions and the host functions that produce them. To share
an existing Boolean identity instead, add this mapping to `macros.dep.kio`
before fetching or run `kio dep remap macros` after adding it.

```text
rehost macros/types to app/types;
```

Here `app/types` declares the consumer's `host type Bool role(bool);`.
Materialization replaces the library's `Bool` with an ordinary alias to that
exact type. Bridge the chosen host-capability provider with the entries your
host calls. [Rehosting](../guides/pkg.md#rehosting-a-dependencys-host-items-with-rehost)
explains compatible provider declarations; [Using libraries](../guides/using-libraries.md#the-minimal-dependency-workflow)
explains locks, materialized sources and contract discovery.

Pick the macro modules your code calls — `control` for `if` and Boolean operations,
`sequence` for `scope` and `do`, `spine_macros` for the spine palette,
`algebraic_macros` for the algebraic one, `match` for `match`,
`derive` for `derive`, and so on. The coercion and dispatch macros import `macro_util` themselves.
Only authors using its helpers directly, such as `checked_sum_dispatch`,
need to import it. With `macros` declared under
the local name `macros`, the modules re-root beneath it:

```kio {@imports_check}
import macros/match { macro match }
import macros/spine_macros { macro fit }
```

Select each macro with `macro name`; calls use the local name directly.
The [`macros.md`](../guides/macros.md) guide covers
the compile-time API if you want to *write* one rather than reuse these.

## See also

- [Defining macros](../guides/macros.md) — the declaration ABI and
  `import __comptime__;` reflected-type API.
- [Building and testing macros](../guides/macro-authoring.md) —
  complete generators, calls, and verification.
- [Using libraries](../guides/using-libraries.md) — the
  module map of this same package.
- [The optics library](optics.md) — a library *built on* the spine palette and
  `match`, with its own `equiv` laws.
- [Higher-kinded types](hkt.md) — uses `derive` for a single-target instance
  pick.
- [`specs/language.md` § macros are imported, not ambient](../../specs/language.md#macros-are-imported-not-ambient)
  — the call mechanism every form here shares.
- [`specs/formal/equiv.md`](../../specs/formal/equiv.md) — how the `equiv`
  laws above are discharged.
- [`test-data/poc/macros/`](../../test-data/poc/macros/) — the full worked package
  this case study reads through.
