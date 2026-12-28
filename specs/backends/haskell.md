# Haskell backend

**Host API stability:** `evolving`

Status policy: [`README.md` § Host API stability](README.md#host-api-stability).

**Family:** `native-HKT` (see
[`README.md` § Language families](README.md#language-families)).

> **Known host-source compatibility caveat.** When retained type declarations
> require incompatible epochs of one exact nominal identity, Haskell omits the
> affected compatibility equations and type closure. Existing host source must
> delete or rewrite those equations and generated-type references. See
> [§ Incompatible retained declaration epochs are not source-stable on Haskell](#incompatible-retained-declaration-epochs-are-not-source-stable-on-haskell).

The `"haskell"` build target ([`specs/package.md` § Build target
files](../package.md#build-target-files)) emits a Cabal library with public Haskell modules. This page describes the surface a Haskell host calls against.

Haskell is the first **`native-HKT`** family member: a statically typed
host whose own type system expresses higher-kinded and rank-N
polymorphism, so Kio's kind-`*→*` carriers map onto Haskell type
constructors directly (`F[A]` → `f a`) with no carrier brand and no
carrier-walk (see [`README.md` § Higher-kinded types](README.md#higher-kinded-types)).
The package does have a host-authored context type `h`, but that context parameter
selects the package's exact `host type` bindings; it does not brand or
erase HKT carriers. The genuinely hard host-language difference is
**strict evaluation in a lazy host** (§ Boundary semantics, strict
evaluation).

The package's exported surface is polymorphic in both the host-type
context `h` and the host monad `m`. Calls are constrained by `Monad m`;
the host selects exact host types through owner `Types h` instances and
implements owner `Host h m` classes whose methods receive the context value. The host commonly uses
`IO` for `m`, or a pure/test monad when appropriate. An all-pure
rendering is a non-goal — the host boundary is monadic.

## Language version

The generation baseline is `ghc9_10`; see
[baseline selection](../package.md#per-target-keys).

Emitted code targets **GHC 9.10+** with the `text` package for generated string
values. The gating features are ordinary GHC source extensions supported by
that floor. Generated modules enable the extensions they use with `LANGUAGE`
pragmas:

- `RankNTypes` — rank-N value payloads cross at their `forall` type
  directly (no erasure), with each first-class type-application stage
  returning its next stage through `m`.
- `ExistentialQuantification` — an existential Kio newtype retains its
  hidden payload binders in a native Haskell carrier.
- `ImpredicativeTypes` — rank-N payloads remain usable inside ordinary
  product, sum, and type-application positions.
- `TypeFamilies` / `KindSignatures` / `ExplicitNamespaces` — each owner Types class carries one
  kind-correct associated type per exact Kio `host type` declaration,
  while the package's structural product and sum families fold type-level
  slot lists to native Haskell carriers. `ExplicitNamespaces` lets a
  history-only associated family carry the native
  `{-# DEPRECATED type … #-}` marker without ambiguity.
- `DataKinds` / `TypeOperators` — structural slot lists use promoted lists
  and `':`.
- `PatternSynonyms` — stable boundary aliases expose flat bidirectional
  product and sum patterns over those carriers.
- `TypeAbstractions` / `TypeApplications` — generated native bodies use
  explicit one-binder type abstractions and applications for rank-N values and
  exact impredicative bindings. A known declaration may keep adjacent binders
  as consecutive native `forall`s. An escaped polymorphic value instead uses
  one monadic result stage per `forall`, so every first-class value of the same
  Kio type has one uniform callable representation.
- `ViewPatterns` — generated, non-exported view helpers preserve rank-N product
  and sum slots behind the ordinary flat pattern surface.
- `PolyKinds` plus per-instance overlap pragmas — a private
  generated superclass constraint rejects an instance that omits any live
  host-type equation, at that equation's exact kind.
- `ConstraintKinds` — the private host-type completeness superclass is
  assembled as a constraint synonym.
- `PackageImports` — references to standard modules select their supplying
  `base` or `text` package explicitly. Generated imports bind those modules to
  namespace-derived, strict-descendant aliases, so an otherwise valid package
  namespace may have the same spelling as a standard module without creating
  a self-import or an ambiguous qualifier.
- `FlexibleContexts` — ordinary Haskell constraints record what each
  module function's literals and conditionals require of the exact
  host-selected types it uses.
- `BangPatterns` / strict data fields — Kio's strict evaluation forces
  bound values in Haskell's lazy host (§ Boundary semantics).
- `ScopedTypeVariables` — for the boundary wrappers' local annotations.

Host instance modules enable `TypeFamilies`, `MultiParamTypeClasses` and
`FlexibleInstances`. A host writing a rank-N type enables `RankNTypes`;
impredicative occurrences inside native products, sums or applications also
use `ImpredicativeTypes`. Explicit visible selection such as `value @Bool`
uses `TypeApplications`. These are ordinary stable source extensions at the
declared floor.

Memory is **GC** — automatic, so the body threads no ownership annotations.

## Output layout

Source mode omits the `.cabal` file. Each exposed module moves under
`public/` and each hidden module under `private/`, preserving its ordinary
module path relative to that root. These are exactly the two lists used
for `exposed-modules` and `other-modules` in package mode. The host must
build a separate library with the same exposure policy.

The following layout describes the default [package mode](../package.md#per-target-keys).

For a package named `<pkg>` whose `<pkg>.pkg.kio` carries a build block

```kio
build {
  cache "out/.kio-cache/";

  target haskell {
    out "out/haskell/";
  }
}
```

`kio build haskell` writes a Cabal library under `out`. Its public namespace
`<Ns>` defaults to the title-word-cased Kio package name (`csv_reconcile` →
`CsvReconcile`). The conversion drops a leading underscore and retains
trailing underscores (`_my_app_` → `MyApp_`). The defaults for `main` and
`prelude` are `MainPackage` and `PreludePackage`, respectively. The
`module` field in the [target naming block](../package.md#per-target-keys)
sets an exact dotted GHC module path. Every segment matches `[A-Z][A-Za-z0-9_']*`, and
the whole is neither `Main` nor `Prelude`. A default module named after a
Windows device takes a trailing underscore. An explicit module with a
device-name segment produces a warning where the path can be created and
a path error on Windows.

The output includes:

| Path or module | Public role |
| --- | --- |
| generated `.cabal` manifest | library name, exposed modules and dependencies |
| `<Ns>` | abstract `Package h m`, `HostTypes h`, and `create` |
| `<Ns>.<owner>` | bridged source entries and abstract nominal heads |
| `<Ns>.Host.<owner>` | owner `Types(..)` and, when present, `Host(..)` capabilities |
| `<Ns>.Host.Types.<owner>` | associated-type class and families, also re-exported by the owner host module |
| `<Ns>.Types.<owner>.<type>` | exactly the nominal members made public by Kio |
| `<Ns>.Interface` | package and host-type constraint aliases used by public signatures |

The owner and leaf mappings are specified in § Item naming. For source package
`greeter`, namespace `Greeter` and owner `greeter/main`, the entry module is
`Greeter.Main`; a nominal `Box` is the actual head `Greeter.Main.Box h m a`,
with members in `Greeter.Types.Main.Box`. Dotted modules use normal GHC
module-path directories. Private implementation modules appear only in
Cabal's `other-modules`; hosts depend on the library's exposed modules.
All generated files are rewritten by builds and are not host-editable inputs.

The Cabal library name defaults to the Kio package name with internal
underscores replaced by hyphens and edge underscores removed. The default
takes a `-package` suffix for `base` and `text`, the generated library's
own dependencies. Explicitly choosing either name preserves it in the emitted
manifest and produces a build warning. The default also adds `-package`
for Windows device names. An explicit device name produces a warning where
the Cabal file can be created and a path error on Windows. Set
`naming { package "acme-greeter" }` to select a Cabal name. Cabal names
consist of hyphen-separated alphanumeric words, each containing a nondigit.
For `pkg greeter`, the default is `greeter.cabal`. With the override,
`acme-greeter.cabal` declares `name: acme-greeter` while the default
public module remains `Greeter`.

Use the manifest's name in `build-depends`. The local version is
`0.0.0`. Add both the generated output directory and host project to
`cabal.project`. The library declares `base` and `text` as dependencies.

## Loading protocol

Per the [shared synchronous in-process contract](README.md), a Haskell host:

1. includes the generated library directory in `cabal.project`, and lists its
   manifest `name` in the host component's `build-depends`;
2. imports `<Ns>` for `create`, owner entry modules for package calls, and
   `<Ns>.Host.<owner>` for each required capability class;
3. defines a context type `h` and owner `Types h` instances selecting every
   live exact host type;
4. defines owner `Host h m` instances, implementing methods over the context;
5. calls `<Ns>.create context` to obtain `<Ns>.Package h m`, then invokes the
   public owner entries or nominal members with that handle.

Creation requires `Monad m`, all live owner type bindings and all live owner
host-function instances. A missing or ill-kinded live type equation is a GHC
compile error even if unused by package calls. A missing required `Host`
instance also fails at creation. A wrong method argument/result/monad is a
type error. Omitting a required class method follows GHC's native behavior:
a missing-method warning and an undefined implementation; a host can reject
that omission with `-Werror=missing-methods`. The interface performs no general
runtime validation of arbitrary host implementations.

Literal/conditional constraints remain on the entries that need them, not on
unrelated package creation. No separate runtime loading or registration step
is required for this compiled Cabal library.

## Package API

Exported ordinary functions live in the source owner's public module. For
source package `greeter`, `pub fn round_trip` in `greeter/api` is
`Greeter.Api.roundTrip`. Its first argument is `Greeter.Package h m`, followed
by the Kio value arguments, returning `m <ret>`. A multi-value-group export
takes every group's parameters flat in one call and regroups them onto the
internal layers ([function-type FFI canonicalization](README.md#function-type-ffi-canonicalization)).
Nominal constructor/projector entries live in their own
`<Ns>.Types.<owner>.<type>` module as `mk` and `get`; only the public member
sides are exported. They also take the package handle first.

An exported wrapper's signature is the host's typed contract: each value
parameter is its boundary shape (§ FFI surface), and the return is its
boundary shape (`()` for a `()` return). The wrapper runs the package
function while threading effects through `m`; any body representation is
internal and never replaces a concrete host type or native boundary shape
in the wrapper's public signature.

Every public nominal type contributes one declaration-specific host
surface, even when it exports no member wrappers. It exposes exactly the
[constructor and projector whose declarations are `pub`](README.md#public-newtype-capabilities):

| Public members | Haskell boundary value |
| --- | --- |
| neither | an abstract nominal carrier with no member wrappers |
| constructor only | the carrier plus only its constructor wrapper |
| projector only | the carrier plus only its projector wrapper |
| both | the backend's established transparent-or-nominal representation |

For the both-member case, a nullary, non-recursive, non-existential newtype
is transparent: both wrappers use the declared payload's exact boundary
type. Every parametric or recursive newtype instead has one
declaration-stable abstract Haskell type constructor, including
dictionary-shaped and ordinary function-payload newtypes. Opaque and
one-member newtypes use such a carrier regardless of payload shape, so the
unexported operation cannot be recovered from raw representation access. The
same nominal head appears in every boundary signature, whether unsaturated
or fully applied; substituting its parameters never changes its identity.

An exported **existential newtype** is carried by a native Haskell
existential carrier. Its constructor quantifies the universal and hidden
binders, accepts the exact payload boundary shape, and seals the hidden
types in the carrier. Its projector quantifies the universals and result
type outside, then accepts a rank-N continuation. Each hidden binder is a
first-class application stage: a one-slot payload with one hidden binder uses
`forall hidden. m (payload -> m r)`, while canonical Unit uses
`forall hidden. m (m r)`. Further hidden binders nest another
`forall hidden. m (...)` stage apiece. The hidden binders never escape in the
result type. These are public continuation schemes: native type application
supplies no term-level type argument. The carrier type is exported abstractly;
its raw Haskell data
constructor and internal unpacker are not exported, so only the Kio members
whose own visibility is `pub` grant construction or elimination authority.
Each selected member retains its exact Kio scheme in the Haskell boundary
signature.

Carrier identity is the exact declaring module plus newtype name. Two
same-leaf declarations in different modules remain different Haskell types.
A carrier is an atomic boundary leaf: its hidden payload is not walked while
deriving an enclosing shape. Thus a both-member `Outer` whose payload is an
opaque `Hidden` contains the `Hidden` carrier rather than reopening its
payload, including when the declarations refer to one another.

There is no separate generic intrinsic API for constructing opaque
structural values: a structural value crosses the boundary as its
native pair / `Either` carrier, named at each boundary slot by a stable alias.
Exported flat pattern synonyms let the host build and read that value without
depending on its nested carrier spelling. See § FFI surface.

### Doc comments

The [shared documentation contract](README.md#doc-comments-on-the-emitted-surface)
uses Haddock comments on exported signatures, owner host-class methods,
associated host types, and public nominal declarations.
Transparent newtypes without a nominal declaration have no separate type
slot. Authored markup is rendered as Haddock, with unresolved references
and native control syntax retained as inert text. Existing representation
notes follow the authored documentation in the same block.

The Haddock entry for `create` identifies the owner classes that need
instances and the modules with exported functions. When a live callable
has a declaration-local view module, its documentation gives the qualified
import using the allocated module name. For a product result with a local
pattern, it also identifies that pattern and its field count.

## Host record contract

The host supplies a context value `h` and ordinary Haskell class instances
organized by source owner. For source owner `greeter/api`, import
`Greeter.Host.Api (Types(..))` for associated-family equations and import
`Greeter.Host.Api` qualified for capability instances. Every owner has its
own class namespace:

- `Types h` selects exact Kio host types with associated families.
- `Host h m` supplies host methods taking the context before value arguments.
  It has superclass `Types h` when the owner has live host types.

A same-leaf host type or method in another owner remains independently
addressable. The same context type can implement both classes and select
identical or distinct representations. Context *values* can carry different
state, file handles or callbacks while using those same instances. `create`
stores the supplied context's capabilities in the package; there is no
instance-global mutable-state requirement. Kio dictionaries remain ordinary
Kio values and are not converted to Haskell classes.

Each live host declaration contributes its own owner-local associated family,
regardless of role or whether a live method mentions it. For example,
`api.Str` maps to `Greeter.Host.Api.Str h`. Parameterized roleless
`host type Array[T]` maps to a family `Array h :: Type -> Type`; its source
parameters appear in the result kind, so the host selects a constructor once.
The instance must define every live equation. A type variable or unreduced
host family remains a valid selection; completeness requires no extra host
marker. Missing equations are errors without warning-as-error flags.

Roles admit source literal syntax and never select a Haskell type. An
integral literal induces `Num`, a fractional literal `Fractional`, and a string
literal `Data.String.IsString` at its exact selected type. A Boolean literal
or conditional condition requires equality with `Bool`. Each entry carries
only applicable constraints from its body and the top-level functions it
transitively reaches, including references captured by closures. The factory
requires live owner capabilities and `Monad m`; unrelated literal use does
not constrain creation or other entries.

Numeric constructors preserve Kio's [checked literal values](../language.md#literals).
For floating roles the selected carrier must preserve the role's IEEE value,
including subnormals and signed zero. `Float` and `Double`, or faithful
wrappers, satisfy the corresponding roles; a `Fractional` instance alone
does not prove that obligation. In particular, `Rational` cannot represent
signed zero. Host arithmetic remains the host's choice.

Each `host fn` in a bridged module contributes one owner `Host h m` method.
For `host fn print(output: Output, s: Str)` in the package's own root module,
`Greeter.Host.Source.print` has the scheme
`h -> Output h -> Str h -> m ()`. Import the class qualified when defining
its instance to avoid colliding with a Prelude name.

Each written value parameter is one native argument: `f(x: A, y: B)` gives
`h -> a -> b -> m c`, whereas `f(pair: A & B)` gives
`h -> (a, b) -> m c`. A direct Unit domain contributes no term argument.
An established generic slot instantiated with Unit or a product remains one
argument. The shared prepared source partition preserves semantic slots and
application stages. A generic method quantifies its Kio type binders with
native `forall`, including higher-kinded parameters, and adds no term-level
type arguments. Adjacent declaration binders remain adjacent quantifiers.
When such a callable is passed as a first-class polymorphic value, each binder
becomes its own `forall a. m next` stage. Bind that action before continuing
with the next application. Plain data shapes carry no `m`; function results
and first-class type-application stages do.

Structural shapes under generic binders follow the shared
[generic substitution and opaque-constructor contract](README.md#generic-substitution-and-opaque-constructors)
and remain fully typed. A product or
sum that mentions scoped parameters adds those parameters to its stable
declaration-local view alias in lexical binder order, preserving both repeated occurrences
and binder kinds. The alias expands through `<Ns>.Interface.Product` or
`<Ns>.Interface.Sum`; substituting a parameter changes only the family arguments,
never the representation rule. Thus substituting `T := B & C` in `A & T`
yields the same Haskell type as translating `A & (B & C)` directly. An
abstract application such as `F[A & B]` is therefore
`f (a, b)` (or its declaration-local view) on both sides of the call; the backend does not attempt
to traverse an arbitrary host-supplied `f`.

Arguments of an opaque host or abstract type constructor retain their native
value representation, including callable domains. For example, `Box[. -> A]`
uses `ApiHost.Box h (() -> m a)`, not `ApiHost.Box h (m a)`, where
`ApiHost` qualifies the declaring owner's host module.
The Unit argument is omitted only at a direct callable boundary where the
backend can adapt that callable; it cannot change a function hidden inside
an opaque constructor. Products, sums and polymorphic stages nested inside
such an argument retain this same native representation.

## Deprecated host items

The [shared removal contract](README.md#deprecated-host-items) applies through
owner classes. A representable removed `host fn` remains a deprecated method
on its owner `Host` class, with a default implementation. An older host may
keep its override; a new host may omit it. The method is not a live package
capability and has no current dispatch path. Live methods appear in the
class's `MINIMAL` declaration; removed methods do not.

A representable removed `host type` remains a deprecated associated family
with a private, kind-correct default. An older instance may keep its equation;
a new instance may omit it. It is excluded from live completeness checks and
current package signatures. Associated families use native
`{-# DEPRECATED type ... #-}` and methods use `{-# DEPRECATED ... #-}`, naming
the removed declaration and signature version. An exact identity that is live
again is required, not deprecated: live provenance wins.

A view module belongs to one callable. When only a removed method uses
it, the module carries a `DEPRECATED` pragma covering its aliases, patterns
and record selectors. The owner’s `Host` class is deprecated when all its
methods have been removed. The `Types` class remains current while the
owner has any live host type or method. Otherwise it too is deprecated.

When a retained signature, view or type equation must refer to a retired
type, Kio [suppresses deprecation warnings in the affected generated module](../../evidence/backend-decisions.md#haskell-deprecation-warnings-in-generated-modules).
Application code still receives the deprecation notices.

### Incompatible retained declaration epochs are not source-stable on Haskell

One Haskell nominal identity cannot represent incompatible exact declaration
epochs simultaneously. Under the [shared incompatible-epoch rule](README.md#incompatible-retained-declaration-epochs),
the generator omits retained roots and type closure depending on that conflict.
An old host must delete or rewrite affected compatibility equations and
references to omitted generated types. Current instances require only live
capabilities. This is the caveat mirrored at the top of this page and the host
guide.

Adding a live host type requires another associated-type choice; adding a
live host function requires an implementation of that method. These are host
requirement additions under the [versioning compatibility relation](../versioning.md#the-compatibility-relation).

## Boundary semantics

Each cross-cutting property is inherited from [`README.md`](README.md);
the Haskell instantiations:

- **Synchronous calling convention** ([`README.md`](README.md)) — a host
  call is a context-taking class method sequenced through `m`; an exported
  invocation is a direct function call returning `m a`. No async, no
  scheduler beyond the monad the host chooses.
- **Native HKT, no carrier erasure at the FFI** ([`README.md`](README.md))
  — the *skin* is fully typed and native. A kind-`*→*` carrier maps onto a
  Haskell type constructor (`f a`); a rank-N payload crosses at its
  `forall` type (`RankNTypes`), with each first-class `forall` stage yielding
  its next stage through `m`. No carrier-walk and no `Any`-erasure of
  the HKT carrier: the host's own kind system carries `F[A]` directly,
  where the erased families (`erased-static`, `dynamic`) instead ride the
  universal erased value. This is the **HKT-carrier** handling the
  native-HKT family does natively, per [`README.md`
  § Higher-kinded types](README.md#higher-kinded-types). Exact host types
  likewise remain their associated-family applications through generic
  and rank-N signatures.
- **Facade topology and execution provenance** ([`README.md`](README.md#facade-topology-and-execution-provenance))
  — one package-complete prepared catalog supplies every live host method,
  export, and public-newtype member, plus retained compatibility identities.
  Haskell realizes the catalog's exact sites, stages, slots, nested callback
  layouts, and structural keys directly; the paired execution layout alone
  rebuilds native source products and Unit values for the body. A removed host
  method has a compatibility default and no current package dispatch path. The
  separately retained compatibility-only host type is type-level and does not
  become a callable site.
- **Strict evaluation in a lazy host** — Kio is strict; Haskell is lazy.
  Effect order is carried by the monad: host effects are `m a` sequenced
  with `>>=`, so the order Kio specifies is the order the monad runs, by
  construction. Native `forall` carries no term argument. A direct known
  declaration may keep adjacent quantifiers compact; an escaped polymorphic
  value has one monadic adapter stage per quantifier. The adapter pure-lifts a
  work-free stage and sequences real computation at the stage where Kio
  performs it, before a following type or value application. Value strictness
  is imposed by forcing bound values: a
  `let` / `Seq` binding forces its value to weak-head normal form (`seq` /
  strict fields), so a bound Kio value is evaluated when the strict
  semantics says it is, not lazily on first use. This is the per-backend
  runtime concern, handled in the body and runtime support, **not** a spec
  carve-out.
- **Open-world property** ([`README.md`](README.md)) — adding a
  declaration to a module body never changes the meaning of existing
  emitted code. Every public callable and nested slot is selected by its exact
  module/declaration/site identity and stable boundary path; no ambient name
  occupancy or source-position search participates in the selection.
  Structural types use the namespace-derived product / sum families plus
  aliases derived from that exact boundary member and slot, so another
  declaration cannot rename or reinterpret an existing shape. A host-type
  family name and every nominal newtype head depend only on that declaration's
  exact module path and leaf. A newly bridged host declaration extends the
  host contract but never changes an existing declaration's identity.
- **Package isolation**, **exception propagation**, **well-foundedness
  inheritance**, **behavioral additivity** ([`README.md`](README.md)) —
  inherited unchanged. Each package exports its own owner capability classes, so one
  context type may implement two packages' contracts without merging
  same-named host types. Native `__absurd__` elimination is
  `Data.Void.absurd`. A host `exit(n)` propagates through the process exit code
  (the host's `exit` method can use `System.Exit`).

## Body model

How the emitter renders the package body is an **emitter-internal** concern,
not part of the host contract. Rendering must preserve the typed FFI contract
(§ Host record contract, § Package API, § FFI surface).

The boundary does not expose or derive authority from that internal choice.
Every concrete Kio host type remains the exact associated family selected by
`h`, and generic or rank-N boundary positions use native Haskell
quantification. An internal universal representation, when used, is not a
substitute for either public type identity.

Observable application stages and effect timing follow the shared
[function-type FFI canonicalization](README.md#function-type-ffi-canonicalization)
and [call-by-value contract](README.md#9-call-by-value-evaluation-order).
Every public host-function slot, exported function slot and exported newtype
member remains exactly bridgeable regardless of body strategy; an inexact
public slot makes emission fail rather than weakening its type.

## FFI surface

Host values follow the shared
[declared-type responsibility](README.md#11-host-values-satisfy-their-declared-types).

### Host-selected and atomic types

Every Kio `host type`, role-bearing or not, crosses as its exact associated
family applied to the host context `h`. The host chooses the Haskell type. Roles
govern which literal or conditional syntax Kio admits; they are not a
representation registry. For example, two declarations carrying `role(str)`
may be bound to `[Char]` and `Data.Text.Text`, or to two distinct domain types,
provided the Haskell constraints induced by the package's actual string
literals are satisfied. Likewise, `role(i32)` does not impose a 32-bit Haskell
representation.

`()` (unit) is native Haskell `()`. Kio `!` is `Data.Void.Void`, including when
it appears inside a structural or nominal boundary type. A host eliminates an
incoming value with `Data.Void.absurd`; a host function returning `!` has an
`m Data.Void.Void` result and therefore cannot return normally. Numeric and
string constants are emitted as ordinary overloaded Haskell literals at their
selected associated types. Boolean constants become `True` / `False`, and a
Kio conditional becomes an ordinary Haskell conditional, so the selected type
in either position must be `Bool`. These requirements are reflected in the
exact per-function constraints described in § Host record contract.

### Structural and nominal types

Native structural values follow the shared
[unchanged-data rule](README.md#10-shared-data-stays-unchanged). Opaque host
state retains its declared host operations.

The skin is driven through the shared FFI framework
([`README.md` § Structural FFI shape conventions](README.md), the
right-spine walk + 3-step key fallback). A compound type's Haskell shape:

- **Product** → the exported closed family whose preferred spelling is
  `<Ns>.Interface.Product`. Writing that resolved family as `<ProductFamily>`, its equations
  are `<ProductFamily> '[] = ()`, `<ProductFamily> '[a] = a`, and
  `<ProductFamily> (a ': as) = (a, <ProductFamily> as)` for two or more slots.
  Thus `(A & B & C)` reduces to `(a, (b, c))`.
- **Sum** → the exported closed family whose preferred spelling is
  `<Ns>.Interface.Sum`. Writing its resolved name as
  `<SumFamily>`, its equations are `<SumFamily> '[] = Data.Void.Void`,
  `<SumFamily> '[a] = a`, and
  `<SumFamily> (a ': as) = Either a (<SumFamily> as)` for two or more arms.
  Thus `(A | B | C)` reduces to `Either a (Either b c)`.
- **Boundary presentation** → public sum aliases in bridged modules are
  exported as type synonyms from their declaring module. A saturated written use in a live
  host or export signature reuses the synonym when its expansion is the exact
  native type at that occurrence. For example, `LookupResult h` can denote
  `Either (Contact h) ()` without changing matching or application.
  Removed host methods keep the exact native type from their sealed signature.
  Declaration-local view modules provide typed
  aliases and bidirectional patterns for compound boundary positions. Product
  patterns have selectors and a one-pattern `COMPLETE` set; sum patterns have
  one pattern per arm and a `COMPLETE` set containing every arm. They expose
  flat construction and matching over the native nested pair or `Either`,
  without introducing a value wrapper. Rank-N slots retain their `forall`
  types and the `m` layer after each first-class type application.
- **Non-existential newtype** → with both members public, a nullary,
  non-recursive declaration is transparent, while every parametric or
  recursive declaration uses one declaration-local abstract nominal head.
  With neither member or exactly one member public, every declaration uses
  the abstract nominal head and hidden storage. Fully applying a parametric
  newtype at the boundary does not expand it to its payload; boundary
  signatures use the same head for unsaturated applications. Only public
  constructor and projector wrappers provide the corresponding conversion.
- **Existential newtype** → a native existential carrier, constructed from
  its exact payload and eliminated only through its rank-N CPS projector.
  The carrier is a nominal leaf inside the structural family application that
  contains it. Its universal arguments use their direct native
  representation, so applying the carrier to a structural type does not
  change the carrier's identity across the boundary.
- **Function value** → a native Haskell function returning `m ret`.
  An explicit product domain `(A & B) -> C` takes one tuple argument,
  `(a, b) -> m c`; direct Unit is nullary. The paired layout adapts that
  interface to the body's original tuple/domain representation, including a
  declaration passed as a value. Compound legs are converted across the
  boundary, and the function value itself crosses as a real Haskell function.
- **First-class polymorphic value** → `forall a. m next`, nested once per
  successive Kio `forall`. The host uses visible type application and binds
  the returned action before applying the next stage. This preserves the
  Kio type's application structure without adding a term-level type argument.
- A **type-variable** position in a generic host function becomes a
  native Haskell type variable under `forall`; a higher-kinded parameter
  keeps its corresponding Haskell kind. It is not replaced by a
  package-wide host box, and it adds no term-level argument. The boundary
  adapter converts the compact public scheme to the uniform internal callable
  when the function is used as a value, pure-lifting work-free type stages and
  preserving the actual host action at its declared value-call stage.

### Carve-outs

**None.** Haskell expresses every spec- and IR-admitted FFI shape its host
language can carry: exact host-selected types, structural products as pairs,
sums as `Either`, flat boundary patterns, function values as native functions,
and higher-kinded / rank-N carriers at their native Haskell types
— **including a functor/monad dictionary**, whether threaded internally or
crossing the host boundary as a `host fn` parameter / return. A parametric
dictionary newtype has the same declaration-stable nominal identity as every
other parametric newtype; its exported constructor and projector expose the
exact rank-N payload type.

An internal body representation (§ Body model) is not a carve-out: it cannot
change or erase the typed FFI skin the host observes.

## Item naming

### Public owner paths

Let `P` be the exact source package name and `<Ns>` the configured Haskell
namespace. Apply one owner mapping consistently to entry, host and member
roles:

- owner `P` maps to `Source`;
- owner `P/api` maps to `Api`, and `P/api/user_data` to `Api.User_data`;
- a different root `other/api` maps to `Modules.Other.Api`.

A source module component uppercases its initial letter and preserves its
remaining letters, digits and underscores. A leading underscore receives
`K'` before the exact source component (`_api` → `K'_api`). Windows device
stems `con`, `prn`, `aux`, `nul`, `com1`–`com9` and `lpt1`–`lpt9` also receive
`K'` (`con` → `K'Con`). Actual source and generated modules that would occupy the same native file
are allocated distinct names. A source module wins a same-generation tie;
a surviving earlier claim retains its name. Private implementation files are
allocated around public claims. The selected paths are used consistently by
the generated imports and declarations.

Thus `P/foo_bar` and `P/foobar` remain distinct as `Foo_bar` and `Foobar`,
including on case-insensitive filesystems; `P/foo/bar` remains `Foo.Bar`.
The explicit namespace is retained exactly, rather than recased by this
source-component mapping.

### Entry, host-type and nominal leaves

Public value names use lower camel case; every trailing source underscore
becomes one terminal prime: `round_trip` → `roundTrip`, `round_trip_` →
`roundTrip'`, and `round_trip__` → `roundTrip''`. If the stem is a reserved Haskell word,
including a contextual keyword used by the generated extensions, append
one more prime. Thus `data` becomes `data'` and `data_` becomes `data''`,
even when only one of the two occurs. A leading underscore uses `k'`
followed by the exact source spelling, as in `_value` → `k'_value`.

Types use title camel case and the same terminal-prime rule: `Foo_bar_` →
`FooBar'`. A leading underscore uses `K'` plus exact source spelling. Owner
host-type families additionally escape fixed class names `Types` and `Host`
(`Types` → `K'Types`). Each family remains local to its owner; no flattened
module prefix is part of its leaf name. Host methods have the same value
mapping as entries and receive `h` before their value arguments.

A public nominal head is its owner-local type name: `Greeter.Api.Box h m a`.
It is the actual abstract Haskell head, not an unsaturated type synonym.
Raw storage constructors are hidden. Its public members live under
`Greeter.Types.Api.Box` as `mk`/`get`. A type-owned *module segment* retains
source underscores, so source `Foo_bar` has head `FooBar` and member module
`Greeter.Types.Api.Foo_bar`; leading underscores and Windows device stems
use the module escape above. Member-module paths and source child-module
paths have separate fixed roles. A child module `greeter/api/box` therefore
cannot capture `Greeter.Api.Box` the type or `Greeter.Types.Api.Box` members.

Every public identity derives from the exact configured namespace, resolved
source owner, declaration and role. Allocation considers actual native name
collisions and sealed signature history, not source order or body uses.

### Boundary views and patterns

Ordinary tuples, `Either`, functions, and `forall` remain usable directly.
Each public product alias with a nominal field key contributes a type synonym,
a bidirectional record pattern of the same name, and selectors to its source
owner module. The synonym takes the host context and monad only when its
field types use them, followed by its declared type parameters. For example,
`Contact = Name & Email` with transparent text fields gives `Contact h`,
`pattern Contact`, `name`, and `email`. The pattern builds and matches the
ordinary native tuple. A field with an abstract carrier retains that carrier,
including when accessed through a record selector.

A selector prefers its resolved nominal key in lower camel case or a positional
`itemN` (one-based). Selectors and exported functions share their source
owner's value namespace and follow the shared public-name allocation rules.
A retained nominal and a live row in the same owner's type namespace also
follow those rules. The row's pattern uses the spelling allocated to its type.
A source-written row alias appears in callable signatures and other public
row type synonyms when its local representation and type parameters permit
the reference. For example, `Box[Contact]` uses `Box h (Contact h)` for a
host type `Box`. An opaque argument with a different callable domain retains
the native domain specified above.

A callable with remaining compound boundary positions has a declaration-local view
module under `<Ns>.Interface.Views.Host`, `.Exports`, or `.Members`, followed
by its source owner and declaration components. The member path includes its
newtype and member. These modules contain aliases and typed bidirectional
patterns for those positions.

A single input is named `Input` and a result `Result`; multiple inputs use
`Arg1`, `Arg2`, and so on, with stage prefixes where needed. Nested positions
use apostrophe-separated steps such as `TypeArg1`, `Field1`,
`CallbackInput`, and `CallbackResult`. A product pattern shares its alias's
name and exports selectors such as `resultFirst`. Positional sum arms use
`First`, `Second`, and `Third` for the preferred sum; other sum patterns
prefix the boundary position. Nominal keys retain the resolved type identity
in selectors and sum patterns. Aliases retain the exact binders, kinds and
type arguments of their positions; naming introduces no wrapper, type
application, or stage execution.

### Public calls

For package `greeter`, owner `greeter/api` and source `round_trip_`, the entry
is `Greeter.Api.roundTrip'`; a host function at that owner is the method
`Greeter.Host.Api.roundTrip'`. A public nominal `Box` uses
`Greeter.Types.Api.Box.mk` and `.get`. Private flattened dispatch and
representation identifiers are not host API entry points.

### Native module conflicts

Module allocation uses actual emitted file paths and the native filesystem's
component constraints. A public source owner and an emitted view module that
prefer the same file path receive distinct paths. Directory components also
compete under ASCII case folding within their parent directory. Modules with
the same exact preferred directory share its allocation. A displaced
directory component takes the first available apostrophe suffix, reserving
its siblings' preferred names and using a bounded stem and ordinal when
necessary to fit the native component limit. Every descendant uses the
allocated directory spelling in its module name and file path.

A claim that survives a sealed signature boundary keeps its allocation.
A new source module wins a tie with a new generated claim. A shared
directory uses the priority of its highest-priority contributing module
when the directory is first allocated. It keeps its allocation for as
long as it has a public descendant at every recorded boundary. Once all
its descendants have been withdrawn, a later claim starts a new allocation.
Private implementation files and directories are allocated after the public
claims.

## Worked example

The [host guide's complete example](../../docs/hosts/haskell.md#worked-example)
builds this source package as a Cabal library:

```kio
// greeter.pkg.kio
pkg greeter;
build { cache "out/.kio-cache/"; target haskell { out "out/haskell/"; baseline ghc9_10 } }
bridge { greeter; greeter/** }
```

```kio
// greeter.kio
mod greeter;
host type Str role(str);
host type Output;
host fn stdout() -> Output;
host fn print(output: Output, s: Str);
```

```kio
// greeter/main.kio
mod greeter/main;
import greeter { type Str; fn print; fn stdout }
pub type { Box[A]: A { pub mk; pub get } }
pub fn main() { print(stdout(), "hello\n"[Str]) }
```

The generated `greeter.cabal` exposes `Greeter`, `Greeter.Main`,
`Greeter.Host.Source`, and `Greeter.Types.Main.Box`, alongside package-interface
and host-type support modules. The host includes `out/haskell` in
`cabal.project` and depends on `greeter`:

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

`cabal run greeter-host` using the guide's host component prints `hello` and
exits 0. The role-bearing `Str` is bound to ordinary `String`; the role does
not force `Data.Text.Text`. `Box` crosses at its abstract owner head, and only
its public `mk`/`get` modules provide construction and elimination.
