# Swift backend

**Host API stability:** `evolving`

Status policy: [`README.md` § Host API stability](README.md#host-api-stability).

**Family:** `erased-static` (see
[`README.md` § Language families](README.md#language-families)).

> **Known host-source compatibility caveat.** When retained signatures require
> incompatible epochs of one exact nominal declaration, Swift omits the
> affected protocol requirements and type closure. Existing host source must
> delete or rewrite the affected extra methods and generated-type references.
> See
> [§ Incompatible retained declaration epochs are not source-stable on Swift](#incompatible-retained-declaration-epochs-are-not-source-stable-on-swift).

The `"swift"` build target ([`specs/package.md` § Build target
files](../package.md#build-target-files)) emits a self-contained Swift
module. This page describes the surface a Swift host calls against.

Swift is the **`erased-static`** family's **native-sum** member: a
statically-typed host with a typed FFI skin over an **erased body**.
Swift's body uses `Any`-valued execution interfaces while preserving the
native type of each carried value. The host-facing **skin** is exact: bound types are
Swift generic parameters, higher-kinded applications have generic nominal
carriers, and `Any` appears only in internal storage and adapter bodies, never
in a generated public type spelling (see [`README.md` § Higher-kinded
types](README.md#higher-kinded-types) and the note under § Language families).
Swift uses a **native `enum` with associated values**, matched by an
exhaustive `switch`, for every sum on the typed host surface.

## Language version

The generation baseline is `v6_4`; see
[baseline selection](../package.md#per-target-keys).

Emitted code targets **Swift 6.4+**.

All other constructs are standard Swift: `struct`s, `enum`s with associated
values, `switch`, closures, protocols with associated types, implicitly opened
existentials, generics, and the
standard library only. The body is erased to `Any`; the host-facing package
handle and every boundary type that contains an exact nullary host type are
generic over the host conformance. Boundary type variables remain Swift
generic parameters. Memory is **ARC** — automatic, so the body threads no
ownership annotations.

## Output layout

Source mode writes the five Swift sources directly in the output directory
and omits `Package.swift`. The host compiles them together as a separate
module with the selected name and chooses how to distribute it.

The following layout describes the default [package mode](../package.md#per-target-keys).

For a package named `<pkg>` whose `<pkg>.pkg.kio` carries a build block

```kio
build {
  cache "out/.kio-cache/";

  target swift {
    out "out/swift/";
  }
}
```

`kio build swift` writes the SwiftPM manifest at `out/swift/Package.swift`.
It declares one library product and one target. The target uses the module
name, independently of the product name. Its explicit source list selects
the five files in `out/swift/Sources/<Module>/`.

For a module name that is a reserved Windows device name or exceeds 255
bytes, Kio puts the files directly in `out/swift/Sources/` and sets the
target path to `Sources` on every platform. The module name stays intact.

- `API.swift` publishes the module-name marker on its first line. It gives
  the import, host protocol and factory for this package, followed by
  `<Ns>.create(host:)`, the handle class and the export namespaces with their
  public methods. Those methods forward to the instance implementation.
- `HostRequirements.swift` declares `<Ns>Host` and the module-owned
  provider protocols under `<Ns>Capabilities`. The host selects each required
  provider type and supplies the live callable providers. See
  [Deprecated host items](#deprecated-host-items) for removed declarations.
- `Values.swift` contains `KioUnit`, `Product`, `Sum`, application carriers,
  declaration-owned host and newtype carriers, rank-N callables and boundary
  type aliases. Aliases containing exact nullary host types are specialized
  to the host conformance.
- `Implementation.swift` contains internal execution methods, their typed
  adapters and the instance that stores the host and its providers.
- `KioRuntime.swift` provides internal support for generated code. Its
  content is byte-identical across emitted packages.

The filenames are fixed independently of the module and product names.
Both modes compile the same five sources together.

In the [target's naming block](../package.md#per-target-keys), `product`
sets both the SwiftPM library product and the manifest's package display name.
The product name must be nonempty. It defaults to the title-word-cased Kio package name with edge underscores
removed. `module` sets the compiled module and target name. For
`pkg my_pkg`, `naming { product "AcmeGreeter" }` selects product
`AcmeGreeter` while Swift source still uses `import MyPkg`.

SwiftPM derives local dependency identity from the dependency path. Two output
directories with the same final component require distinct host-visible paths,
for example by choosing distinct output directory names or by using distinct
symlinks. The target and imported Swift module retain the namespace above.

### Native documentation

Swift `///` comments on the factory, handle and module properties explain
how to reach the exported calls. The host protocol points back to the
factory. Its live provider requirements distinguish type selection from
supplying a value. An empty host contract says how to satisfy it.
An exported method returning a product with more than two fields points
to the corresponding tuple view.

[Retained boundary documentation](README.md#doc-comments-on-the-emitted-surface) is emitted as
Swift `///` comments on exported methods, live host-protocol methods and nullary
associated types, parameterized host-type carriers, and public newtype carriers.
Authored prose precedes any synthesized declaration notes in the same doc block.
Native DocC directive and symbol-link syntax in authored prose remains literal
documentation rather than selecting host documentation metadata or resolving
Swift symbols. Line endings are framed so authored text remains inside the
comment.

### The package namespace

Every top-level name the module contributes — the handle type, the factory,
the host protocol, the shell and carrier types, the runtime-support items —
lives under one per-package **namespace**, per [`README.md`
§ The package facade](README.md#the-package-facade). Swift realizes the
namespace as the emitted **module name**.

A Swift source carries **no** module declaration: a module's name is
imposed at compile time (`swiftc -module-name <Ns>`, or the SwiftPM
target name), never written in a file. So the namespace is **published,
not declared** — `API.swift`'s first line is a machine-readable marker:

```swift
// kio-swift-module: <Ns>
```

This marker and this page tell the host developer which module name to use
when building or importing the package. This is a **contract by documentation**:
a Swift compiler does not read the marker, so the host's build
configuration must set `-module-name <Ns>` (or name its SwiftPM target
`<Ns>`) to match it.

The module name defaults to the title-word-cased Kio package name, as in
`greeter` → `Greeter` and `csv_reconcile` → `CsvReconcile`. The conversion
drops a leading underscore and retains trailing underscores
(`_my_app_` → `MyApp_`). The default inserts `Package` before any trailing
underscores when the name collides with a reserved Swift word, an imported
standard module, or a generated support name. For example, `swift` gives
`SwiftPackage`, `foundation` gives `FoundationPackage`, and `kio_unit`
gives `KioUnitPackage`. A default module name equal to a Windows device
name takes a trailing underscore, as in `pkg con` → module `Con_` and
product `Con`.

The support-name set is `KioUnit`, `KioNative`, `KioNativeConstructor`,
`Product`, `Sum`, the numeric `KioApplyN` names, and the generated-name
classes `KioFacade_...`, `KioHostTypeMk_...`, `KioHostTypeIdentity_...`,
`KioNewtype_...`, `KioNewtypeMk_...`, and `KioForall_...`. A type can
shadow a same-named module in dot qualification. The name `Swift` is
reserved by the compiler, and renaming the default for `foundation`
lets clients also import the standard Foundation module.

The `module` field in the target's `naming` block overrides this default.
Its grammar is `[A-Z][A-Za-z0-9_]*` — a capital initial (matching the
default derivation and Swift's module convention), then letters, digits,
and underscores; a reserved word, a shadowing stdlib module, or any exact
generated support name from the set above is rejected. The explicit namespace
is retained exactly, including underscores. An explicit Windows device
name produces a warning about SwiftPM build output. A consumer can choose
another SwiftPM build name through `moduleAliases` while keeping the
original name in Swift imports.

### Branded names

The namespace is the Swift module name. Each module exports a `Package<H>`
handle and `create(host:)` factory, qualified by that module. If the module
itself is named `Package`, its handle is `Package_` so the module remains
available as a qualifier. The host protocol retains the module-derived name.

| Surface | For module `Greeter` |
| --- | --- |
| Package handle type | `Greeter.Package<H>` |
| Host contract protocol | `GreeterHost` |
| Factory | `Greeter.create(host:)` |

The handle and its export namespaces retain the concrete host conformance as
`H`; the factory infers it from the host argument. Generated references use
module qualification, and the module and `Swift` bindings are protected in
nested lexical scopes. Two packages with distinct namespaces remain distinct
Swift modules ([`README.md` § The package facade](README.md#the-package-facade)
§ Coexistence).

## Loading protocol

Per [`README.md`](README.md) (synchronous, in-process). A Swift host,
having built the package under its module name `<Ns>` (read from the
`API.swift` marker — § Output layout):

1. `import <Ns>` (e.g. `import Greeter`);
2. supplies a value conforming to the `<Ns>Host` protocol (§ Host
   record contract);
3. calls `<Ns>.create(host:)` to obtain a `<Ns>.Package` handle specialized to
   that host conformance — all
   unqualified, since the import brings the module's public names into
   scope (§ Output layout § Branded names);
4. invokes exported items through the handle's namespace properties
   (§ Package API).

Package instantiation has no failure mode at the boundary: a structural
type mismatch between the host and the emitted protocol is a Swift
**compile error**, caught when the host module is built — the
statically-typed interface is the contract.

Every factory call creates a separate instance holding its host and
providers. The handle and each callable module property share that instance.
A detached module or callback remains usable after the caller releases
the handle. Generated references alone form no retain cycle. Once the last
handle, module or captured reference to an instance goes away, ARC releases
the instance's references to the host and providers. Host code can create its
own cycle by retaining a module or callback that refers back to the host.

## Package API

Exported items (`pub fn` in a bridged module) are reached through the
`<Ns>.Package` handle's **export-namespace tree**. Module properties use
word-cased source names, with Swift keyword escaping. A `pub fn` in module
`a/b` is reached at `pkg.a.b.fn()`, and a function in module `m` at
`pkg.m.fn()`. Namespace types nest under the package handle: the type of
`pkg.a.b` is `<Ns>.Package<H>.A.B`. The allocation rules below resolve native
collisions without dropping either entry. A multi-value-group export
takes every group's parameters flat in one call — the method applies
the internal curried layers group by group
([`README.md` § Function-type FFI canonicalization](README.md#function-type-ffi-canonicalization)).

An exported method's signature is the host's typed contract: each value
parameter is its boundary shape (§ FFI surface), and the return is its
boundary shape (`KioUnit` for a `()` return). The method runs the package
function with those native values; its public interface never exposes `Any`.

Each public nominal declaration contributes a Swift value type in its
declaring module's type namespace. The source name `a/b.T` is available
as `<Ns>.Package<H>.A.B.T`, subject to collision allocation. For example, `Package<H>.Api.ContactId`
is the Swift struct for a nullary nominal.

| [Public members](README.md#public-newtype-capabilities) | Swift operations |
| --- | --- |
| neither | transport the exact nominal value |
| constructor only | construct with `T(payload)` |
| projector only | inspect a value with its read-only `.value` property |
| both | construct with `T(payload)` and inspect with `.value` |

A Unit payload uses `T()`. Type arguments declared on the nominal
appear on its Swift type. An existential constructor introduces Swift
generic parameters for its hidden arguments. Each hidden parameter
absent from the input type is selected by a zero-based
`asKioTypeN:` metatype argument. An existential projector's `.value`
property returns the exact rank-N callable for its CPS result. Select
that callable's result type and supply a continuation, which receives
the payload at its scoped type, including `KioUnit` for Unit.

A parameterized newtype publishes its constructor marker in the same source
module. For example, `Package<H>.Api.BoxConstructor` is the marker for
`Package<H>.Api.Box<A>`. Its public initializer and projector require the exact
applied constructor of that declaration. Host conformances to generated
support protocols cannot grant access to another declaration's payload.

The applied `Package<H>.Api.Box<A>` is an alias of
`KioApply1<Package<H>.Api.BoxConstructor, A>`. Passing a value through an abstract
application needs no conversion. The exact declaration, host conformance and
every ordered type argument remain part of its type; assignment cannot
rebrand those identities or expose its payload.

Carrier identity is the exact declaring module plus newtype name. Two
same-leaf declarations in different modules remain different Swift types. A
carrier is an atomic boundary leaf: its hidden payload is not walked while
deriving an enclosing shell. Thus recursive and mutually recursive nominal
graphs remain finite without exposing an erased public fallback.

Module properties, public nominal type aliases, and callable methods use
word-cased source names. When their native names collide, the shared naming
allocation preserves earlier sealed claims and gives a module precedence among
same-generation claims; the remaining entries receive distinct suffixes.

There is no separate generic intrinsic API for constructing opaque
structural values: a structural value crosses the boundary as its
**named Swift shape** (a `struct` / `enum` value the host builds and
reads directly), not as an opaque handle. See § FFI surface.

## Host record contract

Each bridged source module owns a Swift provider protocol under
`<Ns>Capabilities`. A host function is a method on its declaring module's
provider, using the word-cased source leaf. An exact nullary host type is an
associated type on that provider. For example, `app/io` owns
`<Ns>Capabilities.App.Io.Host`, and its `make_pair` method is `makePair`.

The `<Ns>Host` protocol selects each provider as an associated type and
has a getter for each owner with a live callable. The getter is named from the
source module path, for example `appIo`. The factory reads each required
provider exactly once in source module-path order, with parents before their
descendants, and stores the returned values before package initialization.
If a getter traps, construction stops before any later getter or initializer.
Calls and escaped callbacks use those stored providers. A type-only owner
requires a type selection but no provider getter or acquisition; an owner
retained only for removed declarations is not acquired.

Names are allocated in their actual Swift scopes using the shared
[public-name rule](README.md#source-derived-public-names): existing sealed
claims retain their names, and a module wins a same-generation tie. Escapes
are used only where native declarations collide. The host and its providers
retain the same selected type identity throughout a package instance.
The Swift metatype spellings `Type` and `Protocol` are unavailable as provider
associated-type names and use the same collision escape.

A parameterized `host type F[A, ...]` is not a Swift protocol associated type:
Swift protocols cannot express an associated type constructor directly. It
instead has a declaration-owned generic carrier such as
`Package<H>.Api.Box<T0>` and a zero-case constructor
marker `Package<H>.Api.BoxConstructor`. That spelling aliases
`KioNative<Root>`, where `Root` is the host-independent nominal identity
under the corresponding source module in the branded
`<Ns>TypeConstructors` namespace. A fully applied occurrence uses
the carrier. A partial or abstract application uses the marker as its exact
head and `KioApplyN<F, T0, ...>` as the generic application carrier. The fully
applied source-owned carrier is an alias of that same ordered application. Its
public generic initializer and `value(as:)` accessor let a host
choose its native storage without exposing `Any` in the public signature.

Abstract application carriers are opaque: an unconstrained `KioApply1<F, A>`
has no public initializer or storage accessor. The host-declaration overloads
apply only to that exact fully applied host constructor.
`KioApplyN<F, A, ...>` is an alias of the
ordered nested unary applications, so flat and grouped application spellings
retain the same complete identity, including a partially applied nominal's H.

Native application storage is accessed through the closed
`KioNativeConstructor<F>` witness. `KioNative<Root>.constructor` supplies the
root witness; a generated host constructor marker exposes the same property.
`witness.applying(A.self)` derives the witness for `KioApply1<F, A>`.
`witness.lift(value)` produces `KioApply1<F, A>` at the result's selected A;
`witness.project(application, as: Storage.self)` retrieves its native storage.
Witnesses cannot be directly initialized by a client. An unconstrained F or a
nominal marker supplies no witness. Wrapping a nominal marker in `KioNative`
creates a distinct native constructor; it cannot access values belonging to
the original nominal constructor. Native storage consistency remains the
host's responsibility, as with fully applied host carriers.

A role constrains which literals the selected provider's associated type
accepts. The host chooses the concrete Swift representation. The root host
protocol declares the following constraints for live types. A
[retained type](#deprecated-host-items) declares the same constraints in
its own `where` clause.

| Kio declaration | Swift associated-type constraint |
| --- | --- |
| `role(i8)` … `role(i128)`, `role(u8)` … `role(u128)` | `ExpressibleByIntegerLiteral` |
| `role(f32)`, `role(f64)` | `ExpressibleByFloatLiteral` |
| `role(str)` | `ExpressibleByStringLiteral` |
| `role(bool)` | `ExpressibleByBooleanLiteral, Equatable` |
| no role | none |

Kio accepts a lexical literal at that exact host type only when the
declaration's role admits the literal category. An explicit literal annotation
or concrete contextual inference determines the exact declaration. Selection
does not bypass the role check. A roleless host type therefore accepts no
lexical literal, and a mismatched literal is rejected before Swift emission.

Numeric values follow the shared [literal contract](../language.md#literals).
An associated type's literal initializer must preserve the checked integer
or selected IEEE float value, including signed zero and subnormals. Protocol
conformance alone does not establish this value-preservation obligation for
a custom carrier.

`Equatable` is required only because emitted `if` / `else` code compares an
exact Boolean value with that associated type's `true` literal. A host chooses
the concrete type in its conformance—for example
`typealias String = Swift.String`—and may choose a custom type with a
nonstandard literal carrier. Kio's role declaration makes no further Swift
representation promise.

Host-fn value parameters and non-unit results take their boundary types
(§ FFI surface). These include an exact nullary host atom owned by the provider as `Self.<associatedtype>`
(or as `Root.<OtherProvider>.<associatedtype>` for another owner), a parameterized
host atom as its declaration-owned carrier, a structural compound as its
generic semantic shell, and a unit value parameter as `KioUnit`. A
provider method returning unit omits the result type (Swift `Void`).
The adapter supplies `KioUnit()` after such a call returns. Exported
methods and first-class callbacks use `KioUnit` for a unit result.
Callable type stages become
Swift method generic parameters; value parameters follow the prepared source
layout exactly. Method type parameters use the [checked declaration's names](README.md#source-derived-public-names) in Swift
word casing where the declaration head provides them, including a
retained host declaration. Names are allocated within the method's Swift
type scope. A head generic absent from all native value parameters and
the result is selected with a trailing labeled metatype parameter
`asKioType<i>: T.Type`, where `i` is its zero-based head-binder index. Host
protocol requirements include this parameter; exported methods default it to
`T.self`. This selects the declared native generic, not a representation
codec, and does not add a Kio value parameter.

## Deprecated host items

This section instantiates the cross-backend removal-side idiom in
[`README.md` § Deprecated host items](README.md#deprecated-host-items) for
Swift.

Swift re-emits a removed `host fn` whose frozen closure has no incompatible
nominal epoch as an
`@available(*, deprecated, message: ...)` protocol requirement with an equally
deprecated protocol-extension default that unconditionally traps. The method's
exact frozen signature comes from sealed signature history. An unchanged host
method remains its witness, while a host written against the current package
omits it and receives the default. The retained requirement and default never
enter the package's host adapter, loader match, capability set, or dispatch;
package code cannot call them.

Every emitted declaration whose only use is that frozen signature is likewise marked
`@available(*, deprecated, message: ...)`. These include the aliases and
exact structural, parameterized-host, public-newtype, application and rank-N
carriers in `Values.swift`. A declaration reached by a live site remains live
and is not deprecated.

When a retained method names a removed nullary `host type`, the protocol keeps
its associated type as a deprecated requirement with a concrete default. The
default is `Swift.Int` for an integer role, `Swift.Double` for a floating role,
`Swift.String` for `role(str)`, `Swift.Bool` for `role(bool)`, and `KioUnit` for
a roleless type, so every role constraint is satisfied without a choice from a
current host. An unchanged method witness may still infer a different concrete
associated type from its frozen signature.

Any role constraint on a retained type applies to the provider that
`Root` selects. For example, if the root selects `ApiProvider`, a removed
string type named `Retired` carries the constraint
`where Root.ApiProvider.Retired: Swift::ExpressibleByStringLiteral` on its
deprecated declaration. Other providers with the same `Root` can still use
a different `Retired` type without satisfying that constraint themselves.
A removed nullary host type that no retained method reaches needs no
protocol member. An old host may keep its extra nested `typealias`.

This is Swift's source-stable realization of a compatible env-side removal
(see [`../versioning.md` § The compatibility
relation](../versioning.md#the-compatibility-relation)). It does not turn any
removed function or type into a current host obligation.

### Incompatible retained declaration epochs are not source-stable on Swift

One generated Swift nominal identity cannot describe two incompatible exact
declaration epochs. Under the shared
[`README.md` rule](README.md#incompatible-retained-declaration-epochs), Swift
omits every retained protocol requirement, default, carrier, and support
declaration that depends on the conflict. An extra old method is harmless only
while its complete signature remains nameable; affected host source must
delete or rewrite that method and any reference to an omitted generated type.
Current conformers still implement and select only live declarations.

The shared degradation site is
`PreparedBoundaryCallableSitesCollector::preflight_retained_nominal_conflicts`
in [`boundary_facade.rs`](../../kio-rs/src/backends/boundary_facade.rs); its
comment cites the shared rule's explicit backend fan-out to this subsection.

Swift remains **addition**-breaking, exactly as the cross-backend idiom notes: a
new `host fn` or exact nullary `host type` adds a provider requirement, so a
host type that does not implement it no longer conforms — a Swift **compile
error** at the host call site. The contravariant asymmetry — removals tolerated,
additions breaking — holds on Swift as on every backend; only the
*removal*-side retention is backend-specific, and the Rust backend's
`#[deprecated]` re-emit
([`rust.md` § Deprecated host items](rust.md#deprecated-host-items)) is Rust's
corresponding host-language realization.

## Boundary semantics

Each cross-cutting property is inherited from [`README.md`](README.md);
the Swift instantiations:

- **Synchronous calling convention** ([`README.md`](README.md)) — a host
  call and an exported invocation are each a direct Swift method call.
  No async, no scheduler.
- **Type erasure at the FFI** ([`README.md`](README.md)) — the body is
  erased to `Any`; the *skin* is fully typed. `Any` is confined to internal
  storage and adapter bodies. A boundary binder becomes a Swift generic type
  parameter, a higher-kinded application uses an exact generic carrier, and a
  rank-N value uses an exact callable carrier. Internal polymorphic callables
  retain the ordered stages specified by [`README.md` § 2](README.md#2-type-erasure-at-the-ffi).
  A polymorphic value exposes one `specialize` method per binder, returning
  the exact residual value. Named declarations retain their prepared native
  parameter grouping.
- **Generic substitution and opaque constructors**
  ([`README.md`](README.md#generic-substitution-and-opaque-constructors)) —
  structural nodes, function domains, nominal applications and callable
  carriers keep the same native representation under substitution. Host-owned
  constructor storage is not traversed or reindexed.
- **Facade topology and execution provenance** ([`README.md`](README.md#facade-topology-and-execution-provenance))
  — the package execution plan and package facade contain current callable
  sites only. A removed host function may leave a deprecated,
  defaulted protocol requirement plus its exact frozen type dependencies for
  source compatibility, but it leaves no package dispatch entry, live adapter,
  loader requirement, or executable package route.
- **Open-world property** ([`README.md`](README.md)) — adding a declaration
  to a module body never changes the meaning of existing emitted code. A
  structural node uses the fixed binary `Product` or `Sum`; each nominal
  carrier or member is a pure encoding of its exact qualified declaration;
  and each callable carrier reversibly encodes its binder-dependent type
  structure, with independent subtrees supplied as generic arguments.
  Canonical types and execution adapters consume those identities and the
  live prepared catalog. Named row properties and type aliases follow the
  shared [public-name rule](README.md#source-derived-public-names).
- **Package isolation**, **exception propagation**, **well-foundedness
  inheritance**, **behavioral additivity** ([`README.md`](README.md)) —
  inherited unchanged. A Kio `__absurd__` / bottom-typed dead end emits a
  Swift `fatalError`; a host `exit(n)` propagates through the process
  exit code.

## FFI surface

Swift names local parameter bindings using the shared [source naming
rule](README.md#source-derived-public-names) and uses `_` for the external
value-argument label.

Host values follow the shared
[declared-type responsibility](README.md#11-host-values-satisfy-their-declared-types).

### Atomic types

An exact nullary host type crosses as the corresponding `<Ns>Host`
associated type. Its role supplies only the literal-protocol constraint in
§ Host record contract; the host's conformance selects the concrete Swift
type. Consequently two Kio declarations with the same role—or even the same
leaf name in different modules—remain distinct associated types and may have
different Swift representations. Matching-role literals are constructed
directly at that exact associated type; roleless and role-mismatched literals
are rejected by Kio typing.

`()` (unit) is the canonical `KioUnit`, an empty `struct`. Only a direct
unit result on a provider method uses Swift `Void`.

Kio's bottom type `!` maps to Swift's `Never`. A method with a `Never`
parameter retains its full signature, including in a provider protocol.
No call can supply that value. Evaluating the arguments still preserves
their order and effects. A host method returning `Never` can run and
terminate the process, as in `exit(n)`.

### Structural and nominal types

These values follow the shared
[unchanged-data rule](README.md#10-shared-data-stays-unchanged). Value-type
shells do not remove that obligation for nested referenced Kio data; opaque
host state retains its declared operations.

The skin consumes the shared prepared boundary transaction
([`README.md` § Structural FFI shape conventions](README.md)). A compound
type's Swift realization is:

- **Product** `(A & B & C)` → `Product<A, Product<B, C>>`. The binary struct
  has read-only fields `head` and `tail` and an initializer `init(head:tail:)`.
  `asTuple2()` returns those two values. A generic tail remains one value
  even when instantiated with a product.

  Each wider product in a public signature or alias supplies a tuple view
  for its [right-spine width](README.md#the-right-spine-walk). For example,
  `value.asTuple3()` returns `(A, B, C)`. These methods apply to any product
  with the required structure. The last component keeps the entire remaining
  tail, and a product in a left component stays together. The width comes
  from the method name, independent of type inference or other declarations.
  `init(tuple:)` accepts the corresponding Swift tuple at each supported
  width, including two. Each component in either direction retains its exact
  Swift type, including nominal values. Several separate parameters of a
  declaration do not by themselves introduce a tuple view.

  A row-typed record exposes a labelled initializer and read-only properties
  for nominal fields on that same native type. Each field follows the shared
  [spine key and fallback rules](README.md#3-step-key-fallback). An initializer
  takes a field payload when its constructor is public and takes an existing
  carrier otherwise. A property uses a public projector when available and
  returns the opaque carrier otherwise. An existential field follows its
  public member's type stages, including a continuation for projection.
  An unnamed, non-nominal field in a mixed row uses its positional label
  in the initializer and is read through the tuple view.
  A public alias of a product supplies a named Swift alias in its declaring
  module's type namespace, including when the module provides only types.
- **Sum** `(A | B | C)` → `Sum<A, Sum<B, C>>`. The binary native enum has
  cases `._0(A)` and `._1(B)`; an exhaustive `switch` distinguishes each
  branch. A generic tail remains one tail value under substitution.
- **Newtype** → the exact
  carrier under its source module, such as `Package<H>.Api.Box<T0>`. Visibility
  controls which initializer and projection property the type exposes. The carrier keeps
  its identity and cuts recursive nominal graphs at the public boundary.
- **Function value** → a Swift closure `(Domain) -> Result` with one semantic
  domain, including `KioUnit`. This is distinct from the source-grouped
  parameters of a named host or exported method. A function-valued domain is
  `@escaping`, including inside nested closure types, matching the convention
  when a generic domain is instantiated with that function type.
- **Type variable / abstract application** → the corresponding Swift generic
  type parameter, or `KioApplyN<F, ...>` when applying an abstract head.
- **Rank-N value** → an exact stage carrier presented under its source
  type name or callable context in the declaring module's type namespace.
  `specialize<T>(asKioType: T.Type = T.self)` advances exactly one binder and
  returns its native residual type. The optional metatype selects `T` when
  result context does not infer it. The companion `...Implementation`
  protocol has a generic `specialize<T>(_: T.Type)` requirement returning
  that same residual. Its implementation can perform effects at that stage,
  retain state in the returned carrier or closure, and advance another binder
  only when requested. These metatype arguments select native generics;
  they are not Kio value parameters or host-supplied representation codecs
  ([`README.md` § 2](README.md#2-type-erasure-at-the-ffi)).

A written public product, sum, or callback type supplies its source-owned name in a signature.
An anonymous product or sum at a callable parameter or result can be named
through its callable context in `Values.swift`. For example, a host function
`app.make_pair` can return `Package<H>.App.MakePairResult`. Anonymous
structural parameters use their source parameter name when present. A
structural argument or result of a callback appends `Argument` or `Result`
to the callback's context. These aliases denote the same canonical native
product or sum. A first-class generic stage uses its source-owned or
contextual stage aliases. Ordinary closures and atoms use their Swift types.
Opaque nominal payloads are not traversed.

### Carve-outs

None. Swift expresses every spec- and IR-admitted FFI shape its host
language can carry: structural products as `struct`s, **sums as native
`enum`s with associated values** (exhaustive
`switch`), exact host-selected nullary atoms, function values as closures, and
the erased higher-kinded body.

## Item naming

At the FFI surface:

Swift uses [shared source-component word casing](README.md#source-derived-public-names)
(`do_work` → `doWork`, `Native_token` → `NativeToken`) before exact escaping.

- **Top-level branded names** — the module name `<Ns>` (the marker's
  value), the handle type `<Ns>.Package`, the host protocol
  `<Ns>Host`, and the factory `<Ns>.create` (§ Output layout
  § Branded names).
- **Host providers** — nested source-module owners under
  `<Ns>Capabilities`, with word-cased method and associated-type leaves.
  `<Ns>Host` selects providers and exposes the live callable-owner getters
  described in § Host record contract.
- **Exported items** — module properties, callable methods, and public
  value type aliases use word casing with Swift keyword escaping. Module
  types nest under `<Ns>.Package<H>` and their parent namespaces. Native
  collisions use the shared history-aware allocation and underscore suffixes.
- **Nominal carriers** — public newtypes and parameterized host types use
  the source name under their declaring module. Parameterized declarations
  also publish a constructor marker, such as `Package<H>.Api.BoxConstructor`.
  Constructor names share native collision allocation and retained lifetimes
  with other declarations in that module. Same-leaf declarations in different
  modules never share a carrier or marker. Abstract applications use
  `KioApply<arity>`.
- **Structural nodes** — fixed `Product` and `Sum`. Payload types are
  generic arguments. Products use `head` and `tail`. Sums use `_0` and `_1`.
- **Rank-N names** — a public type alias whose body is a stage supplies
  the value's name. An inline stage uses the owning declaration and its
  parameter name or result role. Structural descendants extend that
  context; another type stage adds `Next`. The companion protocol name
  uses `Implementation`, and `Specialized` names the result of selecting
  that stage. Native collisions use the usual scope and sealed
  allocation history. These are Swift type aliases to an exact shared
  carrier and implementation protocol. The carrier's binder-dependent
  shape determines its identity and binder-independent subtrees become
  generic arguments in occurrence order.
- **Structural context aliases** — a callable-derived type name under its
  declaring module type. Results append `Result`. Parameters append the
  title-word-cased source parameter name, or `Argument` with a one-based
  position when there is no source name. Collisions use the same source-name
  priority and sealed allocation history as other public types. Retained
  provider signatures refer to aliases derived from the retained contract.

On `Product`, the fields `head`, `tail` and the method names `asTupleN`
for decimal widths N of at least two without leading zeros are reserved
in every version, even before the first use of a width. Named product
views additionally expose semantic spine-slot keys for nominal fields.
The same key and exact projection share one property. A colliding property
receives the shared name escape when both projections can apply to one
generated carrier. Sealed assignments keep their allocated spelling.

## Worked example

A package `greet` with a host `print` and an exported `main`:

```kio
// greet.pkg.kio
pkg greet;
build { cache "out/.kio-cache/"; target swift { out "out/swift/"; } }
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

`kio build swift` writes `out/swift/Package.swift` and the five sources in
`out/swift/Sources/Greet/`. The first line of `API.swift` gives the module
name derived from `greet` as
`// kio-swift-module: Greet`; the host builds the package under
`-module-name Greet` and:

```swift
import Greet

struct AppProvider: GreetCapabilities.App.Host {
    typealias Root = MyHost
    typealias Str = Swift.String
    func print(_ s: Swift.String) { Swift.print(s, terminator: "") }
}

struct MyHost: GreetHost {
    var app: AppProvider { AppProvider() }
}

let pkg = Greet.create(host: MyHost())
pkg.app.main.main()
```

This prints `hello` and exits 0.
