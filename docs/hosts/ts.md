# Hosting Kio in TypeScript

**Host API stability:** `evolving`

Status policy: [Host API stability](../../specs/backends/README.md#host-api-stability).

You'll compile a Kio package to TypeScript, supply the operations it needs
from the host, and call its exports with full type checking. See the
[TypeScript backend specification](../../specs/backends/ts.md) for the complete interface.

> **Known host-source compatibility caveat.** When removed host signatures
> depend on incompatible epochs of one exact nominal declaration, the `.d.ts`
> omits those signatures and their conflicting type closure. Existing host
> source must delete or rewrite the affected optional properties and any
> import or annotation that names the superseded generated type. See the
> TypeScript contract's
> [incompatible-retained-epochs section](../../specs/backends/ts.md#incompatible-retained-declaration-epochs-are-not-source-stable-on-typescript).

For `pkg greeter`, `kio build ts` writes `greeter.js` and `greeter.d.ts`.
For the same runtime baseline and `runtime_checks` setting, the JavaScript
is byte-identical to the output of the JS backend. The declaration file
gives editors and TypeScript the types for the same API.
The npm package’s export map selects both files, so your host can import
from the configured package name. See [Hosting Kio in JavaScript](js.md).

## The build target

The concrete generation baseline is `v5_0`. Write `baseline v5_0`
to keep that compatibility contract across compiler upgrades, or `baseline latest`
to follow the compiler's newest baseline. If you omit the field, `kio fmt`
pins the newest baseline by writing its concrete name. See
[baseline selection](../../specs/package.md#per-target-keys) for the shared rules.

A package emits to TypeScript by declaring a `ts` target in `<pkg>.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target ts {
    out "out/ts/";
    baseline v5_0;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

`kio build` or `kio build ts` writes the package surface under the target output directory:

```text
out/ts/greeter.js     # runtime ES module
out/ts/greeter.d.ts   # TypeScript declarations
out/ts/package.json   # local npm package and type entry
```

`greeter.d.ts` exports `GreeterHostTypes`,
`GreeterHost<B>`, `Greeter<B>`, `GreeterTypes<B>`, the structural
`GreeterTypeLambda` / `GreeterApply` / `GreeterBind` protocol, and the
`create` factory. Its type names and the two entry filenames derive from
Kio `pkg`. The runtime targets ECMAScript 2020, and the declarations
support TypeScript 5.0+ under `--strict`.

### Generated documentation

Hover over `create` to see whether you need a host object, a type map,
or both. Follow the named host type to see which functions to supply.
Use completion on the returned package to find the functions you can call.
For a result with three or more components, the function's help names
the tuple helper to import.

The declaration file carries Kio docs as JSDoc on host requirements, package
members, and named boundary types. Your editor can display them with the
corresponding declaration. References remain written Kio names; at-signs and
comment terminators are visibly escaped rather than interpreted as annotations.
See [boundary documentation](../../specs/backends/ts.md#boundary-documentation).

### Diagnosing host calls

A type assertion can hide a mistake in a callback supplied by JavaScript.
Add `runtime_checks host_boundary` to your `ts` target and rebuild to check the values
as they cross the boundary. The declarations stay the same. The generated
JavaScript checks even a callback that you save and invoke later.

A `TypeError` identifies the operation and the offending argument or
result, down to the field. Checks also catch changes to shared fields
when the host returns normally or calls back into the same package
instance. They cannot see inside an opaque host object. Remove the option
or set `runtime_checks ()` to return to ordinary calls.
See [checked host calls](../../specs/backends/README.md#checked-host-calls).

### Building the sources yourself

Add `output source` to the `ts` target to leave out `package.json`.
Keep the `.d.ts` and `.js` files together. Import the `.js` path so that
TypeScript finds its declarations and your runtime finds the implementation.
In Node.js, set `"type": "module"` in the enclosing package. Run both the
type checker and the application to verify the import.

## Looking up a contact

The package asks the host to look up a contact ID. A successful lookup returns a
row-typed record with a name and email address. The other result is `Not_found`.

In a separate directory, save the module below as `src/contacts.kio`.
For `contacts.pkg.kio`, copy the [build target example](#the-build-target),
change `pkg greeter;` to `pkg contacts;` and replace the bridge with
`bridge { contacts }`.
Run `kio build ts`. Save the TypeScript program below as `host.ts`
beside `contacts.pkg.kio` and use the [worked example](#worked-example)
to set up Node.js, compile it and run it.

<!-- contacts-source -->
```kio {variant=module}
mod contacts;

host type Text role(str);

pub type { Contact_id: Text; Name: Text; Email: Text; Not_found: . }

pub type Contact = Name & Email;

host fn lookup(id: Contact_id) -> Contact | Not_found;

pub fn find_contact(id: Contact_id) -> Contact | Not_found { lookup(id) }
```

The generated package exports `Contact` for type-only imports. This row's
fields have fixed TypeScript types, so `Contact` takes no host binding argument.
`Contact.fromFields` checks the names and types used to construct a contact,
and `Contact.fields` gives the caller typed access to its name and email.
The `ContactsHost` interface checks both lookup results.

<!-- contacts-host -->
```ts
import { create, type Contact, type ContactsHost } from './out/ts/contacts.js';

const host: ContactsHost = {
  contacts: {
    lookup: id => id.ContactId === '1'
      ? { _0: api.Contact.fromFields({ name: 'Ada', email: 'ada@example.test' }) }
      : { _1: api.NotFound.mk() }
  }
};
const api = create(host).contacts;

for (const key of ['1', '0']) {
  const result = api.findContact(api.ContactId.mk(key));
  if ('_0' in result) {
    const contact: Contact = result._0;
    const { name, email } = api.Contact.fields(contact);
    console.log(`${name} <${email}>`);
  } else {
    console.log('Contact not found');
  }
}
```

## Loading the package

A TypeScript host brings the package online in three steps — the same steps a JS host follows, with types added.

### 1. Import the factory

```ts
import { create, type Greeter, type GreeterApply, type GreeterHost, type GreeterHostTypes, type GreeterTypeLambda } from './out/ts/greeter.js';
```

Here `create` is a value and the remaining imports are types.
TypeScript resolves the sibling `greeter.d.ts` for `greeter.js`
automatically. Importing the module does nothing observable; the package only
comes online when you call the factory.

For a package-name import, install the output with `npm install ./out/ts`
and import from `'greeter'`. Set `naming { package "@acme/greeter" }` on
the target to use that specifier. The same specifier resolves the runtime
and declaration entry points. Relative imports still use `greeter.js`.
For a Kio package named `fs`, Node resolves the bare name to its filesystem
module. Import `'./out/ts/fs.js'` or choose a distinct npm name.
For example, `pkg con` gives the npm name `con_` and files
`con_.js` and `con_.d.ts` so they work on Windows. For `pkg _my_app_`,
Kio gives the default npm name `my_app_` and the
pair `_my_app_.js` and `_my_app_.d.ts`. See the
[JavaScript output contract](../../specs/backends/js.md#output-layout)
for the shared npm naming rules.

### 2. Build the host record

The host record is typed by `GreeterHost<B>`: one callable per `host fn`
under its source module's nested owner path. `foo/bar` uses `host.foo.bar`,
while `foo_bar` uses `host.fooBar`. Each owner allocates child modules and
functions together using sealed signature history. Callable leaves use word
casing (`do_work` → `doWork`). A
`host fn print` in module `greeter` is supplied as the readonly callable
property `greeter.print`:

```kio {variant=module}
// src/greeter.kio
mod greeter;

host type String role(str);

host fn print(s: String);
```

```ts
const host: GreeterHost = {
  greeter: {
    print: (s) => { process.stdout.write(s); return null; },
  },
};
```

TypeScript checks the supplied record at compile time, including generic and
rank-N parameter and return relations. A `host type` needs no runtime property
— types remain erased from the JavaScript value. A `role(...)` annotation admits
the corresponding Kio literal syntax; the TypeScript backend represents host
types carrying these roles with the primitives listed below (here `String` →
`string`).
Function-valued properties preserve strict parameter variance under
`--strictFunctionTypes`.

A class instance can supply a module's host methods. The package calls the
methods with that instance as `this`, so methods can use instance fields.

### Selecting native host types

Every roleless `host type` is selected once in an interface extending
`GreeterHostTypes`. The outer property applies word casing per module component
while keeping `/`: module `api/data_store` uses the quoted key `"api/dataStore"`.
The inner property is the word-cased declaration name (`Native_token` →
`NativeToken`). These type-selection keys differ from runtime host-record keys.
A nullary declaration
selects a native type directly. A positive-arity declaration selects a
structural type-lambda witness:

```ts
type NativeBox<A> = { readonly value: A };

interface BoxK extends GreeterTypeLambda<readonly [unknown]> {
  readonly type: NativeBox<this["arguments"][0]>;
}

interface AppTypes extends GreeterHostTypes {
  readonly app: {
    readonly Token: URL;
    readonly Box: BoxK;
  };
}

type BoxedText = GreeterApply<BoxK, readonly [string]>;
const boxedText: BoxedText = { value: "hello" };
```

For a nested module the outer key stays readable and exact, for example
`readonly "app/model": { ... }`; this type-only key is independent of the
mangled runtime host-record key. Role types never need selection. Annotating a
host as `GreeterHost<AppTypes>` lets `create(host)` infer the same
`AppTypes` for the returned handle. A package with no host functions takes no
runtime argument; if it still has roleless types, write
`create<AppTypes>()` to select them.

TypeScript checks every slot in the generated facade. Missing or partial selections,
`any`, `unknown`, `never`, wrong constructor arity, and constructors without a
concrete result produce branded, uninhabited diagnostic types instead of
silently weakening the boundary.

After a host function is removed, the declaration file keeps its exact old
function type as an optional property marked `@deprecated` whenever its frozen
type closure is representable alongside the other declaration epochs. This
matters for object literals: the old function's parameters and result remain
contextually typed under `--strict`, while a new host simply leaves it out. If
every function under an old module path has been removed, that outer property
is optional and deprecated too. A module that still has a live function
remains required, with only its removed members optional.

Any host-type selection, carrier, alias, or helper declaration kept solely for
that old signature is also deprecated. When retained declaration epochs are
compatible, old binding maps may continue to select those types; new maps need
not include them. If current source uses the same
declaration again, it is live, required where applicable, and not deprecated.
The factory checks only current host functions. The package never calls
a removed function. A retained signature can keep a pair of tuple helpers
available in the module. If only retained declarations use that width,
both helpers are marked `@deprecated`.

If the frozen host signature names a public alias, the type catalogue can
retain it as a deprecated entry. Annotations can still use that entry when
its name is available. If the same entry has an incompatible live or frozen
alias, spell the old type in full. The optional method still has its exact
frozen type.

Two incompatible frozen nominal declarations cannot share one exact generated type
path. In that case the declaration file omits every affected retained method
and type rather than widening either signature or requiring a current host to
select history. An old host deletes or rewrites those optional properties and
replaces imports or annotations that name the superseded generated type. See
the caveat banner above.

### 3. Instantiate and invoke

```ts
const pkg = create(host);
pkg.greeter.main.main();
```

`create(host)` returns a value typed by `Greeter<B>`; `B` is inferred
from an annotated host when the package has roleless types. Its runtime
behavior is the JavaScript backend's. Module segments, functions and public
newtype handles use word casing and share their containing object's
[allocation scope](../../specs/backends/README.md#public-name-allocation).
An export `main` from module
`greeter/main` is therefore reached as
`pkg.greeter.main.main`.

A public nominal type adds a typed namespace containing only its public
constructor and projector. A nonexistential newtype with both operations
public uses the visible `{TypeName: payload}` shape unless its payload has an
uncut payload-visible recursive cycle. Member-hidden and existential newtypes,
and those uncut cycles, use a declaration-private invariant nominal carrier
parameterized by the host selection and visible generic arguments. TypeScript
can infer the type of the value. Host code can use only the operations
the Kio author made public. An existential projector exposes its hidden
type only inside the exact generic CPS continuation. A newtype with no public
members has an empty namespace type.

If you export the result of a Kio call from a TypeScript library, you can
let TypeScript infer its type and write the declaration file for you.

You can also give an opaque value an explicit type. Suppose the package
`exposure` defines `Wrapped[T]` in module `api` and exports only its
constructor. With `Bindings` as the package’s host type map, the result of
`pkg.api.Wrapped.mk("hello")` has type
`ExposureTypes.Api.Wrapped<Bindings, string>`. Import `ExposureTypes` with
`import type` from the same module as `create`. The name lets you pass the
value on without exposing the string inside it.

For generic code, `ExposureTypes<Bindings>["api"]["Wrapped"]` names the
type constructor before you choose the payload type. You can also write
it as `ExposureTypeLambda.Api.Wrapped<Bindings>`. Applying it to `string`
with `ExposureApply` gives the instance type above. A generic Kio alias
exported as `Alias` exposes its constructor as `Alias.Constructor<Bindings>`
when it uses the host selection.

Instances created from the same imported factory with the same host selection
and visible type arguments can exchange nominal values. No new nominal type
is created per instance, and private members stay private. Their JavaScript
runtime storage belongs to the loaded artifact, not to an individual factory
call; separately loaded artifacts do not share that identity. Exchanged
callbacks retain their original captures and host bindings. See
[package isolation](../../specs/backends/README.md#4-package-isolation).

An opaque or one-member carrier is already atomic at the JS boundary and cuts
the recursion walk. An enclosing visible wrapper such as
`Root : Hidden[Root]` therefore remains the host-constructible structural
`{ Root: Hidden<Root> }` shape. Its declaration uses a private structural
interface only to give the recursive reference a finite name; that interface
is not a nominal brand.

### Destructuring a product

For a three-part result, import `asTuple3` and `fromTuple3` as values
alongside `create`. Suppose `step` has type `Number & Bool & Number`,
where `Number` has `role(i32)` and `Bool` has `role(bool)`. Then
`const [index, replay, weight] = asTuple3(step)` infers `number`,
`boolean` and `number`. Use
`fromTuple3([index, false, weight])` to send a changed product back.
The module exports a pair for each width of three or more in the
interface. A product in the last generic slot stays one element.
See [tuple views](../../specs/backends/ts.md#tuple-views).

## Types at the boundary

The `.d.ts` types the **JS shapes** values cross in — the runtime is the JS
backend's, so the declarations describe exactly the plain-object / primitive
shapes the `.js` produces while preserving Kio's type relations.

- **Atomic role types** map to TypeScript primitives: `str` → `string`, `bool` → `boolean`, the `i8`…`i32` / `u8`…`u32` / float roles → `number`, and the wide-integer roles `i64` / `i128` / `u64` / `u128` → `bigint` (the `.js` carries those as `BigInt`).
- **Products** `(A & B)` are binary objects `{ _0: shape(A); _1: shape(B) }`. Each child keeps its complete shape, including nested products and newtype wrappers.
- **Sums** `(A | B)` are discriminated unions `{ _0: shape(A) } | { _1: shape(B) }`. Set exactly one property when constructing a value. TypeScript narrows the branch with `"_0" in value`, but even a strict checker can accept an object with both properties.
- **Newtypes** follow the visible/nominal rule above. Generic parameters remain
  visible in either representation. Existentials and uncut payload-visible
  recursive cycles stay nominal; recursion through an atomic hidden carrier
  can leave an enclosing public wrapper structural.
- **Unit** is `null` and **bottom** is `never`. First-class functions use
  `GreeterCallable<A, R>`: one complete `A` argument, including `null` for
  Unit. Supply an ordinary function with that signature.
- **Ordinary Kio type variables** are TypeScript generics. A public
  `pub fn id[T](x: T) -> T` is `<T>(x: T) => T`, and callbacks, returns, and
  nested polymorphic values instead use `GreeterPoly` with one generic
  `.advance<T>()` per type parameter. For example, an identity value is
  invoked as `identity.advance<string>()("hello")`. Supply an object with a
  generic `advance<T>()` method returning the next callable or polymorphic
  layer at each step.
- **Roleless host types** use the selected `B["<module>"]["<name>"]` entry.
  Use `GreeterApply` to apply a constructor to all its arguments in host code.
  Use `GreeterBind` to supply a prefix and keep the remaining arguments open.
  A generated alias can also carry a partial constructor.

`GreeterTypeLambda`, `GreeterApply`, and recursive `GreeterBind` are structural
and have no arity cap. Independently authored witnesses and partial
applications work across generated packages. `GreeterApply` diagnoses a bare
base witness, wrong arity, and `any` or `unknown` results. An explicitly
declared result of `never` remains `never` after application. Runtime type
arguments remain erased. The callable helpers preserve
the same value and type-stage boundaries when values cross the host boundary.

`GreeterTypes<B>` provides a readable declaration-keyed catalogue of selected
host types, fixed role types, public Kio newtype constructors, and
public type aliases in bridged modules for generic host-side composition.
Use a nullary alias directly through its catalogue path, for example
`GreeterTypes<B>["api"]["Contact"]`. Apply a parameterized alias with
`GreeterApply`.

Catalog and type-selection paths word-case each module component while
retaining `/`, and word-case the type leaf. Newtype wrapper keys use the
word-cased type name; binary product/sum keys remain `_0` and `_1`.
The nominal type brand's opaque identity is not derived from these display keys.

Keep shared tuple fields and nested Kio values unchanged while a retained value
or closure can still use them; create a new tuple to change a field. A
host-managed mutable `Box` may change through declared `get` and `set` host
functions while the tuple keeps the same box. No fresh snapshot is promised.
See [shared data stays unchanged](../../specs/backends/README.md#10-shared-data-stays-unchanged).

Keep values consistent with their declared types, including callback results
and values transported through generic or opaque containers. TypeScript's
static checks do not add runtime checks to the JavaScript package. See
[host values satisfy their declared types](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types).

Tuple and choice field reads must return the same value without side effects.
A getter that returns a fixed value is fine; a changing or counter-incrementing
getter is not. This is a behavior rule, not a ban on getter or Proxy syntax.

See [`specs/backends/ts.md` § FFI surface](../../specs/backends/ts.md#ffi-surface) for the full mapping.

## Worked example

`greeter.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target ts {
    out "out/ts/";
    baseline v5_0;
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
host fn print(s: String);
```

`src/greeter/main.kio` imports it and exports `main`:

<!--kio {file}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target ts {
    out "out/ts/";
  }
}

bridge {
  greeter;
  greeter/**;
}
-->

<!--kio {harness=greeter_ts_main file placeholder="__SNIPPET__"}
mod greeter/main;

import greeter {type String; fn print}

__SNIPPET__
-->

```kio {@greeter_ts_main placeholder={"mod greeter/main;":"","import greeter {type String; fn print}":""}}
mod greeter/main;

import greeter {type String; fn print}

pub fn main() { print("hello from kio\n"[String]) }
```

Build:

```sh
kio build ts
```

The declarations in `out/ts/greeter.d.ts` have this simplified form.

```ts
export interface GreeterHostTypes {}

export type GreeterHost<
  B extends GreeterHostTypes = GreeterHostTypes,
> = {
  readonly greeter: {
    readonly print: (s: string) => null;
  };
};

export type Greeter<
  B extends GreeterHostTypes = GreeterHostTypes,
> = {
  greeter: {
    main: {
      main: () => null;
    };
  };
};

export function create<B extends GreeterHostTypes = GreeterHostTypes>(
  host: GreeterHost<B>,
): Greeter<B>;
```

A Node host can run the package using the following `host.ts`, saved beside
`greeter.pkg.kio`:

```ts
import { create, type GreeterHost } from './out/ts/greeter.js';

const host: GreeterHost = {
  greeter: {
    print: (s) => { process.stdout.write(s); return null; },
  },
};

const pkg = create(host);
pkg.greeter.main.main();
// → writes "hello from kio\n" to stdout
```

Mark that directory as an ES-module package by adding `"type": "module"`
to `package.json`, or create this file:

```json
{
  "type": "module"
}
```

Install TypeScript and Node's type declarations for the host's `process`
usage, then compile the host and run it:

```sh
npm install --save-dev typescript @types/node
npx tsc --strict --target ES2020 --module NodeNext \
  --moduleResolution NodeNext --types node host.ts
node host.js
```

The compiler checks the host against `out/ts/greeter.d.ts`; it compiles
`host.ts` to `host.js`. Kio's generated `.js` runs directly as emitted.

## Where this leads

- [`specs/backends/ts.md`](../../specs/backends/ts.md) — the full backend contract.
- [Hosting Kio in JavaScript](js.md) — the runtime `.js` contract the TypeScript backend shares.
- [`specs/backends/README.md`](../../specs/backends/README.md) — cross-cutting properties shared by every backend.
- [Getting started with the Kio tooling](../tutorials/tooling.md) — build and check a package before loading it in a host.
- [`specs/cli.md`](../../specs/cli.md) — the exact `kio build` command contract.
