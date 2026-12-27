# Hosting Kio in Swift

**Host API stability:** `evolving`

Status policy: [Host API stability](../../specs/backends/README.md#host-api-stability).

You'll compile a Kio package to Swift, supply the operations it needs
from the host, and call its exports. See the
[Swift backend specification](../../specs/backends/swift.md) for the complete interface.

> **Known host-source compatibility caveat.** When retained signatures require
> incompatible epochs of one exact nominal declaration, Swift omits the
> affected protocol requirements and types. Existing host source must delete
> or rewrite the affected extra methods and generated-type references. See the
> Swift contract's
> [incompatible-retained-epochs section](../../specs/backends/swift.md#incompatible-retained-declaration-epochs-are-not-source-stable-on-swift).

The generated module requires **Swift 6.4 or newer** and uses only the
standard library.

## The build target

The concrete generation baseline is `v6_4`. Write `baseline v6_4`
to keep that compatibility contract across compiler upgrades, or `baseline latest`
to follow the compiler's newest baseline. If you omit the field, `kio fmt`
pins the newest baseline by writing its concrete name. See
[baseline selection](../../specs/package.md#per-target-keys) for the shared rules.

A package emits to Swift by declaring a `swift` target in `<pkg>.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target swift {
    out "out/swift/";
    baseline v6_4;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

Run `kio build swift`. In Xcode, add `out/swift/` as a local package
dependency and link the `Greeter` product to your app target. Select the
directory that contains `Package.swift`. If you also want to see the Kio
files in Xcode, add `greeter.pkg.kio` and `src/` as a separate group.
Leave `out/` outside folders that Xcode automatically adds to your app
target. If you already added the generated Swift files to the target's
Compile Sources list, remove those entries when you link the package.

```text
out/swift/
├── Package.swift               // SwiftPM manifest
└── Sources/Greeter/
    ├── API.swift               // Greeter.create(host:) and exported functions
    ├── HostRequirements.swift  // GreeterHost and its providers
    ├── Values.swift            // arguments and results
    ├── Implementation.swift    // internal code for the exported functions
    └── KioRuntime.swift        // internal support shared by those functions
```

Open `API.swift` to see what your app can call. `HostRequirements.swift`
shows what your app must provide. Implement those protocols in your app
target. Kio rewrites the generated files when you rebuild.

If your build names the source files individually, update their paths to
`out/swift/Sources/Greeter/`. The directory follows the module name. If
the name exceeds 255 bytes or is a reserved Windows device name, look
directly in `out/swift/Sources/` instead.

The module's **name is the package's namespace**. For `greeter` the
module is `Greeter`, the handle type is `Greeter.Package`, the host protocol
is `GreeterHost`, and the factory is `Greeter.create(host:)`. The first
line of `API.swift` gives you the module name to use at build time.

```swift
// kio-swift-module: Greeter
```

Build the package under that name (`swiftc -module-name Greeter`, or a
SwiftPM target named `Greeter`) and `import Greeter`. The default module
name is the title-word-cased package name (`my_pkg` → `MyPkg`,
`_my_app_` → `MyApp_`). Set
`naming { module "Billing" }` to use `import Billing` and
`Billing.create(host: …)`.

When another import exposes a type with the same name as the package module,
use Swift’s explicit module selector. With both `import Foundation` and
`import Host`, write `Host::create(host: app)` and `Host::Package<MyHost>`.

For `pkg con`, the module is `Con_` so SwiftPM can write its build files
on Windows. The product name remains `Con`.
A default name that collides with Swift, an imported stdlib module, or an
emitted support name takes a `Package` suffix before any trailing
underscores (`foundation` → `FoundationPackage`). An explicit override with
the same collision is rejected. Support collisions include `KioUnit`, `Product`,
`Sum`, `KioNative`, `KioNativeConstructor`, the numeric `KioApplyN` names, and the reserved generated-name classes
`KioFacade_...`, `KioHostTypeMk_...`, `KioNewtype_...`,
`KioNewtypeMk_...`, `KioHostTypeIdentity_...`, and `KioForall_...` names.

For a SwiftPM client, add `.package(path: "out/swift")` and select
`.product(name: "Greeter", package: "swift")`. The product defaults to
the title-word-cased Kio package name. Set
`naming { product "AcmeGreeter" }` to select `AcmeGreeter` in that
dependency entry while keeping `import Greeter`.

SwiftPM identifies the local dependency by its directory basename,
`swift` here. To use multiple generated packages in one SwiftPM host, give
their dependency paths distinct basenames. You can choose different output
directory names or use distinct symlink names.

### Building the sources yourself

If your build defines its own Swift target, add `output source` to the
Kio target. Kio then writes the five files directly into `out/swift/`
and omits `Package.swift`. Compile them together as one module. For example,
with `naming { module "BillingAPI" }`, give that target the name `BillingAPI`
in your build and use `import BillingAPI` in the application.

## How Swift hosts the package

Swift checks the generated host protocol, boundary value types, and exported
signatures. This matters in practice in two ways:

- A higher-kinded application crosses through an exact generic carrier, so a
  declaration-owned type constructor remains distinct from every other head.
- A boundary type variable becomes a Swift generic parameter. A rank-N value
  has an exact public callable carrier and companion implementation protocol;
  generated public signatures never ask the host to cast an `Any`.

Values use Swift's ordinary automatic reference counting; embedding the
package requires no manual memory management.

## Loading the package

A Swift host brings the package online in four steps.

### 1. Import the module

```swift
import Greeter
```

The module name is the one on `API.swift`'s marker line (`Greeter` here);
you build the package under it and import it by that name.

### 2. Conform to the GreeterHost protocol

The generated `GreeterHost` protocol selects a provider for each declaring
module. A provider protocol owns that module's exact nullary host types and
host functions. For example, `greeter` has the provider protocol
`GreeterCapabilities.Greeter.Host`, whose `print` method is an ordinary Swift
method:

```kio {variant=module}
// src/greeter.kio
mod greeter;

host type String role(str);

host fn print(p0: String);
```

```swift
import Greeter

struct GreeterProvider: GreeterCapabilities.Greeter.Host {
    typealias Root = MyHost
    typealias String = Swift.String

    func print(_ arg0: Swift.String) {
        Swift.print(arg0, terminator: "")
    }
}

struct MyHost: GreeterHost {
    var greeter: GreeterProvider { GreeterProvider() }
}
```

The root host protocol name is the module name plus `Host`. The provider's
`Root` associated type identifies that host; its other associated types select
the exact native host types for the module. Here `role(str)` requires `String`
to accept string literals. A custom `ExpressibleByStringLiteral` type is also
valid.

The factory reads each required provider property once in source module-path
order. Calls and escaped callbacks use the resulting providers. When a
module requires only associated types, select the provider with a
`typealias` on your host. You do not need to construct that provider.
If the root protocol has no requirements, an empty conformance suffices.

After a host method is removed, the generated protocol keeps its frozen
signature as an `@available(..., deprecated, ...)` requirement when its
nominal epochs are compatible. A deprecated
protocol-extension default traps, so a new conforming type does not implement
the removed method; an existing method on the corresponding provider still satisfies the requirement.
The same deprecation marker appears on every host-visible alias, carrier,
carrier member, and structural shell kept only so that old signature still
compiles. A declaration also reached by current code stays nondeprecated. None
of this compatibility surface is connected to package dispatch, and package
code cannot call it.

If that method used a nullary host type removed at the same time, the protocol
also keeps a deprecated associated type with a constraint-correct default. A
new host chooses nothing, while Swift can still infer the old host's concrete
type from its unchanged method witness. A removed host type that no retained
method uses disappears from the protocol; an old host may leave its extra
nested `typealias` in place.

If sealed history contains incompatible declarations at one exact nominal
identity, no generated Swift type can preserve both frozen signatures. The
generator omits the affected retained requirements and type closure. Existing
host source must delete or rewrite affected extra methods and direct
generated-type references; current conformers remain live-only. See the
caveat banner above.

### 3. Instantiate the package

```swift
let pkg = Greeter.create(host: MyHost())
```

`Greeter.create(host:)` returns a `Greeter.Package<MyHost>`. Swift infers
`MyHost` from the argument and checks its conformance at compile time.

You can keep `pkg.greeter.main` or a callback returned by the package and
use it after `pkg` goes out of scope. The package and its modules share one
instance that keeps your host and providers alive. Swift releases the
instance when the last reference goes away. If your host stores a module or
a closure that captures the instance, break that cycle in your app.

### 4. Invoke exports

```swift
_ = pkg.greeter.main.main()
```

The `Greeter` handle's **export-namespace tree** uses word-cased module
properties and callable names. For example, `greeter/main` is accessed as
`pkg.greeter.main`; its namespace type is `Greeter.Package<MyHost>.Greeter.Main`.
Public newtype names appear as Swift value types in their module's namespace type.
Swift keywords are escaped, and native name collisions receive distinct
underscore suffixes while earlier sealed names remain stable.

Host methods, associated-type leaves, and source-readable carrier/slot frames
also word-case their source components; their fixed role delimiters stay fixed.

## Structural values at the boundary

Keep shared tuple fields and nested Kio data unchanged while a retained
value or closure can still use them, even after a call returns. Construct a
changed tuple instead. A host-managed mutable `Box` may change through its
declared `get` and `set` host functions while the tuple keeps the same box.
See [shared data stays unchanged](../../specs/backends/README.md#10-shared-data-stays-unchanged).

Supply values matching their declared types, including values transported
through generic or opaque storage. Swift's static types and required casts are
not a recursive runtime validation guarantee. See
[host values satisfy their declared types](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types).

When a host fn or an exported fn takes or returns a structural value, that
value crosses as a **typed Swift value**, not an opaque handle.

- A **product** groups several values. For a result of type `A & B & C`,
  write `let (a, b, c) = result.asTuple3()`. Read just the second value
  with `result.asTuple3().1`. To send three values back as one Kio argument,
  use `Product(tuple: (a, b, c))`. The module provides a tuple view for
  each product width in its public interface. If you store `init(tuple:)`
  as a function, give it a function type with the desired tuple width.
  Swift can otherwise pick the two-field initializer.

  Keep the product itself when passing it on or storing it. Swift uses
  `Product<A, Product<B, C>>` for the triple. You can also split a product
  into its first field and everything after it with
  `let (first, rest) = result.asTuple2()`. These are the `head` and `tail`
  fields. Use `Product(head: first, tail: rest)` to put them back together.
  This keeps a generic tail intact even when it contains several values.

  A public row alias such as `Contact = Name & Email` names that Swift type
  in its module's exported namespace. With public constructors and
  projectors, construct a contact with `Contact(name: ..., email: ...)`
  and read `.name` and `.email`. A restricted field accepts or returns its
  original nominal value in the direction where the member is private.
  Tuple views always give you the nominal values themselves.

- A **sum** `(A | B)` is the native `enum` `Sum<A, B>`. Wider sums nest to
  the right: `(A | B | C)` is `Sum<A, Sum<B, C>>`. Each case carries its
  payload as an associated value. Exact nominal carriers keep recursive
  declarations finite.
  You construct an arm by writing the case directly and distinguish the
  inhabited arm with an exhaustive `switch`:

  ```swift
  switch result {
  case ._0(let left):
      use(left)   // the first arm's payload
  case ._1(let right):
      use(right)  // the second arm's payload
  }
  ```

  This is the idiomatic Swift native encoding — an exhaustive `switch`
  with no default branch.

Use the source type name when the package names a structure or callback. An anonymous
product or sum has a contextual name under the callable's module. For
example, a host fn `greeter.make_pair` can return
`Package<MyHost>.Greeter.MakePairResult`. A structural parameter uses
the callable and source parameter names. Native atoms and ordinary
closures use their Swift types directly. The contextual alias names the same
binary structure in annotations, stored fields, and generic code.

## Looking up a contact

This package accepts a contact ID and returns a contact or a
`Not_found` value. Save the module as `src/contacts.kio`. For its
`contacts.pkg.kio`, use the Swift target above with `pkg contacts`
and `bridge { contacts }`.

<!-- contacts-source -->
```kio {variant=module}
mod contacts;

host type Text role(str);

pub type { Contact_id: Text; Name: Text; Email: Text; Not_found: . }

pub type Contact = Name & Email;

host fn lookup(id: Contact_id) -> Contact | Not_found;

pub fn find_contact(id: Contact_id) -> Contact | Not_found { lookup(id) }
```

The host chooses `Swift.String` for `Text`. The module's type namespace
contains `ContactId`, `Contact`, and `NotFound`. The provider reads the ID,
constructs a contact with named arguments, and returns the native sum
through the contextual type `Api.LookupResult`. The
caller handles both outcomes with an exhaustive `switch`.

<!-- contacts-host -->
```swift
import Contacts

typealias Api = Contacts.Package<App>.Contacts

struct Provider: ContactsCapabilities.Contacts.Host {
    typealias Root = App
    typealias Text = Swift.String

    func lookup(_ id: Api.ContactId) -> Api.LookupResult {
        if id.value == "1" {
            return ._0(Api.Contact(name: "Ada", email: "ada@example.test"))
        }
        return ._1(Api.NotFound())
    }
}

struct App: ContactsHost {
    var contacts: Provider { Provider() }
}

let pkg = Contacts.create(host: App())
for key in ["1", "0"] {
    switch pkg.contacts.findContact(Api.ContactId(key)) {
    case ._0(let contact):
        print("\(contact.name) <\(contact.email)>")
    case ._1:
        print("Contact not found")
    }
}
```

## Atomic types

Every exact nullary host type crosses as an associated type of the generated
host protocol. A role says which literal syntax it accepts, not which concrete
Swift type represents it:

- integer roles require `ExpressibleByIntegerLiteral`;
- floating roles require `ExpressibleByFloatLiteral`;
- `role(str)` requires `ExpressibleByStringLiteral`;
- `role(bool)` requires `ExpressibleByBooleanLiteral` and `Equatable`;
- a roleless host type has no extra constraint.

A Kio literal must match the exact declaration's role. An explicit literal
annotation or concrete local context determines that declaration. Selection does not override the role: a string literal cannot inhabit an integer-role type, and a roleless
host type accepts no lexical literal. Those mismatches are Kio compile errors,
before the generated Swift module is built.

Literal initializers and Boolean tests must succeed without side effects
on valid values. For a custom Boolean, comparison with the type's `true`
literal must give its truth. Kio may fold a literal condition at compile
time and skip both operations.

You may bind these to familiar standard-library types (`Int32`, `Int128`,
`String`, `Bool`, and so on) or to custom types. Each declaration has its own
associated-type member, but compatible members may select the same concrete
Swift type.

Kio checks integer bounds and rounds each float literal directly to its
selected IEEE role before constructing the associated type. Custom literal
initializers must preserve that value, including signed zero and subnormals;
`ExpressibleByFloatLiteral` conformance alone does not prove this. Host
arithmetic remains host-defined. See the
[shared literal contract](../../specs/language.md#literals).

A parameterized declaration such as `host type Box[A]` cannot be a Swift
associated type constructor. For a declaration in module `api`, a Swift host can import the module
and write `typealias Api = Package<MyHost>.Api`. Use `Api.Box<A>` in
ordinary host signatures and `Api.Box<A>(storage)` to wrap native storage.
The type aliases the corresponding ordered `KioApply1` application. Its generic
initializer stores any native host value, and
`value(as:)` retrieves it at the host-selected storage type. A fully applied
host method therefore stays generic and exact without exposing `Any` in its
signature. Those construction/access methods apply only to that exact host
declaration, not an arbitrary application or a Kio newtype.

For a higher-kinded use, select the native constructor through
`Api.BoxConstructor`. Use its `.constructor` witness to transfer
storage: `witness.lift(value)` creates an application, and
`witness.project(application, as: Storage.self)` retrieves it. The result type
of `lift` selects the application's type argument. Use
`witness.applying(A.self)` to select an argument of a partially applied
constructor before lifting its final argument. Your own native constructor
uses `KioNative<YourMarker>.constructor`. Keep its storage representation
consistent across your host functions, just as for a fully applied host type.

An exported method returning unit gives you a `KioUnit`, an empty
`struct`. Use `KioUnit()` when passing unit to a callback. When you
implement a host method that returns unit, omit the return type. Swift
uses `Void` for that method.

Kio's `!` maps to `Never`. A command-line host can implement a function
returning `Never` by calling `exit`. Swift still requires you to implement
methods that take a `Never` argument, even though no caller can supply
it. For a unit result, you can write
`func discard(_ value: Never) { Void() }`. For a method returning a
value of type `A`, use a body such as
`switch value { default: fatalError("impossible Never argument") }`.

## Newtypes and function values

- A public **newtype** in module `a/b` is available as
  `Greeter.Package<MyHost>.A.B.T`. Its public constructor becomes a Swift
  initializer and its public projector becomes the read-only `.value`
  property. A unit payload uses `T()`. Use the type directly in host methods,
  including when the module exports only types.

  A parameterized newtype takes its declaration arguments on that type, such
  as `T<Int32>`. It remains the exact generic application
  `KioApply1<Greeter.Package<MyHost>.A.B.TConstructor, Int32>`. The host
  conformance and every type argument stay part of the value's identity.
  Flat `KioApply2<F, A, B>` and nested `KioApply1<KioApply1<F, A>, B>`
  spellings denote the same type.

  An existential constructor infers its hidden type arguments from the input
  where possible. Pass an explicit metatype using `asKioType0:` when the
  first hidden type is absent from the input type. For an existential
  projector, `.value` is a polymorphic callable. Select its result type
  and call it with a continuation conforming to the generated
  `...Implementation` protocol for that result's argument. The continuation
  receives the payload at its exact scoped type, including `KioUnit` for
  a Unit payload.

- A monomorphic **function value** is a Swift closure with one argument:
  its whole input type. A function from `A & B` receives `Product<A, B>`;
  a function from Unit receives `KioUnit`. Named host and exported methods
  still preserve their written parameter groups. Function-valued arguments
  are `@escaping`, also in higher-order closure types, so a received callback
  can be retained in another returned value.

- A polymorphic value uses a generated carrier. Call
  `value.specialize(asKioType: Int32.self)` to select one type argument and
  receive the next carrier or ordinary closure. A return-type annotation can
  infer the selection, allowing `value.specialize()` instead. Selecting a type
  is an actual stage: effects at that stage happen then, before a later
  specialization or closure invocation.
  To supply one, implement the generated companion protocol and pass your
  implementation to the value's initializer. When Kio declares
  `pub type Identity = [T] T -> T` in `api`, use
  `Package<App>.Api.Identity` and `Package<App>.Api.IdentityImplementation`.
  The protocol's `specialize<T>(_: T.Type)` returns `(T) -> T` in this
  example. `IdentitySpecialized<T>` names that same result. The protocol's
  `H` associated type selects your host conformance.
  An inline rank-N parameter called `callback` on `apply` uses
  `ApplyCallback` in the callable's type namespace, and an inline return
  uses `ApplyResult`. Descendant stages use the enclosing type context,
  such as `IdentityNext` for another binder. These aliases name the
  same exact Swift value even when a generic function or host container
  carries it. Opaque nominal payloads do not contribute callback aliases.

- A named method retains every declared type binder and shows its written
  name in Swift casing, with a distinct spelling for any name collision.
  If a binder is absent
  from its native arguments and result, select it with the trailing
  `asKioType<i>: T.self` parameter, using its zero-based head-binder index.
  A host protocol implementation declares the matching `T.Type` parameter.
  This is native generic selection, not an extra Kio value or representation
  witness; the written value-parameter groups stay unchanged.

## Worked example

`greeter.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target swift {
    out "out/swift/";
    baseline v6_4;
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

  target swift {
    out "out/swift/";
  }
}

bridge {
  greeter;
  greeter/**;
}
-->

<!--kio {harness=greeter_swift_main file placeholder="__SNIPPET__"}
mod greeter/main;

import greeter {type String; fn print}

__SNIPPET__
-->

```kio {@greeter_swift_main placeholder={"mod greeter/main;":"","import greeter {type String; fn print}":""}}
mod greeter/main;

import greeter {type String; fn print}

pub fn main() { print("Hello from Kio!\n"[String]) }
```

Build it:

```sh
kio build swift
```

Save this host as `main.swift` beside the Kio package manifest:

```swift
import Greeter

struct GreeterProvider: GreeterCapabilities.Greeter.Host {
    typealias Root = MyHost
    typealias String = Swift.String

    func print(_ arg0: Swift.String) {
        Swift.print(arg0, terminator: "")
    }
}

struct MyHost: GreeterHost {
    var greeter: GreeterProvider { GreeterProvider() }
}

let pkg = Greeter.create(host: MyHost())
_ = pkg.greeter.main.main()
```

To use `swiftc` with the default package layout, compile the files in
`Sources/Greeter/` together. SwiftPM reads `Package.swift` to configure
the build. Passing it to `swiftc` alongside the library sources causes a
`no such module 'PackageDescription'` error. Use the module name from
the first line of `API.swift` when building the library.

```sh
mkdir -p out/swift-host
swiftc -emit-library -static -emit-module -module-name Greeter \
  -emit-module-path out/swift-host/Greeter.swiftmodule \
  out/swift/Sources/Greeter/*.swift -o out/swift-host/libGreeter.a
swiftc -I out/swift-host -L out/swift-host -lGreeter \
  main.swift -o out/swift-host/host
./out/swift-host/host
```

Running this prints `Hello from Kio!` and exits 0.

## Where this leads

- [`specs/backends/swift.md`](../../specs/backends/swift.md) — the full backend
  contract: output layout, boundary semantics, FFI surface, item naming, and
  the carve-out catalogue.
- [`specs/backends/README.md`](../../specs/backends/README.md) — cross-cutting
  properties shared by every backend, including where Swift sits in
  the language family taxonomy.
- [Getting started with the Kio tooling](../tutorials/tooling.md) — build and
  check a package before loading it in a host.
- [`specs/cli.md`](../../specs/cli.md) — the exact `kio build` command
  contract.
