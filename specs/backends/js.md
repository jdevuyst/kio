# JavaScript backend

**Host API stability:** `evolving`

Status policy: [`README.md` § Host API stability](README.md#host-api-stability).

**Family:** `dynamic` (see [`README.md` § Language families](README.md#language-families)).

The `"js"` build target ([`specs/package.md` § Build target files](../package.md#build-target-files))
emits JavaScript. This page describes the surface the host must call against.

## Language version

The generation baseline is `es2020`; see
[baseline selection](../package.md#per-target-keys).

Emitted code targets **ECMAScript 2020**, packaged as an ES module. The two
gating features are **module syntax** (`export function …`) and `BigInt`
literal syntax (`42n`, emitted for any ≥64-bit integer literal in source).
All other constructs are ES2015 (arrow functions, `const` / `let`, template
literals).

In runtime terms that means Node 14+, Deno, Bun, and all evergreen browsers
from 2020 onward.

## Output layout

Source mode omits `package.json`. The host supplies ES module loading
and any mapping for a bare package import. The JavaScript entry point is unchanged.

The following layout describes the default [package mode](../package.md#per-target-keys).

For a package named `<pkg>` whose `<pkg>.pkg.kio` carries a build block

```kio
build {
  cache "out/.kio-cache/";

  target js {
    out "out/js/";
  }
}
```

`kio build js` writes under the `out` directory:

- `<stem>.js` is the package's ES module. It exports the `create` factory
  and [tuple views](#tuple-views) for the product widths the package exposes.
- `package.json` declares a private local npm package, with ES-module
  type, version `0.0.0`, and an export pointing to `<stem>.js`.

The file stem defaults to Kio `pkg`. A Windows device name such as `con`
takes a trailing underscore in the file stem and in the default npm name.

The npm dependency name defaults to `<pkg>` with leading underscores
removed, since npm rejects a leading underscore in an unscoped package
name. If this gives the reserved npm name `node_modules`, the default is
`node-modules`. For example, `pkg _my_app_` produces the npm name
`my_app_` and the relative entry `_my_app_.js`.

Set `naming { package "@acme/greeter" }` to choose an explicit local npm
package name. Its spelling must be valid in npm. This setting changes the
bare import after installation. Relative imports keep `<stem>.js`, and both
forms expose `create`. Node resolves the bare specifier `fs` to its built-in
module. A generated package named `fs` can be loaded by relative path or
installed under a distinct npm name. For an explicit npm name whose leaf is a Windows
device name, Kio warns about the install directory. A host can install
the dependency under an npm alias. See [target naming keys](../package.md#per-target-keys).

### Boundary documentation

The [shared documentation contract](README.md#doc-comments-on-the-emitted-surface) renders
Markdown JSDoc on exported-function and public-newtype object properties.
The public factory explains whether to pass a host object and lists every
required function with its allocated path and parameter names. It includes
the authored documentation for host members, package functions and newtypes.
Erased host types have no JavaScript declaration slot.

The factory returns its fresh, null-prototype package object with the
property structure and function signatures visible to JavaScript editors.
Named wrappers use the same word-cased parameter labels as the TypeScript
declarations. Reserve legal labels first. A repeated or restricted label
takes trailing underscores until free. An anonymous label or one that
still cannot form a legal wrapper parameter takes `p` and its zero-based
public position, with underscores appended as needed. Single-argument
constructors take `payload` and single-argument projectors take `value`.
Labels do not change call grouping. A package function returning a product
of width three or more names its `asTupleN` helper in the property JSDoc.
For a host function returning such a product, the factory's host record
names the corresponding `fromTupleN` helper.

JSDoc framing writes `*/` as `*\/` and every `@` as `\@`, including in code.
These visible escapes prevent comment termination and native tags. No
documentation-only typedefs, globals, or executable wrappers are generated.

## Loading the package

A host that wants to call into the package performs three steps in order.

### 1. Import the factory

```js
import { create } from './out/js/<stem>.js';
```

Importing the module writes no globals and performs no I/O. Calling
`create` synchronously reads the providers and functions from the host
record. These property reads can invoke host getters.

### 2. Build the host record

The host argument is a plain JS object that supplies one callable per
`host fn` the bridged modules declare. Source module components form nested
objects: `foo/bar` uses `host.foo.bar`, while `foo_bar` uses `host.fooBar`.
Each owner allocates child modules and host functions together using the shared
public-name history rule. Callable leaves use word casing (`do_work` becomes
`doWork`). A `host fn print` in module `app` is supplied as `host.app.print`.
`host type` declarations are erased at runtime and require nothing of the host.

```js
const host = {
  app: {
    // one property per `host fn` declared in module `app`
    print: (s) => { process.stdout.write(s); return null; },
  },
  // … one nested object per module that declares host fns
};
```

### 3. Instantiate and invoke

```js
const pkg = create(host);
pkg.app.main.main();
```

`create(host)` checks that required host items are present, copies the items it
cares about into a frozen internal record, evaluates the package's modules
in dependency order, and returns the package's exposed surface as a plain
record. Module segments and public newtype handles use their word-cased source
names, subject to [public-name allocation](README.md#public-name-allocation)
when entries share an object. An export `main`
from module `app/main` is therefore reached as
`pkg.app.main.main`.

```js
// app/main.kio declares `pub fn main() -> .;`, module app/main is bridged
pkg.app.main.main();
```

Exporting a public type exposes that type's pub members atomically
(see [`specs/package.md`](../package.md#package-file));
members are reachable under the type's module namespace through its
word-cased type selector.

## Host record contract

This realizes the shared [host-trait descriptor contract](README.md#8-host-trait-descriptor).

The host record's shape mirrors the bridged modules' `host fn` surface: one
nested object per module that declares host fns, and one property on that
object per `host fn`. Nothing else is required — there are no implicit
per-role operations (no built-in `add_i32`, no `int_to_string`, no `panic`),
no allocator hook, no ambient runtime. If a package wants something from its
host, a module must declare it with a `host fn`; the host then supplies
exactly that.

For each `host fn <name>(p0: <args...>) -> <ret>;` declared in module `<m>`
(whose allocated owner path is `<NS>`), let `<name>` below denote its
allocated host leaf:

- `host.<NS>.<name>` is a JS function called synchronously with positional
  arguments. Its JavaScript receiver is the provider object at `host.<NS>`.
- Argument and return types follow the FFI value layout below.
- The host is responsible for honoring the item's declared semantics; the type system commits to type and arity, not to behavior.

`host type` declarations carry no runtime obligation — types are erased at
runtime. A `role(...)` annotation on a host type governs literal admission,
checked numeric values, and their encoding at the FFI boundary (see
below); it does not require the host to install any functions and does
not create a canonical JS-side type object.

**Construction-time completeness.** The `create` factory looks up
every declared `host fn` on its module provider using ordinary JavaScript
property access, including inherited properties. An undefined lookup throws
`Error("missing host item: <NS>.<name>")`. By default a present
non-callable value raises a JavaScript `TypeError` when the package first
calls it. With `runtime_checks host_boundary`, `create` throws a
`TypeError` immediately if `typeof` the value is not `"function"`.
The host may supply extra properties for forward compatibility.

**Isolation.** The factory resolves each provider and acquires each declared
function once during creation. The package keeps those functions and their
providers in its internal frozen record. Replacing a function property or
replacing a provider on `host` after creation leaves existing package calls
bound to the acquired function and provider. Methods can observe changes to
the provider's own state through JavaScript's ordinary `this` rules.

## Deprecated host items

This section instantiates the cross-backend removal-side idiom in
[`README.md` § Deprecated host items](README.md#deprecated-host-items) for JS.

The JS backend is **removal-tolerant**. The factory reads only current
host functions. An existing host can keep supplying a removed function
without affecting construction or dispatch. Host types impose no runtime
requirements. Adding a host function requires supplying the new function
or `create` throws `Error("missing host item: <NS>.<name>")`.

A retained host signature can keep a [tuple view](#tuple-views)
available. A signature omitted under the
[incompatible-epoch rule](README.md#incompatible-retained-declaration-epochs)
does not contribute a width. These helpers use no host functions. When
only retained signatures use a width, its two helpers carry `@deprecated` JSDoc in both
the JS module and the [TypeScript declarations](ts.md#tuple-views).
A live use keeps both helpers current.

## Boundary semantics

This backend inherits the cross-cutting properties enumerated in
[`README.md`](README.md) — synchronous calling, type erasure,
FFI additivity, package isolation, exception propagation,
well-foundedness inheritance, behavioral additivity. The notes
below cover only the JS-specific instantiations and details.

**Facade topology and execution provenance.** Under the shared
[`README.md` rule](README.md#facade-topology-and-execution-provenance), the JS
facade and host record use the current callable declarations only. A removed
host function contributes neither a facade property nor a package dispatch
entry; an extra property left on the host object remains host-owned data that
the package never reads. One package-complete preparation fixes every live
`host fn`, exported function, and public-newtype member together with its
source-parameter execution layout. JS keeps one public object argument for a
source parameter whose direct type is a product; declaration
value groups are still flattened into one public call. A directly written
canonical Unit domain is nullary. When substitution changes an existing
non-Unit source slot to Unit, that slot instead remains one explicit `null`
argument. Nominals are
routed by their exact declaring module and type name from that same
preparation; adding an unrelated same-leaf declaration cannot change an
existing adapter.
`!` remains an impossible facade slot, so a product or sum containing `!`
still receives its ordinary structural JS conversion rather than becoming an
opaque compile-time value. These rules change only generated adapters: host
types and their type arguments remain dynamically represented, with no exact
host-binding syntax added to JavaScript.

**Synchronous calling.** A host that calls `pkg.x()` blocks until
`x` returns, and package code that calls `__host__.y()` blocks until
`y` returns. The package runs on whichever thread invoked it,
inheriting JS's single-threaded-per-realm model. Across re-entrant
calls the package retains no globally-mutable state — only the
frozen host record (built at factory-call time) and the
lexically-scoped module closures.

**Type erasure.** A `fn run[A](cfg: Config[A]) -> A`
lowers to the `run(cfg)` method under its module namespace; a
`host fn` declared with a rank-N
parameter type (`f: [T] T -> T`) receives only the value
argument. A first-class polymorphic value exposes one nullary `.advance()`
per quantified binder. Advancing performs that stage's computation and returns
the next value; transporting the value does not enter any stage.
No runtime type argument is passed.

**Exception propagation.** A `host fn` that throws propagates its
exception unchanged: it unwinds through the Kio call stack and
emerges from the originating `pkg.x()` invocation. The package wraps
no host call in `try`/`catch`. Symmetrically, a `pkg.x()` call that
itself throws (most commonly the `__absurd__` runtime guard described
under § Carve-outs, or a `host fn` the package invoked) unwinds through
the host call stack the same way. Hosts that need to isolate package
failures wrap their `pkg.x()` calls in `try`/`catch` themselves.

**Value identity and lifetime.** FFI-shape values produced by package
calls (the binary structural objects — see §
FFI surface > Structural and nominal types) have no specified
reference identity: two calls that happen to produce
structurally-equal values may return distinct JS objects. Hosts may compare them
with deep-equal helpers (`lodash.isEqual` / JSON-shape comparison)
since the JS shape is a public contract; identity equality (`===`,
`Object.is`) has no preservation guarantee across calls. Structural values follow
[shared data stays unchanged](README.md#10-shared-data-stays-unchanged),
including when a value escapes through a retained closure.
Atomic referenced children remain references: an erased type variable or opaque
host-constructor application instead retains its reference, as do roleless
host values. The frozen host record is captured at construction; closures and
nominal handles may retain their values. Nominal-handle storage is weakly keyed, so the
storage does not keep the handle alive and its payload becomes
collectible with the handle.

## FFI surface

Host values follow the shared
[declared-type responsibility](README.md#11-host-values-satisfy-their-declared-types).

How values cross the JS boundary, in three categories. Atomic
role-typed values flow as JS-native primitives. Structural values flow as
**plain JS objects** with binary structural keys. Newtypes use explicit nominal
wrappers or declaration-specific handles under the visibility, existential,
and recursion rules in § Structural and nominal types below. A small set of carve-outs
(unit, function values, bottom) flow as JS-native by design.

### Atomic types (governed by `role`)

A `role(...)` annotation on a `host type` makes that type a receiver for
source-level literal tokens whose shape its role admits (see
[`specs/language.md` § Literals](../language.md#literals)). At the JS
boundary, the JS backend represents host types carrying these roles with the
following value shapes. These FFI requirements also apply to host-supplied
values; Kio checks source literal bounds and rounding under the shared
[literal contract](../language.md#literals).

| Role                       | JS shape                                        |
| -------------------------- | ----------------------------------------------- |
| `role(str)`                | JS `string`                                     |
| `role(bool)`               | JS `boolean` (`true` / `false`)                 |
| `role(i8)` … `role(i32)`   | JS `Number` (integer, in this backend's range) |
| `role(u8)` … `role(u32)`   | JS `Number` (non-negative integer)              |
| `role(i64)`, `role(i128)`  | JS `BigInt` (signed, two's-complement at width) |
| `role(u64)`, `role(u128)`  | JS `BigInt` (non-negative)                      |
| `role(f32)`, `role(f64)`   | JS `Number`                                     |

An `f32` literal is represented by its exact binary32 value widened to
`Number`, including signed zero and subnormals; source decimal spelling
does not cause an independent binary64 rounding decision.

`Number` and `BigInt` are not interchangeable in JS arithmetic — `1 + 1n`
throws `TypeError` — so a `host fn` that takes a `role(i64)` argument
must accept a `BigInt` literal (`42n`), not a plain `Number` (`42`).

**Out-of-range and non-integer inputs.** A host that hands a value
outside this backend's range for the declared role — e.g., `1.5` for a
`role(i32)` slot, `2n ** 64n` for `role(u64)`, or `NaN` for `role(f64)` — gets implementation-defined
package behavior by default. The host supplies values within range.
With [`runtime_checks host_boundary`](README.md#checked-host-calls), role checks distinguish
`Number` from `BigInt`, enforce signedness and integer width, and require
finite floating-point values within the range of the declared role.
The runtime also checks `null` for unit, the absence of a normal result for
bottom, product fields, exactly one sum alternative, callable stages, visible
nominal payloads and the owning store of opaque handles. It does not coerce
values or inspect an opaque handle's payload.

**String surface.** A `role(str)` JS string may contain any code point,
including lone surrogates and code points outside the BMP — the
`string` type imposes no restrictions and the package preserves
whatever it receives. Source-level string literals inside the package
are restricted to the escape grammar in [`specs/language.md`](../language.md#literals)
(BMP-only `\uXXXX`); values flowing in from host calls, projections,
or package returns are unrestricted.

### Non-atomic host types

A `host type Foo;` declaration without a `role(...)` annotation —
"non-atomic" because there is no primitive role to pass through to
— surfaces in JS as a **plain reference**. The host picks any JS
value of its choosing to represent `Foo`-typed values; the package
threads those references unchanged through any `Foo`-typed
argument, return, or compound-position slot.

JS's dynamic typing means the backend has nothing to bookkeep here.
A `host type Foo;` adds no entry to the host record (in contrast
to a `host fn`, which requires a named property on the host object):
the host's representation is whatever the host's `host fn`
implementations produce and accept. There is no constructor, no
shape declaration, no per-type slot to wire up.

Polymorphic non-atomic host types (`host type Array[T];`) flow
identically: the host's representation handles every instantiation,
and the type-parameter is erased to its host-chosen reference
identity.

The host's only obligation is **consistency across calls**. A
`Foo`-typed value the package returns to the host and later
receives back must be accepted as the same reference; identity
or equality bookkeeping happens on the host side, not inside the
package.

### Structural and nominal types

Values of structural type (built from `&`, `|`) cross the FFI as **plain JS
objects**. A nonexistential `newtype` uses a structural wrapper when
both its constructor and projector are public and its payload-visible graph
has no uncut recursive cycle. If either member is hidden, a
structural payload object would expose the missing operation implicitly: a
host could construct the nominal by passing the object in, or project it by
reading the object on the way out. Such a newtype therefore uses an opaque
nominal handle instead. These rules use the lowered declaration and its exact
payload dependencies, independent of the source declaration grouping.

The shape is compositional over the resolved type. Each binary constructor
retains the complete representations of its children, including an abstract
child that later becomes a product, sum, nominal, or callable:

- `()` (unit) — JS `null`.
- `!` (bottom) — has no inhabitants; never crosses the boundary.
- A `role(...)` type — its JS-native shape per the role table
  above.
- A function type — a callable value with one domain argument (see § Carve-outs).
- A type variable (`[A]`-quantified) — passes through whatever the
  host hands in, without inspecting, copying, or reindexing it.
- A nonexistential `newtype` with payload `X`, both members public, and no
  uncut payload-visible cycle — a JS object
  `{ [k]: shape(X) }` where `[k]` is the newtype's FFI key (its type name)
  per § FFI keys for newtype slots below. A nominal `F` introduced by
  `type { F: X; }` uses this shape.
- A public `newtype` with fewer than two public members, an existential, or an
  uncut payload-visible cycle — a frozen,
  null-prototype nominal handle with no payload property. The loaded artifact
  keeps the payload in private weak storage keyed by the exact declaring
  `(module, type name)` identity. Instances of that artifact can exchange
  handles when their host type representations are compatible, following
  [package isolation](README.md#4-package-isolation). Opening the payload
  requires the artifact and declaration that minted the handle; their authorized access
  operation throws `TypeError` for an invalid handle. Merely passing or
  storing a handle does not promise this check. The host may retain and shuttle a handle but
  cannot inspect its payload. This is an atomic leaf when nested in a product,
  sum, function, or another payload: enclosing conversion never descends into
  the hidden payload.
- A product type `(A & B)` — `{_0: shape(A), _1: shape(B)}`.
- A sum type `(A | B)` — `{_0: shape(A)}` or `{_1: shape(B)}`, with
  **exactly one** key set.

The shared [semantic right-spine walk](README.md#the-right-spine-walk) does
not flatten this value representation. `((A & B) & C)` flows as
`{_0: shape(A & B), _1: shape(C)}` (left-nested, two slots);
`(A & (B & C))` flows as `{_0: shape(A), _1: {_0: shape(B), _1: shape(C)}}`.
The same representation is used when the value is stored in or extracted
from an opaque host container through a generic parameter; no traversal of
the container is implied.

**Recursive payload-visible newtypes.** A newtype whose constructor and
projector are both public and whose payload transitively reaches
itself without crossing an atomic carrier — directly (`List : . | (I32 & List)`)
or through a chain of payload-visible newtypes — has no finite structural shape. Such a
value crosses the boundary as a declaration-specific nominal handle,
*not* a `{ [k]: shape(X) }` object: the host receives an opaque
carrier it round-trips through the package's own constructors /
projectors and must not introspect. A member-hidden newtype already uses its
nominal handle regardless of recursion and cuts traversal of the payload-visible
graph. For example, a both-public nonexistential `Root : Hidden[Root]` remains
a structural wrapper when `Hidden` has a hidden member: its child is an atomic
handle, so the cycle does not expand structurally.

#### Tuple views

For every product width `N` of at least three exposed by the prepared
boundary, the ES module exports `asTupleN(value)` and `fromTupleN(fields)`.
These functions are independent of the package instance. A function
named `as_tuple3` in module `api` still appears on `pkg.api.asTuple3`.

The width is the length of the [right spine](README.md#the-right-spine-walk)
of a product value. Count grouped arguments, results, nested function
domains, public alias bodies and visible newtype payloads, including
products inside other types. Separate arguments of a named function
do not by themselves expose a product of that width.

`asTuple3` reads two successive `_0` fields and the remaining `_1` tail
into a fresh three-element array. In general, `asTupleN` takes exactly
`N - 1` steps down the right spine. `fromTupleN` accepts an array of
exactly `N` elements or throws `TypeError`. It builds a fresh binary
product in the same order. Both operations preserve each component,
including a left-nested product, newtype wrapper, callback or product
supplied as the final type argument. Neither operation calls the host.

#### Named product aliases

A public alias in a bridged module whose expanded definition is a product
with at least one named slot has a namespace on the package handle.
Its selector follows [public name allocation](README.md#public-name-allocation). For an alias
`Contact = Name & Email`, `pkg.contacts.Contact.fromFields({ name, email })`
constructs the canonical contact and `pkg.contacts.Contact.fields(contact)`
returns its named field record.

The [named view](README.md#named-product-views) uses the ordered
[right spine](README.md#the-right-spine-walk) and
[3-step key fallback](README.md#3-step-key-fallback). A bare type name
uses lower camel case. A qualified key uses word-cased module components
separated by `/`, followed by `.` and the lower-camel-case type name.
Positional keys use `_0`, `_1`, and so on. A product in a left-hand slot
remains a single field.

Construction uses each field's direct public nominal constructor where available.
Without that member, the field supplies its canonical value. The named view
uses a field's direct public projector where available and otherwise returns its
canonical value. Existential fields use their canonical carrier in both
directions. The two operations preserve the canonical binary
carrier and use the same nominal values as the ordinary public members.

#### FFI keys for newtype slots

A visible newtype wrapper uses its word-cased type component
(`Native_token` → `NativeToken`). A nested newtype retains that whole wrapper;
it never replaces its enclosing product or sum's `_0`/`_1` selector. Display
keys do not grant access to a hidden payload or replace nominal identity.

Worked examples (assume `type { T1: I32; T2: Str; T3: I32; }`
declares nominal types `T1`, `T2`, `T3`;
`I32`, `Str` are role-typed host types):

| Kio type                                   | FFI shape                          |
| ------------------------------------------ | ---------------------------------- |
| `T1`                                       | `{T1: <i32>}`                      |
| `T1 & T2`                                  | `{_0: {T1: <i32>}, _1: {T2: <str>}}` |
| `(I32 & Str)` (no nominal fields)                  | `{_0: <i32>, _1: <str>}`           |
| `(T1 & Str)`                               | `{_0: {T1: <i32>}, _1: <str>}`      |
| `(T1 \| T2)`                               | `{_0: {T1: <i32>}}` or `{_1: {T2: <str>}}` |
| `(I32 \| Str)`                             | `{_0: <i32>}` or `{_1: <str>}`     |
| `F[I32] & F[Str]` (same parametric nominal)  | `{_0: {F: <i32>}, _1: {F: <str>}}` |

The host dispatches a sum value by checking which key is present:
`if ('_0' in v) … else if ('_1' in v) …`.

#### Conversion semantics

The package and host agree on the compositional shapes above. The
[generic substitution law](README.md#generic-substitution-and-opaque-constructors)
applies in both directions, including callbacks, returned values, and opaque
host-container storage. Concrete protection never guesses a shape from an
erased `T` or inspects an opaque `F[A]`.

**Equality.** Hosts may compare two FFI-shape values using a
deep-equality helper (`lodash.isEqual`, JSON-shape comparison,
recursive-walk-by-key). The JS shape is a public contract, so
structural equality is well-defined. Identity equality (`===`) is
*not* preserved across calls: two calls returning structurally-equal
values may return distinct JS objects.

**Mutation and aliasing.** The shared
[unchanged-data rule](README.md#10-shared-data-stays-unchanged) applies to these
objects and their nested Kio values, including callback arguments and results.
Fresh objects or independent snapshots are not promised. Abstract `T`, opaque
host applications, roleless references and sealed nominal handles remain
atomic; their contents are not inspected to derive a structural conversion.
Callable conversion still applies; nominal payload access retains its matching
owner requirement in both modes.

### Carve-outs

The following value interfaces are distinct from binary structural objects:

- **Unit `()`** is JS `null`. Construct and match as JS `null` directly; there's no construction wrapper because there's nothing to construct.
- **Function values** (`A -> R`) are plain JS functions, synchronously callable
  with exactly one complete domain value. Direct Unit therefore uses
  `callable(null)`, unlike a named direct-Unit declaration's nullary native view.
- **Polymorphic values** are objects exposing `advance()`. Each advance enters
  exactly one type stage and returns the next value. A host supplies an object
  with that method directly. Plain host functions supplied as named host-record
  entries retain their ordinary native calling interface.
- **Bottom `!`** has no JS value. A `fn` declared `-> !` is contractually obliged not to return normally — typically by throwing, calling `process.exit`, or looping indefinitely. A normal return from a `-> !` host fn is undefined behavior at the boundary: Kio code may have eliminated the value via the inline `__absurd__` lowering (which throws a runtime guard) or omitted handling for it entirely. A `!`-typed *return from package code* is unreachable in well-typed programs.

These carve-outs are stable across implementations.

## Package API

The value returned by `create(host)` exposes the bridged modules'
`pub` items under their declaring module path. Module segments, public newtype
handles and function leaves use word casing. Entries sharing an object follow
the [public-name allocation rule](README.md#public-name-allocation); source
modules win same-generation ties. A multi-value-group export's
record entry takes every group's parameters flat in one call — the wrapper
applies the internal curried layers group by group
([`README.md` § Function-type FFI canonicalization](README.md#function-type-ffi-canonicalization)). The shape is additive — future
kio versions may add new exports at the same level, and widening the bridge
globs sweeps in more modules — but hosts should consume only what their
package's bridged modules declare.

### Exports

One method (or property) per `pub fn`, plus one handle for each public newtype,
all under the declaring module's namespace. Preferred function leaf names match the Kio
declaration after word casing (`do_work` → `doWork`):

```js
// module app/main declares `pub fn main() -> .;`, module app/main is bridged
pkg.app.main.main();
```

Because exports keep their module namespace, two `pub fn main`s in different
bridged modules (`a/main` and `b/main`) are distinct entries
(`pkg.a.main.main` and `pkg.b.main.main`); there is no
leaf-name collision and no rename.

**Polymorphic exports.** Type arguments are erased at codegen, so a
polymorphic `pub fn` presents as a JS function taking only its value
parameters. Given a `pub fn id[T](x: T) -> T { id_impl[T](x) }` in module
`m`, a host calls

```js
pkg.m.id("hello");        // <t> is not passed; only the value argument
```

First-class polymorphic arguments and results instead retain their explicit
`advance()` protocol, without runtime type arguments (see § Boundary semantics).

**Type exports.** A `pub` type `Bar` in a bridged module `m` whose target is a
`newtype` exports the newtype's pub members atomically: members are
reachable as `pkg.m.Bar.<member>`. An alias has the runtime representation of
its expansion. [Named product aliases](#named-product-aliases) also
provide a namespace of field operations. Other aliases introduce no
property on the package handle.

### Public newtype namespaces

For each public newtype in a bridged module `m`, the package exposes a
namespace object `pkg.m.<Type>` whose properties are the
newtype's pub members (constructor and projector), under the declaring
module's namespace. The preferred selector uses word casing
(`Native_token` → `NativeToken`).
The boundary rule depends on the nominal declaration and its [member visibility](README.md#public-newtype-capabilities).

```kio
// module m
pub type { Counter: I32; }
```

```js
const c = pkg.m.Counter.mk(0);     // constructor: I32 → Counter
const n = pkg.m.Counter.get(c);   // projector:   Counter → I32
```

Public newtype members use the same boundary representation as `pub fn`
parameters and returns. `mk` accepts `shape(I32)` and returns
`shape(Counter)` (`{Counter: <i32>}`); `get` accepts that same
`shape(Counter)` and returns `shape(I32)`. A value built with
`pkg.m.Counter.mk` can therefore be passed directly to any
`Counter`-typed public function, and a `Counter` returned by such a function
can be passed directly to `pkg.m.Counter.get`. Payload products, sums,
functions, polymorphic binders, and existential projector continuations use
the same recursive conversion rules as every other public signature.

Only public members are properties of the host namespace. If exactly one
member is public, the namespace exposes that member and the nominal uses the
hidden handle representation from § Structural and nominal types. A
constructor-only namespace can mint handles but cannot inspect them; a
projector-only namespace can inspect package-produced handles but cannot mint
them. If neither member is public, the namespace is empty and handles can only
be obtained from and shuttled through other public functions. This preserves
the declaration's operation visibility at the host boundary; a structural
payload object also requires a nonexistential declaration without an uncut
payload-visible cycle.

## Higher-kinded types

JS public calls carry no runtime type arguments. Private protection plans and
staged callable carriers preserve the value contract without exposing type
evidence to the host. The cross-cutting scheme is documented at
[`backends/README.md` § Higher-kinded types](README.md#higher-kinded-types);
the per-backend realization is:

- A type-constructor application — `F[A]` for a kind-`*→*` binder, `Either[String]` for a partially-applied multi-arity newtype — retains its canonical value carrier. Applying a type does not add a runtime type object or inspect an opaque host value.
- An opaque host constructor is transported without inspection. Concrete Kio
  newtypes retain their declared wrapper or nominal handle; their constructors
  and projectors preserve that representation and operation visibility.

**Polymorphic newtype payloads.** The dictionary pattern (`pub type { Monad[*F]: [A][B](F[A] & (A -> F[B])) -> F[B]; }`) stores the same first-class staged value used elsewhere. Each binder is one explicit `advance()`; computation at that stage runs before the next stage is returned. With both members public it uses the ordinary visible wrapper; hiding either member selects the nominal handle rule. Construction, storage, and projection do not enter or compact its payload's stages. See the shared [polymorphic payload contract](README.md#polymorphic-newtype-payloads).

## Item naming

JS uses the [shared source-component word casing](README.md#source-derived-public-names):
`do_work` → `doWork`, `Native_token` → `NativeToken`, `_do_work_` → `_doWork_`.
An `<exact-component>` escapes remaining `_` as `_u` after word casing;
an `<exact-path>` additionally escapes `/` as `_s`.

Items appear on the host record (`host.<NS>.<name>`) and on the returned
package under their declaring module's namespace. Each host-input owner
allocates its child modules and functions together; each returned owner
separately allocates its modules, functions and newtype handles. Both use the
shared public-name history rule. JS reserved words (e.g. `class`, `delete`,
`new`) are permitted because these names appear at property-access positions.

## Worked example

Given a package `hello` with:

```kio
// hello.pkg.kio
pkg hello;

build {
  target js {
    out "out/js/";
    baseline es2020;
  };
}

bridge {
  hello;
  hello/**;
}
```

```kio
// hello.kio
mod hello;

host type String role(str);
host fn print(s: String);
```

```kio
// hello/main.kio
mod hello/main;

import hello {type String; fn print}

pub fn main() { print("hello\n"[String]) }
```

Run `kio build js` in the package directory. A Node host can then use
the generated module.

```js
import { create } from './out/js/hello.js';

const pkg = create({
  hello: {
    print: (s) => { process.stdout.write(s); return null; },
  },
});

pkg.hello.main.main();
// → writes "hello\n" to stdout
```

### Structural values in action

A package that exposes a fn whose argument and return type are
structural products lets the host build and unpack values directly as
binary JS objects:

```kio
// pair_swap.pkg.kio
pkg pair_swap;

build {
  target js {
    out "out/js/";
    baseline es2020;
  };
}

bridge {
  pair_swap;
  pair_swap/**;
}
```

```kio
// pair_swap.kio
mod pair_swap;

host type I32    role(i32);
host type String role(str);
```

```kio
// pair_swap/main.kio
mod pair_swap/main;

import __intrinsics__;
import pair_swap {type I32; type String}

pub fn pair_swap(p: (I32 & String)) -> (String & I32) {
  __pair__[String][I32](__snd__[I32][String](p), __fst__[I32][String](p))
}
```

```js
import { create } from './out/js/pair_swap.js';
const pkg = create({});

const p = { _0: 42, _1: "hello" };               // construct an (I32 & String)
const q = pkg.pairSwap.main.pairSwap(p); // (String & I32)
console.log(q._0, q._1);                         // "hello" 42
```

The host constructs and inspects values via the same binary shape on
both sides of the boundary. Keep the pair fields unchanged while either side
can still use them; construct a new pair for a changed value. Conversion does
not promise independent snapshots.

A package with nominal fields surfaces them in the FFI shape too. Given the
following in a bridged module `hello/main`:

```kio
pub type { Greeting: String; }

pub fn say_hello(g: Greeting) { print(Greeting.get(g)) }
```

```js
pkg.hello.main.sayHello({ Greeting: "hello\n" }); // nominal singleton
```

### Browser

A browser host loads it the same way:

```html
<script type="module">
  import { create } from './hello.js';
  const pkg = create({
    hello: {
      print: (s) => { document.body.append(s); return null; },
    },
  });
  pkg.hello.main.main();
</script>
```
