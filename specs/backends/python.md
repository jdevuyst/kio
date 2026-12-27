# Python backend

**Host API stability:** `evolving`

Status policy: [`README.md` § Host API stability](README.md#host-api-stability).

**Family:** `typed-dynamic` (see [`README.md` § Language families](README.md#language-families)).

> **Known host-source compatibility caveat.** Python omits every declaration
> retained only by sealed signature history. Existing host source that imports
> or annotates with one of those removed generated names must delete or replace
> that reference. See
> [§ History-only generated names are not source-stable on Python](#history-only-generated-names-are-not-source-stable-on-python).

The `"python"` build target ([`specs/package.md` § Build target files](../package.md#build-target-files))
emits a Python module. This page describes the surface the host calls.

## Language version

The generation baseline is `v3_10`; see
[baseline selection](../package.md#per-target-keys).

Emitted code targets **Python 3.10+**. The gating surface is ordinary modern
Python module loading plus standard-library `json`, `types`, and
`importlib` support; no third-party package is required.

## Output layout

Source mode omits `pyproject.toml`, `setup.py`, `MANIFEST.in` and
`kio-support.pth`. The entire `src/` tree remains, including the declaration
shards, both `py.typed` markers and the shared `kio_static` namespace. A
host installer must preserve independent ownership of each distribution's
contribution to that namespace.

The following layout describes the default [package mode](../package.md#per-target-keys).

For a package named `<pkg>` whose `<pkg>.pkg.kio` carries a build block

```kio
build {
  cache "out/.kio-cache/";

  target python {
    out "out/python/";
  }
}
```

`kio build python` writes under the `out` directory:

- `src/<ns>/__init__.py` — the invocable runtime module.
- `src/<ns>/__init__.pyi` and `src/<ns>/_kio_stub_<index>.pyi` — its public typed entry and private declaration shards.
- `src/<ns>/py.typed` and `src/kio_static/py.typed` — typing markers.
- `src/kio_static/*.pyi` — the complete shared static support closure.
- `pyproject.toml`, `setup.py`, `MANIFEST.in`, and `kio-support.pth` — the local Python distribution build metadata.

The runtime and stubs share the import namespace `<ns>`. The project uses setuptools
84.1.0 or newer at build time, has local version `0.0.0`, and requires the selected
Python baseline; it has no runtime dependency. Install the output directory
with `python -m pip install ./out/python` and reinstall after rebuilding. A
source distribution and wheel retain the same import and typing surface.
Ordinary pip build isolation requires its build dependency to be available.

Every installed distribution owns a separate physical support portion and a
path file; all portions contribute to the shared `kio_static` namespace. Removing
one distribution therefore does not remove another's support files. Matching
and disjoint definitions follow the [shared static type declaration contract](README.md#shared-static-type-declarations).
The `src` directory also retains the support namespace for direct source-path use.
The distribution name defaults to the Kio package name with internal
underscores replaced by hyphens and edge underscores removed. Set
`naming { distribution "acme-greeter" }` to select the distribution name.
Python packaging normalizes names for dependency resolution. If the
normalized default is a Windows device name, the distribution takes a
`-package` suffix. An explicit name of this kind produces a warning about
building the wheel from source on Windows. The author can build a wheel
on another platform for installation.

The import package `<ns>` defaults to the Kio package name. A Python keyword,
the entry module name `__main__`, or the reserved shared support name
`kio_static` takes a trailing underscore. A default Windows device name
also takes a trailing underscore, so `pkg con` gives `import con_` and
the distribution `con-package`. An explicit device name for the import
package produces a warning where its directory can be created and a path
error on Windows.
For example, `pkg class` gives `import class_` and keeps the distribution name
`class`.
Set `naming { package "billing" }` to select the import package.
The explicit name must match `[A-Za-z_][A-Za-z0-9_]*` and may not be a
Python hard keyword. The support directory reserves every ASCII capitalization of
`kio_static` for the import package, including on case-sensitive build hosts.
The import name determines both the
runtime and stub directory. The factory exported by that module is `create`.
For example, `pkg my_pkg` defaults to distribution `my-pkg` and import package
`my_pkg`. Both names can be set independently in the
[target's naming block](../package.md#per-target-keys).

An import package whose default name matches a CPython standard-library
root takes a trailing underscore. For example, `pkg calendar` gives
`import calendar_` and keeps the distribution name `calendar`. A regular
wheel installation can choose the standard module first. Kio uses the
union of the cross-platform root inventories in the following CPython
releases. The list includes platform-only names, such as Windows `winreg`,
so the default import spelling is the same on each platform.
[3.10.22](https://github.com/python/cpython/blob/v3.10.22/Python/stdlib_module_names.h),
[3.11.18](https://github.com/python/cpython/blob/v3.11.18/Python/stdlib_module_names.h),
[3.12.16](https://github.com/python/cpython/blob/v3.12.16/Python/stdlib_module_names.h),
[3.13.18](https://github.com/python/cpython/blob/v3.13.18/Python/stdlib_module_names.h),
[3.14.10](https://github.com/python/cpython/blob/v3.14.10/Python/stdlib_module_names.h),
and [3.15.2](https://github.com/python/cpython/blob/v3.15.2/Python/stdlib_module_names.h).

Explicitly choosing an inventoried name or the entry module name
`__main__` preserves the spelling and produces a build warning. For
other conflicts in the host's import setup, set the `package` field
to an unused import name.

### Boundary documentation

The [shared documentation contract](README.md#doc-comments-on-the-emitted-surface) renders
plain-text docstrings on typed-stub host and export methods, parameterized host
type classes, and public newtype classes. Nullary host types represented only by
generic type parameters have no declaration docstring slot.
Callable docstrings attach to their Python method names, including the
keyword-stem spellings defined in § Item naming.

The factory's runtime and stub docstrings list the required host functions
by their allocated paths and the conversion methods by direction. If the
host is optional, the factory documents the argument-free call.
For a product result with three or more components, the package method
names the corresponding `as_tupleN` helper. A host method with such a
result directs the implementer to `from_tupleN`.

Each documented runtime export callable exposes the same plain-text body as
`__doc__`, usable by `help()` and `pydoc`. It is attached to fresh package-owned
boundary callables, not to host-supplied callables or internal closures. Stub
docstrings are their declaration body's first string expression. Quotes,
backslashes, newlines, and control characters are escaped as Python string
content rather than interpreted as source.

`inspect.signature` on a named export, constructor or projector reports
the same positional-only parameters as its stub method after binding
`self`. The runtime function's `__name__` is its allocated leaf name and
`__qualname__` is its path on the handle. Both checked and ordinary
packages use the same names. Reserve legal source names first. A keyword,
`self` or a repeated name takes trailing underscores until free. A missing
name takes `p` and its zero-based public position, with trailing underscores
as needed. Single-argument constructors take `payload` and single-argument
projectors take `value`. Keyword arguments remain invalid on these methods.

## Loading protocol

A host that wants to call into the package performs three steps in order.

### 1. Import the module

```python
import hello as mod
```

The public factory is `mod.create`. Importing the module performs no
package I/O and calls no host functions. The package comes online when the
host calls the factory.

### 2. Build the host record

The host argument supplies one callable per `host fn` the bridged modules
declare. Module components form nested objects: `foo/bar` is `host.foo.bar`,
while `foo_bar` is `host.foo_bar`. Callable leaves retain source snake case.
Each owner allocates child modules and host functions together using the shared
public-name history rule. Hard keywords first gain an underscore; collisions use
available underscore suffixes. A `dict` with the same keys is also accepted at
any level.

```python
import types

host = types.SimpleNamespace(
    string_to_kio=lambda value: value,
    string_from_kio=lambda value: value,
    hello=types.SimpleNamespace(
        print=lambda s: (print(s, end=""), None)[1],
    ),
)
```

### 3. Instantiate and invoke

```python
pkg = mod.create(host)
pkg.hello.main.main()
```

## Package API

The runtime factory has signature `create(host)` when a live host function
or role conversion is required. Omitting that argument raises Python's
`TypeError`. With no such requirements the signature is `create(host=None)`
and `create()` is valid. The factory returns a namespace tree exposing the
bridged modules' `pub` items under their declaring module paths. Module and function selectors retain source snake case; public
newtype handles use the word-cased type name. Selectors that share an object
follow the [public-name allocation](README.md#public-name-allocation) rule,
including keyword escapes. A multi-value-group
export takes every group's parameters flat in one call — the exported callable
applies the internal curried layers group by group
([`README.md` § Function-type FFI canonicalization](README.md#function-type-ffi-canonicalization)).

```python
# module hello/main declares `pub fn main() -> .;`
pkg.hello.main.main()
```

Polymorphic exports erase type arguments at the FFI, per
[`README.md` § Type erasure at the FFI](README.md#2-type-erasure-at-the-ffi).
A `pub fn id[T](x: T) -> T` is called as `pkg.m.id(value)`.

For each public nominal type in a bridged module, the package exposes a
namespace object under its allocated type selector whose attributes are the
newtype's [public constructor and projector members](README.md#public-newtype-capabilities). The constructor accepts the payload's
FFI shape and returns the newtype's FFI shape; the projector accepts that
newtype shape and returns the payload shape. An existential projector instead
returns its ordinary CPS callable, whose continuation receives the opened
payload in its FFI shape. These are the same conversions used by `pub fn` and
`host fn` boundaries, so a value from a public constructor can be passed
directly to any function accepting that newtype. A private member is absent.

A public newtype uses a declaration-specific sealed carrier with no public
payload representation, including when both members are public.
A constructor-only namespace exposes only a constructor that produces that
carrier; a projector-only namespace exposes only a projector that consumes it;
a namespace with neither member public is empty. Hosts can carry such a value
between calls that name the exact newtype, but cannot use a raw payload in its
place. Two declarations remain distinct even when their payload types are
equal.

## Host record contract

The host record mirrors the bridged modules' `host fn` surface: one nested
namespace per module that declares host functions, and one callable attribute
or mapping entry per `host fn`. It also realizes each exact role-bearing host
binding through the declaration-keyed conversion pair described below. Those
conversions are the Python representation choice for a declared host type,
not extra Kio `host fn` items; there is no allocator hook or ambient runtime.

For each `host fn <name>(p0: <args...>) -> <ret>;` declared in module `<m>`
(whose allocated owner path is `<NS>`):

- `host.<NS>.<name>` or `host["<NS>"]["<name>"]` is called synchronously with
  positional arguments.
- Argument and return values follow the FFI surface below.
- Extra host fields are tolerated.

Every nullary `host type` is an independent public type parameter on the
generated host protocol, package handle, namespace classes, and factory. Two
declarations remain two parameters even when they carry the same role or the
host chooses the same concrete Python type for both. A roleless declaration
adds no host member; its selected value crosses unchanged.

Following the shared [declaration-keyed conversion-adapter
rule](README.md#declaration-keyed-conversion-adapters), for each nullary
`host type T role(r)`, the host record additionally supplies two root-level
methods:

- `<type>_to_kio(value: T) -> <role-type>` converts the selected public value
  to its private role representation.
- `<type>_from_kio(value: <role-type>) -> T` converts the private representation
  back to the selected public type.

The stem is the Kio type name in Python snake case, including its source
underscores. For example, `contacts.Text` supplies `text_to_kio` and
`text_from_kio`. Each direction participates independently in the host root's
[public-name allocation](README.md#public-name-allocation), together with module
properties and adapters from other modules. Conflicts append underscores.
If a root module already owns `text_to_kio`, a later `Text` binding uses
`text_to_kio_` and `text_from_kio`. Declarations that share a role or a type
name can use distinct Python classes. Each adapter receives the value of its
own exact declaration. A host that selects the ordinary Python role type may
implement both methods as identity functions.

A parameterized declaration such as `host type Box[T];` in module `api`
contributes the exact module-level storage helper `BoxStorage[T]`.
`BoxStorage[T].from_native(object)` creates its canonical application
value; `BoxStorage[T].to_native(value)` recovers the host-owned native
value and rejects a carrier from another declaration. These are deliberately
opaque endpoints: callable signatures retain the exact applied index
`KioApply1[BoxConstructor, T]`, not `object`. Runtime subscription erases
the type argument while the stub preserves it for the type checker. General
`KioApply1` has no construction or storage access methods; it cannot bypass a
newtype's public-member visibility.

For a supplied host, including an explicit `None`, `create` checks that
every declared `host fn` and every live role conversion exists. A missing
function raises
`RuntimeError("missing host item: <NS>.<name>")`; a missing conversion reports
its allocated directional method name. A present but
non-callable value fails at first call with Python's ordinary callable error.

## Deprecated host items

This section instantiates the cross-backend removal-side idiom in
[`README.md` § Deprecated host items](README.md#deprecated-host-items) for
Python.

The Python backend is removal-tolerant: removing a `host fn` means the current
package no longer validates or calls that field, so a host that still supplies
the old field keeps working. Both the typed-stub package and `.py` are live-only: a sealed
removed signature contributes no host root, adapter, parameterized-host or
public-newtype carrier, method, or transitive support declaration. Adding a
`host fn` or role-bearing host type is a construction-time contract change:
the host argument becomes required if it was optional. A supplied host
without the new callable or conversion fails with the missing-host-item
`RuntimeError` described above.

### History-only generated names are not source-stable on Python

The Python 3.10 language floor has no standard-library deprecation marker for
declarations in a generated type stub. Retaining a history-only stub
declaration would therefore violate the cross-backend rule that every retained
declaration is visibly deprecated. Python omits the complete history-only
transitive closure from both artifacts instead. An existing host that imported
a removed generated type or used it in an annotation must delete that import
or replace that annotation with the current live type. Extra runtime host
fields remain valid because Python host records are structural and tolerate
them; only source that names a removed generated declaration requires an edit.

The omission sites are the live-origin and execution filters in
`PreparedPythonStub` in
[`stub.rs`](../../kio-rs/src/backends/python/stub.rs) and
`python_boundary_ir` in
[`serialized_runtime_ir.rs`](../../kio-rs/src/backends/serialized_runtime_ir.rs);
their comments cite this subsection in turn.

## Boundary semantics

The Python backend inherits the cross-cutting properties in
[`README.md`](README.md): synchronous calls, type erasure at the FFI,
package isolation, exception propagation, well-foundedness inheritance, and
behavioral additivity. Backend-specific notes:

- Host exceptions propagate through package calls unchanged. Package runtime
  guards surface as ordinary Python exceptions.
- **Facade topology and execution provenance** ([`README.md`](README.md#facade-topology-and-execution-provenance))
  — the typed stubs and runtime interface agree on callable stages, parameter
  grouping, structural slots, and nominal identities. Retained compatibility
  declarations add no current host requirement or executable package entry.
- **Open-world property** ([`README.md`](README.md)) — exact host binding and
  nominal names depend only on complete qualified declaration identities;
  callable and shape names depend only on their prepared site identities and
  semantic keys. No ambient declaration lookup, encounter order, or occupied
  Python name set participates. Adding an unrelated declaration therefore
  cannot rename an existing public binding, change an existing conversion, or
  alter a prepared callable's topology.
- Values with a public structural Python shape have structural equality by that
  shape; object identity is not a contract. Equality of nominal newtype carriers
  is not part of the host contract.

## FFI surface

Host values follow the shared
[declared-type responsibility](README.md#11-host-values-satisfy-their-declared-types).

The host selects the public Python type for every nullary host declaration.
For a declaration carrying `role(r)`, its exact adapter pair converts that
selected type to and from the following private runtime representation:

| Role | Python shape |
| --- | --- |
| `role(str)` | `str` |
| `role(bool)` | `bool` |
| `role(i8)` … `role(i128)` | `int` |
| `role(u8)` … `role(u128)` | non-negative `int` |
| `role(f32)`, `role(f64)` | `float` |

Kio establishes [numeric literal values](../language.md#literals) before
emission. An `f32` literal's binary32 value is widened exactly to the
private Python `float`; its original decimal spelling is not rounded anew.

The host supplies values within the role's range.
With [`runtime_checks host_boundary`](README.md#checked-host-calls), the runtime checks a
private primitive when a `to_kio` adapter produces one. It checks its
primitive type, integer width and signedness or finite floating-point range.
It never invokes an adapter solely to inspect a value. A host-selected
public type may differ from the primitive. Checks also enforce `None` for
unit, no normal return at bottom, product and sum structure, callable
stages and nominal carrier ownership. Payloads hidden by nominal or host
storage remain private. A roleless nullary declaration uses its
exact selected Python type unchanged.

A parameterized host declaration `api.F[A][B]` uses the exact nested index
`KioApply1[KioApply1[FConstructor, A], B]`. The declaration and every
argument remain visible in the stub. Its private native value is accessible
only through that declaration's `FStorage` storage helper.

Shared values follow the
[unchanged-data rule](README.md#10-shared-data-stays-unchanged).

Structural products use binary dictionaries `{"left": a, "right": b}`.
`A & B & C` nests the right field: `{"left": a, "right": {"left": b,
"right": c}}`. Structural sums use `{"tag": "left", "value": a}` or
`{"tag": "right", "value": b}`; a right-associated sum nests its right
alternative in the same way. A newtype in either position remains a complete
nominal value; structural dictionaries never absorb its payload or name.
These representations obey
[generic substitution and opaque constructors](README.md#generic-substitution-and-opaque-constructors).

For each live product width `N` of at least three the module exports
`as_tupleN(value)` and `from_tupleN(fields)`. Count the
[right spine](README.md#the-right-spine-walk) of product values in
parameters, results, nested function types, public aliases and visible
newtype payloads. Several separate arguments to a named function do
not by themselves introduce a product.

`as_tuple3` converts a binary product to a Python tuple `(a, b, c)`.
`from_tuple3` accepts that tuple and builds fresh binary dictionaries.
In general these operations take `N - 1` steps along the right spine and
preserve all component values, including a final generic argument that is
itself a product. The stub preserves each component type in both directions.
Passing anything except a tuple of length `N` to `from_tupleN` raises
`TypeError`. These helpers follow the
[live-only policy](#history-only-generated-names-are-not-source-stable-on-python).

Every explicit newtype crosses as a declaration-specific sealed value. No
payload dictionary or field is public; accessing its payload requires the
matching declaration's authorized operation. Passing a value back into the
package does not itself promise a nominal check. The namespace exposes
whichever constructor and projector members are public. Their arguments and
results use the same representation conversions as ordinary public functions,
including conversions at returned callable stages. Abstract type variables and
opaque host applications pass through without inspecting their contents.

A public row alias with eligible named fields exposes a namespace on its
module handle. Its `from_fields` method accepts a typed dictionary of the
fields and constructs the canonical product. Its `fields` method projects
the canonical product into a shallow typed dictionary. Dictionary keys use
the field's source name in Python snake case. Qualified field names keep their
module path before the dot, and positional fields use `_0`, `_1`, and so on.
A named fields dictionary uses the row name followed by `Fields`, such as
`ContactFields`. When construction and projection expose different field
types, the constructor takes a separate dictionary named `ContactInput`.
Construction accepts a nominal field's payload when its constructor is
public and otherwise requires an existing nominal value. Projection yields
the payload when its projector is public and otherwise returns the nominal
value itself. Existential fields use the complete nominal value in both
directions. Nested payloads and opaque host storage keep their existing
representation.

The carve-outs are:

- Unit (`.`) crosses as `None`.
- A function value uses `KioFn[Domain, Result]`, called with one domain value.
  Its typed view is the alias `typing.Callable[[Domain], Result]`, with one
  positional-only argument; hosts implement ordinary callable functions or
  objects rather than subclassing this type alias.
  Its Unit domain takes `None`; a product domain takes one binary product.
  Named declaration calls retain their source parameter grouping, with a
  directly written Unit parameter omitted. The typed interface displays
  source parameter names with the positional-only marker `/`.
- Bottom (`!`) has no value; an attempted absurd elimination raises a
  Python exception.

Hosts pass an ordinary Python function, bound method, or callable object
directly as a first-class callback. It receives one complete domain value,
including `None` for Unit. A returned Kio callable can likewise be passed
directly.

Each first-class type binder is one argument-free `advance()` on its generated
`KioForall_<shape>` protocol. The result retains the type selected at that
stage; advancing does not also invoke the next value stage. A dynamic host
passes an ordinary object with an `advance` method to `kio_lift_stage`. A
statically checked host subclasses the corresponding readable `Source` view
(below). Lifting a stage does not advance it. Ordinary named generic functions
still receive no runtime type arguments.

## Typed stub

Alongside the runtime `src/<ns>/__init__.py`, `kio build python` emits typed stubs — the Python analogue of the TypeScript backend's `.d.ts`. Its public
`__init__.pyi` re-exports declarations from private `.pyi` shards. Callable and
application definitions are re-exported from the shared immutable support
closure under the [shared static type declaration contract](README.md#shared-static-type-declarations),
so independently generated packages retain the same static structural
indices. Package handles, exact nominal declarations and their privacy remain
package-owned. The stub files contain no runtime code and type exactly the
public surface `create` exposes, so a host that runs a static type checker
(pyright or mypy) checks the embedding at author time. The generated stubs carry
only targeted Pyright suppressions: `reportInvalidTypeVarUse` where Pyright
would otherwise widen an exact single-use Kio binder, and
`reportPrivateUsage` on the exact import or annotation line that transports a
deliberately private shard module or support declaration between sibling
shards. Pyright and mypy still check the transported type and the rest of the
surface. Type checkers resolve the stub package as the module's typed view;
a dynamic host that runs no checker selects and executes `__init__.py`.
The stub is truthful to the runtime: exposed operations match values the `.py`
actually produces; checker-only type aliases describe those values. Exact declaration bindings, generic applications, callable
stages, and constructor relationships remain typed even though the evaluator
body is dynamic.

The handle and host contract names derive from Kio `pkg`. For
`pkg my_pkg` they are `MyPkg` and `MyPkgHost`. With
`naming { package "Billing" }`, the generated package provides
`Billing.create` at runtime and `Billing.MyPkg` and `Billing.MyPkgHost`
to type checkers.

- `def create(host: <Handle>Host[...]) -> <Handle>[...]: ...` — the
  factory carries the same exact nullary host bindings from the input protocol
  to the returned handle. The `| None = None` default is present exactly when
  the package declares neither a `host fn` nor a live role conversion,
  matching the [runtime factory](#package-api).

  When that default is present and a roleless exact binding has no host member
  from which to infer its selection, an expected result annotation selects it:
  `pkg: <Handle>[Token] = create()`. A bare call has no evidence from
  which a type checker could infer that exact choice.
- `<Handle>` is a class whose attribute tree mirrors the package surface
  (§ Package API): nested module and public-type attributes, a
  method per `pub fn`, and a nested class per public nominal type carrying its
  public constructor / projector methods. The stub and runtime resolve the
  same selectors.
- `<Handle>Host[...]` is a `typing.Protocol` parameterized by one exact
  type variable per exact nullary host declaration. It has one read-only
  property per declaring-module namespace `<NS>` (§ Host record contract),
  each typed as a nested `Protocol` whose methods are that module's `host fn`s,
  plus the exact role conversion methods. The property is read-only so a
  host's own concrete class structurally matches it.

Each boundary value is typed at its § FFI surface Python shape: an exact
nullary host declaration at its own type parameter; a parameterized
declaration at nested `KioApply1` indices; a site type binder at its exact
`typing.TypeVar`; unit as `None`; a function as its exact `KioFn` callable alias;
a polymorphic stage as its exact protocol; a binary product as a two-field
`typing.TypedDict`; and a binary sum as the union of its two tagged `TypedDict`
arms. Newtypes have exact nominal
indices and no public payload member. A
newtype namespace's constructor and projector use those same exact payload and
newtype types (§ Package API); an existential projector retains its generic
CPS callable relationship.

### Readable type views

A public nominal or structural type takes its word-cased source name in
the generated package. For example, `ContactId[Text]` names a sealed
nominal value and `Contact[Text]` describes a structural row. The
module handle's `Contact.from_fields` and `Contact.fields` operate on
that same row. A newtype exposes only its authorized members on the
module handle. Its type annotation is independent of those permissions.

Callable signatures use the public alias written at the corresponding
source occurrence. A directly exposed anonymous product, sum or function
takes its callable and parameter name, or its callable name and `Result`.
For instance, the unnamed sum returned by `lookup` is `LookupResult`.
An unnamed parameter uses `Argument1`, `Argument2`, and so on. Anonymous
shapes in a constructor application add `TypeArgument1`, `TypeArgument2`,
and so on. A source parameter or alias that reduces to a single type variable
uses the variable itself. Generic structural aliases take the free parameters
of their Python right-hand side in order of first use. A product dictionary
binds the host type variables it uses followed by the live declaration
parameters in declaration order. For `pub type Reversed[A][B] = B & A`,
`Reversed[int, str]` therefore has a `str` on the left and an `int` on the
right. Nested product tails share a binary dictionary declaration with
the tuple helpers so the mutable field types agree in both directions.

When a type checker expands a sum alias, the backing dictionary names
identify its left and right alternatives. Package-local dictionaries use
the source or callable context where available. A shared polymorphic
stage names its alternatives independently of the packages that use it.

A saturated host application `Box[T]` is an exact alias of
`KioApply1[BoxConstructor, T]`. Use the class `BoxStorage[T]` to
store and recover native data. `WrapperConstructor` identifies a
parameterized newtype declaration, and `Wrapper` names its applied value.
Newtype annotations take the package's nullary host bindings followed by
the declaration parameters. A newtype constructor index takes the package
bindings alone. Host storage helpers take their declaration parameters.
Host constructor indices have no parameters. Nominal classes, storage
classes, and constructor indices are runtime imports. Import structural
annotations and host application aliases under `typing.TYPE_CHECKING`.
The stub package lists its public names in `__all__`, including declarations
with a source-leading underscore. At runtime the list contains the factory,
the tuple helpers, the stage adapter and runtime classes. Exact identities
used to implement the private declaration shards stay inside those shards.

Generic callback stages use their public source alias at an exact written
occurrence. For `pub type Identity = [T] T -> T`, import `Identity` to
annotate values and subclass `IdentitySource` to implement the stage.
An inline parameter named `callback` of `apply` uses `ApplyCallback` and
`ApplyCallbackSource`; a generic return of `make` uses `MakeResult` and
`MakeResultSource`. Unnamed parameters use their position. Nested names
append their type-argument, field, callback argument, result, or next-stage
context. Public nominal members also include their owning type name.
A source alias is selected by the written declaration reference.
Stage views and their authoring classes share the Python module namespace.
The chronological allocator assigns a fallback only for an actual competing
claim and preserves surviving sealed names. History-only stages follow the
same omission rule as their removed callable. Nominal payloads remain
opaque at application sites.

A stage template's capture parameters follow left-to-right occurrence order
of maximal subtrees with no free reference to a binder introduced within the
template, including a partially applied constructor prefix. Equal capture
occurrences remain separate parameters. Ordinary slot aliases are checker-only.
Stage and `Source` aliases are runtime-importable names for the existing
package-local stage classes and preserve generic subscription. Subclassing the
source view gives the type checker the generic signature of `advance()`.
`kio_lift_stage` accepts that instance and performs no stage execution.

`object` occurs at an explicit parameterized-host-carrier native endpoint.
Callable positions preserve host declarations, generic applications, newtypes,
structural shapes, rank-N callables, and scoped binders. A namespace component
that cannot be written as an attribute uses `__getattr__` with an `object` result.

## Higher-kinded types

Python is type-erased at runtime. Kio's higher-kinded type constructor
identity therefore has no separate Python value representation. The
`typed-dynamic` family keeps that dynamic body while its natural-exact static
skin preserves the constructor relationship described in
[`README.md` § Higher-kinded types](README.md#higher-kinded-types).
The typed stub preserves the exact type relation with declaration-owned
markers such as `BoxConstructor` and `WrapperConstructor`, and unary
`KioApply1[Constructor, Argument]`. Known, partial, and abstract constructor
applications use the same nested indices. A generated `Wrapper`
alias names the corresponding exact applied newtype; it grants no payload
access. Constructor markers are static identities, not runtime type arguments.
Polymorphic newtype payloads retain their complete staged callable, including
computation performed at each `advance()`. Only value arguments appear in
ordinary named calls, as required by
[`README.md` § 2](README.md#2-type-erasure-at-the-ffi).

## Item naming

Python module and callable names retain their source snake case
(`do_work` → `do_work`, `my_module` → `my_module`). Public newtype handles
and named row alias handles use word-cased type names
(`User_token` → `UserToken`). Each returned object
allocates its module, function and type selectors together. Each host-input
owner allocates its child modules and host functions together. The host root
allocates its module properties and directional role adapters together.
Exact hard keywords gain an underscore before collision allocation, and the
shared allocation rule selects the first available underscore suffix. Soft
keywords need no escape. The runtime looks up host functions at each call;
replacing a host owner or callback after factory construction affects later
calls.

Source type names, contextual helper names, package brands and common
support names share Python's package-module namespace. A complete identifier
that is a hard keyword gains an underscore before collision allocation. For a
package named `none`, the handle is `None_`, its host protocol is `NoneHost`,
and its factory is `create`. A collision in that namespace uses the first
available underscore suffix. Sealed history
preserves a surviving name when its original competitor is removed.
Runtime handles have their own attribute scopes: a module-level `Contact`
annotation and `api.Contact` row operations can share the source name.

## Worked example

Given a package `hello` with:

```kio
// hello.pkg.kio
pkg hello;

build {
  cache "out/.kio-cache/";

  target python {
    out "out/python/";
  }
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

A Python host loads and calls it as:

```python
import hello as mod
import types


host = types.SimpleNamespace(
    string_to_kio=lambda value: value,
    string_from_kio=lambda value: value,
    hello=types.SimpleNamespace(print=lambda s: (print(s, end=""), None)[1]),
)
pkg = mod.create(host)
pkg.hello.main.main()
```
