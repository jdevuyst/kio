# Hosting Kio in Python

**Host API stability:** `evolving`

Status policy: [Host API stability](../../specs/backends/README.md#host-api-stability).

You'll compile a Kio package to Python, supply the operations it needs
from the host, and call its exports. See the
[Python backend specification](../../specs/backends/python.md) for the complete interface.

> **Known host-source compatibility caveat.** Python omits every declaration
> retained only by sealed signature history. Existing host source that imports
> or annotates with one of those removed generated names must delete or replace
> that reference. See the Python contract's
> [history-only generated names section](../../specs/backends/python.md#history-only-generated-names-are-not-source-stable-on-python).

## The build target

The concrete generation baseline is `v3_10`. Write `baseline v3_10`
to keep that compatibility contract across compiler upgrades, or `baseline latest`
to follow the compiler's newest baseline. If you omit the field, `kio fmt`
pins the newest baseline by writing its concrete name. See
[baseline selection](../../specs/package.md#per-target-keys) for the shared rules.

A package emits to Python by declaring a `python` target in `<pkg>.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target python {
    out "out/python/";
    baseline v3_10;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

`kio build python` writes the runtime module and its typed-stub package under the
target output directory:

```text
out/python/src/greeter/__init__.py
out/python/src/greeter/__init__.pyi
out/python/src/greeter/_kio_stub_0000.pyi
out/python/src/kio_static/core.pyi
```

`__init__.pyi` is the public typed entry point. The `_kio_stub_*` files are
private supporting shards; host code imports `greeter`, never a shard.
The generated `kio_static/` directory holds shared type definitions, with
additional files as the package needs them. Keep the complete output tree when
distributing typing support. Each build supplies everything its stubs need;
there is no extra package to install and no shared runtime to load. A dynamic
host can use the runtime module without checking types. Packages combined in one host build use
the same support implementation. The source tree places the import package beside
`src/kio_static/`. The import package field therefore reserves `kio_static`
in every capitalization, so both directories survive when the source
distribution is unpacked on a case-insensitive filesystem. A source
package named `kio_static` receives the default import package `kio_static_`.
A Python keyword takes the same suffix, so `pkg class` gives `import class_`.
Names in the [portable standard-library inventory](../../specs/backends/python.md#output-layout)
also take this suffix. For example, install the `calendar` distribution
built from `pkg calendar` and use `import calendar_`. The host can still
import Python's own `calendar` module in the same process.

The distribution name appears in dependency metadata and wheel filenames.
For `pkg con`, the Windows-compatible defaults are the distribution
`con-package` and `import con_`. Kio warns if you explicitly select a
distribution with a Windows device name. You can build that wheel on
another platform and install it. For `pkg my_pkg`, the distribution
defaults to `my-pkg` and Python source imports
`my_pkg`. A target can set `naming { distribution "acme-greeter" }` for the
distribution or `naming { package "billing" }` for the code import. When
you set only the distribution, existing imports keep their names.

Install the generated local distribution, then import it normally:

```sh
python -m pip install ./out/python
```

Reinstall after rebuilding. The generated project uses setuptools
84.1.0 or newer at build time. Make sure pip can obtain it for the isolated build.
Its local version is `0.0.0`, and the runtime uses only the standard library.
Installed distributions keep separate copies of their shared static support,
so uninstalling one does not remove another's typing files. The selected
baseline sets the minimum Python version.

### Generated documentation

Start with `help(create)`. It lists the host functions and conversion
methods to supply, or tells you to call `create()` when none are needed.
If the signature is `create(host)`, omitting `host` raises `TypeError`.
Passing an incomplete host raises `RuntimeError` and names the missing
functions or conversions.

Use `dir(pkg)` on the returned package to find its modules. On a function
such as `pkg.contacts.find_contact`, `inspect.signature` shows the
argument names. The slash marks the arguments as positional only.
For a result with three or more components, the method's help names
the tuple helper to import.

Documented package functions expose their Kio prose through `__doc__`, `help()`,
and `pydoc`. Typed stubs also carry docstrings on host and package methods,
public newtype classes, and parameterized host-type classes. Host types that
are only generic parameters have no separate docstring. Your own host callable
objects are not modified. See
[boundary documentation](../../specs/backends/python.md#boundary-documentation).

### Diagnosing host calls

If a host function returns an invalid choice, the error can surface far
from the call. Add `runtime_checks host_boundary` to your `python` target and rebuild
to check the result on return. When a role adapter converts your own
class to a Kio primitive, the check applies to the converted value. The
runtime never calls the adapter just to inspect a value.

A `TypeError` identifies the operation and the offending argument or
result, down to the field. Checks also catch changes to shared fields
when the host returns normally or calls back into the same package
instance. They cannot see inside an opaque host object. Remove the option
or set `runtime_checks ()` to return to ordinary calls.
See [checked host calls](../../specs/backends/README.md#checked-host-calls).

### Building the sources yourself

Add `output source` to the `python` target to get the complete `src/` tree
without the installation scripts and metadata. Add that directory to both
the Python import path and your type checker's search path. Keep the stub
shards, both `py.typed` markers and `kio_static/`. If you distribute multiple
generated packages, give each its own source root so that uninstalling one
leaves the others' typing support intact.

## Looking up a contact

The package asks the host to look up a contact ID. A successful lookup returns a
row-typed record with a name and email address. The other result is `Not_found`.

In a separate directory, save the module below as `src/contacts.kio`.
For `contacts.pkg.kio`, copy the [build target example](#the-build-target),
change `pkg greeter;` to `pkg contacts;` and replace the bridge with
`bridge { contacts }`.
Run `kio build python` and install the generated package with
`python -m pip install ./out/python` in the environment you’ll use to
run the Python program below.

<!-- contacts-source -->
```kio {variant=module}
mod contacts;

host type Text role(str);

pub type { Contact_id: Text; Name: Text; Email: Text; Not_found: . }

pub type Contact = Name & Email;

host fn lookup(id: Contact_id) -> Contact | Not_found;

pub fn find_contact(id: Contact_id) -> Contact | Not_found { lookup(id) }
```

The host chooses Python strings for `Text`. The lookup provider accepts a
nominal contact ID and returns one arm of the generated sum type.
`Contact.from_fields` builds a contact from named fields, and `Contact.fields`
reads those fields. The generated type annotations are available to Pyright
through the stub package.

<!-- contacts-host -->
```python
from __future__ import annotations
from typing import TYPE_CHECKING

from contacts import create

if TYPE_CHECKING:
    from contacts import Contact, ContactId, Contacts, ContactsHost, LookupResult

class Provider:
    def lookup(self, contact_id: ContactId[str], /) -> LookupResult[str]:
        if api.ContactId.get(contact_id) == "1":
            contact: Contact[str] = api.Contact.from_fields({"name": "Ada", "email": "ada@example.test"})
            return {"tag": "left", "value": contact}
        return {"tag": "right", "value": api.NotFound.mk()}

class App:
    def __init__(self) -> None:
        self.contacts = Provider()

    def text_to_kio(self, value: str, /) -> str:
        return value

    def text_from_kio(self, value: str, /) -> str:
        return value

host: ContactsHost[str] = App()
package: Contacts[str] = create(host)
api = package.contacts

for key in ("1", "0"):
    result = api.find_contact(api.ContactId.mk(key))
    if result["tag"] == "left":
        fields = api.Contact.fields(result["value"])
        print(f"{fields['name']} <{fields['email']}>")
    else:
        print("Contact not found")
```

These methods use the same product value as ordinary calls. If a field's
constructor is private, supply an existing nominal value for that field. If
its projector is private, `fields` returns the nominal value itself.

## Loading the package

A Python host brings the package online in three steps.

### 1. Import the generated module

```python
import greeter as mod
```

The module exposes `create`. Importing it does not call host functions.

### 2. Build the host record

The host record supplies one callable per `host fn` the bridged modules
declare and one declaration-keyed conversion pair per role-bearing host type.
Host functions follow the source module tree: `foo/bar` uses `host.foo.bar`,
while `foo_bar` uses `host.foo_bar`. Each owner allocates its child modules and
functions together. A hard keyword first gains an underscore, and collisions
receive an available underscore suffix using sealed signature history. The
runtime looks up the current host owner and callback on each call, so replacing
one after factory construction affects later calls. For module `greeter`, the host capability lives under `greeter`:

```kio {variant=module}
mod greeter;

host type String role(str);

host fn print(p0: String);
```

```python
import sys
import types

def write_stdout(s):
    sys.stdout.write(s)
    return None

host = types.SimpleNamespace(
    string_to_kio=lambda value: value,
    string_from_kio=lambda value: value,
    greeter=types.SimpleNamespace(print=write_stdout),
)
```

For `greeter.String`, `string_to_kio` converts the selected host value to a
Python `str`, and `string_from_kio` converts it back. Identity lambdas work
when the host chooses `str`. Each declaration has its own pair, so two
`role(str)` declarations may use different Python classes. When names collide
on the host root, the generated host protocol shows the allocated spelling,
such as `string_to_kio_`.

`dict` records with the same namespaced keys work as well.

Literal and Boolean adapters must always return the correct value for
valid inputs, without side effects. For example, Kio can choose a branch
at compile time and skip both the construction and the test of a literal
condition. Put logging in an ordinary host function.

### 3. Instantiate and invoke

```python
pkg = mod.create(host)
pkg.greeter.main.main()
```

The returned package surface is a namespace tree. Module and function names
retain source snake case (`my_module` → `my_module`); public newtype handles
use word-cased type names. Names that share an object follow the
[public-name allocation rule](../../specs/backends/README.md#public-name-allocation),
including hard-keyword escapes. An export
`main` from module `greeter/main` is reached as
`pkg.greeter.main.main`.

## Worked example

`greeter.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target python {
    out "out/python/";
    baseline v3_10;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

`src/greeter.kio` declares the host capability:

```kio {file}
mod greeter;

host type String role(str);
host fn print(p0: String);
```

`src/greeter/main.kio` imports it and exports `main`:

<!--kio {file}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target python {
    out "out/python/";
  }
}

bridge {
  greeter;
  greeter/**;
}
-->

<!--kio {harness=greeter_python_main file placeholder="__SNIPPET__"}
mod greeter/main;

import greeter {fn print}

__SNIPPET__
-->

```kio {@greeter_python_main placeholder={"mod greeter/main;":"","import greeter {fn print}":""}}
mod greeter/main;

import greeter {fn print}

pub fn main() { print("hello from kio\n") }
```

Build the package and install it in the virtual environment you’ll use to
run the host.

```sh
kio build python
python -m pip install ./out/python
```

Python host:

```python
import greeter as mod
import sys
import types

def write_stdout(s):
    sys.stdout.write(s)
    return None

host = types.SimpleNamespace(
    string_to_kio=lambda value: value,
    string_from_kio=lambda value: value,
    greeter=types.SimpleNamespace(print=write_stdout),
)

pkg = mod.create(host)
pkg.greeter.main.main()
```

Running the host prints:

```text
hello from kio
```

## Type-checked hosting

Alongside `out/python/src/greeter/__init__.py`, `kio build python` emits
typed stubs declaring the package's surface (see
[`specs/backends/python.md` § Typed stub](../../specs/backends/python.md#typed-stub)).
A host that runs pyright or mypy checks its embedding against it: the factory,
the exported surface, and the host contract are all typed. Importing the module
with `out/python/src` on the path gives type checkers the stub package's view and
Python the `greeter/__init__.py` runtime, with no extra setup.
Independently generated packages reuse compatible static definitions, so typed
callbacks can pass between them through their ordinary package imports.

Exceptionally deep products can exhaust the default stack of the npm Pyright
CLI. The same package runs normally in Python. Check the client with
`mypy --strict`, or give an npm-installed Pyright more stack. For a project-local
installation, run the command from your host project directory.

```sh
node --stack-size=4096 "$(npm root)/pyright/index.js" --project pyrightconfig.json
```

A public Kio type such as `_I32_box` keeps its leading underscore in Python.
Use `from greeter import _I32Box` if the `greeter` package declares it.

The stub exposes `create`, the generic package handle type `Greeter`,
and the generic host protocol `GreeterHost`. A host selects one Python type for
each exact nullary Kio host declaration. Here `GreeterHost[str]` selects `str`
for `greeter.String`; the matching adapter pair is therefore identity. The
factory carries that same selection into `Greeter[str]`, so the host contract,
callbacks, exports, and newtype surfaces cannot drift apart:

```python
from __future__ import annotations

import sys
from typing import TYPE_CHECKING

from greeter import create

if TYPE_CHECKING:
    from greeter import GreeterHost  # pyright resolves the stub package

class GreeterCapabilities:
    def print(self, p0: str) -> None:
        sys.stdout.write(p0)

class Host:
    def __init__(self) -> None:
        self.greeter = GreeterCapabilities()

    def string_to_kio(self, value: str) -> str:
        return value

    def string_from_kio(self, value: str) -> str:
        return value

def run(host: GreeterHost[str]) -> None:
    pkg = create(host)
    pkg.greeter.main.main()  # checked: nullary, returns None

run(Host())
```

pyright flags a wrong host shape (a missing `greeter.print` or exact adapter, a
mistyped argument) or a misused export (wrong arity, a non-existent module
path) at author time. The stub is not required — a dynamic host that runs no
checker loads the same `.py` unchanged.

The generated stub and runtime contain current declarations only. Removing a
host function remains runtime-compatible: an existing host may keep the extra
field because Python host records are structural. Python 3.10+'s standard
library has no type-stub deprecation marker, however, so Kio cannot retain an
old generated root, adapter, carrier, method, or support name while marking it
deprecated. If existing host source imports one of those removed generated
types or names it in an annotation, delete that import or replace the
annotation with the current live type. See the Python contract's
[history-only generated names caveat](../../specs/backends/python.md#history-only-generated-names-are-not-source-stable-on-python).

## FFI shapes at a glance

Keep shared tuple dictionary fields and nested Kio data unchanged while a retained
value or closure can still use them, even after a call returns. Construct a
changed tuple instead. A host-managed mutable `Box` may change through its
declared `get` and `set` host functions while the tuple keeps the same box.
See [shared data stays unchanged](../../specs/backends/README.md#10-shared-data-stays-unchanged).

Each nullary host type is an exact generic binding selected by the host. A
role-bearing binding adapts to a private runtime `str`, `bool`, `int`, or
`float`; the public value can be that primitive or a declaration-specific host
class. For a host type `Box[T]`, annotate values with `Box[int]`.
Use `BoxStorage[int].from_native(value)` to store native data and
`BoxStorage[int].to_native(box)` to recover it. A generic host can also
use the constructor index `BoxConstructor`: applying that index to
`int` gives exactly the same type as `Box[int]`.

Import the generated `Wrapper` type to annotate a newtype value.
The package's authorized newtype members construct and inspect it.
A parameterized newtype also has a `WrapperConstructor` index for
higher-kinded calls. The type-view reference describes the parameter
order. [Python type views](../../specs/backends/python.md#readable-type-views)

When a package needs no runtime host but exposes a roleless exact type, select
that type through the expected handle annotation, for example
`pkg: Library[Token] = create()`. The annotation supplies the static
choice; it adds no runtime argument.

Unit is `None`. A product is `{"left": a, "right": b}`, and a sum is
`{"tag": "left", "value": a}` or `{"tag": "right", "value": b}`.
Longer products and sums nest on the right. These shapes stay the same when
you pass a value through a generic function or keep it inside a host-owned
container; Kio does not inspect that container.

To unpack a three-part product, import `as_tuple3` and `from_tuple3`
alongside `create`. Given a result `step` of type `Number & Bool & Number`,
write `index, replay, weight = as_tuple3(step)`. Iterating the original
dictionary would give its keys. Send `from_tuple3((index, False, weight))`
back to a function expecting that product. Each width of three or more
in the current interface has its own pair of functions. A nested final
value stays intact.

If a generic container needs a particular product alias, annotate the
value before storing it. For example, a package might define
`Group[A][B] = B & B & A` and accept `Box[Group[A][B]]`. Import `Group`
under `TYPE_CHECKING` with postponed annotations, then write
`group: Group[int, str] = from_tuple3(("Grace", "Ada", 7))`.
Now `api.box(group)` infers the exact alias that `api.unbox_group`
expects. Without the annotation a checker can infer the helper's
dictionary type and reject the container. The annotation leaves the
stored object unchanged.

Supply values matching the declared types and layouts, including callback
arguments and results and values kept in generic or opaque containers. Role
values must have the required range and shape; Kio does not defensively coerce
them. Typed stubs help check host code. By default the runtime does not
validate every incoming value. Neither mode promises fresh dictionaries. See
[host values satisfy their declared types](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types)
and the [FFI surface](../../specs/backends/python.md#ffi-surface).

Reading a tuple or choice field must return the same value without side
effects. This field rule does not turn calls to declared mutable host-state
operations into passive reads.

When a generic result has an index absent from its arguments, select that
index with an expected type using the generated public types. For example,
after importing the generated sum arms as `Left` and `Right` and the host
constructor marker as `BoxMarker`, annotate a `put_left(73)` result as
`KioApply1[BoxMarker, Left[int] | Right[str]]`. You can then assign that value
to an equivalent host-defined `TypedDict` union under the same `KioApply1`.
Using the independently defined union directly as the call's expected type
may not give Pyright enough information to infer the absent index.

Every explicit newtype is a sealed value with no public payload field. Use its
public constructor and projector methods instead of building a dictionary.
A constructor-only namespace can create that value, a
projector-only namespace can inspect a value received from Kio, and a namespace
with neither member public is empty. In every case, values from the public
member wrappers pass directly to ordinary exported functions that name the
same newtype.

Pass a Python function or bound method directly. For example, if `apply_twice`
takes an integer callback and a starting value, write
`api.apply_twice(lambda n: n + 3, 10)`.
The callback receives one argument: `None` for Unit, or one product dictionary
for a product domain. In type annotations, `KioFn[Domain, Result]` is an alias
for `typing.Callable[[Domain], Result]`: one positional-only argument and its
result. Write a function or callable object, rather than subclassing `KioFn`.
A callback returned by Kio already has this interface;
pass it on directly. Named package methods and host-record methods keep their
source parameter lists, so a named Unit-only method remains a no-argument call.

A generic function value has one `advance()` for each type parameter. Advancing
selects that parameter and returns the next stage; it does not call the value
function. An untyped host supplies an ordinary class with an `advance` method
and wraps its instance with `kio_lift_stage`; no generated superclass is needed.
A public alias gives a callback stage an importable name. The module below
exports `Identity` for type annotations and `IdentitySource` for subclassing.

Save it as `src/api.kio` in a new directory. For `callback_probe.pkg.kio`,
copy the [build target example](#the-build-target), change `pkg greeter;`
to `pkg callback_probe;` and replace the bridge with `bridge { api }`.
Run `kio build python` and then `python -m pip install ./out/python`.

<!-- callback-source -->
```kio {variant=module}
mod api;

pub type Identity = [T] T -> T;
```

```python
from typing import TypeVar
from callback_probe import Identity, IdentitySource, KioFn, kio_lift_stage

T = TypeVar("T")

class Callback(IdentitySource):
    def advance(self) -> KioFn[T, T]:  # pyright: ignore[reportInvalidTypeVarUse]
        return lambda value: value

identity: Identity = kio_lift_stage(Callback())
for_int: KioFn[int, int] = identity.advance()
assert for_int(42) == 42
```

The generated package exports both names. An inline argument named
`callback` of `apply` instead offers `ApplyCallback` and
`ApplyCallbackSource`. Its `advance` returns the selected `KioFn[T, T]`.
Python 3.10-compatible generic return annotations can require the narrow
`# pyright: ignore[reportInvalidTypeVarUse]` on that method; the returned
callable's input and result still retain the selected type.
Adapting the stage preserves the timing of `advance()` and callback invocation. Hosts
implementing their own callable objects follow the same one-domain call or
`advance()` interface in the
[callable contract](../../specs/backends/python.md#ffi-surface).

A structural annotation uses the public source name when one was
written. An anonymous payload passed to `pkg.api.Shadow.make_shadow`
can be annotated as `ShadowMakeShadowArgument1[BoxString]`. Returned and nested generic callbacks use
their authored result or nested context, such as `MakeResultSource` or
`MakeResultNextSource`. The [type-view naming rule](../../specs/backends/python.md#readable-type-views)
explains the exact names and parameter order. These annotations are optional;
they do not add arguments to calls or change dynamic hosting.

See [`specs/backends/python.md`](../../specs/backends/python.md) for the full
boundary contract and [`specs/backends/README.md`](../../specs/backends/README.md)
for cross-cutting rules shared by every backend.
