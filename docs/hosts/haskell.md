# Hosting Kio in Haskell

**Host API stability:** `evolving`

Status policy: [Host API stability](../../specs/backends/README.md#host-api-stability).

You'll compile a Kio package to Haskell, supply the operations it needs
from the host, and call its exports. See the
[Haskell backend specification](../../specs/backends/haskell.md) for the complete interface.

> **Known host-source compatibility caveat.** When retained type declarations
> require incompatible epochs of one exact nominal identity, Haskell omits the
> affected compatibility equations and types. Existing host source must delete
> or rewrite those equations and generated-type references. See the contract's
> [incompatible-retained-epochs section](../../specs/backends/haskell.md#incompatible-retained-declaration-epochs-are-not-source-stable-on-haskell).

Use **GHC 9.10 or newer** and **Cabal**. The generated library declares its
`base` and `text` dependencies and carries its required language-extension
pragmas. The host executable depends on the generated library; it needs a
direct `text` dependency only when its own code imports that package.

## The build target

The concrete generation baseline is `ghc9_10`. Write `baseline ghc9_10`
to keep that compatibility contract across compiler upgrades, or `baseline latest`
to follow the compiler's newest baseline. If you omit the field, `kio fmt`
pins the newest baseline by writing its concrete name. See
[baseline selection](../../specs/package.md#per-target-keys) for the shared rules.

A package emits to Haskell by declaring a `haskell` target in
`<pkg>.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target haskell {
    out "out/haskell/";
    baseline ghc9_10;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

`kio build haskell` writes a Cabal library under the target's output directory.
For the worked example below, its public entry points include:

```text
out/haskell/
├── greeter.cabal
├── Greeter.hs                  # Package, HostTypes, create
└── Greeter/
    ├── Main.hs                 # source module greeter/main
    ├── Host/Source.hs          # owner Types and Host classes for greeter
    ├── Types/Main/Box.hs       # public Box constructor and projector
    └── Interface.hs            # package types used by public signatures
```

Cabal exposes the public modules and hides generated implementation modules.
Start at `Greeter.create`. Its Haddock entry lists the instances your
application supplies and the modules whose functions take the package.
Add this library to an ordinary host project's `cabal.project`; the complete
files and commands appear in [the worked example](#worked-example).

The root module defaults to the title-word-cased Kio package name
(`greeter` → `Greeter`, `my_pkg` → `MyPkg`, `_my_app_` → `MyApp_`). Set
`naming { module "Com.Acme.Greeter" }` to change the prefix used in
Haskell imports. Set `naming { package "acme-greeter" }` to select the
library in `build-depends` under that name while keeping `import Greeter`.
The default Cabal spelling for `pkg my_pkg` is `my-pkg`. For `pkg text`,
use `build-depends: text-package` and `import Text` to consume the library
alongside the standard `text` library. See the
[output contract](../../specs/backends/haskell.md#output-layout) for
default module names that would collide with `Main` or `Prelude`.
For `pkg con`, use `build-depends: con-package` and `import Con_` so
the generated paths work on Windows.

Source ownership determines imports below that namespace. The package's own
root module lives in `Greeter.Source`; `greeter/api` lives in `Greeter.Api`.
A different root such as `other/api` lives in `Greeter.Modules.Other.Api`.
Host capability classes follow the same owner under `Greeter.Host`, and a
nominal's public members live under `Greeter.Types.<owner>.<type>`. Ordinary
entry names use Haskell casing (`round_trip` → `roundTrip`); trailing source
underscores become primes (`round_trip_` → `roundTrip'`). A reserved word
gets an extra prime, so `data` becomes `data'` and `data_` becomes `data''`. The [item-naming rules](../../specs/backends/haskell.md#item-naming)
make these choices independent of unrelated declarations.

### Building the sources yourself

Add `output source` to the `haskell` target to supply your own Cabal
library stanza. Kio puts exposed modules in `public/` and hidden ones in
`private/`, and omits the `.cabal` file. Add both roots to the library's
`hs-source-dirs`. List the modules under `public/` in `exposed-modules` and
those under `private/` in `other-modules`. To get the module name, take the
path relative to its root, drop `.hs` and replace slashes with dots.

For example, `public/Invoice/API/Modules/Internal/Core.hs` exposes
`Invoice.API.Modules.Internal.Core`. The word `Internal` in the name has
no bearing on visibility. Have the client depend on the library. Adding
the roots directly to the client would let it import hidden modules.

## Looking up a contact

This package accepts a contact ID and returns either a contact or
`Not_found`. The row crosses the Haskell boundary as a pair. The source owner
exports the `Contact` record pattern and its `name` and `email` selectors.

In a separate directory, save the module below as `src/contacts.kio`.
For `contacts.pkg.kio`, copy the [build target example](#the-build-target),
change `pkg greeter;` to `pkg contacts;` and replace the bridge with
`bridge { contacts }`.
Run `kio build haskell`. In the [Cabal project](#worked-example),
use `contacts` in place of `greeter` in `build-depends` and save the
Haskell program below as `host/app/Main.hs`.

<!-- contacts-source -->
```kio {variant=module}
mod contacts;

host type Text role(str);

pub type { Contact_id: Text; Name: Text; Email: Text; Not_found: . }

pub type Contact = Name & Email;

host fn lookup(id: Contact_id) -> Contact | Not_found;

pub fn find_contact(id: Contact_id) -> Contact | Not_found { lookup(id) }
```

The host chooses `String` for `Text` and implements the lookup. The caller
matches on `Left` for a contact and `Right ()` when the ID is missing.

<!-- contacts-host -->
```haskell
{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE MultiParamTypeClasses #-}
{-# LANGUAGE TypeFamilies #-}

import qualified Contacts
import qualified Contacts.Host.Source as Host
import qualified Contacts.Source as Api

data App = App

instance Host.Types App where
  type Text App = String

instance Host.Host App IO where
  lookup _ "1" = pure (Left Api.Contact { Api.email = "ada@example.test", Api.name = "Ada" })
  lookup _ _   = pure (Right ())

main :: IO ()
main = do
  let pkg = Contacts.create App
      display key = do
        result <- Api.findContact pkg key
        case result of
          Left contact -> putStrLn (Api.name contact ++ " <" ++ Api.email contact ++ ">")
          Right ()     -> putStrLn "Contact not found"
  mapM_ display ["1", "0"]
```

## How Haskell hosts the package

Haskell's own type system expresses higher-kinded and rank-N
polymorphism, so Kio's kind-`*→*` carriers map straight onto Haskell
type constructors (`F[A]` → `f a`) — there is nothing to wrap or unwrap
at the boundary. This matters in practice in two ways:

- A higher-kinded value (a `Functor` / `Monad` dictionary's `F[A]`)
  rides Haskell's own type-constructor application; the host pays no
  representation cost for higher-kinded types.
- A polymorphic position you *do* see at the boundary (a rank-N or
  existential payload) crosses at its native `forall` / existential
  type — you receive a real polymorphic Haskell value, not an opaque
  handle you must cast. Applying a type to a first-class polymorphic value
  returns the next stage through the package monad, so bind that result before
  calling the resulting value function.

An opaque constructor keeps its argument's native value representation. Thus
a Kio `Box[. -> A]` holds a Haskell `() -> m a` callback, even though a direct
Unit-domain callback at the public boundary is a nullary `m a` action. The
backend can adapt the direct callback, but does not inspect or map your box.
The same distinction applies inside an abstract `F` and inside its nested
products, sums or polymorphic values.

The package is polymorphic in two host choices:

- A context type `h` selects the exact Haskell representation of every
  Kio `host type` through its owner's `Types h` class.
- A monad `m` carries effects. Use `IO` for printing and input, or a pure
  test monad such as `Identity`, `State`, or `Writer` when appropriate.

Each host owner has a `Types h` class for associated types. Owners with host
functions also have a `Host h m` class. Each method receives the context
value `h`, so two package instances can use the same class instance with different
handles, mutable state or callbacks stored in their contexts. Kio dictionaries remain ordinary
Kio values; they are not translated into Haskell classes.

Every Kio `host type` gets its own associated family, identified by its
declaring module as well as its leaf name. That keeps two same-named
declarations in different modules separately addressable; their equations
may still select the same Haskell type or type constructor. Parameterized
roleless host types become associated families with one Haskell `Type`
argument per Kio parameter. A Kio role does not pick the Haskell
representation: `role(str)` may be `[Char]`, `Data.Text.Text`, or a domain
type selected by the host. The role only admits Kio's string syntax; ordinary
`IsString` constraints check a selected type when the package actually
contains such a literal. A Boolean literal or a value used by `if` requires
its selected type to be `Bool`.

### Strict evaluation in a lazy host

Kio is strictly evaluated; Haskell is lazy. The backend bridges the two
so you do not have to think about it: host effects are sequenced through
the monad (`>>=`), so the order Kio specifies is the order your `IO`
actions run, by construction; and bound values are forced where a lazy
thunk would change observable behavior. From the host's side, a `print`
followed by another `print` inside one Kio function fires in that order.

Generic calls preserve the same order without adding runtime type arguments to
the host API. Exported calls and callbacks still take only their documented
value arguments; generated adapters perform any required sequencing before
the next host-visible value call.

Values use Haskell's ordinary garbage collection; embedding the package
requires no manual memory management.

## Loading the package

A host imports `Greeter` for `create`, source-owner modules for entries, and
owner host classes for its instances. For example, `Greeter.Main.main` is the
entry declared in `greeter/main`, while `Greeter.Host.Source` contains the
capabilities declared in `greeter`.

### 1. Select host types and implement capabilities

Enable `TypeFamilies`, `MultiParamTypeClasses` and `FlexibleInstances` in the
instance module. Import its owner `Types(..)` unqualified so associated-family
names can appear in instance equations; import the owner `Host` class
qualified. This also permits ordinary method definitions when a name such as
`print` is already provided by Prelude.

Define a context type, then an owner `Types` instance selecting every live
host type. Names are local to their owner: `host type Str` in `greeter` becomes
`Str h` in `Greeter.Host.Source`. A second owner can have its own `Str` with a
different equation. A parameterized declaration such as `host type Array[T]`
expects a type constructor of kind `Type -> Type`, not one equation per
element. The host makes these choices even for role-bearing types.

GHC rejects an instance that omits a live type equation. Missing live `Host`
instances fail at `create`. A method with a wrong argument, result or monad is
a type error. Omitting a required class method receives GHC's ordinary
missing-method warning and leaves an undefined method; use
`-Werror=missing-methods` in the host project to reject such omissions.

Implement each owner `Host h m` method with the context as its first argument,
followed by the Kio value arguments. A context can hold a file handle, an
`IORef`, or a callback field. An instance does not require global mutable
state, and creating two packages from different context values preserves that
per-instance choice. The worked host below stores its output handle there.

### 2. Create a package

`Greeter.create context` returns `Greeter.Package h m`. It requires `Monad m`
and a `Types h` instance for each owner with current host types. Each owner
with current host methods also requires a `Host h m` instance. You can omit
instances used only by removed declarations. Literal constraints such as
`Num`, `IsString`, or equality with `Bool` apply only to entries that use them.

The handle's `h` and `m` distinguish its host-selected types and effect monad.
If inference has no use site from which to select the monad, annotate it as,
for example, `Greeter.Package App IO`.

### 3. Call entries and nominal members

An entry in `greeter/main` is called through `Greeter.Main`, passing the package
handle before its ordinary value arguments. The call returns an action in
`m`. A direct Unit domain has no term argument. First-class polymorphic stages
still return their next stage through the monad; bind that action before the
following application.

A public parametric nominal declared there as `Box[A]` has the actual abstract
head `Greeter.Main.Box h m a`; `Greeter.Main.Box h m` can itself be a
higher-kinded argument. Public member operations live in
`Greeter.Types.Main.Box`: `Box.mk pkg value` creates a value and
`Box.get pkg value` reads it, each through `m`. Only the members made public
by Kio are exported. Raw constructors and hidden payloads are inaccessible
through the Cabal library.

A source type `Box` and a child module `box` remain different namespaces:
import `Greeter.Main` and `Greeter.Main.Box` with different aliases when both
are needed. Member helpers retain their separate `Greeter.Types.Main.Box`
owner, so adding a child module cannot capture them.

### Retained host items

A representable removed host method remains a deprecated class member with a
default, so an older instance may keep its override and a new instance may
omit it. A removed associated family likewise has a deprecated compatibility
default and is excluded from live completeness checks. Neither retained item
is dispatched by the current package. GHC also warns if you use the removed
method’s input or result patterns. If the module has no current host methods,
you can omit its `Host` instance. If it has no current host types, you can
omit its `Types` instance.

A declaration that becomes current again loses its deprecation notice.
The incompatible-epoch caveat at the top of this page still applies.

When a configured namespace equals a standard module, enable `PackageImports`
and import the standard module from its supplying package with a different
qualifier, for example `import qualified "text" Data.Text as Text`. The
artifact retains its exact configured namespace.

## Structural values at the boundary

Keep shared tuple fields and nested Kio data unchanged while a retained
value or closure can still use them, even after a call returns. Construct a
changed tuple instead. A host-managed mutable `Box` may change through its
declared `get` and `set` host functions while the tuple keeps the same box.
See [shared data stays unchanged](../../specs/backends/README.md#10-shared-data-stays-unchanged).

Supply values matching the selected types and associated storage equations.
GHC's static checks and representation conversions remain required; they do not
add a general runtime validation pass. See
[host values satisfy their declared types](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types).

A structural Kio type crosses as ordinary Haskell pairs or `Either`:

- A product `(A & B & C)` has the underlying shape `(a, (b, c))`.
- A sum `(A | B | C)` has the underlying shape
  `Either a (Either b c)`.
- Unit and singleton folds stay natural: an empty product is `()`, an empty
  sum is `Data.Void.Void`, and a one-slot fold is that slot itself.

Each written parameter becomes one Haskell argument: `f(x: A, y: B)` takes
two curried arguments, while `f(pair: A & B)` takes one pair. A callback of
type `(A & B) -> C` likewise takes one pair. A direct Unit domain is called
with no term argument; an existing generic slot instantiated with Unit or a
product still takes one argument. Product patterns also work for returned
products and products nested inside other boundary shapes.

Use these native types directly in ordinary host code. For example, a host
function exchanging a product for a sum can have type
`forall a b. (a, b) -> IO (Either b a)` and return `pure (Left b)` from
its second component. A generic identity on a container of pairs can have type
`forall f a b. f (a, b) -> IO (f (a, b))` and simply use `pure`.
No generated alias is needed for either function.

A named row such as `Contact` has one bidirectional pattern in its source owner.
Use `Api.Contact App` in a signature and `Api.Contact { Api.email = address }`
to match one field. A selector for an opaque component returns the abstract
component value. Its public members determine whether the host can construct
or project the payload.

If the contacts module declares `pub type Lookup_result = Contact | Not_found;`
and uses it as the return type of `find_contact`, its Haskell signature uses
`Api.LookupResult App` for a host of type `App`. This synonym stands for
`Either (Api.Contact App) ()`, so the same `Left` and `Right` patterns work.

Optional declaration-local view modules provide readable names for anonymous compound
boundary positions. For a host function `api.direct_sum`, for example, import
`<Ns>.Interface.Views.Host.Api.Direct_sum` qualified as `Reply`. A three-arm
sum can then be constructed and matched as `Reply.First x`, `Reply.Second y`,
or `Reply.Third z`; these are patterns over the same nested `Either`. An
exported function's views are under `Interface.Views.Exports`, and a public
newtype member's views are under `Interface.Views.Members`.

A function's Haddock entry shows the qualified import for its patterns.
For a three-field product, use the suggested `View` import and write
`let View.Result first second third = result`. To change one field, pass
`View.Result first replacement third` back to the package. Both expressions
use the same nested pair as ordinary Haskell code. The selectors
`View.resultFirst` and `View.resultSecond` read individual fields.
Enable `PatternSynonyms`. A
polymorphic slot also needs `ImpredicativeTypes` and `RankNTypes`. The
patterns carry `COMPLETE` declarations for exhaustiveness checking. The
package also exports `<Ns>.Interface.Product` and `<Ns>.Interface.Sum` for
the general folds above.

The [item-naming rules](../../specs/backends/haskell.md#item-naming) describe
nested callback/application views and nominal field keys. Haskell module
names also reflect directory collisions. If two sibling directories differ
only in case, the compiler allocates distinct spellings and uses them in
the published Cabal module names. Use those names in host imports. Earlier
sealed allocations keep priority, and a source module wins a tie with a
generated view.

## Host types and literals

Every Kio `host type` crosses as the exact associated family selected by
`h`. There is no fixed role-to-Haskell table. For example, a host may
choose any of these representations if its package's use sites impose
the corresponding Haskell constraints:

- `host type Str role(str);` may be `[Char]`, `Data.Text.Text`, or a
  custom `IsString` type.
- `host type Count role(i32);` may be `Integer`, `Data.Int.Int32`, or a
  custom `Num` type.
- `host type Flag role(bool);` may be any type when it is used only at the
  host boundary, but a Kio Boolean literal or conditional requires it to
  be `Bool`.
- `host type Token;` may be any host-defined type; it needs no role.

An annotated Kio literal is emitted as an ordinary overloaded Haskell
literal at the selected type. Boolean literals become `True` / `False`;
a Kio conditional is emitted as an ordinary Haskell conditional. Both
therefore require the selected type in that position to be `Bool`. These
are use-site requirements, not alternative representation choices made by
the backend. `()` is native Haskell `()`.

Custom literal instances must produce the specified value without effects
or failure on all admitted literals. In particular, avoid a partial
`fromString` that rejects a valid Kio string.

Kio checks integer bounds and rounds floating literals to their selected
IEEE role before emission. A floating carrier must preserve that value,
including signed zero and subnormals: use `Float` for `f32`, `Double` for
`f64`, or a faithful wrapper. A `Fractional` instance is not enough to prove
this property; `Rational`, for example, cannot preserve negative zero.
Your host operations still determine arithmetic behavior. See the
[shared literal contract](../../specs/language.md#literals).

## Newtypes and function values

Every public newtype in a bridged module has its own host-facing surface.
A newtype with no public members has a declaration-specific abstract type.
With only a public constructor, the host can create values but cannot inspect
them; with
only a public projector, it can inspect values received from the package but
cannot create them. The raw Haskell constructor and storage stay hidden in all
three cases.

With both members public, the established representation remains in place. A
nullary, non-recursive, non-existential newtype is transparent, so its wrappers
use the payload type directly. A parametric or recursive newtype instead has
one declaration-owned, abstract Haskell type constructor such as
`Api.Box h m`. That
remains the same type constructor whether it is partially or fully applied.
The carrier scheme includes dictionary-shaped and plain function-payload
newtypes.

An **existential newtype** crosses as a native Haskell existential carrier.
Its constructor accepts the exact payload and seals the hidden binders. Its
projector accepts a rank-N continuation. With one hidden type, a one-slot
payload has the form `forall hidden. m (payload -> m r)`; canonical Unit has
no runtime argument and uses `forall hidden. m (m r)`. Bind the result of the
visible type application before using the payload stage. More hidden types
repeat that `forall hidden. m (...)` shape. This lets the host inspect the
payload without letting a hidden type escape. A product payload supplies one
tuple argument to the continuation. The carrier has a deterministic
source-owner name such as `Api.Pack h m` and is exported
abstractly; hosts construct and inspect it only through the exported Kio
member wrappers. When an existential carrier appears inside a product or
sum, it remains an abstract leaf of the pair / `Either` fold. Universal
carrier arguments keep their direct native representation, so the carrier
itself crosses by identity.

Each public wrapper keeps the generic types declared by the package. Carrier
identity includes the exact declaring module and type, so same-named
newtypes in different modules remain distinct. An enclosing boundary shape
treats an abstract carrier as one value and never exposes its hidden payload.

A **function value** crosses as a native Haskell function returning `m ret`;
a product domain takes one tuple argument and a direct Unit domain is nullary.
Its compound legs are converted across the
boundary, but the function itself is a real Haskell function you can call or
store. Generic host functions quantify their type parameters with native
Haskell `forall`, including higher-kinded parameters; this adds no term-level
type-argument slots to a host call. Generated adapters preserve the package's
evaluation order before the next visible value call. When a function value
itself starts with `[A]`, its Haskell form starts with
`forall a. m (...)`; use `value @Concrete >>= ...` to obtain and continue with
the next stage.

A type argument can be absent from the value types. In
`host fn shadow[A](callback: [A] (A & A) -> A & A)`, the callback binds
its own `A`. A Haskell caller can still choose `@Bool` or `@String` for
the method’s outer `A`. GHC’s optional `-Wunused-foralls` check, included
in `-Wall`, reports this phantom parameter in the host class and internal
record. Removing it would change the visible type applications.

## Worked example

`greeter.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target haskell {
    out "out/haskell/";
    baseline ghc9_10;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

`src/greeter.kio`:

```kio {file}
mod greeter;

host type Str role(str);
host type Output;
host fn stdout() -> Output;
host fn print(output: Output, s: Str);
```

`src/greeter/main.kio`:

<!--kio {file}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target haskell {
    out "out/haskell/";
  }
}

bridge {
  greeter;
  greeter/**;
}
-->

```kio {file}
mod greeter/main;

import greeter {type Str; fn print; fn stdout}

pub type { Box[A]: A { pub mk; pub get } }

pub fn main() { print(stdout(), "hello\n"[Str]) }
```

Build the package, then create a small host project next to its manifest:

```text
cabal.project
host/
├── host.cabal
└── app/Main.hs
out/haskell/greeter.cabal
```

`cabal.project` lists the host and generated library:

```text
packages: host out/haskell
```

`host/host.cabal`:

```text
cabal-version: 2.4
name: greeter-host
version: 0.0.0
build-type: Simple
executable greeter-host
  main-is: Main.hs
  hs-source-dirs: app
  build-depends: base >= 4.20 && < 5, greeter
  default-language: Haskell2010
  ghc-options: -Wall -Werror=missing-methods
```

Use the generated manifest's `name` in `build-depends` (`greeter` here).
`host/app/Main.hs` binds `Str` to ordinary `String`, `Output` to a Haskell
handle, and selects each package instance's output through its context. It
also constructs and reads the parametric `Box` through its public members:

```haskell
{-# LANGUAGE TypeFamilies, MultiParamTypeClasses, FlexibleInstances, KindSignatures #-}
module Main where

import Control.Monad (unless)
import Data.Kind (Type)
import qualified System.IO as IO
import Greeter.Host.Source (Types(..))
import qualified Greeter.Host.Source as Host
import qualified Greeter
import qualified Greeter.Main as Api
import qualified Greeter.Types.Main.Box as Box

data App = App IO.Handle
data Holder (f :: Type -> Type) = Holder (f Int)

instance Host.Types App where
  type Str App = String
  type Output App = IO.Handle

instance Host.Host App IO where
  stdout (App destination) = pure destination
  print _ destination message = IO.hPutStr destination message

main :: IO ()
main = do
  let pkg = Greeter.create (App IO.stdout)
  boxed <- Box.mk pkg (42 :: Int)
  let held = Holder boxed :: Holder (Api.Box App IO)
  value <- case held of Holder item -> Box.get pkg item
  unless (value == 42) (error "Box round trip failed")
  Api.main pkg
```

Build and run through Cabal:

```sh
kio build haskell
cabal run greeter-host
```

This prints `hello` and exits 0. Cabal compiles only the documented exposed
interface for the host; generated implementation modules remain hidden.

## Where this leads

- [`specs/backends/haskell.md`](../../specs/backends/haskell.md) — the full
  backend contract: output layout, boundary semantics, FFI surface, item
  naming, and the carve-out catalogue.
- [`specs/backends/README.md`](../../specs/backends/README.md) — cross-cutting
  properties shared by every backend, including where Haskell sits in the
  language family taxonomy.
- [Getting started with the Kio tooling](../tutorials/tooling.md) — build and
  check a package before loading it in a host.
- [`specs/cli.md`](../../specs/cli.md) — the exact `kio build` command
  contract.
