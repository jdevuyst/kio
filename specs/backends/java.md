# Java backend

**Host API stability:** `evolving`

Status policy: [`README.md` § Host API stability](README.md#host-api-stability).

**Family:** `erased-static` (see [`README.md` § Language families](README.md#language-families)).

> **Known host-source compatibility caveat.** Removing a nullary bridged
> `host type` removes its package-root generic argument and changes retained
> signatures that depended on the selected Java type to use a deprecated
> declaration-owned carrier. Existing host source must drop that generic
> selection and delete or rewrite dependent method and adapter overrides. Java
> has no optional or default type argument that can preserve those spellings
> without imposing a current-host selection. See
> [§ Host-type removal cannot preserve generic arity](#host-type-removal-cannot-preserve-generic-arity).
> When retained signatures require incompatible epochs of one exact nominal
> declaration, Java omits the affected methods and type closure; existing host
> source must delete or rewrite their overrides and generated-type references.
> See
> [§ Incompatible retained declaration epochs are not source-stable on Java](#incompatible-retained-declaration-epochs-are-not-source-stable-on-java).

The `"java"` build target ([`specs/package.md` § Build target files](../package.md#build-target-files))
emits a typed Java facade over an interpreter body. This page describes
the surface the host calls.

**Family divergence — body strategy.** The `erased-static` family's
members generate per-module host source; the Java backend instead
serializes the routed package IR and evaluates it with an emitted
interpreter (`KioRuntime.java`), erasing the body to `Object` — the
host's universal object — exactly as the family erases to its dynamic
carrier. The divergence is emitter-internal: the observable contract —
a nominal typed FFI skin over an erased body — is the family's. The
emitter code carries the mutual cite
(`kio-rs/src/backends/java/mod.rs`).

## Language version

The generation baseline is `v21`; see
[baseline selection](../package.md#per-target-keys).

Emitted code targets **Java 21+** (sealed interfaces, records, pattern
switches). The generated source uses only the Java standard library.

## Output layout

With `output source`, the Java source root is `<out>`. Kio writes the four
Java files under `<out>/<package dirs>/` and omits `pom.xml`. The host
supplies the build and any archive coordinates.

The following layout describes the default [package mode](../package.md#per-target-keys).

For a package named `<pkg>` whose `<pkg>.pkg.kio` carries a build block

```kio
build {
  cache "out/.kio-cache/";

  target java {
    out "out/java/";
  }
}
```

`kio build java` writes the four source files under
`<out>/src/main/java/<package dirs>/`. Each component of the Java
package name contributes one directory below the Maven source root.
The Java package name defaults to Kio `pkg`.
Set `naming { package "com.acme.greeter" }` to choose a dotted chain of
Java identifiers. No segment of an explicit package name may be a Java
reserved word. A default that collides with a Java reserved word takes a
trailing underscore. For example, `pkg class` emits `package class_;` and
keeps the Maven coordinates `class:class:0.0.0`.
Likewise, `pkg java` defaults to the Java package `java_` and the Maven
coordinates `java:java:0.0.0`. An explicit package whose first segment is
`java` is emitted as written with a build warning because the JVM prevents
ordinary application class loaders from defining its classes. A default
Windows device name also takes a trailing underscore. An explicit package
with a device-name segment produces a warning where the directory can be
created and a path error on Windows.

The handle class and host contract derive from Kio `pkg`. For
`pkg my_app`, changing the Java package with
`naming { package "com.acme.Billing" }` produces
`com.acme.Billing.MyApp` and `com.acme.Billing.MyAppHost`.
The handle class uses the title form of the package name. When that name
matches the generated `Shapes` or `KioRuntime` class ignoring case,
or is a Windows device name, the handle takes a `Package` suffix. For example, `pkg shapes` exposes
`shapes.ShapesPackage`.

- `<Handle>.java` — the package handle: the typed facade the host
  instantiates and calls (`public final class <Handle>`).
- `<Handle>Host.java` — the host contract: `public interface
  <Handle>Host`, with one provider getter per module that supplies host
  operations. The returned provider has the module's host methods.
- `Shapes.java` — the boundary shape declarations: one nominal Java
  type per distinct FFI shape (`public final class Shapes`, nested
  types).
- `KioRuntime.java` — the interpreter body (package-private). Internal
  to the package's emit, not user-modifiable, and not part of the host
  contract.

The output root also contains a Maven `pom.xml` for a local JAR package.
The group ID derives from Kio `pkg`. The artifact ID defaults to the same spelling,
and `naming { artifact "invoices" }` selects a bare Maven artifact ID.
For `pkg billing`, this generates `billing:invoices:0.0.0` and
`invoices-0.0.0.jar` while Java source still uses `package billing`.
A Windows device name takes a trailing underscore in both coordinates
so its Maven repository paths remain portable. An explicit device name
for the artifact ID produces a warning about repository installation.
The version is `0.0.0` and the compiler release is the resolved baseline.
The Maven compiler retains callable parameter names in class metadata.
After Java word casing, legal source parameter names take priority over
escaped names. A keyword, a name that would hide a required qualifier or a
duplicate takes a trailing underscore, repeated as needed. A parameter
without a usable source spelling takes a collision-free positional name.
Maven builds the generated package as library code. The source files
stay out of resource and test outputs. The JAR under `<out>/target/`
contains the compiled package classes and archive metadata, with no
Java source files. The same layout applies to package names such as
`target`, `src.main.resources` and `com.CVS`.

Each generated Java source declares its Java package. Choose distinct
Maven coordinates to resolve dependencies and distinct Java packages when
the generated class names would otherwise collide on the same classpath.

## Loading protocol

A host that wants to call into the package performs three steps in order.

### 1. Compile the generated source

```sh
javac -parameters -d classes out/java/src/main/java/greeter/*.java
```

Alternatively, `mvn -f out/java/pom.xml package` builds
`out/java/target/greeter-0.0.0.jar`, which a host can put on its classpath.

Compilation performs no package I/O and calls no host functions; the
package comes online when the host invokes the factory.

### 2. Implement the host contract

`<Handle>Host` exposes a typed provider for each callable host owner. Each
provider declares its owner's host functions and adapters (see
[§ Host record contract](#host-record-contract)):

```java
import greeter.GreeterHost;

final class Stdout implements GreeterHost<String>, GreeterHost.Greeter<String> {
  @Override public GreeterHost.Greeter<String> greeter() { return this; }
  @Override public String stringFromKio(String value) {
    return value;
  }

  @Override public String stringToKio(String value) {
    return value;
  }

  @Override public void print(String text) {
    System.out.print(text);
  }
}
```

Java's ordinary interface and single-abstract-method rules apply separately to
the root interface and each owner interface.

### 3. Instantiate and invoke

The handle's static factory takes the host and returns the package
handle; exports are reached through the typed namespace fields:

```java
import greeter.Greeter;

Greeter<String> pkg = Greeter.create(new Stdout());
pkg.greeter.main.main();
```

A package that has neither live host fns nor live host-type bindings
additionally has a host-less `<Handle>.create()` overload. Retained signature
history does not create a current host requirement.

Construction validates the host record and evaluates no package code;
each export runs when called. Instantiating twice yields two
independent instances ([`README.md` § Package
isolation](README.md#4-package-isolation)).

## Package API

The factory returns the package handle: `public final class <Handle>`
with one `public final` field per top-level export namespace. Module fields follow their source components with Java word casing and identifier escaping. An export `main` from module `greeter/main` is reached as
`pkg.greeter.main.main()`. The corresponding classes nest under
the handle. For example, a host can write `Greeting.Greeter.Main entry =
pkg.greeter.main;` for a package with handle `Greeting`.

- **Exported fns** are typed methods on their namespace value: one
  parameter per declared value parameter (across all value groups, in
  order), the declared return type, both at the boundary Java types of
  [§ FFI surface](#ffi-surface). A unit return is `void`.
- **Exported newtypes** own their operations under `Shapes`. A nullary
  declaration owns a class, such as `Shapes.Api.Token`. When its constructor
  is public the class has a typed constructor. When its projector is public
  the class has a `value()` method. With neither member public, an existing
  nominal value can still be transported. An existential constructor binds
  its hidden types on the Java constructor, and its projector's `value()`
  returns the CPS callable with its declared type and continuation stages.
  A host can construct and inspect a nominal value independently of package
  instantiation.

  A parameterized declaration owns a marker. Its public constructor and
  projector are typed static `of(payload)` and `value(receiver)` methods on
  that marker. Both use the same nested `Apply1` index as an application
  through a generic function or an opaque host type. Each direction exists
  only when its corresponding Kio member is public. A statically Unit payload
  gives the Java constructor or static factory zero arguments. A generic
  payload later instantiated with Unit retains its argument.
- A both-member recursive newtype keeps its nominal class and refers to that
  same carrier from the prepared payload type. An opaque or one-member carrier
  is a finite nominal leaf, so its hidden payload is not traversed while
  deriving an enclosing boundary shape.

Carrier identity is the exact declaring module plus newtype name, realized
under the module holders in `Shapes` (see [§ Item naming](#item-naming)). The handle, host interface,
namespace nodes, and declaration-owned newtype carriers and markers carry
the package-root host-type parameters in declaration-keyed order. Canonical
products, sums, and functions carry only their constituent type indices;
first-class type-stage interfaces carry their independent captured indices.
Same-leaf declarations in different modules therefore remain distinct,
and adding an unrelated declaration cannot rename or rebind an existing
carrier.

### Doc comments

The handle's Javadoc points to the applicable factory and the module fields
that lead to exported methods. Its public API precedes the embedded program
data. The host interface identifies the required type choices, provider
getters and corresponding provider interfaces. A host-free package points
callers to `create()`. Method documentation explains escaped parameter
names and how to read or construct a result with more than two fields.

The [shared documentation contract](README.md#doc-comments-on-the-emitted-surface)
uses Javadoc on exported methods, host-interface methods, and minted
host-type and newtype carriers and constructor markers. Nullary host types
represented only by generic parameters have no separate declaration slot.
Kio documentation markup is rendered as escaped Javadoc HTML; authored tag
syntax and unresolved references remain inert text.

## Host record contract

`<Handle>Host` exposes one getter for each live callable source owner. Its
nested owner interface declares that owner's host functions and adapters.
For example, `greeter` uses `GreeterHost.Greeter` and `greeter()`, and its
`print` function uses `print`. A slash path combines source components into
the getter and interface name. Source method names use Java word casing, with
collision and keyword escapes allocated within their actual owner scope.
Provider interface names account for case-insensitive classfile collisions and
the complete `<Handle>Host$<owner>.class` component limit. They retain the
readable spelling when it fits and is available; a collision or the native
filename bound selects a distinct bounded spelling. Getter and method scopes
follow Java's case-sensitive identifier rules.
Parameters and returns use the boundary Java types of
[§ FFI surface](#ffi-surface); a unit return is `void`.

Every nullary `host type` contributes an independent package-root Java type
parameter. Its name uses the source leaf when available. A collision with a
native type, an emitted provider interface, or another parameter adds
declaring module components, starting
with the nearest. Remaining collisions take underscore suffixes. Among
competing source leaves, an earlier sealed declaration keeps the leaf and
ties follow qualified declaration order. For example, `contacts.Text` can
use `Text`, while `contacts.String` uses `ContactsString` alongside
`java.lang.String`. `<Handle>`,
`<Handle>Host`, their factories and namespaces, all public newtype carriers,
and every boundary occurrence use that same parameter. A role-bearing type
has owner-local conversion methods. For a declaration named `String`,
`stringFromKio` converts its canonical Kio role value to its selected Java
reference type, and `stringToKio` converts that reference back to the
canonical role value used for condition inspection. Ordinary calls transport
that selected reference unchanged, including through an abstract type or an
opaque host container. Two declarations with the same role remain distinct
even when the host selects the same Java type for both.

A parameterized host declaration uses the canonical nested `Shapes.Apply1`
index rooted at its exact declaration marker, such as
`Shapes.Api.Box`. Its declaration-owned
`Shapes.Api.Box.Storage` helper supplies typed `fromNative(Object)`
and `toNative(...)` storage operations. These helpers apply only to that host
declaration, not to a newtype or an arbitrary application.

At `create(host)`, the generated adapter reads callable owner getters once in
source-module order before package initialization. A throwing getter or null
provider stops construction. The package and escaped callbacks retain those
exact providers, even if later getter calls would return different objects.
Owners whose declarations contain only non-role types are not acquired.

The binding lookup is exact qualified identity, never role, leaf spelling,
declaration order, or another declaration's selected Java type. Adding an
ordinary unrelated declaration therefore cannot change an existing binding.
Adding or removing a declaration in the bridged host/export contract changes
that contract surface and is governed by package signature versioning.

Construction fails with an `IllegalStateException` naming the first
missing host item if the interpreter's host-record validation finds a
gap — unreachable through the typed factory, which accepts only a
complete `<Handle>Host` implementation.

## Deprecated host items

A removed `host fn` whose frozen signature has no removed host-type dependency
or incompatible nominal epoch is re-emitted as a `@Deprecated` `default` method
with a throwing body — the Java analogue of the Rust backend's
`#[deprecated]` diverging default ([`README.md` § Deprecated host
items](README.md#deprecated-host-items)) — so a host still
`@Override`-ing the removed member keeps compiling across the removal.
The package never calls it. A removed `host type` no longer occupies a
package-root generic parameter; a deprecated declaration-owned `Shapes`
carrier keeps frozen signatures nameable without requiring a current host to
select or implement the removed binding. A removed role-bearing type also
retains deprecated throwing role-adapter defaults. A retained nullary
declaration's carrier is an inert interface;
parameterized declarations keep their marker and storage helper. Java cannot
default a removed generic parameter, so old source that
explicitly supplied that history-only type argument must drop it. An old
method or adapter override whose signature used that selected type must also be
deleted or rewritten against the declaration-owned carrier.

Every emitted public `Shapes` declaration, constructor, accessor, callable
helper, and type-constructor witness reached only by history is likewise
`@Deprecated`.
If a live declaration reaches the same support identity, the shared declaration
is live and nondeprecated.

### Host-type removal cannot preserve generic arity

Java has no optional or default type argument. Keeping a removed nullary host
type in the package-root generic parameter list would force every current host
to select a history-only binding, so the backend removes that parameter. An
existing host must drop the old argument from generated host-interface,
handle, factory, namespace, callback, or carrier spellings that explicitly
selected it. A retained method or adapter signature instead names the
deprecated declaration-owned `Shapes` carrier. An old `@Override` written
against the previously selected Java type therefore no longer overrides that
signature and must be deleted or rewritten against the carrier. The retained
methods have throwing defaults, so neither type selection nor adapter
implementation is a current-host obligation.

The degradation site is the `live_root_type_parameters` filter in
`JavaShapes::new` in [`skin.rs`](../../kio-rs/src/backends/java/skin.rs), whose
comment cites this subsection in turn.

### Incompatible retained declaration epochs are not source-stable on Java

One generated Java nominal identity cannot describe two incompatible exact
declaration epochs. Under the shared
[`README.md` rule](README.md#incompatible-retained-declaration-epochs), Java
omits every retained method, adapter, `Shapes` declaration, and transitive
support item that depends on the conflict. An old `@Override` then no longer
overrides a generated method, or its generated parameter type no longer
exists, so affected host source must delete or rewrite the override and any
direct generated-type reference. Current hosts acquire no history obligation.

The shared degradation site is
`PreparedBoundaryCallableSitesCollector::preflight_retained_nominal_conflicts`
in [`boundary_facade.rs`](../../kio-rs/src/backends/boundary_facade.rs); its
comment cites the shared rule's explicit backend fan-out to this subsection.

This is a host-callable compatibility surface, not live package execution.
Under [`README.md` § Facade topology and execution
provenance](README.md#facade-topology-and-execution-provenance), only current
host methods enter the interpreter's host adapter; a deprecated default stays
on the host interface but contributes no adapter entry or path from package
code. The same rule excludes retained host-type adapters from live conversion
paths.

## Boundary semantics

The shared rules for [FFI additivity](README.md#3-ffi-additivity),
[well-foundedness inheritance](README.md#6-well-foundedness-inheritance),
and [behavioral additivity](README.md#7-behavioral-additivity) apply to the
Java facade and interpreter.

Calls in both directions are synchronous and re-entrant
([`README.md` § 1](README.md#1-synchronous-single-threaded-re-entrant-calling-convention)).
Exceptions propagate unchanged in both directions
([`README.md` § 5](README.md#5-exception-propagation)): a host method
that throws unwinds through the package to the originating call site,
and a package runtime guard surfaces as an unchecked Java exception.
Arguments are evaluated call-by-value in declaration order
([`README.md` § 9](README.md#9-call-by-value-evaluation-order)).

## FFI surface

Host values follow the shared
[declared-type responsibility](README.md#11-host-values-satisfy-their-declared-types).

### Host-type bindings

The public type of each nullary `host type` is its exact package-root type
parameter, selected by the host. A role determines only the canonical private
body type accepted and returned by that declaration's adapters:

| role | private adapter body type |
| --- | --- |
| `str` | `String` |
| `bool` | `Boolean` |
| `i8` / `i16` / `i32` / `i64` | `Byte` / `Short` / `Integer` / `Long` |
| `u8` / `u16` / `u32` | `Short` / `Integer` / `Long` |
| `u64` / `i128` / `u128` | `java.math.BigInteger` |
| `f32` / `f64` | `Float` / `Double` |

Roleless and parameterized host declarations have no role adapters; their
values retain the exact selected type or declaration-owned storage. None of
these body types collapses the declaration-keyed public types: the host may
select one Java type for several declarations or different Java types for
declarations sharing a role.

A lexical literal can select an exact host-type declaration only when its
category is admitted by that declaration's role. An explicit literal annotation
or concrete local context chooses the exact declaration.
Selection does not change the literal's category. A
roleless host type therefore has no matching lexical literal. After this
compile-time check, Java constructs the value through that declaration's
existing role-shaped private body type and exact adapter pair.
The constructor preserves the shared [checked numeric value](../language.md#literals).
In particular, an `f32` payload already denotes its binary32 value exactly
when the private Java conversion narrows it from `double` to `float`.

### Structural and nominal types

These values follow the shared
[unchanged-data rule](README.md#10-shared-data-stays-unchanged). Record
shells do not remove that obligation for nested referenced Kio data; opaque
host state retains its declared operations.

Compound values use these canonical types in `Shapes.java`, in package bodies
as well as at the public boundary:

- A **product** `A & B` is `Shapes.Product<A, B>`, a record with `left()`
  and `right()` accessors. A longer right-associated product uses nested
  binary products; an explicitly left-nested product retains that nesting.

  Each [right-spine width](README.md#the-right-spine-walk) `N` above two in
  a public product or product alias supplies a static `Product.asTupleN(value)`
  and a nested `Product.TupleN` record. For example, `Product.asTuple3`
  accepts `Product<A, Product<B, C>>`. Its record has typed accessors
  `item1()`, `item2()` and `item3()`. A product in the first slot or
  the remaining tail stays intact. Nominal fields keep their exact carriers.
  The static `Product.of(a, b, c)` factory returns the canonical product.
  Separate declaration parameters alone do not add product operations.

  Each record has one component per field up to the 254-reference
  constructor limit. Wider records have 253 individual components and
  the remaining product as `rest`, with typed `itemN()` accessors for
  every remaining position. A static factory takes up to 255 references.
  All widths above 255 share the 255-argument overload and pass the
  remaining product as the final argument. A live width keeps any
  shared factory live.

  A public product alias with at least one named component on its right
  spine owns a view under its source module in `Shapes`. For example, `Contact.of(name, email)` returns the exact canonical
  product, and `new Contact<>(product).email()` reads a named field. Direct factory parameters use the same Java names as their field accessors, in source order. Each
  field accepts its payload when construction is public and accepts its
  carrier otherwise. Reading a field uses its public projector when available
  and returns its carrier otherwise. An existential field uses the same
  hidden type parameters or CPS projector as its declaration. A row with more
  than 255 fields takes the first 254 named inputs and the remaining canonical
  product tail in its static factory. All named fields remain readable.
- A **sum** `A | B` is `Shapes.Sum<A, B>`, a sealed interface implemented by
  `Shapes.Left<A, B>` and `Shapes.Right<A, B>`. Both variants retain both
  type indices and expose their selected payload through `value()`. Longer
  sums retain the same binary nesting as their Kio type.
- A **function value** `A -> R` is `Shapes.Fn1<A, R>`, whose `apply`
  method takes exactly one domain value. Unit is explicit at this stage:
  `. -> .` is `Fn1<Shapes.Unit, Shapes.Unit>`.
- The canonical **unit** is the empty record `Shapes.Unit`. A named
  declaration returning Unit uses Java `void`; that method view does not
  alter first-class function values.
- A **first-class forall** has one generic `advance()` method for exactly
  one binder. Its result is the precise remaining callable or value type.
  Consecutive binders therefore require consecutive advances. Java lambdas
  cannot implement generic abstract methods; a host supplies an anonymous
  class or another implementation of the generated interface. A type-stage
  effect runs when that advance occurs, not when a later function is called.
  A function's declaration-head binders become Java method type parameters in
  source order. Live and retained function signatures use [checked declaration names](README.md#source-derived-public-names) in Java
  word casing, as in `<Payload> Payload id(Payload value)`. A collision with
  an enclosing host type parameter, a required Java name or another binder
  adds underscores without displacing another available source name. Java
  reflection exposes the allocated spelling. Anonymous stages use canonical
  binder names.
- A nullary **newtype** uses its exact declaration-owned class, such as
  `Shapes.Api.Token`. Its public operations and a parameterized
  declaration's marker follow [§ Package API](#package-api).
- **Bottom** is `Void`. A **type alias** uses its expansion without adding a
  carrier or changing its surrounding source-parameter group.

These types satisfy the shared
[generic substitution and opaque-constructor law](README.md#generic-substitution-and-opaque-constructors).
A concrete occurrence and its generic substitution use the same native index
and value realization; an opaque host container does not need to expose,
traverse or convert its payload.

Callable parameters follow the shared [source-parameter grouping
contract](README.md#function-type-ffi-canonicalization): each declared value parameter is
one Java parameter, with leading declaration groups compacted into the method.
Thus `first(x: A, y: B)` takes two arguments while `second(pair: A & B)` takes
one product value, even though their Kio types are equal. Type aliases expand
inside their existing parameter. A returned function stays a returned callable;
its domain is not appended to the declaration's method parameters. A declared
Unit parameter is omitted in this named-method view; a generic parameter later
instantiated with Unit still takes a `Shapes.Unit` value. First-class function
values always take their one domain value, including Unit.

An exported or host instance method with at most 254 native reference
parameters exposes those groups directly. A wider method takes one
method-specific argument object. For example, `select` takes a
`Shapes.SelectArguments`. Two methods with equal layouts have distinct
argument classes. The class has typed accessors and a nested `Builder`
with one setter per prepared semantic key. Setters return the builder,
and `build()` takes a snapshot. The wrapper uses the paired execution
layout to pass those slots to the interpreter. Ordinary product values
and first-class functions keep their usual representations.

Each distinct boxed Java slot type in the declaration contributes a type
argument at its first occurrence. Two independent type variables remain
distinct even if the adapter erases both to `Object`. The class provides
a static `builder()`. For an export, its receiver also supplies a builder
method such as `selectArguments()`. This method uses the receiver's type
arguments and declares the same method type parameters as the export.

The class and builder method prefer the upper and lower camel case forms
of the source name respectively, followed by `Arguments`. Both are generated
claims in their own [native scopes](README.md#public-name-allocation).
If the class name is taken, try prefixing the enclosing module's last
component in upper camel case before applying the usual disambiguation.
Count the complete `Shapes$<name>$Builder.class` filename against the
255-byte limit. An overlong preferred name becomes `Arguments` followed
by the 16-digit FNV-1a-64 digest of `arguments:<side>:<module>:<name>`,
with `host` or `export` as the side and slash-separated module components.
The shortened name participates in the same allocation.

## Higher-kinded types

The public index of every application is unary:
`F[A]` is `Shapes.Apply1<F, A>`, and `F[A][ B]` is
`Shapes.Apply1<Shapes.Apply1<F, A>, B>`. A partial and a saturated nominal
application use this same rule. The exact constructor marker is the
declaration-owned interface, such as `Shapes.Api.Box`.
Newtype markers carry the package-root host selections used by their
declaration; host-type markers need no such arguments.

`Apply1` exposes no general raw constructor or payload accessor. Ordinary
newtype members provide precisely the [operations their visibility permits](README.md#public-newtype-capabilities).
A host declaration's own nested `Storage` helper can store and
retrieve host-owned storage at its exact application index; it cannot rebrand
another declaration or project a newtype. Passing a value through abstract
`T` or `F[A]` preserves that value without structural traversal.

First-class polymorphic values retain one `advance()` per binder even under
an opaque constructor. Generated interfaces factor the binder-dependent
shape from independent captured type arguments, so specializing a captured
type does not change the interface's nominal identity. The private erased
body stores instances of these same interfaces. It does not substitute a
different callable representation when constructing or projecting a newtype.
No public host call receives runtime type arguments or representation
witnesses. See the shared
[polymorphic-newtype payload contract](README.md#polymorphic-newtype-payloads).

## Item naming

See [public-name allocation](README.md#public-name-allocation) for the shared
history and collision rules.

At the package surface, a root module and ordinary function/member leaves use
[shared word casing](README.md#source-derived-public-names) (`do_work` → `doWork`,
`Native_token` → `NativeToken`). A Java keyword is unavailable as a field,
method or provider getter. Allocate trailing underscores in the same
namespace as other members. For example, `native` becomes `native_`. If
`native_` first appears in the same version, it keeps its spelling and
`native` becomes `native__`. A sealed `native_` keeps its earlier owner.
Module fields share the Java field namespace at each level.
Sealed signature history preserves prior allocations. Among new claims, modules
receive their preferred spelling first. A collision adds trailing underscores
until the field name is available. The root field for module `java` first tries
`java_` to preserve access to Java's package qualifier. A function named `java`
uses the method `java()`.

Exported methods and provider methods each use their own Java method
namespace. A method cannot take the signature of a method inherited from
`java.lang.Object`, even when Java permits an override. Compare the name
and erased parameter types after unit parameters have been omitted and
wide argument lists have been grouped. A conflicting method tries trailing
underscores under the shared allocation rules. For example, `wait()` becomes
`wait_()`. If a sibling already owns `wait_()`, the next candidate is
`wait__()`. An overload such as `getClass(T value)` keeps its name.
Recheck legality at each sealed signature change. A surviving method keeps
its spelling while it remains legal.

Declaration-owned types follow their source modules under `Shapes`.
For example, `contacts.Contact_id` has the preferred name
`Shapes.Contacts.ContactId`. Module holder classes use title word casing.
Type leaves use source word casing. Each emitted holder contains at least
one emitted declaration, directly or under a nested holder. A nullary newtype
owns its carrier class, and a parameterized host type or newtype owns its
constructor-marker interface. A retained nullary host type owns an inert
interface. Live nullary host types remain package-root parameters.

Holder, type and structural support names that share a Java class scope use
ASCII case-folded filename comparison. Earlier sealed allocations retain
their spelling. For new claims within a version, source modules have priority,
followed by source types and then generated support. For example, when module
`product` and canonical product support first appear together,
`Shapes.Product.Pair` names the source type and `Shapes.Product_` names the
structural product. If structural support already owned `Product`, those
spellings are `Shapes.Product_.Pair` and `Shapes.Product`. Retired compatible
types keep their names. For example, a removed callback can retain a nominal
`Shapes.Records.Former` while a newer product alias at the same source name
provides its view at `Shapes.Records.Former_`. The callback still uses the
original nominal class. Withdrawal followed by reintroduction starts another
allocation episode. An enclosing class name, including `Shapes`, is unavailable
to its nested declarations. Reserve enclosing names before assigning
fallbacks. When modules `shapes` and `shapes_` first appear together,
`shapes_` gets `Shapes.Shapes_` and `shapes` gets `Shapes.Shapes__`.
If `shapes` already owned `Shapes.Shapes_`, it keeps that name.
Apply the same rule to type leaves and export namespaces.

A parameterized host type owns a nested `Storage`
helper, spelled `KioStorage` if `Storage` repeats an enclosing type. When that
alternative also repeats an enclosing type, trailing underscores distinguish it.

The complete nominal classfile basename fits within 255 ASCII bytes, counting
`Shapes$`, all nested-class separators, `.class` and the actual nested storage
helper, when present. A leaf exceeding the limit keeps its owner and uses its
longest legal fitting prefix. Competing names receive distinct available
spellings within this budget. If the owner cannot accommodate a legal leaf,
the declaration uses `Shapes.KioNominal_<role>_H<digest>`, where the role is
`Host`, `Newtype` or `Row` and the digest is the 16-digit lowercase FNV-1a-64 hash
of `<role>:<source-module-path>/<source-type-name>`. A collision between
these full-identity digests is rejected.

Each export module owns a public static nested class in its parent
namespace. Use Java class casing for each component (`my_api` becomes
`MyApi`). Allocate siblings together, preserving earlier signature claims.
Append underscores to avoid enclosing and support names and case-insensitive
classfile collisions. This allocation is separate from the case-sensitive
field names.

When nesting would exceed 255 ASCII bytes for a classfile name, place the
class directly under the handle as `Module<digest>`. The digest is the
16-digit FNV-1a-64 digest of `java-namespace:` followed by the source
module path with slash separators. Children nest under that shortened
class. A collision between complete classfile names after case folding
is rejected. A namespace that makes its own package component
or branded `.java` or `.class` filename exceed this limit is rejected. The
limit also applies to the Maven JAR filename formed from the artifact ID.

A first-class `forall` has one canonical Java interface for its normalized
binder-dependent shape. Captured subtrees become interface type arguments in
occurrence order, retaining their kinds and multiplicity. All equal shapes use
the exact same interface, including under invariant host type arguments. Type
binder names and the names of individual use sites do not affect type equality.

Public callback interfaces live under `Shapes.Callbacks`. This generated
holder participates in ordinary classfile name allocation when at least one
public callback needs it. If occupied, the holder tries `Callbacks_`, then
`Callbacks_2` and successive ordinals, leaving room for its nested classfiles.
A new shape with one source context takes its
declaration name and the role of the occurrence. For example, a function
`relay(value: [A] A -> A)` can supply `Shapes.Callbacks.RelayValue`. The
result role is `Result`. An unnamed or underscore-prefixed parameter uses `Input`, `Input2`, and
successive one-based positions. A newtype uses `Payload` for its constructor
input and ordinary projector result, and `Opening` for an existential
projector. Successive type selections append `Stage2`, `Stage3`, and so on.
Function domains and results append `Input` and `Result`; binary product
fields and sum arms append `Field1`, `Field2`, `Arm1`, and `Arm2`.
Type-application children use `Constructor` and one-based `TypeArgN`.

When several distinct contexts first expose an equal shape together, it
gets the shared name `Result` if every occurrence is a result, `Payload`
if all are nominal payloads, and `Callback` otherwise. Distinct shapes competing
for the same classfile name follow ordinary public-name allocation.
A sealed name remains assigned while any live or compatible retained public
signature reaches the shape, including when the source that first named it
retires. Withdrawal of the last public use releases the spelling.
The interface takes a fitting prefix when its complete classfile name exceeds
the native 255-byte limit. Body-only stage interfaces are package-private.

## Worked example

`greeter.pkg.kio`:

```kio
pkg greeter;

build {
  cache "out/.kio-cache/";

  target java {
    out "out/java/";
  }
}

bridge {
  greeter;
  greeter/**;
}
```

`greeter.kio` declares the host capability; `greeter/main.kio` exports
`main`:

```kio
mod greeter;

host type String role(str);

host fn print(p0: String);
```

```kio
mod greeter/main;

import greeter {type String; fn print}

pub fn main() { print("hello from kio\n") }
```

Java host:

```java
import greeter.Greeter;
import greeter.GreeterHost;

final class Stdout implements GreeterHost<String>, GreeterHost.Greeter<String> {
  @Override public GreeterHost.Greeter<String> greeter() { return this; }
  @Override public String stringFromKio(String value) {
    return value;
  }

  @Override public String stringToKio(String value) {
    return value;
  }

  @Override public void print(String text) {
    System.out.print(text);
  }
}

public final class Main {
  public static void main(String[] args) {
    Greeter<String> pkg = Greeter.create(new Stdout());
    pkg.greeter.main.main();
  }
}
```

```sh
javac -parameters -d classes out/java/src/main/java/greeter/*.java Main.java
java -cp classes Main
```

Running the host prints:

```text
hello from kio
```

See [`README.md`](README.md) for cross-cutting rules shared by every
backend.
