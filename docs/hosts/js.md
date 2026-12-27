# Hosting Kio in JavaScript

**Host API stability:** `evolving`

Status policy: [Host API stability](../../specs/backends/README.md#host-api-stability).

You'll compile a Kio package to JavaScript, supply the operations it needs
from the host, and call its exports. See the
[JavaScript backend specification](../../specs/backends/js.md) for the complete interface.

## The build target

The concrete generation baseline is `es2020`. Write `baseline es2020`
to keep that compatibility contract across compiler upgrades, or `baseline latest`
to follow the compiler's newest baseline. If you omit the field, `kio fmt`
pins the newest baseline by writing its concrete name. See
[baseline selection](../../specs/package.md#per-target-keys) for the shared rules.

A package emits to JavaScript by declaring a `js` target in `<pkg>.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target js {
    out "out/js/";
    baseline es2020;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

`kio build` or `kio build js` writes the package surface under the target output directory, for example:

```text
out/js/greeter.js
```

The emitted code targets ECMAScript 2020: ES modules plus `BigInt` literals for wide integers.

### Generated documentation

Start at the named export `create`. Its JSDoc shows whether to supply a
host and lists every required function with its path and parameters.
After `const pkg = create(host)`, use completion on `pkg.` to explore
the package. Your editor can show the Kio documentation on function
and newtype properties. For a result with three or more components,
the function's help names the tuple helper to import. Erased host types
have no separate declaration. At-signs and comment terminators use visible backslash escapes instead of becoming JSDoc
instructions. See [boundary documentation](../../specs/backends/js.md#boundary-documentation).

### Diagnosing host calls

If a callback returns `undefined` where Kio expects unit (`null`), the
mistake might only surface much later. Add `runtime_checks host_boundary` to your `js`
target and rebuild. The generated code checks the callback's result as
soon as it returns, even if Kio discards that result.

A `TypeError` identifies the operation and the offending argument or
result, down to the field. Checks also catch changes to shared fields
when the host returns normally or calls back into the same package
instance. They cannot see inside an opaque host object. Remove the option
or set `runtime_checks ()` to return to ordinary calls.
See [checked host calls](../../specs/backends/README.md#checked-host-calls).

### Building the sources yourself

Add `output source` to the `js` target if your application already supplies
an ES module environment. Kio omits `package.json`. In Node.js, set
`"type": "module"` in the enclosing package and import the generated
`.js` file by relative path. If you want to import by package name, configure
that name in your own package resolver.

## Looking up a contact

The package asks the host to look up a contact ID. A successful lookup returns a
row-typed record with a name and email address. The other result is `Not_found`.

In a separate directory, save the module below as `src/contacts.kio`.
For `contacts.pkg.kio`, copy the [build target example](#the-build-target),
change `pkg greeter;` to `pkg contacts;` and replace the bridge with
`bridge { contacts }`.
Run `kio build js`. Save the JavaScript program below as `host.mjs`
beside `contacts.pkg.kio` and run `node host.mjs`.

<!-- contacts-source -->
```kio {variant=module}
mod contacts;

host type Text role(str);

pub type { Contact_id: Text; Name: Text; Email: Text; Not_found: . }

pub type Contact = Name & Email;

host fn lookup(id: Contact_id) -> Contact | Not_found;

pub fn find_contact(id: Contact_id) -> Contact | Not_found { lookup(id) }
```

`Contact.fromFields` constructs the row from its named fields.
`Contact.fields` reads those fields from the canonical contact.
The result still uses one property to indicate which arm of the sum it contains.

<!-- contacts-host -->
```js
import { create } from './out/js/contacts.js';

const api = create({
  contacts: {
    lookup: id => id.ContactId === '1'
      ? { _0: api.Contact.fromFields({ name: 'Ada', email: 'ada@example.test' }) }
      : { _1: api.NotFound.mk() }
  }
}).contacts;

for (const key of ['1', '0']) {
  const result = api.findContact(api.ContactId.mk(key));
  if ('_0' in result) {
    const { name, email } = api.Contact.fields(result._0);
    console.log(`${name} <${email}>`);
  } else {
    console.log('Contact not found');
  }
}
```

## Loading the package

A JS host brings the package online in three steps.

### 1. Import the factory

```js
import { create } from './out/js/greeter.js';
```

Use `create` to instantiate the package. You can also install the local
package with `npm install ./out/js` and use the bare import
`import { create } from 'greeter'` in an ES module.

Set `naming { package "@acme/greeter" }` on the target to import the
installed package by that name. Relative imports still use `greeter.js`.
If your Kio package is named `fs`, Node's `import 'fs'` loads its own
filesystem module. Use `'./out/js/fs.js'` for the generated file, or set a
distinct npm name and use that in the import.
For `pkg _my_app_`, the default installed name is `my_app_` and the
relative entry is `_my_app_.js`. For `pkg node_modules`, the installed
name defaults to `node-modules`. For `pkg con`, Kio writes `con_.js` and
uses the npm name `con_` so both paths work on Windows. An explicit npm
name with a Windows device name as its last component can be installed
under an npm alias.
If you use two packages, you can import each factory under a local name,
such as `import { create as createGreeter } from 'greeter'`. Importing
either one leaves it uninstantiated until you call its factory.

### 2. Build the host record

The host record is a plain JS object that supplies one callable per `host fn`
the bridged modules declare. Source module components form nested objects:
`foo/bar` uses `host.foo.bar`, while `foo_bar` uses `host.fooBar`. Each owner
allocates child modules and functions together using sealed signature history.
Callable leaves use word casing (`do_work` → `doWork`). A `host fn print` in module `greeter`
is supplied as `greeter.print`:

```kio {variant=module}
// src/greeter.kio
mod greeter;

host type String role(str);

host fn print(p0: String);
```

```js
const host = {
  greeter: {
    print: (s) => { process.stdout.write(s); return null; },
  },
};
```

A module provider can be a class instance. Its methods receive that instance
as `this`. The package captures the methods when you call the factory, and
those methods can keep using the provider's state.

`host type` declarations need no runtime property; types are erased. A `role(...)` annotation admits the corresponding Kio literal syntax. The JavaScript backend represents host types carrying these roles with the JS value shapes listed below.

| Role | JavaScript value |
| --- | --- |
| `str` | `string` |
| `bool` | `boolean` |
| `i8` … `i32` | `Number`, integer in the role's signed range |
| `u8` … `u32` | `Number`, non-negative integer in the role's range |
| `i64`, `i128` | `BigInt`, signed two's-complement at the role's width |
| `u64`, `u128` | `BigInt`, non-negative and in the role's range |
| `f32`, `f64` | `Number` |

These are JavaScript FFI requirements, not additional literal-typing rules;
see [Atomic types](../../specs/backends/js.md#atomic-types-governed-by-role).
The host must supply values valid for each role. `Number` and `BigInt` are not
interchangeable in JavaScript arithmetic.

Named exported functions, host functions, and public newtype members follow
their Kio source parameters. A parameter `cfg: Left & Right` is one JS object
argument; separate parameter groups are combined into one native call. A
direct Unit domain is nullary, while a retained generic parameter specialized
to Unit remains an explicit `null` argument.

Callbacks and returned functions instead take one complete domain value. A
callback of type `A & B -> R` receives `{_0: a, _1: b}`, and a callback of type
`. -> R` is called as `callback(null)`. Supply an ordinary JS function with
that one-argument interface. Polymorphic values expose one `.advance()`
step per type parameter; for example, an identity value of type `[A] A -> A`
is used as `identity.advance()(value)`. Supply an object with an `advance`
method returning the next function or polymorphic stage.

### 3. Instantiate and invoke

```js
const pkg = create(host);
pkg.greeter.main.main();
```

`create(host)` checks that required host items are present, freezes an internal copy, evaluates
the package modules, and returns the package's exposed surface as a plain
object. Module segments, function names and public newtype handles use word
casing (`my_module` → `myModule`, `Native_token` → `NativeToken`). Names that
compete within one object follow the [allocation rule](../../specs/backends/README.md#public-name-allocation).
Leading and trailing underscores are preserved by word casing. An export `main` from module `greeter/main` is
therefore reached as `pkg.greeter.main.main`.

A public nominal type adds a namespace containing only its public constructor
and projector. When both are public, the newtype is nonexistential, and its
payload-visible graph has no uncut cycle, those methods and public functions use
the same `{TypeName: payload}` boundary object. Otherwise,
the value is instead an opaque, package-produced handle: it can be retained
and passed back, but has no payload property and cannot be forged. A
constructor-only namespace can mint handles; a projector-only namespace can
inspect handles produced by the package. If neither member is public, the
namespace is empty and values can only be obtained from and shuttled through
other public functions. An opaque child cuts payload traversal, so a visible
wrapper can contain that child even when its hidden payload refers back to the
wrapper's type.

Two instances created from the same imported factory can exchange these
handles when their host type representations agree. For example, a handle
returned by one instance can be passed to the other instance's public reader;
its private payload remains inaccessible to host code. A separately loaded
artifact does not acquire access by having the same source or names. Exchanged
callbacks keep their original host bindings and captures; calls to the
receiving instance's own functions use its host bindings. See
[package isolation](../../specs/backends/README.md#4-package-isolation).

Newtype wrapper keys use word casing: `Native_token` gives `NativeToken`.
Products and sums always use binary `_0`/`_1` keys, retaining each child as a
complete value. Thus `A & (B & C)` is `{_0: a, _1: {_0: b, _1: c}}`; a newtype
child retains its own wrapper rather than becoming a product field name.

To destructure a three-part result, import `asTuple3` and `fromTuple3`
alongside `create`. For a result `step` of type `Number & Bool & Number`,
write `const [index, replay, weight] = asTuple3(step)`. Pass
`fromTuple3([index, false, weight])` to a function expecting that
product. The module exports the matching pair for each width of three or
more in the interface. A nested final value stays intact.
See [tuple views](../../specs/backends/js.md#tuple-views).

Keep a tuple's fields and nested Kio values unchanged after passing it to Kio
or receiving it from Kio, including through callbacks. A retained closure can
still use them after the call returns; create a new tuple to change a field.
A host-managed mutable `Box` can instead change through its declared `get` and
`set` host functions, while the tuple keeps the same box in the same field.
No fresh snapshot is promised. See
[shared data stays unchanged](../../specs/backends/README.md#10-shared-data-stays-unchanged).

Supply values matching the declared types and layouts, including callback
arguments and results and values kept in generic or opaque containers. By
default the package can accept an invalid value and fail only when it
uses that value, after other effects, or never. See
[host values satisfy their declared types](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types).

Reading a tuple or choice field must return the same value without side
effects. A getter that simply returns that fixed value is fine; one that
changes the value or increments a counter is not. Getter or Proxy syntax
alone does not decide this: the field's behavior does.

## Worked example

`greeter.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target js {
    out "out/js/";
    baseline es2020;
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

  target js {
    out "out/js/";
  }
}

bridge {
  greeter;
  greeter/**;
}
-->

<!--kio {harness=greeter_js_main file placeholder="__SNIPPET__"}
mod greeter/main;

import greeter {type String; fn print}

__SNIPPET__
-->

```kio {@greeter_js_main placeholder={"mod greeter/main;":"","import greeter {type String; fn print}":""}}
mod greeter/main;

import greeter {type String; fn print}

pub fn main() { print("hello from kio\n") }
```

The generated `out/js/package.json` marks the emitted directory as an
ES-module package. A host may also use that directory as a local npm
dependency; Kio does not run npm or install it.

Build the package:

```sh
kio build js
```

Save this host as `host.mjs` beside `greeter.pkg.kio`.

```js
import { create } from './out/js/greeter.js';

const pkg = create({
  greeter: {
    print: (s) => { process.stdout.write(s); return null; },
  },
});

pkg.greeter.main.main();
```

Run it from that directory:

```sh
node host.mjs
```

It prints `hello from kio` followed by a newline.

## Where this leads

- [`specs/backends/js.md`](../../specs/backends/js.md) — the full backend contract.
- [`specs/backends/README.md`](../../specs/backends/README.md) — cross-cutting properties shared by every backend.
- [Getting started with the Kio tooling](../tutorials/tooling.md) — build and check a package before loading it in a host.
- [`specs/cli.md`](../../specs/cli.md) — the exact `kio build` command contract.
