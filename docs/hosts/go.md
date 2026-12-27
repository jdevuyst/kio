# Hosting Kio in Go

**Host API stability:** `evolving`

Status policy: [Host API stability](../../specs/backends/README.md#host-api-stability).

> **Known host-source compatibility caveat.** Removing a nullary bridged
> `host type` removes its generic argument from the generated host interface,
> handle, factory, and any boundary aliases that used the binding.
> Existing host source must drop that selection
> because Go has no optional or default type argument. See the Go contract's
> [host-type removal section](../../specs/backends/go.md#host-type-removal-cannot-preserve-generic-arity).
> When retained signatures require incompatible epochs of one exact nominal
> declaration, Go also omits the affected aliases and types; existing host
> source must delete or rewrite method signatures and other references that
> name them. See the contract's
> [incompatible-retained-epochs section](../../specs/backends/go.md#incompatible-retained-declaration-epochs-are-not-source-stable-on-go).

You'll compile a Kio package to Go, supply the operations it needs
from the host, and call its exports. See the
[Go backend specification](../../specs/backends/go.md) for the complete interface.

Generated Go packages require **Go 1.27 or newer**. A module that builds
one declares `go 1.27`; this is ordinary stable Go and requires neither a
`toolchain` directive nor `GOEXPERIMENT`.

## The build target

The concrete generation baseline is `v1_27`. Write `baseline v1_27`
to keep that compatibility contract across compiler upgrades, or `baseline latest`
to follow the compiler's newest baseline. If you omit the field, `kio fmt`
pins the newest baseline by writing its concrete name. See
[baseline selection](../../specs/package.md#per-target-keys) for the shared rules.

A package emits to Go by declaring a `go` target in `<pkg>.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target go {
    out "out/go/";
    baseline v1_27;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

`kio build` or `kio build go` writes a self-contained Go package — a
single flat directory, since a Go package *is* a directory:

```text
out/go/
├── go.mod          // generated local module identity
├── pkg.go          // generic handle, factory, and module functions
├── host.go         // generic host interface and exact role adapters
├── shapes.go       // generic products, row-anchored sums, nominal carriers
├── ffi.go          // stable slot aliases, sum cases, and constructors
└── kio_runtime.go  // internal: the canonical Unit
```

Each Go file in this example declares `package greeter`. A Go keyword or
`main` takes a trailing underscore in the package clause, so `pkg main`
gives `package main_`. For `pkg con`, the module path is `con_` and
the package qualifier is `con`. Go rejects Windows device names in
module paths on every platform. The default module path for `pkg main`
is also `main_` because Go
rejects imports of the exact path `main`. Set
`naming { package "billing" }` to change the qualifier in Go source
to `billing.New(host)`. Set `naming { module "example.com/acme/greeter/v2" }`
to change the path in `go.mod` and the quoted import. Both names default
from Kio `pkg`. If your Kio package is named `fmt`, a bare import can
conflict with Go's standard `fmt` package even with a local `replace`.
Set a distinct module path, for example `naming { module "example.com/app/fmt" }`,
and use that path in the import and in the consuming module's `go.mod`.

A module path ending in `/v2` uses a matching requirement such as
`v2.0.0` with a local `replace`. Use the unsuffixed path for v0 and v1.
For `gopkg.in` paths, use `.vN` even for v0 and v1.

The public roles are always `Package`, `Host`, and `New`. Hosts write
`greeter.New(host)`, name `greeter.Package` and implement `greeter.Host`.
An import alias works the same way: `g.New(host)`. Go's import qualification
keeps two packages' roles and support types distinct. See the precise
[namespace rules](../../specs/backends/go.md#output-layout).

### Building the sources yourself

Use `output source` to put the generated package inside an existing Go
module. For example, set `out "internal/billing/"` under a module named
`example.com/shop` and import `"example.com/shop/internal/billing"` from
the application. Kio omits `go.mod` and removes a previously generated one
when you switch modes. Use `naming { package "billing" }` to select the
name you use in Go source.

## How Go hosts the package

The generated facade is statically typed: the host interface, exported
methods, generic products, concrete sums, and public-newtype operations all
use ordinary Go types, so a mismatch is a Go compile error. Each nullary Kio
host-type declaration is an independent type parameter on the generated host
interface, package handle, namespaces, and factory. The host selects those
types explicitly; two declarations do not collapse merely because both use the
same Kio role or the same underlying Go representation.

Generic exported methods accept ordinary Go values and infer their Go type
arguments where possible. Use an index when you need to write the type of
a prepared value. For example, if `Number` is represented by `int`, its
prepared type is `Prepared[NumberIndex[int]]`. A callback named `notify`
in `send_to` can have the type `SendToNotify` and index `SendToNotifyIndex`. A parameterized host
declaration has its own generated carrier named after the source declaration.

## Loading the package

A Go host brings the package online in three steps.

<!-- markdownlint-disable-next-line MD033 -->
<a id="1-make-the-package-importable"></a>

### 1. Make the package importable

Point your build at the emitted directory (a `replace` directive in a
multi-module setup, a vendored copy, or a local module path — whatever
your project uses). The package qualifies as its namespace — `greeter`
here:

```text
// go.mod
module ffihost

go 1.27

require greeter v0.0.0
replace greeter => ./out/go
```

Kio writes `out/go/go.mod` with module path `greeter` and
`go 1.27`. Your `replace` points the module path at the generated directory.
For a path ending in `/v2`, use a matching `require` version such as
`v2.0.0`. Use the name from `package` in calls unless you choose an
import alias.

### 2. Implement the host interface

The generated `Host` interface in `host.go` declares one method
per `host fn` the bridged modules declare. A `host fn print` becomes the
exported method `Print`. If two requirements would spell the same method,
the earlier sealed signature entry keeps the name. For example, a later
`audit.print` can become `AuditPrint`. Implement the methods shown in your
generated `Host` interface.

```kio {variant=module}
// src/greeter.kio
mod greeter;

host type String role(str);

host fn print(p0: String);
```

```go
package main

import "greeter"

type HostString string

type MyHost struct{}

func (MyHost) StringToKio(value HostString) string {
    return string(value)
}

func (MyHost) StringFromKio(value string) HostString {
    return HostString(value)
}

func (MyHost) Print(arg0 HostString) {
    print(string(arg0))
}
```

A role-typed declaration adds the two declaration-keyed adapter methods shown
above. `StringToKio` converts the host-selected type to the Go type used
for the Kio role. `StringFromKio` converts in the other direction. The
generated `Host` interface shows the names allocated when two declarations
want the same method name. Selecting `string` directly would make both adapters
identities; selecting `HostString` proves that the public declaration remains
distinct. A roleless nullary declaration needs no adapters. Go interface
satisfaction is structural — `MyHost` satisfies `Host[HostString]`
because it has the right methods, with no explicit declaration. If the emitted
interface ever drifts from what you implement, your host fails to compile; the
interface is the contract.

Keep literal and Boolean conversions free of side effects. They must
succeed for every valid input. Put logging in an ordinary host function,
where Kio preserves the call even when it knows a condition in advance.

For `host type Box[A]` in module `api`, ordinary signatures use the
declaration-owned `Box[T]` carrier, with `T` the native Go
argument type. If `Number` and `Count` both use Go's `int`, their ordinary
boxes have the same Go type. Choose distinct named Go types for the
bindings if the Go compiler should distinguish their boxes. Kio uses the
role adapter for the declaration in the concrete signature. In an explicitly
selected index slot, use the index shown by the typed signature.

For an ordinary `Box[Number]` with native `int`,
`greeter.UnsafeBoxFromNative[int](storage)` wraps a native
host container, and
`box.UnsafeNative()` retrieves it. Store
Kio payloads inside that container as `Value`, using the typed views below.
These unsafe operations do
not check that erased native storage agrees with its selected Go type index.
Keep that storage consistent with the selected type arguments, including when
a generic host function returns its payload. See the
[host-type contract](../../specs/backends/go.md#atomic-types).

A generic host-interface method has no Go method-local type parameters.
Its unselected payload argument is `Value`; an application such as `Box[A]`
uses `Box[ErasedIndex]` in that method's signature.
Follow the generated method signature and keep erased storage consistent
with the Kio type promised by that operation. Generic exports and public
members that use a variable as an exact nominal carrier argument retain
its index in the method signature. Use `Prepared[I]` for bare values of
that indexed variable.

When a later package signature removes a `host fn`, the generated interface
simply drops that method. Your host may leave its extra method in place because
Go interface satisfaction accepts a superset. If that method names generated
boundary types and its retained epochs are compatible, the old boundary
aliases and the generic-shell or nominal declarations they need remain
available from the frozen signature; the removed
method itself is not generated and cannot be called by the package. Every
exported declaration kept only for that history has a standard
`// Deprecated: …` directive. A declaration also used by live source remains
ordinary and is not marked deprecated.

Current host type arguments and adapter methods cover live `host type`
declarations only. If a removed host type remains in an old signature, its
history-only Go nominal or parameterized carrier is deprecated and
source-addressable, but a new host neither selects it nor implements adapters
for it. Removing a nullary host type changes the generated generic arity, so an
existing host must drop that old type argument; Go cannot make that argument
optional.

If sealed history contains incompatible declarations at one exact nominal
identity, no generated Go type can preserve both frozen signatures. The
generator omits every affected retained alias and type. Existing host source
must delete or rewrite any extra method signature or direct reference that
names an omitted declaration; current hosts remain live-only. See the caveat
banner above.

### 3. Instantiate and invoke

```go
pkg := greeter.New[HostString](MyHost{})
pkg.Greeter.Main.Main()
```

`New[HostString]` returns a `*Package[HostString]` whose surface mirrors the
bridged exports under their module namespace. Module fields, type handles and
methods use exported Go word casing. A leading underscore is omitted from the
preferred exported spelling; trailing underscores remain. If declarations
prefer the same selector, the public-name allocator supplies distinct stable
spellings. An export `main` from module `greeter/main` is normally reached as
`pkg.Greeter.Main.Main()`. The host value is held for the package's lifetime.

Run `go doc New` and `go doc Host` in the generated package to see which
types and methods to supply. If the interface has no methods, you can
pass `struct{}{}`. For example, if the package needs just one opaque
type and you choose Go strings, call `catalog.New[string](struct{}{})`.
The type argument is important because Go cannot infer it from the
empty interface.

The module receiver is a public Go type. For example, `go doc Main.Main`
inside the generated package shows the entry above. A host can also pass
`pkg.Greeter.Main` to a function parameter of type `greeter.Main[HostString]`.
A nominal handle uses a type such as `TicketOperations`; `go doc TicketOperations`
lists the operations exposed by that Kio declaration.

## Looking up a contact

The host supplies a lookup for a contact ID. The result contains either a
contact with named `Name` and `Email` fields or the `Not_found` case.

In a separate directory, save the module below as `src/contacts.kio`.
For `contacts.pkg.kio`, copy the [build target example](#the-build-target),
change `pkg greeter;` to `pkg contacts;` and replace the bridge with
`bridge { contacts }`.
Run `kio build go`. In the host’s `go.mod`, use `require contacts v0.0.0`
and `replace contacts => ./out/go`.

<!-- contacts-source -->
```kio {variant=module}
mod contacts;

host type Text role(str);

pub type { Contact_id: Text; Name: Text; Email: Text; Not_found: . }

pub type Contact = Name & Email;

host fn lookup(id: Contact_id) -> Contact | Not_found;

pub fn find_contact(id: Contact_id) -> Contact | Not_found { lookup(id) }
```

The host chooses `string` for `Text`, constructs the appropriate result
case, and calls the package through `FindContact`. The caller uses a Go
type switch to handle the two cases.

<!-- contacts-host -->
```go
package main

import (
    "fmt"

    "contacts"
)

type app struct{}

func (app) TextToKio(value string) string  { return value }
func (app) TextFromKio(value string) string { return value }

func (app) Lookup(id string) contacts.LookupResult[string] {
    if id != "1" {
        return contacts.NewLookupResultNotFound[string](contacts.Unit{})
    }
    record := contacts.Contact[string]{
        Name:  "Ada",
        Email: "ada@example.test",
    }
    return contacts.NewLookupResultContact(record)
}

func main() {
    pkg := contacts.New[string](app{})
    for _, key := range []string{"1", "0"} {
        switch result := pkg.Contacts.FindContact(key).Case().(type) {
        case contacts.FindContactResultContact[string]:
            contact := result.Value()
            fmt.Printf("%s <%s>\n", contact.Name, contact.Email)
        case contacts.FindContactResultNotFound[string]:
            fmt.Println("Contact not found")
        }
    }
}
```

```text
Ada <ada@example.test>
Contact not found
```

## Structural values at the boundary

Keep shared tuple fields and nested Kio data unchanged while a retained
value or closure can still use them, even after a call returns. Construct a
changed tuple instead. A host-managed mutable `Box` may change through its
declared `get` and `set` host functions while the tuple keeps the same box.
See [shared data stays unchanged](../../specs/backends/README.md#10-shared-data-stays-unchanged).

Keep values consistent with their declared types, including the payloads of
unsafe erased storage. Go's static types and required assertions do not promise
an early check of every stored value. See
[host values satisfy their declared types](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types).

When a host fn or an exported fn takes or returns a structural value,
use the source alias or the callable's contextual alias from `ffi.go`.
For example, a Kio function `echo(value: Contact) -> Contact` accepts and
returns the same Go `Contact` alias. Its name also appears in callback
and container types such as `func(Contact[Text]) Contact[Text]` and
`Box[Contact[Text]]`. An anonymous return can use `LookupResult`. A direct
nullary host binding uses the package-root type parameter itself because Go
does not permit a generic alias whose right-hand side is only that parameter.

For a Kio alias `Outcome = Text | Count`, a Go host that supplies `string`
for `Text` and `int32` for `Count` writes `Outcome[int32, string]`.
The arguments follow the package's host binding order. You can construct
the text case with `NewOutcomeCase1[int32, string]("ready")`, even before
creating a package instance. Adding a separate host type such as `Clock`
to the package leaves these two spellings unchanged.

- A **product** is a flat generic `struct` application. The ordinary
  positional pair is `Product[T0, T1]` with exported fields `F0` and `F1`;
  the stable site alias fixes the concrete arguments, so you construct it
  with an ordinary struct literal. Named fields use exported Go names.
  For example, three occurrences of `Label` from module `api` give you
  `Label`, `ApiLabel` and `F2`. If a separate field already claims
  `ApiLabel`, the qualified label becomes `ApiLabel_`.
- A **sum** is a concrete `KioSum[Row]` hidden behind its stable site alias.
  Construct a case with its named constructor, such as
  `NewLookupResultNotFound`. Inspect it with `.Case()`, a type switch on
  the exported case types, and the case's typed `.Value()`. A zero-initialized
  sum selects the first arm with its payload's Go zero value. For a Unit
  first arm this gives you a usable sum. For an opaque first arm, obtain
  the nominal from the package and pass it to the named case constructor.

When several functions use the same fields or cases in the same order,
you can use one generic type across them. For example, a product with
fields `Label` and `Rank` uses `LabelRankProduct[A, B]`. A sum with those
cases uses `KioSum[LabelRankRow[A, B]]`. To construct the second case,
call `NewSumRank[LabelRankRow[A, B]](b)`. Its case type is
`SumRankCase[LabelRankRow[A, B], B]`. Look in `shapes.go` for the exact
names if another declaration has the same spelling.

When defining a generic Go helper that chooses both sides of a positional
sum itself, name its value `Sum[A, B]`. To construct the first arm use
`NewSumCase1[SumRow[A, B]](a)`. Recover it from `value.Case()` with the
case type `SumCase1[SumRow[A, B], A]` and call `.Value()`.
For independently chosen payloads of a named or wider row, use its generated
row type as `R` in `KioSum[R]`. The same type can be an argument to a
host-owned generic container. A declared alias such as `Contact[T]` fixes
both of its fields to the same type; a generic product struct takes one
type argument per field.

A Kio declaration `fn first(x: A, y: B)` takes two Go arguments. A declaration
`fn second(pair: A & B)` instead takes one product struct, even if it
destructures that parameter. This also applies to host methods and newtype
members. Multiple parameter groups in a declaration head join one native
call; a function returned by that call remains a separate callable value.

A callback written as `(A & B) -> R` takes one product argument. A callback
written as `. -> R` is a nullary Go `func() R`. A generic
one-argument callback such as `A -> R` keeps that argument when `A` is later
set to Unit. In a selected generic view, pass its exact prepared Unit value.

A polymorphic value `[A] R` crosses as a `TypeStage`. Use its source or
context selector and pass the chosen Kio index. For a named two-stage
`Functor`, use `SelectFunctor[NumberIndex](stage)` and then
`SelectFunctorResult[TextIndex](next)`. The selected mapping takes the
typed `FunctorInput[F, A, B]` product. Each selection runs that stage once; repeated calls to a
returned function reuse the selection. Selecting the original stage again
runs it again. For a direct polymorphic field of a nominal payload, such as
the second field of `Shadow[A]: A & ([B] B -> B)`, look for its
source-owned helper `SelectShadowF1`. The same helper works through a constructor, projector or
callable when the exact stage type agrees. A stage's `Invoke()` method runs one
stage using its abstract result view. Storing, preparing, transporting, or ignoring a stage runs nothing.
Nested type binders in the selected view require one selection each. After
`Invoke()`, later binders use ordinary nullary functions in the abstract
view; call each once to advance to its result.

The selection helper takes the stage alone. It keeps the host conversion
context already associated with that view. If you request a view through
another compatible package instance, that view uses the other instance's
adapters; the Kio callback still retains its original captures and host
bindings. To supply a Go-authored stage, use its generated
`New<Name>Stage(host, func() R)` helper, such as
`NewFunctorStage(host, native)`. The function waits until
selection or invocation to run. When you pass it into another instance,
the receiving instance supplies its argument and result conversions.

The same host can construct a native pair and a named sum case.

```go
pair := greeter.Product[int32, string]{
    F0: int32(7),
    F1: "seven",
}
use(pair.F0)
use(pair.F1)

choice := greeter.NewChoiceResultCase1("left")
switch arm := choice.Case().(type) {
case greeter.ChoiceResultCase1:
    use(arm.Value())
case greeter.ChoiceResultCase2:
    use(arm.Value())
}

var zero greeter.ChoiceResult
switch arm := zero.Case().(type) {
case greeter.ChoiceResultCase1:
    use(arm.Value())
}
```

Context aliases name compound values the host needs to construct or
inspect. Plain pairs and nested functions use their ordinary Go types.
Positional sum cases use `Case1`, `Case2`, and so on. Exact indices still
identify the specific Kio types.

### Passing values through generic slots and host containers

Ordinary concrete calls use their native Go arguments and results. Select a
typed conversion view when a host needs to pass a native value through an
exact generic slot or store it in an opaque host container.

`pkg.Api.NumberView().Prepare(number)` produces a prepared value indexed
by the exact Kio declaration. `pkg.Api.NumberView().Unprepare(prepared)`
recovers the native value and requires that same index. Two declarations
can both use Go `int` while accepting only their own prepared values.

A boundary with its own native representation exposes a contextual view.
For `resolve_invoice(lookup: Cache[Account_id -> Invoice_id])`, select
`pkg.Api.ResolveInvoiceLookupCallbackView()` to prepare the native
callback for storage. The view selects the callback's exact Kio roles even
when both Go parameter and result types are `int`. Products, sums, and
public nominal carriers use their ordinary Go syntax before preparation.
For a declared nominal such as `Poly`, select its representation through
`pkg.Api.Poly.View()`. A view of a polymorphic stage can be stored and
recovered before either selecting or invoking the stage.

A generic export or public newtype member is a generic receiver method. For
example, `pkg.Api.Box.Mk(value)` selects type arguments from the receiver and
value when Go can infer them. When inference needs help, provide ordinary method
type arguments explicitly. A truly polymorphic host capability follows its
own generated host interface; Go does not have generic interface methods.

Call `prepared.Erase()` for storage as an opaque `Value`. Recover a
native value from that storage with `view.Native(value)`, using a view
selected on the receiving package instance. A generic selector may need
explicit type arguments to identify captured indices. Erased storage
carries no static index, so keep its contents consistent with the view
you request.

When a host owns `Box[T]`, it may choose native `Box[Value]` storage. Prepare
the payload before storing it; the declared `box_get` operation returns the
stored `Value` unchanged. Use a typed native view only after that extraction.
The generated package does not look inside your box. Keep the public carrier's
type index consistent with the stored Kio value.

Preparation runs no role adapters or callbacks. The consuming package uses
its own adapters when the value enters Kio; a native view uses the instance
on which you request it. A callback already converted by another compatible
instance keeps its original captures. Private nominal payloads remain private
through `Value`, too.

Passing a prepared native view to a generic identity function still enters
Kio and performs that view's requested conversion. Relaying an already
converted `Value` or an `Atom` performs no conversion; passing a host box
does not convert or inspect its contents.

For an otherwise abstract value chosen solely by the host, use
`greeter.PrepareAtom("text")`, which has index `greeter.AtomIndex[string]`.
For erased atom storage, use `greeter.Atom("text")` and
`greeter.NativeAtom[string](value)`. This is opaque
native storage, not a way to encode a declared Kio product or nominal.
Use the exact typed view for those. A nil native interface is a valid atom
and is distinct from Unit.

## Newtypes

Every public newtype in a bridged module has its own handle under its module namespace, even
when that handle has no methods. Its public operations match the members the
package made public:

- With no public constructor or projector, values use an opaque Go type.
- With only a public constructor, the host can create values but cannot
  inspect them.
- With only a public projector, the host can inspect values received from
  the package but cannot create them.
- With both public, a non-recursive newtype keeps Go's transparent
  representation. Its ordinary constructor and projector use the payload type
  directly.

The opaque and one-member forms use a declaration-owned Go type with private
storage. Their Go zero value has no Kio nominal body, even when the payload is
Unit. A nominal constructed by Kio can carry a nil pointer or interface when
the host payload type allows it. A declaration named `Ticket` prefers
`Ticket` in the generated Go package. The package allocates distinct names when declarations compete for
the same spelling. Generic declarations carry their exact
type indices as carrier arguments. Their public operations retain exact host
bindings and declaration-owned host-type applications. An
existential projector accepts a continuation instead of returning its payload
directly. Canonical Unit contributes no continuation argument; every other
payload, including a product, contributes one. This allows the host to use the hidden value without returning
its hidden type. Known declaration arguments keep their exact prepared types
inside that continuation; hidden existential arguments and its result use
`Value`. Follow its generated callback signature when supplying the
continuation. A recursive both-member newtype also uses a source-named
carrier with exact type indices. Construct and inspect it through its public
members, using their generic methods when applicable. An opaque or one-member
carrier inside a transparent newtype stays sealed.

Same-named newtypes in different modules therefore remain different Go types.
When an enclosing newtype contains such a carrier, it stays a single boundary
value rather than exposing its hidden payload. Normal host code reaches it
through the newtype handle's public operations and the named slot aliases.

## Worked example

`greeter.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target go {
    out "out/go/";
    baseline v1_27;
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

host type String role(str);
host fn print(p0: String);
```

`src/greeter/main.kio`:

<!--kio {file}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target go {
    out "out/go/";
  }
}

bridge {
  greeter;
  greeter/**;
}
-->

<!--kio {harness=greeter_go_main file placeholder="__SNIPPET__"}
mod greeter/main;

import greeter {type String; fn print}

__SNIPPET__
-->

```kio {@greeter_go_main placeholder={"mod greeter/main;":"","import greeter {type String; fn print}":""}}
mod greeter/main;

import greeter {type String; fn print}

pub fn main() { print("Hello from Kio!\n"[String]) }
```

Save this host as `main.go` beside the Kio package manifest. Create the host's
`go.mod` from [Make the package importable](#1-make-the-package-importable):

```go
package main

import "greeter"

type HostString string

type MyHost struct{}

func (MyHost) StringToKio(value HostString) string {
    return string(value)
}

func (MyHost) StringFromKio(value string) HostString {
    return HostString(value)
}

func (MyHost) Print(arg0 HostString) {
    print(string(arg0))
}

func main() {
    pkg := greeter.New[HostString](MyHost{})
    pkg.Greeter.Main.Main()
}
```

Build the package and run the host from that directory:

```sh
kio build go
go run .
```

Running this prints `Hello from Kio!` and exits 0.

## Where this leads

- [`specs/backends/go.md`](../../specs/backends/go.md) — the full backend
  contract.
- [`specs/backends/README.md`](../../specs/backends/README.md) — cross-cutting
  FFI properties shared by every backend.
- [Getting started with the Kio tooling](../tutorials/tooling.md) — build and
  check a package before loading it in a host.
- [`specs/cli.md`](../../specs/cli.md) — the exact `kio build` command
  contract.
