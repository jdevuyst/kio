# Go backend

**Host API stability:** `evolving`

Status policy: [`README.md` § Host API stability](README.md#host-api-stability).

> **Known host-source compatibility caveat.** Removing a nullary bridged
> `host type` removes its package-root generic argument, so an existing host
> must drop that selection from `Host[...]`, `Package[...]`, `New[...]`,
> and any boundary alias that used it. Go has no optional or default type
> argument. See
> [§ Host-type removal cannot preserve generic arity](#host-type-removal-cannot-preserve-generic-arity).
> When retained signatures require incompatible epochs of one exact nominal
> declaration, Go also omits the affected aliases and type closure; existing
> host source must delete or rewrite method signatures and other references
> that name them. See
> [§ Incompatible retained declaration epochs are not source-stable on Go](#incompatible-retained-declaration-epochs-are-not-source-stable-on-go).

**Family:** `erased-static` (see
[`README.md` § Language families](README.md#language-families)).

The `"go"` build target ([`specs/package.md` § Build target
files](../package.md#build-target-files)) emits a self-contained Go
package. This page describes the surface a Go host calls against.

Go is an **`erased-static`** backend: a statically typed host facade over
an erased body. Generic exported methods accept ordinary native Go values;
concrete positions retain their native types.
Type application neither supplies a runtime type descriptor nor traverses
an opaque host container
(see [`README.md` § Higher-kinded types](README.md#higher-kinded-types)).

## Language version

The generation baseline is `v1_27`; see
[baseline selection](../package.md#per-target-keys).

Emitted code and consuming host modules target **Go 1.27+**. The selected
stable line provides:

- The predeclared **`any`** alias for `interface{}` (Go 1.18). The
  emitted body uses `any` for its private universal representation.
- **Generic type aliases**, finalized and enabled by default since Go 1.24.
  The Go 1.27 floor includes this host-facing type facility without an
  experiment flag.

A module that builds the emitted package declares `go 1.27`. No
`toolchain` directive or `GOEXPERIMENT` setting is required. The erased
body itself remains non-generic: its universal representation is `any`,
independently of the typed host-facing declarations.

`i128` / `u128` map to `*math/big.Int` (standard library); see
§ FFI surface > Atomic types.

## Output layout

Source mode omits `go.mod`. The enclosing module and the path from its
root determine the import path. The generated Go package declaration
still uses the selected package name.

The following layout describes the default [package mode](../package.md#per-target-keys).

For a package named `<pkg>` whose `<pkg>.pkg.kio` carries a build block

```kio
build {
  cache "out/.kio-cache/";

  target go {
    out "out/go/";
  }
}
```

`kio build go` writes a self-contained Go package as a flat directory
under `out`. In the [target's naming block](../package.md#per-target-keys),
`module` sets the module path in `go.mod` and `package` sets the clause
in each `.go` file. Each defaults independently from Kio `pkg`.
A Go keyword or the program package `main` takes a trailing underscore in
the package clause. The default module path for `pkg main` is also `main_`,
because Go rejects imports of the exact path `main`. If explicitly configured
as a module path, `main` is written to `go.mod` and the build warns about
that import restriction. A default module path equal to a Windows device
name takes a trailing underscore, as in `pkg con` → `module con_` and
`package con`. Go rejects any module path segment whose stem before the
first dot is a Windows device name, even on other operating systems.
An explicit package clause matches `[a-z_][a-z0-9_]*` and excludes Go keywords, `main`, and the
blank identifier `_`. Hosts use this qualifier or a local import alias to
name `Package`, `Host`, and `New`.

- `go.mod` declares the local module path and Go baseline. For example,
  `pkg greeter` gives `module greeter`; `naming { module "example.com/acme/greeter/v2" }`
  changes the dependency and import path while keeping `package greeter`.
  The host can use a local `replace` and a compatible requirement such as
  `v2.0.0` for that path. An ordinary numeric major suffix is `/vN`
  for `N >= 2` without leading zeroes or dots. Major versions 0 and 1
  use the unsuffixed path. A path under `gopkg.in/` instead ends in
  `.vN` without leading zeroes, including `.v0` and `.v1`. Its
  `-unstable` suffix is accepted for positive major versions.
  Go's import visibility rules also apply to the chosen path. For example,
  `example.com/acme/internal/greeter` is importable by consumers under
  `example.com/acme`. Use a path such as `example.com/acme/greeter` to make
  the package importable from outside that prefix.
- `pkg.go` — the package's invocable surface: the generic `Package[...]`
  handle, the `New[...](host)` factory, the export-namespace tree, ordinary
  exported methods, including generic methods. **The entry point.**
- `host.go` — the generic `Host[...]` interface (one method per
  `host fn`, plus declaration-keyed role conversion methods). The host selects
  every exact host-type binding and implements the resulting interface.
  **Part of the surface.**
- `shapes.go` — the reachable generic product shells, sum-row declarations,
  row-anchored `KioSum` support, exact type indices, and nominal carriers. Payload
  types are generic arguments rather than separate payload-specific
  declarations. **Part of the surface** (host code constructs products and
  matches sums through the stable aliases in `ffi.go`).
- `ffi.go` — source-named and contextual aliases for compound boundary
  types, typed sum cases and their constructors, and helpers for specializing
  generic functions. Ordinary native types appear directly in signatures.
  See [Stable boundary aliases](#stable-boundary-aliases) for the naming rules.
- `kio_runtime.go` — the runtime-support file containing the canonical
  `Unit`, with canonical content below its `package` clause. **Internal**;
  rewritten on every build, not user-modifiable. Named without a leading
  `_` because the Go toolchain ignores `_`-prefixed source files.

The manifest determines the generated module’s import path and package name.
Public member names follow the declarations and their sealed naming history.
Go import qualification keeps fixed names such as `Package` and `New` distinct
when a host uses two generated packages.

## Loading protocol

Per [`README.md`](README.md) (synchronous, in-process). A Go host (for
a package `greeter`):

1. imports the emitted package (import path host-chosen — a `replace`
   directive, vendoring, or a local module path; the package qualifies
   as its namespace, `greeter`);
2. selects one Go type for every exact host-type binding and supplies a value
   implementing the resulting `Host[...]` interface (§ Host record
   contract);
3. calls `greeter.New[...](host)` to obtain a `*Package[...]`;
4. invokes exported items through the package's namespace fields
   (§ Package API).

Package instantiation has no failure mode at the boundary: a structural
type mismatch between the host and the emitted interface is a Go
**compile error**, caught when the host package is built — the
statically-typed interface is the contract.

## Package API

Exported items (`pub fn` in a bridged module) are reached through the
package handle's **export-namespace tree**. A multi-value-group export
takes every group's parameters flat in one call — the wrapper applies
the internal curried layers group by group
([`README.md` § Function-type FFI canonicalization](README.md#function-type-ffi-canonicalization)).
For a package `greeter`, a `pub fn` in module `a/b` is reached at
`pkg.A.B.<Fn>()`. Module and function names use exported Go word casing.
Leading underscores are omitted from a preferred exported spelling and
trailing underscores are retained. Module fields, public-newtype handles and
function methods share their receiver's selector scope. When preferred names
collide, the shared public-name allocator gives each declaration a stable
spelling, preserving sealed historical assignments and the documented
same-generation priority. Thus the exact spelling is determined from the
package interface and its retained signature history.

An exported callable's signature is the host's typed contract: each exposed
written parameter is its boundary shape (§ FFI surface), and the return is its
boundary shape (`Unit` for a `()` return). A canonical Unit-domain layer adds
no parameter; a concrete Unit in an already-planned slot maps to `Unit`. The
wrapper converts each typed argument into the internal representation, runs the
package function, and converts the result back to the typed shape — the host
never sees the internal `[]any` rep.

Go 1.27 concrete methods can declare type parameters. Generic exports and
public newtype members therefore use methods on their source-owned receiver,
for example `pkg.Api.Identity(value)` or `pkg.Api.Box.Mk(value)`. Go normally
infers type arguments from the receiver and value arguments; callers may write
method type arguments when inference needs them. Concrete exported methods
use the [checked declaration's type parameter names](README.md#source-derived-public-names), such as
`Identity[Item any](value Item) Item`. A lexical collision uses an available
underscore suffix. Generic methods are not interface methods: a genuinely polymorphic host capability uses its declared
host representation rather than a generic interface method.

Written parameter grouping is retained: `fn first(x: A, y: B)` has two Go
parameters, while `fn second(pair: A & B)` has one product parameter.
Destructuring a single product parameter does not split it. The same rule
applies to host methods and public newtype members. Only declaration-head
groups join the callable's parameter list; a returned function remains a
returned function, with its own parameter list.

Every public nominal type contributes a **per-type handle** under its
module namespace, even when it exports no members: a newtype `T` in module
`a/b` is normally reached at `pkg.A.B.T`. Its handle exposes exactly the
[constructor and projector whose declarations are `pub`](README.md#public-newtype-capabilities). Module fields,
type-handle fields and callable methods share the receiver selector namespace;
when their preferred spellings coincide, the public-name allocator assigns
distinct stable names. The four surfaces are:

| Public members | Go boundary value |
| --- | --- |
| neither | a declaration-specific opaque carrier |
| constructor only | the carrier, constructible only through that operation |
| projector only | the carrier, inspectable only through that operation |
| both | the established transparent payload representation when finite |

An opaque or one-member carrier is one exported Go `struct` with hidden
storage, parameterized by its exact Kio type arguments when the declaration
has binders. A zero-initialized carrier has no Kio nominal body, even for a
Unit payload. A constructed nominal can contain a nil host payload when its
host type permits nil. A public declaration named `Ticket` prefers `Ticket` in the
Go package (§ Item naming). The carrier's identity belongs to the qualified
Kio declaration, so a same-leaf newtype in another module remains a distinct
Go type. Its selected member has the exact declared Kio member scheme after
the Go boundary mapping, including exact host-type applications, and an
existential projector takes a continuation rather than returning the hidden
type. With both members public and no existential
binders, the constructor (`payload → T`) and projector (`T → payload`)
remain identities at the boundary and use the payload's boundary shape
unchanged. An existential projector keeps its CPS signature: canonical Unit
contributes zero continuation value arguments; every other payload, including
a product, contributes one argument of its boundary type. A both-member
recursion that is not already cut by an opaque or one-member carrier keeps the
declaration-owned recursive carrier described under § FFI surface.

Carrier identity is the exact declaring module plus newtype name. Two
same-leaf declarations in different modules remain different Go types.
A carrier is an atomic boundary leaf: its hidden payload is not walked
while deriving an enclosing shape. Thus a transparent `Outer` whose
payload is an opaque `Hidden` contains the `Hidden` carrier rather than
reopening its payload, including when the two declarations refer to one
another.

There is no separate intrinsic API for structural values. A product crosses
as a concrete application of a generic Go `struct` shell; a sum crosses as a
concrete `KioSum[Row]`. Boundary aliases give source or context names to
compound shapes and supply the sum's typed cases and constructors. See § FFI surface.

### Doc comments

The [shared documentation contract](README.md#doc-comments-on-the-emitted-surface)
uses Go doc comments on exported methods, host-interface methods, and minted
host-type and newtype carriers. Nullary host types are generic parameters,
and transparent newtypes without a carrier have no separate type declaration
on which to attach documentation. Authored prose uses Go's documentation
markup; unresolved references remain inert text.

## Host record contract

Each `host fn` declared in a bridged module becomes one method on the
host-contract **interface** `Host` in `host.go`. The host supplies an
implementation; Go interface satisfaction is structural, so any value
with the right method set satisfies it.

A host method uses the exported Go word-cased function name. For example,
`host fn print` becomes `Print`. All host functions compete in the single
`Host` selector namespace, regardless of signature. The
[shared allocation rule](README.md#public-name-allocation) preserves earlier
sealed allocations. Ties between host functions use their exact qualified
source identities in lexical order. A conflicting function prefixes the
preferred name with its exported word-cased module path, concatenating the
components. If that spelling also conflicts, it appends as many underscores
as needed. For example, if `Print` is already allocated, a later `audit.print`
can become `AuditPrint`. The interface declaration, direct host calls and
first-class host function values use the same allocation.

Every live host-type declaration contributes an exact declaration-keyed
binding. Live nullary bindings are type parameters on `Host[...]`,
`Package[...]`, every generated namespace and newtype handle that carries
them, and `New[...]`. Their order is the generated declaration's
exact qualified-name order. Two live Kio declarations remain two independent
parameters even when both have the same role or the host selects the same
underlying Go representation. History-only declarations never add a current
host type parameter or adapter method.

Each written parameter takes its boundary shape (§ FFI surface): an
exact nullary host binding uses its selected type, a parameterized host type
uses its declaration-owned carrier application, a structural compound uses
its `shapes.go` type, and Unit that occupies an already-planned slot uses
`Unit`. A canonical Unit-domain declaration adds no parameter. The return
takes its boundary shape except that a `()`-returning method has no return
clause.

Signatures can use an emitted source or callable-context alias for the exact
native type. Method parameters use the shared [source naming
rule](README.md#source-derived-public-names). Parameter labels do not affect
Go interface satisfaction.

Following the shared [declaration-keyed conversion-adapter
rule](README.md#declaration-keyed-conversion-adapters), for each live nullary
`host type T role(r)`, the interface additionally declares
declaration-keyed methods such as `TextToKio(value Text) string` and
`TextFromKio(value string) Text`. These are the only conversion between the
host-selected public type and the erased body's private role representation.
Selecting the role's ordinary Go type makes them identity methods; selecting a
distinct named Go type keeps that public identity everywhere without changing
the body's numeric, string, or other role operation. A roleless nullary host
type needs no conversion methods and crosses the skin as its selected type.

Apart from those declaration-keyed role conversions, the host-contract
interface declares exactly the package's `host fn` items. It is not a
value-layout table, and a roleless host type contributes no method of its own.

## Deprecated host items

This section instantiates the cross-backend removal-side idiom in
[`README.md` § Deprecated host items](README.md#deprecated-host-items) for Go.

The Go backend is **removal-tolerant at the method boundary**. Go interface
satisfaction is structural: a host value satisfies the host-contract
interface as long as its method set is a superset of the interface's
([§ Host record contract](#host-record-contract)). Removing a `host fn` is a
compatible env-side change at the language level (see
[`../versioning.md` § The compatibility
relation](../versioning.md#the-compatibility-relation)); the regenerated
interface declares one fewer method, and a host that still implements that
method satisfies the smaller interface because the extra method is ignored.
The removed method itself is never re-emitted.

The old method's source may name generated boundary types, so for a
representable frozen closure `ffi.go` keeps its stable
boundary alias tree from the version-exact
signature. An old sum constructor can use a contextual payload name from that
frozen interface. A current alias with the same spelling does not establish
that both occurrences refer to the same declaration. `shapes.go` likewise keeps only the generic
shells and concrete nominal carriers reachable from that signature. These are
plan-only type dependencies: they contribute no host-interface method,
package export, handle capability, or executable body. Every exported
history-only alias, shape, nominal, and constructor carries Go's standard
`// Deprecated: …` doc directive naming its signature removal version. The
directive propagates through the complete retained dependency closure. When a
declaration is reached from both live source and history, live provenance wins
and the shared declaration has no deprecation directive.

A removed `host type` that remains reachable from a frozen signature is a
deprecated concrete nominal (or, when parameterized, its deprecated
declaration-owned carrier). It is not a package-root generic parameter and
adds no role-adapter method. A host authored against current source therefore
selects and implements only live items.

### Host-type removal cannot preserve generic arity

Go has no optional or default type argument. Keeping a removed nullary host
type as a package-root parameter would force every new host to select a
history-only type, so the backend removes that parameter. An existing host
must drop the old argument from the host interface, handle, factory, and
any boundary alias that uses the removed binding. Code that
directly used the removed selected type may also need to migrate to the
emitted deprecated nominal.
When emitted, the retained nominal remains source-addressable for inspection and migration,
but it is never a current host selection or package execution capability.
The degradation site is `GoHostBindingPlan::prepare` in
[`facade.rs`](../../kio-rs/src/backends/go/facade.rs), whose comment cites this
section.

### Incompatible retained declaration epochs are not source-stable on Go

One generated Go type identity cannot describe two incompatible exact
declaration epochs. Under the shared
[`README.md` rule](README.md#incompatible-retained-declaration-epochs), Go
omits every retained root, boundary alias, nominal, and structural shell
that depends on the conflict. An old host's extra method remains structurally
acceptable only while every type in its signature is still nameable; affected
source must delete or rewrite that method signature and any direct reference
to an omitted generated type. Current hosts still implement and select only
live declarations.

The shared degradation site is
`PreparedBoundaryCallableSitesCollector::preflight_retained_nominal_conflicts`
in [`boundary_facade.rs`](../../kio-rs/src/backends/boundary_facade.rs); its
comment cites the shared rule's explicit backend fan-out to this subsection.

Go remains **addition**-breaking, exactly as the cross-backend idiom notes: a new
`host fn` adds a method the host-contract interface now requires, so a host that
does not implement it fails to satisfy the interface — a Go **compile error** at
the host call site. The contravariant asymmetry — removals tolerated, additions
breaking — holds on Go as on every backend; only removal-side dependency
aliases remain, and the Rust backend's `#[deprecated]` method re-emit
([`rust.md` § Deprecated host items](rust.md#deprecated-host-items)) has no Go
analogue because Go needs none.

## Boundary semantics

Each cross-cutting property is inherited from [`README.md`](README.md);
the Go instantiations:

- **Synchronous calling convention** ([`README.md`](README.md)) — a host
  call and an exported invocation are each a direct Go call. No
  async, no scheduler.
- **Type erasure at the FFI** ([`README.md`](README.md)) — the body is
  erased to `any`; the *skin* is fully typed. Generic exported methods use
  native Go type parameters; declaration-owned carriers retain their
  application arguments. Polymorphic
  callable values retain the ordered stages specified by
  [`README.md` § 2](README.md#2-type-erasure-at-the-ffi): every binder of an
  escaped value is one callable stage (`TypeStage` in an exact selected
  view), while declaration-owned leading binders are selected by the generic
  receiver method. No stage receives
  a runtime type argument.
- **Facade topology and execution provenance** ([`README.md`
  § Facade topology and execution
  provenance](README.md#facade-topology-and-execution-provenance)) — one
  authoritative semantic topology determines Go's generic/row declarations,
  stable aliases, host interface, and export surface. Retained sites
  contribute only reachable declarations and aliases; only live sites can
  contribute methods, exports, handles, or body calls. Generic product
  declarations and the row/`Case()` sum representation are Go's
  host-language realization of that topology.
- **Open-world property** ([`README.md`](README.md)) — adding a
  declaration to a module body never changes the meaning of existing
  emitted code. Each site's authoritative semantic topology and
  live/retained provenance are fixed before rendering; Go emits only the shells
  and carriers reachable from that site. A shell identity depends only on its
  structural kind and ordered semantic keys. The qualified declaration
  identifies each nominal carrier and its index. Public names share the Go
  package scope. Replaying the checked signature reserves existing names
  before allocating new ones. A later declaration cannot take a sealed
  name or grant a retained site execution.
- **Package isolation**, **exception propagation**, **well-foundedness
  inheritance**, **behavioral additivity** ([`README.md`](README.md)) —
  inherited unchanged. A Kio `__absurd__` / bottom-typed dead end emits a
  Go `panic`; a host `exit(n)` propagates through the process exit code.

## FFI surface

Host values follow the shared
[declared-type responsibility](README.md#11-host-values-satisfy-their-declared-types).

### Atomic types

The host selects the public Go type for every nullary host declaration. For a
declaration carrying `role(r)`, the generated declaration-keyed adapter methods
convert that selected type to and from the following private body type:

| role | Go type | role | Go type |
| --- | --- | --- | --- |
| `i8` | `int8` | `u8` | `uint8` |
| `i16` | `int16` | `u16` | `uint16` |
| `i32` | `int32` | `u32` | `uint32` |
| `i64` | `int64` | `u64` | `uint64` |
| `i128` | `*math/big.Int` | `u128` | `*math/big.Int` |
| `f32` | `float32` | `f64` | `float64` |
| `bool` | `bool` | `str` | `string` |

Literal values obey the shared [numeric contract](../language.md#literals).
Negative floating zero is constructed through typed variable negation,
because Go constant conversion discards its sign.

`i128` / `u128` have no fixed-width Go primitive, so they map to
`*big.Int` from the standard library (`math/big`). This is **not** a
per-backend carve-out: `math/big` is standard and expresses
arbitrary-width integers exactly; the emitter injects the `math/big`
import when a file references `big.`. `()` (unit) is the canonical `Unit`
(`struct{}` — Go has no built-in unit value).

A parameterized host declaration `F[A, ...]` has a declaration-owned
`F[T, ...]` carrier. Ordinary applications
use the native Go view for each kind-`*` argument. Two Kio arguments with
the same native Go type therefore give the same ordinary Go application of
that carrier. Distinct named Go argument types give distinct applications.
Kio dispatch and role conversion use the checked declarations.
Explicitly selected index slots use the corresponding kinded indices.

Go cannot abstract over a host-selected type constructor. The carrier stores
the erased runtime payload privately and exposes the explicitly unsafe
integration pair `UnsafeFFromNative` /
`UnsafeNative`. These operations wrap and unwrap the stored payload.
Distinct host declarations retain distinct carrier types.

The host is responsible for keeping that erased storage consistent with the
selected type arguments and for returning the declared type from generic host
functions. When such storage holds a Kio value, prepare it through the typed
operations below before erasing it to `Value` for native storage.
The unsafe integration operations do not check that relationship; their
availability does not guarantee runtime rejection of a mismatched payload.

### Abstract values and typed views

`Prepared[I]` has private storage and carries a value with its exact Kio
type index. Distinct declaration indices remain distinct even when the host
chooses the same Go representation for both. A declaration index takes
the declaration's exported name followed by `Index`. A nullary host
declaration includes its native selection, for example `NumberIndex[int]`.
An exact index at a public site takes the site's contextual name followed
by `Index`, as in `LedgerResultIndex`. The exact index of `Unit` is
`UnitIndex`. Go cannot alias a bare selected index parameter. Indices
describe products, sums, functions, nominal applications, and binder kinds;
they are static Go types, not runtime type descriptors.

A `View[T, I]` binds the native Go type `T` and the exact Kio index
`I` to a package instance. Use `Prepare(T) Prepared[I]` to keep that
index and `Unprepare(Prepared[I]) T` to recover the native representation.
`Native(Value) T` recovers that same representation from erased storage
known to hold the declared Kio type.

A host type has a declaration-owned selector such as
`pkg.Api.NumberView()`. A public nominal uses its type handle, for example
`pkg.Api.Entry.View()`. When a public nominal member exposes an independently
convertible payload, `pkg.Api.Entry.PayloadView()` uses the payload's exact
index. A constructor and projector share that selector when their payload
views agree. An existential projector keeps its hidden payload inside the
continuation. A contextual selector covers a distinct native
representation at a structural or callable occurrence, such as a callback
stored in an opaque host container. For example,
`pkg.Api.ResolveInvoiceLookupCallbackView()` selects the exact Kio roles
of the lookup function even when the host supplies both roles as `int`.
Ordinary arguments and results use their native Go types. A selected
generic binder already has its typed `Prepared[I]` value. Use `UnitView()`
for exact Unit and `PrepareAtom[T](T)` for an opaque native atom.

The package receiver fixes the host selections. A selector whose view
captures a Kio index may need an explicit method type argument, as in
`pkg.Api.BoxView[NumberIndex]()`. Bottom has no value to prepare.
Unselected values use their declared erased representation.

`Prepared[I].Erase()` produces `Value` storage for an erased host
operation or host-owned container. The host's declared extraction operation
retrieves that same storage. Erasure preserves the carried value's type.
Preparing or transporting a value runs no role adapters or callbacks.
Adapters run when the value enters the consuming package or when a native
view is requested. A previously converted callable retains its captures and
host. Receiving packages must have compatible exact host type instantiations
under [package isolation](README.md#4-package-isolation).

Views use checked Kio declarations even when several share a Go type.
Nominal storage remains sealed. Supplying a `Value` with the wrong
declared type is a host error. `Atom[T](T) Value` and
`NativeAtom[T](Value) T` store and retrieve opaque native atoms. A nil
interface atom and exact Kio Unit are distinct.

### Structural and nominal types

These values follow the shared
[unchanged-data rule](README.md#10-shared-data-stays-unchanged). Value-type
shells do not remove that obligation for nested referenced Kio data; opaque
host state retains its declared operations.

Go follows the structural FFI conventions
([`README.md` § Structural FFI shape conventions](README.md), including the
right-spine walk and 3-step key fallback). The authoritative semantic topology
is realized as follows:

- **Product** `(A & B & C)` → one flat generic `struct` shell with one
  type parameter and field per right-spine slot. The ordinary positional
  binary shell is `Product[T0, T1]`, with fields `F0` and `F1`; other key
  topologies use a shared name such as `LabelRankProduct`. Field names
  follow the [product field rules](#item-naming). Payload types do not
  participate in the shell name. A plain binary product can use `Product[int32, string]`
  directly. Compound payloads that need a contextual name have stable
  aliases.
- **Sum** `(A | B | C)` → a concrete, row-anchored
  `KioSum[Row]`. The row records the ordered arm keys and payload types and
  self-anchors every constructor and case to that exact row, so cases for
  another sum topology cannot inhabit it. The site's stable declaration is
  `type <alias> = KioSum[<site-local Row>]`. For each arm `<i>`, `ffi.go`
  declares a typed case alias using the case name and a corresponding
  `New` constructor. A host inspects a value through
  `value.Case()`, type-switches on those case aliases, and obtains the typed
  payload with `Value()`. On a zero-initialized sum, `Case()` reports the
  first arm with its payload's Go zero value. The sum is usable as a Kio
  value exactly when that zero represents a value of the payload's Kio type.
  The positional binary family also has the reusable spelling
  `Sum[A, B]`. For another row, `KioSum[R]` directly names the fully
  generic value. A caller that independently chooses both payload types
  can use `NewSumCase1[SumRow[A, B]](a)` and the case type
  `SumCase1[SumRow[A, B], A]`. Number positional cases from one.
  For a named key such as `Rank`, the preferred constructor is `NewSumRank`
  and the preferred case is `SumRankCase`. Include module components
  in the stem of a qualified key. Allocate the constructor and case
  independently in the package namespace. The same arm operation works for
  each row with that key and payload, including wider rows. The row
  argument preserves the distinction between different sums even when
  their selected payload types coincide. A public constructor's parameter
  uses the source row or contextual payload alias when that alias has
  the exact native type. A written generic row keeps its declared type
  argument order. For example, the arm `Pair[Y][X]` of `Reply[X][Y]`
  uses `Pair[I, T]` when Go represents `X` by native type `T` and
  `Y` by index `I`.
- **Newtype** → when both members are public, carried with the established
  transparent representation: in the erased body it shares its payload's
  `[]any` rep, and the skin re-imposes no wrapper, so its boundary type is
  its instantiated payload's. With neither member or exactly one member
  public, the boundary type is instead that declaration's
  source-named carrier application (for example, `Ticket[I]`), with one exact index per declaration
  binder; the hidden payload does not contribute to an enclosing shape.
- **Function value** → a Go `func(...) ...` whose compound legs are
  converted across the boundary. The host sees that value-only callable;
  a product domain is one product parameter, so `(A & B) -> R` is
  `func(Product[A, B]) R`. A first-class `[A] R` is a
  `TypeStage[I, R, H]`. A selector such as `SelectFunctor[ChosenIndex](stage)`
  selects one binder and returns the exact instantiated native view;
  `stage.Invoke()` executes the same stage with its abstract result view.
  Each selection or invocation executes that stage once; calling a returned
  value function does not repeat it. Construction, preparation, return, and
  transport do not execute a stage. `Invoke()` returns the abstract view;
  further binders in that view are nullary Go functions rather than typed
  selection stages. A directly
  written `. -> R` is `func() R`. Instantiating `A -> R` with `A = .`
  preserves that existing argument slot; a selected generic view receives
  the exact prepared Unit value in that slot.
- An ordinary generic exported method uses a native Go type parameter for
  a kind-`*` variable. If the variable is needed as an exact argument of a
  nominal carrier, the method uses that index throughout its signature.
  A bare value of the indexed variable uses `Prepared[I]`. A generic
  host-interface method uses `Value` for an unselected bare variable and
  `ErasedIndex` in its unselected kind-`*` carrier arguments.

An existential projector preserves exact known declaration indices, but its
hidden existential positions and elimination result use the erased `Value`
continuation view. A binder without a complete exact index is an ordinary
nullary function stage in that view, rather than a `TypeStage` with a
selection helper.

A both-member **recursive newtype** whose boundary cycle is not cut by an
opaque or one-member carrier — one whose payload reaches itself, directly
(`List : . | (I32 & List)`) or through a chain of mutually recursive
newtypes (`Tree : I32 | Forest`, `Forest : . | (Tree & Forest)`) — has no
finite host shape, so it does not surface its payload type at the
boundary: it crosses as a declaration-owned carrier with exact indices,
which the host round-trips through its typed construction and inspection
operations. Only a non-recursive both-member newtype surfaces its instantiated
payload type.
An opaque or one-member carrier is already a finite atomic leaf, so reaching
one stops this recursion test.

### Higher-kinded types

Go realizes the shared
[generic substitution law](README.md#generic-substitution-and-opaque-constructors)
with kind-constrained constructor indices and exact application indices.
Selecting an index substitutes it throughout products, sums, callbacks,
nominal carriers, and subsequent `TypeStage` results. A parameterized host
declaration keeps its declaration-owned carrier at every application;
selection never traverses or maps its native storage.

`SelectS` receives the stage alone, with no replacement host argument. It
uses the conversion context captured when the stage's native view was made.
The `H` parameter ties that view to the package's exact native host
selections. A package-created callback retains its defining captures;
requesting a native view through another compatible instance uses that
instance's adapters without replacing those captures. A host-authored stage
is constructed with `NewSStage(host, func() R)`; construction is inert and
the function executes only when that stage is selected or invoked. Passing
that native callback into a package uses the receiving instance's adapters,
following [package isolation](README.md#4-package-isolation).

### Stable boundary aliases

A written public product or sum alias has a source-owned Go name over the
canonical carrier. An occurrence written with that alias reuses its Go name
when the applied alias denotes the same native type. A parameterized host
declaration uses its own carrier name applied to the native arguments,
such as `Box[Contact[Text]]`. An index-specialized application can have
its own contextual name. Other compound shapes
use their callable context. Append the written parameter name in Go
casing, as in `SendToNotify` for `send_to(label, notify)`. When the callable
name already ends in that label, append `Input` instead, as in
`SumValueInput` for `sum_value(value)`. An unnamed parameter uses `Arg` and its zero-based position. A return value uses
`Result`, as in `LookupResult`. Checked signature history
reserves a contextual name only where that native view used it. A retained
site can reuse a live alias when its checked frozen declaration has the same
parameterized Kio type and nominal dependencies. The stable exact index
aliases retain their own names. A selected stage with a compound input can
use the source nominal, as in `FunctorInput[F, A, B]`, and quantifies the
binders used by that input. Plain positional pairs, raw `Value`, Unit,
bare prepared binders, and nested native functions use their ordinary Go
types. An independent nominal or structural case retains its exact typed
shape and visibility.

A public value alias takes the package host bindings its representation uses,
in the package's binding order, followed by its declared type parameters.
Its sum case types and constructors take the same arguments as the sum.
Nested aliases apply this rule at each referenced declaration. This also
applies to contextual and retained aliases. A representation that captures
the package's host interface carries the bindings that interface requires.

A case's preferred name appends the source semantic name, an explicitly
written Go-visible payload alias for an otherwise positional arm, or
`Case1`, `Case2`, and so on. Its constructor prepends `New`. Types and
constructors share Go's package namespace. The shared chronological allocator
keeps a sealed surviving name when a later declaration competes for it,
including while a deprecated host declaration still exposes the name.
These aliases preserve the Go type, the ordered row, and the exact host role
bindings.

## Item naming

At the FFI surface:

Go uses [shared source-component word casing](README.md#source-derived-public-names),
with title casing for exported leaves (`do_work` → `DoWork`).

- **The facade names** — the `package` clause is the namespace
  (§ Output layout); the package-qualified roles are `Package`, `Host`, and
  `New`. They are independent of the namespace's spelling.
- **Host interface methods** — exported source leaves with collision
  alternatives allocated in the `Host` selector namespace
  (§ Host record contract).
- **Exact host bindings** — one lexical root parameter per live nullary
  declaration. A source `Text` prefers `Host[Text any]`. A native scope
  collision uses the word-cased owner path and, when needed, underscores.
  The canonical declaration order fixes application order.
- **Parameterized host carriers** — A source declaration `Box[T]` prefers
  `Box` and `UnsafeBoxFromNative` in the Go package. A collision with another
  emitted declaration uses the package's ordinary underscore suffixes and
  sealed signature history. The private identity and unsafe storage boundary
  remain declaration-specific.
- **Role adapters** — append `ToKio` and `FromKio` to the source type's
  Go leaf. They share the `Host` selector namespace with the source methods.
  The chronological allocator preserves a surviving sealed allocation. For
  simultaneous claims it prefers source methods, then applies the
  word-cased owner path and, when needed, underscores to competing names.
- **Exported items** — module and nominal handles and callable methods use
  exported Go word casing in their receiver's selector namespace. A leading
  underscore is omitted from the preferred exported spelling; trailing
  underscores remain. Preferred-name collisions use the shared chronological
  public-name allocator, including actual module priority and source-owned
  claims. Names from sealed surviving declarations remain stable.
- **Module receiver types and nominal operations** — each module in the
  package's export tree has an exported receiver type named from its source
  leaf. A nominal handle's receiver prefers its source leaf followed by
  `Operations`. Both own their methods and retain the package instance.
  Their names share the Go package namespace with carriers and aliases.
  The shared chronological allocator gives a source module priority over a
  source declaration and a source declaration priority over a generated
  operations name when new claims arrive together.
- **Newtype carriers** — a public opaque or one-member declaration, or a
  recursive public declaration that needs a carrier, prefers its exported
  source leaf in the Go package. Collisions use the package's shared
  chronological allocator and underscore alternatives. Each named carrier
  keeps its declaration's private storage and nominal identity.
- **Generic product and row declarations** — one declaration per structural
  kind and ordered sequence of semantic keys. The positional binary types
  are `Product`, `Sum` and `SumRow`. Wider positional shapes include their
  arity, as in `Product3` and `Sum3Row`. For other shapes, concatenate the
  keys in exported Go word casing and append `Product` or `Row`. Include
  each module component of a qualified key. A positional slot among named
  keys contributes `Slot` followed by its one-based position.
  For example, the keys `Label` and `Rank` give `LabelRankProduct[A, B]`
  and `KioSum[LabelRankRow[A, B]]`. A structural index adds `Index` to the
  preferred product or row name. Positional sums use the sum name as the
  index stem. Allocate these names in the package namespace, with the
  same source priority and sealed history as other generated types. The
  exact keys distinguish shapes even when their preferred names coincide.
  Payload types are generic arguments and never enter the name.
- **`ffi.go` aliases** use source or callable context names
  (§ Stable boundary aliases).
- **Value selectors** — A host type uses its source leaf and `View` in
  its module. A named nominal uses `View` on its type handle and can share
  `PayloadView` across its public members. Contextual selectors use callable names, written parameter labels, and `Result`
  for the return position. A unique callback inside a host-carrier
  argument uses `Callback`. Positional fallbacks identify distinct
  unnamed arguments. View methods share the native selector scope and
  sealed allocation of the surrounding module or type.
- **Exact indices and stage selection** — Declaration markers and
  callable index aliases prefer the source or contextual name followed by
  `Index`. They share the package allocator and signature history with
  value aliases. A private field distinguishes each declaration marker.
  A nullary host declaration index also carries its native type selection.
- **Type-stage helpers** — Names prefer the stage's source nominal or
  callable context. A second named stage uses a result name such as
  `SelectFunctorResult`. Equivalent stages of the same owner share
  `New<Name>Stage` and `Select<Name>` when their exact index, native
  argument and result shapes, and captured binder constraints and order
  agree. A direct polymorphic product field retains its nominal payload owner
  when reached through a callable or a nominal member. Distinct source fields,
  declarations and native specializations retain distinct helpers.
  The maker takes the host explicitly. The selector uses the context
  captured by the stage and accepts its exact stage type.

Product fields and sum arms use the shared [three-step key fallback](README.md#3-step-key-fallback).
Allocate fields independently within each product. A positional field
keeps `F` followed by its zero-based position. A bare key prefers its
exported Go name. A qualified key includes each module component, so
`api.Label` prefers `ApiLabel`. Give positional fields first choice, then
bare keys, then qualified keys, in field order within each group. Claim all
available preferred names before appending underscores to resolve conflicts
in the same order. Field order in the struct stays unchanged.

For example, a named `F1` keeps that spelling unless a positional second
field needs it. With that positional field and a literal `F1_` present,
the named `F1` becomes `F1__`. A new use of the product elsewhere cannot
change these names.

## Worked example

A package `greet` with a host `print` and an exported `main`:

```kio
// greet.pkg.kio
pkg greet;
build { cache "out/.kio-cache/"; target go { out "out/go/"; } }
bridge { app; app/**; }
```

```kio
// app.kio
mod app;
host type Str role(str);
host fn print(s: Str);
```

```kio
// app/main.kio
mod app/main;
import app {type Str}
import app {fn print}
pub fn main() { print("hello\n"[Str]) }
```

`kio build go` writes `out/go/{go.mod, pkg.go, host.go, shapes.go, ffi.go,
kio_runtime.go}`, with `package greet` in the Go sources; the handle is `Package`,
the host contract `Host`, the factory `New`.

Place the host's `go.mod` beside `greet.pkg.kio`:

```go.mod
module greet-host

go 1.27

require greet v0.0.0

replace greet => ./out/go
```

Build the generated local module:

```sh
kio build go
```

Save the following host as `main.go` beside the host's `go.mod`:

```go
package main

import "greet"

type Stdout struct{}

func (Stdout) StrToKio(value string) string { return value }
func (Stdout) StrFromKio(value string) string { return value }
func (Stdout) App__print(arg0 string) { print(arg0) }

func main() {
    pkg := greet.New(Stdout{})
    pkg.App.Main.Main()
}
```

Run `go run .` from that directory. This prints `hello` and exits 0.
