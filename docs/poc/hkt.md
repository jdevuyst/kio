# Case study: higher-kinded types (`hkt`)

This case study follows the
[`hkt` package](../../test-data/poc/hkt/), one runnable program that combines
higher-kinded types with explicit operation dictionaries. The definitions
below are the program's own source.

The `hkt` package is a **worked example**. It uses two wrappers, `Box` and
`Identity`, to show how the same functions can work with both. You’ll see
how to pass a type constructor, supply operations in a dictionary, sequence
steps with `do` and derive an instance with `derive`.

Two companion documents cover the same ground from different angles, and this
case study links to them rather than restating them:

- [`higher-kinded-types.md`](../guides/higher-kinded-types.md)
  is the **language reference** for the HKT machinery — kind annotations,
  type-constructor application, the polymorphic nominal payload contract,
  multi-arity type constructors, instance dictionaries, and explicit
  conversions. Read it for the
  *why* behind any mechanism this case study merely *uses*.
- [`docs/poc/macros.md`](macros.md) is the **macro-POC case study**, where
  `derive`'s resolution algorithm — including the recursive and polymorphic
  derivations a monad-transformer stack needs — is exercised against `equiv`
  laws. This page uses only the simplest `derive` shape (a single-target
  pick); the macro POC covers the rest.

What this page adds is the *single-program* view: how all of those pieces
sit together in one package whose `main` runs on every backend.

## What the package contains

The package name is `hkt`. Its `workdir/` is laid out like any worked-example
POC:

- [`hkt.pkg.kio`](../../test-data/poc/hkt/workdir/hkt.pkg.kio) — the package
  file: a `build { ... }` block targeting `js`, `ts`, `python`, `java`,
  `kio-prime`, `rust`, `go`, `swift`, and `haskell`, and a `bridge { ... }`
  block exposing the `testapi` host modules
  (`testapi; testapi/**; macros/testapi;`).
- [`src/testapi/main.kio`](../../test-data/poc/hkt/workdir/src/testapi/main.kio) —
  the two wrappers, the dictionaries, the functions that use them and `main`.
- `src/testapi.kio` and `src/testapi/{io,text,fmt}.kio` — host-boundary scaffolding
  (`host type` / `host fn` declarations) standing in for the capabilities a
  real host supplies. The program uses three of them: `String`, `print`, and
  `string_concat`. A user replaces this scaffolding with their own host.
- `macros.dep.kio` supplies the [macro library](../guides/using-libraries.md).
  Its modules in `deps/remapped/macros/` include `derive.kio`, the shared
  utilities in `macro_util.kio` and `sequence.kio`. The program imports
  `derive` with `import macros/derive {macro derive}` and `do` with
  `import macros/sequence {macro do}`. The latter runs a sequence using an
  explicit bind function.

Running the package chains `kio check`, `kio test`, the per-backend build, and
the runner; `main` prints five lines:

```text
higher-kinded box ok
higher-kinded identity ok
pipeline over Box ok
pipeline over Identity ok
derived functor over identity ok
```

Each line corresponds to one section below.

The snippets in this case study thread together — each picks up where the
previous one left off — and a hidden harness validates them as one growing
program, the same way the POC's `testapi/main` module is one growing module.
The harness supplies `String`, `print` and `string_concat` and imports
`derive` and `do` from the macro library.

<!--kio {harness=hkt placeholder="__INSERT_CODE_HERE__" accumulate}
bridge {
  kiodoc;
}

mod kiodoc;

import derive {macro derive}
import sequence {macro do}

host type String role(str);
host fn print(p0: String);
host fn string_concat(p0: String, p1: String) -> String;

__INSERT_CODE_HERE__
-->

## Two wrappers for the same value

Both `Box` and `Identity` take one type argument. Each stores a single
value of that type.

```kio {@hkt}
pub type { Box[A]: A { pub mk; pub get } }

pub type { Identity[A]: A { pub mk; pub get } }
```

`Box.mk(s)` and `Identity.mk(s)` wrap the same string in distinct types.
A function expecting a `Box[String]` rejects an `Identity[String]`.
A function taking `F[String]` can work with either wrapper if it declares
`[*F]` and the caller supplies the operations it needs.

`Box.get(Box.mk(s))` gives you `s` back. How a host stores the wrapper
depends on the [backend](../../specs/backends/README.md).

See [Type constructors](../guides/higher-kinded-types.md#type-constructors)
for the difference between `[A]` and `[*F]`.

## Instance dictionaries with polymorphic payloads

Four instance nominal types capture the operations the program dispatches over.
Each carries a **polymorphic function** as its payload — the language feature
that makes first-class `Functor[F]` / `Monad[F]` instances possible:

```kio {@hkt}
pub type { Monad[*F]: [A][B] (F[A] & (A -> F[B])) -> F[B] { pub mk; pub get } }

pub type { Functor[*F]: [A][B] ((A -> B) & F[A]) -> F[B] { pub mk; pub get } }

pub type { Pure[*F]: [A] A -> F[A] { pub mk; pub get } }

pub type { Extract[*F]: [A] F[A] -> A { pub mk; pub get } }
```

`[*F]` stands for a constructor that takes one ordinary type. The payloads
use `F[A]` and `F[B]`. Each payload is
itself polymorphic — `Monad`'s `[A][B]` are bound at construction time inside
the lambda literal that goes into `Monad.mk`, and the projector preserves
that polymorphism. So `Monad.get(monad)` yields a value whose remaining
`[A][B]` polymorphism is intact, and one instance handles every carrier pair.

`Pure[F]` supplies a function from `A` to `F[A]`. `Extract[F]` supplies
one from `F[A]` to `A`. A function that takes `[*F]` cannot use `Box.mk`
to produce an `F[A]`. The caller might have chosen `Identity`.
The dictionaries give it the operations for the caller’s choice.

> Why a nominal payload may be a polymorphic function is explained in
> [`higher-kinded-types.md` § Polymorphic nominal payloads](../guides/higher-kinded-types.md).
> For host-side storage and projection, see the [host guides](../README.md#host-integrations)
> and [`specs/backends/README.md` § Polymorphic newtype payloads](../../specs/backends/README.md#polymorphic-newtype-payloads).

## Dictionaries for `Box` and `Identity`

The dictionaries for each wrapper use its `mk` and `get` members.
For example, `box_functor` applies `step` to the value inside a `Box`
and wraps the result in another `Box`.

```kio {@hkt}
fn box_monad() -> Monad[Box] {
  Monad.mk(.[A][B](m, k) { k(Box.get(m)) });
}

fn box_functor() -> Functor[Box] {
  Functor.mk(.[A][B](step, value) { Box.mk(step(Box.get(value))) });
}

fn box_pure() -> Pure[Box] {
  Pure.mk(.[A](x) { Box.mk(x) });
}

fn box_extract() -> Extract[Box] {
  Extract.mk(.[A](m) { Box.get(m) });
}

fn identity_monad() -> Monad[Identity] {
  Monad.mk(.[A][B](m, k) { k(Identity.get(m)) });
}

fn identity_functor() -> Functor[Identity] {
  Functor.mk(.[A][B](step, value) { Identity.mk(step(Identity.get(value))) });
}

fn identity_pure() -> Pure[Identity] {
  Pure.mk(.[A](x) { Identity.mk(x) });
}

fn identity_extract() -> Extract[Identity] {
  Extract.mk(.[A](m) { Identity.get(m) });
}
```

Both `Monad` dictionaries unwrap the input before calling `k`.
The continuation already returns a wrapped result, so the dictionary
can return it directly. The `Functor` dictionaries take an ordinary
function instead and have to wrap its result.

## Unwrap and wrap again

`rewrap` works with either wrapper. It extracts an `A` from its
argument, then wraps that value in the same type of container.

```kio {@hkt}
fn rewrap[*F][A](pur: Pure[F], ext: Extract[F], x: F[A]) -> F[A] {
  Pure.get(pur)(Extract.get(ext)(x));
}
```

For any `F`, the types tell us that `rewrap` takes an `F[A]` and returns
an `F[A]`. Whether it returns the same value depends on the dictionaries.
For `Box`, `box_extract` unwraps the value with `Box.get` and `box_pure`
wraps it again with `Box.mk`. The two operations undo each other. The
`Identity` dictionaries have the same property.

The first two lines of output come from these calls. Each passes
the dictionaries for the wrapper it uses.

```kio {@hkt}
fn run_box(s: String) -> String {
  let wrapped = Box.mk(s);
  let rewrapped = rewrap(box_pure(), box_extract(), wrapped);
  Box.get(rewrapped);
}

fn run_identity(s: String) -> String {
  let wrapped = Identity.mk(s);
  let rewrapped = rewrap(identity_pure(), identity_extract(), wrapped);
  Identity.get(rewrapped);
}
```

## One `do` block for both wrappers

`pipeline` starts with a string wrapped in `F`. It gets the bind
function from `Monad[F]` and uses `Pure[F]` to wrap each new string.

```kio {@hkt}
fn pipeline[*F](monad: Monad[F], pur: Pure[F], seed: F[String]) -> F[String] {
  do (Monad.get(monad)) {
    let prefix <- seed;
    let middle = " ok"[String];
    let trailed <- Pure.get(pur)(string_concat(prefix, middle));
    Pure.get(pur)(string_concat(trailed, "\n"[String]));
  };
}
```

`Monad.get(monad)` projects the `Monad[F]` instance to a value whose
`[A][B]` polymorphism survives — that is what makes it a valid bind function
for `do` against an abstract `F`. Inside the block:

- `let prefix <- seed;` is a bind step: it unwraps `seed : F[String]` and
  names the carrier `prefix : String`.
- `let middle = " ok"[String];` is a pure let — no bind, just a local
  binding interleaved between steps.
- `let trailed <- Pure.get(pur)(...);` lifts the concatenated string back
  into `F[String]` (via the threaded `Pure` instance, since `F` is abstract)
  and binds the next step.
- the final expression is the block's overall `F[String]` result.

The `do` macro evaluates `Monad.get(monad)` once and uses the
result for both bind steps. The following functions run the same
pipeline with different dictionaries.

```kio {@hkt}
fn run_box_pipeline(s: String) -> String {
  let monad = box_monad();
  let seed = Box.mk(s);
  Box.get(pipeline(monad, box_pure(), seed));
}

fn run_identity_pipeline(s: String) -> String {
  let monad = identity_monad();
  let seed = Identity.mk(s);
  Identity.get(pipeline(monad, identity_pure(), seed));
}
```

The two drivers pass different seeds and dictionaries to the same
`pipeline` function. Each unwraps the result with its own projector.

> Sequence projection and the bind-function contract are specified in
> [`specs/language.md` § Monadic `do` blocks](../../specs/language.md#monadic-do-blocks);
> the abstract-vs-concrete lift/project distinction is
> [`higher-kinded-types.md` § Abstract type constructors and generic
> code](../guides/higher-kinded-types.md#abstract-type-constructors-and-generic-code).

## Deriving an instance with `derive`

The last line of output uses the [`derive`](../guides/using-libraries.md)
macro to select a functor instance. Both instances are handwritten. The
harness imports the macro from `derive` (the POC uses `macros/derive`).

```text
import derive {macro derive}
```

The POC's use is the simplest possible derivation: pick the right base
instance out of a candidate tuple. The leading `_` elides the `Candidates`
type, which is inferred from the tuple listing the two functor builders.
The trailing `Target` type argument is omitted and inferred from the function's
return type:

```kio {@hkt}
// Candidates type elided as `_`; target inferred from the return type.
// `derive` unifies each candidate's result type against the goal
// `Functor[Identity]` and finds exactly one that fits — `identity_functor`.
fn derived_identity_functor() -> Functor[Identity] { derive[_]((box_functor, identity_functor)) }
```

The public type is `[Candidates] Candidates -> [Target] Target`.
The `_` in `derive[_]` lets Kio infer `Candidates` from the tuple.
The return type supplies the target, `Functor[Identity]`.

Which candidate produces that type? `box_functor` returns `Functor[Box]`,
so it cannot match. Only `identity_functor` returns `Functor[Identity]`.
The macro expands to `identity_functor()`. That's the call you would see
in Kio' if you had written it by hand.

This single-target pick is the smallest case of `derive`. The
[macro case study](macros.md#derive--instance-deriving) also shows recursive
composition of wrapper rules and polymorphic rules whose type argument comes
from the requested goal. Those examples explain how a derivation builds its
dependencies before applying the outer rule. The precise resolution contract
is in [`specs/language.md` § The `derive` macro](../../specs/language.md#the-derive-macro).

`run_derived_functor` uses `Functor.get` to obtain the mapping function.
It appends text to a string inside an `Identity`, then calls `Identity.get`
to return the resulting string.

```kio {@hkt}
fn run_derived_functor(s: String) -> String {
  let functor = derived_identity_functor();
  let wrapped = Identity.mk(s);
  let mapped =
    Functor.get(functor)[String][String] (
      , .(value) { string_concat(value, " ok\n"[String]) }
      , wrapped
      );
  Identity.get(mapped);
}
```

`Functor.get(functor)` returns the mapping function. The first `[String]`
selects the input type and the second selects the output type. The value
group supplies the transformation and the value to transform as one product.

## Running the example

`main` is the package's only `pub fn`. It runs the five drivers in order and
prints each result, matching the five output lines verbatim:

```kio {@hkt}
pub fn main() {
  print(run_box("higher-kinded box ok\n"[String]));
  print(run_identity("higher-kinded identity ok\n"[String]));
  print(run_box_pipeline("pipeline over Box"[String]));
  print(run_identity_pipeline("pipeline over Identity"[String]));
  print(run_derived_functor("derived functor over identity"[String]));
}
```

The first two calls already contain `" ok\n"` in their input.
The pipeline and the derived functor append it themselves.

## What the example checks

The five lines show what these dictionaries do on particular inputs.
The package does not declare any `equiv` laws. For an example that
checks laws, see [Optics](optics.md) and [Testing with `equiv`](../guides/equiv.md).

## Adopting the package

To reuse the HKT pieces in your own package:

1. Copy the instance types you need (`Monad`, `Functor`, `Pure`, `Extract`)
   and the wrappers they operate on. `Box` and `Identity` each take one
   ordinary type argument.
2. Supply a host that provides `String`, `print`, and `string_concat` (or
   adjust the program to your host's capabilities), replacing the `testapi`
   scaffolding.
3. Follow the [macro library setup](macros.md#adopting-the-macros).
   Import `macros/derive { macro derive }` for the derived instances and
   `macros/sequence { macro do }` for the pipeline.

For a wrapper declared as `Maybe[A]`, pass `Maybe` as the constructor.
You still need the dictionaries for the operation you choose. `rewrap` needs `Pure`
and `Extract`; `pipeline` needs `Monad` and `Pure`. The two canonical wrappers
here support all four dictionaries. An optional container, for example, cannot
generically supply `Extract[F]`: an absent value contains no `A` to return.
Choose the dictionaries your constructor can support, then use the matching
generic operations.

## See also

- [`higher-kinded-types.md`](../guides/higher-kinded-types.md)
  — the HKT language reference (kinds, application, polymorphic payloads,
  multi-arity, instance dictionaries, and explicit conversions).
- [The macro POC](macros.md) — the case study where `derive`'s resolution
  (including recursive and polymorphic derivations) is exercised per shape
  against `equiv` laws.
- [`using-libraries.md`](../guides/using-libraries.md)
  — the map of the `macros` POC modules, including the `derive` macro.
- [The optics library case study](optics.md) — the companion POC built from
  function pairs and spine macros.
- [`specs/language.md` § The `derive` macro](../../specs/language.md#the-derive-macro)
  — the `derive` surface contract.
- [`test-data/poc/hkt/`](../../test-data/poc/hkt/) — the full worked package
  this case study reads through.
