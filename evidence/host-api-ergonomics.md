# Kio host APIs in use

When you embed a Kio package, your application uses a generated API to
supply the types and functions the package needs and to call its exported
operations. These examples show what you can learn from your language’s
documentation tools, what the compiler can infer and where you need an
extra import, type annotation or conversion.

The examples come from [tests in eight host languages](../test-data/emissions/README.md).
Each task draws on selected applications and documentation checks. The
tests verify the calls and the information available to callers. They
do not measure how easily a new user finds the right call.

The [shared examples](../specs/backends/README.md#host-interface-example-portfolio)
describe the behavior these programs exercise. The [host guides](../docs/hosts/) show
complete integrations. The [backend decisions](backend-decisions.md) explain
constraints on particular representations.

## Bring two packages into one application

The [Swift application](../test-data/emissions/swift/native_local_packages/host/Sources/Host/main.swift)
imports `Alpha` and `Beta`. It calls `Alpha.create` and `Beta.create` and
uses the same Swift type to supply both packages. The
[SwiftPM manifest](../test-data/emissions/swift/native_local_packages/host/Package.swift)
selects the products `Alpha` and `BetaKit`. The second package uses a
different name for its product while the app still imports `Beta`.

The [Swift build](../test-data/emissions/swift/native_local_packages/run.sh)
also passes `Sources/Alpha/*.swift` directly to `swiftc`. This selects the
library sources and leaves `Package.swift` for SwiftPM. The
[Java build](../test-data/emissions/java/maven_source_roots/run.sh) checks
what Maven puts in the JAR when a Java package name such as
`src.main.resources` resembles a build directory.

The [JavaScript application](../test-data/emissions/js/native_local_packages/host/main.js)
instead gives two imported `create` functions local names. Both applications
call the same operation on each package and check which implementation ran.
Native qualification or import aliases let the caller distinguish packages
without prefixes on every operation.

Both clients start with the name `create`. The [documentation checks](#find-an-operation-and-understand-its-arguments)
show what a programmer can learn from the installed package.

## Supply the application's capabilities

The [Swift provider example](../test-data/emissions/swift/module_host_providers/host/driver.swift)
uses `typealias Flag = Bool` in `DefsTypes` and declares
`typealias DefsProvider = DefsTypes` on the host. That is enough to
choose the flag type. The host supplies an actual object for `api`,
whose methods the package calls.

The [JavaScript example](../test-data/emissions/js/host_acquisition/host/main.mjs)
passes an object with getters. The package reads each provider and method once
during creation and preserves the method's receiver. The application can use
methods that depend on `this` without binding each one by hand.

## Find an operation and understand its arguments

### Names and signatures

The [Python client](../test-data/emissions/python/native_snake_names/host/consumer.py)
calls `package.word_api.round_trip(41)` and uses `UserToken` in the same
namespace. Module and function names follow Python conventions while the
type is easy to distinguish. A [second Python client](../test-data/emissions/python/named_row_views/host/consumer.py)
uses `inspect.signature` to check the argument names and `inspect.getdoc`
to find how to unpack the result.

The [Java client](../test-data/emissions/java/native_packages/host/Main.java)
checks the parameter names in the built JAR and calls `echoed` with two
values of the same type. The [original declaration](../test-data/emissions/java/native_packages/workdir/src/api.kio)
names the arguments `packet` and `record`. Reflection shows `packet` and
`record`. The same client checks a harder collision. The parameter
`protected_` keeps its name, so `protected` becomes `protected__`. A
generated name for an ignored parameter also avoids a literal `p2`.

### What documentation tools show

The [JavaScript documentation check](../test-data/emissions/js/native_docs/inspect.cjs)
uses the TypeScript compiler to follow the return type of `create`.
Two modules export functions with the same name. The check looks up
each function and verifies that it has its own documentation.

A [TypeScript library](../test-data/emissions/ts/inferred_exports/host/library.mts)
exports `wrapped` without writing its type. TypeScript emits a declaration
that a [second project](../test-data/emissions/ts/inferred_exports/host/client.mts)
can use as `ExposureTypes.Api.Wrapped<Bindings, string>`. The client can
pass the value back but cannot substitute a string for it. The
[export check](../test-data/emissions/ts/native_docs/inspect.cjs) also
asks TypeScript which names can be imported. No private class may appear
as an exported value.

The [Haskell check](../test-data/emissions/haskell/native_docs/run.sh)
reads the pages Haddock generates for a provider. Both paths to the
`Types` class explain which associated types the application must supply.
The defaults identify missing bindings by name, such as `MissingString`.

The [Swift documentation check](../test-data/emissions/swift/native_docs/run.sh)
examines the compiler's public symbol graph. It checks that a method carries
the author's documentation even when names repeat. It also looks for
instructions on the factory, package, module property, host protocol and
provider requirements. The [Swift guide](../docs/hosts/swift.md) follows
these instructions from `API.swift` through a complete host call.

The [Java Javadoc check](../test-data/emissions/java/native_docs/run.sh)
follows the generated handle to the factory and host interface. It checks
the getter and provider pages for the same source module.

The [Go documentation check](../test-data/emissions/go/native_docs/run.sh)
uses `go doc` to follow the factory, host interface and package fields.
An interface with no methods accepts `struct{}{}`. The factory still
needs explicit type arguments for host types the compiler cannot infer.

## Read several results

Reading three fields can be straightforward even when a value consists
of nested pairs. Passing the same fields to a generic function can
require making the grouping explicit.

### Direct fields and patterns

The [Go client](../test-data/emissions/go/host_constructor_substitution/host/main.go)
reads `F0`, `F1` and `F2` directly after unpacking a concrete product
from a box. To pass the last pair as one generic field, the client
builds a separate nested product, prepares both fields with explicit
type indices and puts that value in a new box.

The [Haskell client](../test-data/emissions/haskell/declaration_views/host/Host.hs)
constructs and unpacks three values with `Pair.Result n b c`. The same
value fits in `Maybe` and compares equal to the nested pair. The pattern
lets the caller read three fields without counting branches in a tree.
The caller imports the module for the `direct_product` operation as
`Pair`. A different operation can need its own import.

The [Rust client](../test-data/emissions/rust/structural_surface/host/src/main.rs)
borrows a field with `let (_, text, _) = (&triple).into();`. It can then
pass the whole product to `keep_tail::<Tail>(triple)`. That generic call
requires an explicit type for the last pair. On return,
`let (number, text, flag) = returned.into();` moves the fields out.
The pattern tells Rust how many fields to unpack. A [client that counts
clones](../test-data/emissions/rust/named_row_views/host/main.rs) checks
that neither conversion copies the payload by calling `clone`.

### Choosing the number of fields explicitly

The [Java client](../test-data/emissions/java/host_constructor_substitution/host/Substitution.java)
uses `Product.asTuple3(value)` inside a callback and after unpacking
host-owned storage. It reads the result through typed accessors or a
record pattern. `Product.of(first, flag, third, last)` builds the original
product from the four fields of that pattern.

The [Swift client](../test-data/emissions/swift/application_carrier_visibility/host/driver.swift)
uses `let (first, second, third) = value.asTuple3()` before and after
storage. The extra method call chooses how many fields to unpack.
On a four-field value, `asTuple3()` keeps the last pair together and
`asTuple4()` exposes all four fields. The original product passes
unchanged through the generic callback and box.

The [JavaScript](../test-data/emissions/js/named_product_rows/host/check.mjs)
and [TypeScript](../test-data/emissions/ts/named_product_rows/host/check.mts)
clients import `asTuple3` and `fromTuple3` alongside `create`. Both use
`const [index, replay, tail] = asTuple3(step)`. The JavaScript client
changes one field with `fromTuple3([index, false, tail])`. The TypeScript
client adds `as const` to the array. The last field is still the same
contact object. When a caller supplies only two fields, JavaScript
throws a `TypeError` and TypeScript catches the mistake before the code runs.

The [Python client](../test-data/emissions/python/named_row_views/host/consumer.py)
uses `index, replay, tail = as_tuple3(step)`. It also unpacks a generic
product whose fields use the type arguments in a different order from
their declaration. For `Group[int, str]` the checker expects
`tuple[str, str, int]`. Before storing the product in a generic box,
the client writes `packed_group: Group[int, str] = from_tuple3(flat_group)`.
It checks that the box returns the same object it received.

## Read and write fields by name

- The [Swift contact](../test-data/emissions/swift/named_product_rows/host/driver.swift)
  has a labelled initializer and `contact.email`. The client also checks
  that a box holding the contact survives generic calls as the very same
  storage object.
- The [Java client](../test-data/emissions/java/named_product_rows/host/Driver.java)
  builds a product with `Shapes.Api.Contact.of("Ada", 17)`. A second
  step, `new Shapes.Api.Contact<>(product)`, gives the caller a view
  with `row.name()` and `row.email()`.
- The [TypeScript client](../test-data/emissions/ts/named_product_rows/host/check.mts)
  uses `Contact.fromFields` and `Contact.fields`. The checker knows the
  types of both fields. The example also checks repeated names and a nested
  contact that must remain one field.
- The [Python client](../test-data/emissions/python/named_row_views/host/consumer.py)
  uses `Contact.fields` to read a dictionary by name after an opaque round
  trip. The original object survives. Iterating a dictionary gives its keys,
  so unpacking it positionally would not read the field values.

## Handle alternatives

The [Go lookup](../test-data/emissions/go/source_owned_rows/host/main.go)
uses a type assertion on `found.Case()` to distinguish a record from a
missing result. The successful branch can read `value.Value().Email`.
The [Haskell client](../test-data/emissions/haskell/declaration_views/host/Host.hs)
matches `Reply.First`, `Reply.Second` and `Reply.Third` over nested
`Either` values. Both examples let the caller select an alternative
without walking the nested representation.

## Keep a module or callback alive

The [Swift application](../test-data/emissions/swift/module_host_providers/host/driver.swift)
keeps a child module or a callback after releasing the package handle.
Both can still call the original host. The application uses weak references
to check that the host and its state are released once the last caller
lets go. The module and callback each retain the state they need without
keeping the package handle alive.

The [Rust client](../test-data/emissions/rust/shared_host_context/host/src/main.rs)
drops its package handles and still calls a saved callback. The callback
retains the right host even when one package calls back into another.
The thread-safe configuration also lets a scoped thread borrow the callback.

## Diagnose an invalid callback result

In the [JavaScript checked-call example](../test-data/emissions/js/active_host_checks/host/client.mjs)
a callback returns a number where Kio expects unit. The error identifies
the operation, the callback result and the expected type. The client checks
the error even when the next operation would discard the result. This
diagnostic depends on [checking the host boundary](../specs/backends/README.md#checked-host-calls).

## Run the examples

Each client belongs to a [host emission case](../test-data/emissions/README.md).
For example, run
`kio-ci test run emissions/haskell/declaration_views --impls=haskell`.
The other examples use the backend and case names in their links.
