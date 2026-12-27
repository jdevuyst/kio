# TypeScript backend

**Host API stability:** `evolving`

Status policy: [`README.md` § Host API stability](README.md#host-api-stability).

**Family:** `typed-dynamic` (see [`README.md` § Language families](README.md#language-families)).

> **Known host-source compatibility caveat.** When removed host signatures
> depend on incompatible epochs of one exact nominal declaration, the `.d.ts`
> omits those signatures and their conflicting type closure. Existing host
> source must delete or rewrite the affected optional properties and any
> import or annotation that names the superseded generated type. See
> [§ Incompatible retained declaration epochs are not source-stable on TypeScript](#incompatible-retained-declaration-epochs-are-not-source-stable-on-typescript).

The `"ts"` build target ([`specs/package.md` § Build target files](../package.md#build-target-files))
is the **typed-skin companion of the JS backend**. It emits the JavaScript
backend's [package module](#output-layout) plus a generated TypeScript
declaration file (`.d.ts`) that types the FFI boundary, so a TypeScript host
calls into the package with full type-checking while the runtime artifact is
the same one a JS host runs. This page describes the surface a TypeScript host
calls against; everything about the runtime `.js` is governed by
[`js.md`](js.md). See [JavaScript boundary semantics](js.md#boundary-semantics)
for the shared calling and execution rules. The typed facade also follows
[FFI additivity](README.md#3-ffi-additivity) for recorded public interfaces.

## Language version

The generation baseline is `v5_0`; see
[baseline selection](../package.md#per-target-keys).

The `.d.ts` targets **TypeScript 5.0+** and is written to type-check cleanly
under `--strict` (`--noImplicitAny`, `--strictNullChecks`, …). The runtime
`.js` is the JS backend's, so its floor is the JS backend's **ECMAScript 2020**
([`js.md` § Language version](js.md#language-version)): a TypeScript host runs
the emitted `.js` in any ES2020 runtime (Node 14+, Deno, Bun, evergreen
browsers) with no build step — the `.d.ts` is purely additive, the standard
way a typed npm package ships type annotations for plain JavaScript.

## Output layout

Source mode omits `package.json`. The JavaScript runtime and the adjacent
`.d.ts` declarations remain a pair. The host supplies ES module loading and
resolves the same entry point at type-check time and at run time.

The following layout describes the default [package mode](../package.md#per-target-keys).

For a package named `<pkg>` whose `<pkg>.pkg.kio` carries a build block

```kio
build {
  cache "out/.kio-cache/";

  target ts {
    out "out/ts/";
  }
}
```

`kio build ts` writes under the `out` directory:

- `<stem>.js` is byte-identical to the [JavaScript backend's ES
  module](js.md#output-layout) for the same Kio package, runtime baseline
  and [`runtime_checks` setting](../package.md#per-target-keys).
- `<stem>.d.ts` declares its TypeScript interface, including `create`,
  `<Handle>HostTypes`, `<Handle>Host<B>`, `<Handle><B>`, `<Handle>Types<B>`,
  and the `<Handle>TypeLambda`, `<Handle>Apply`, and `<Handle>Bind` protocol.
- `package.json` describes the private local npm package and identifies
  `<stem>.d.ts` through its `types` field and conditional `types` export.

The declaration names derive from Kio `pkg`. The file stem and npm name follow the
[JavaScript output contract](js.md#output-layout), including its Windows device-name defaults,
installation warning, and
`naming { package "…" }` override. This override changes the bare
import specifier and leaves both relative filenames and the declarations
intact. The declarations remain package-local under the
[shared static type declaration contract](README.md#shared-static-type-declarations).

### Boundary documentation

The [shared documentation contract](README.md#doc-comments-on-the-emitted-surface) renders
Markdown JSDoc on live host members, exported package members, host-type binding
and type-catalog entries, and public newtype namespaces and nominal carriers.
The `create` documentation describes the required host argument and any
type map the caller must supply. It refers to the generated host and binding
types by name. Callable parameter names follow the
[JavaScript wrapper rules](js.md#boundary-documentation). A package
function returning a product of width three or more names its `asTupleN`
helper in the property JSDoc. The host member for a function returning
such a product names the corresponding `fromTupleN` helper. The runtime
JavaScript retains
[its own documentation presentation](js.md#boundary-documentation).

JSDoc framing writes `*/` as `*\/` and every `@` as `\@`, including in code.
These visible escapes prevent native tags or comment termination. Documentation
does not add typing or link directives; retained-history deprecation annotations
keep their separate specified meaning.

## Loading the package

A TypeScript host brings the package online exactly as a JS host does
([`js.md` § Loading the package](js.md#loading-the-package)) — the steps are
unchanged because the runtime is the same `.js`; the `.d.ts` only adds types.

### 1. Import the factory

```ts
import {
  create,
  type <Handle>,
  type <Handle>Host,
  type <Handle>HostTypes,
  type <Handle>TypeLambda,
} from './out/ts/<stem>.js';
```

TypeScript resolves the sibling `<stem>.d.ts` for the imported `<stem>.js`
automatically. The names marked `type` exist only in the declarations.
Import [tuple views](#tuple-views) as values alongside `create`.

### 2. Build the host record

The host argument is typed by `<Handle>Host<B>`: one callable per `host fn`
under its source module's nested owner path, matching the JS host record
([`js.md` § Build the host record](js.md#2-build-the-host-record)). Each owner
allocates its child modules and functions together using sealed history.
Callable leaves use word casing (`do_work` → `doWork`).
The native receiver is the supplied module's provider object, as in the
[JavaScript host record contract](js.md#host-record-contract). Class instances
can implement the same structural interface.

Roleless host types are selected separately by an interface `B` extending
`<Handle>HostTypes`. Its outer keys apply word casing to each module component
while retaining `/`, rather than using runtime ABI keys: `app` is a bare
property and `app/data_store` becomes the quoted key `"app/dataStore"`.
Its inner keys are word-cased type leaves (`Native_token` → `NativeToken`). A nullary
entry selects the native type directly; a positive-arity entry selects a
structural `<Handle>TypeLambda` witness (see § Higher-kinded types). Role types
are fixed TypeScript primitives and never appear as selectable entries.

```ts
interface ArrayK extends <Handle>TypeLambda<readonly [unknown]> {
  readonly type: readonly this["arguments"][0][];
}

interface AppTypes extends <Handle>HostTypes {
  readonly app: {
    readonly Token: NativeToken;
    readonly Array: ArrayK;
  };
}

const host: <Handle>Host<AppTypes> = {
  app: {
    print: (s) => { process.stdout.write(s); return null; },
  },
};
```

TypeScript checks both the binding map and the supplied record. Independently
generated packages use the same structural witness properties, so a host
witness or partial constructor can serve more than one artifact.

### 3. Instantiate and invoke

```ts
const pkg = create(host); // infers AppTypes from the annotated host
pkg.app.main.main();
```

`create(host)` returns `<Handle<AppTypes>>`; the runtime behavior is
the JS backend's ([`js.md` § Instantiate and invoke](js.md#3-instantiate-and-invoke)).

## Package API

The value `create` returns is typed by **`<Handle<B>>`**: the
bridged modules' `pub` items under the same word-cased namespaces and
collision-directed selectors as the JS package surface
([`js.md` § Package API](js.md#package-api)). The `.d.ts` types this surface;
it does not change which items are present.

- One function-valued member per `pub fn`, typed from its full Kio scheme (see
  § FFI surface). Type arguments remain erased at runtime but surface as
  TypeScript generics: `pub fn id[T](x: T) -> T` presents as
  `id: <T>(x: T) => T`. The direct facade combines separate declaration-head
  value groups into one call while retaining the declaration's source-value
  parameter partition. Each runtime-bearing source parameter remains one
  TypeScript parameter; a product-typed parameter remains one object parameter
  with its binary structural keys, while a direct Unit-only domain is nullary.
  Callbacks, returns, and nested `forall`s remain first-class values and retain
  their own callable and generic layers.
- One namespace per public nominal type under its module namespace, whose typed
  members are the newtype's [pub constructor and projector](README.md#public-newtype-capabilities)
  ([`js.md` § Public newtype namespaces](js.md#public-newtype-namespaces)).
  Each member is typed from its exact synthesized scheme. With both members
  public, a nonexistential newtype whose boundary recursion is not an uncut
  payload-visible cycle maps the payload to `{ <TypeName>: … }`; its projector
  maps that same structural type back to the payload. Existential projectors
  retain their exact generic CPS continuation. A newtype with a hidden member,
  an existential, or an uncut payload-visible recursive cycle instead uses the
  declaration-specific nominal handle from § FFI surface; the namespace
  exposes only the public member. A public newtype with no public members has
  an empty namespace type.

The `<Handle<B>>` shape is additive in the same sense as the JS surface — a
later kio version may add members; existing host call sites keep type-checking.

## Host record contract

`<Handle>Host<B>` mirrors the bridged modules' `host fn` surface, one nested
object per module that declares host fns and one readonly function-valued
member per `host fn`, using word-cased callable leaves
([`README.md` § 8 Host-trait descriptor](README.md#8-host-trait-descriptor)).
Nothing else is required — there are no implicit per-role operations, no
allocator hook, no ambient runtime; a package asks for a capability only by
declaring a `host fn`, and the host supplies exactly that.

For each `host fn <name>(p0: <args...>) -> <ret>;` declared in module `<m>`
(whose allocated runtime owner path is `<NS>`):

- `host.<NS>.<name>` is a property typed `<binders>(parameter: <T0>, …) => <Ret>`,
  with each parameter and the return at its exact boundary type (see § FFI
  surface). Making it a function-valued property rather than an interface
  method preserves strict parameter variance under `--strictFunctionTypes`.
  Polymorphic callbacks and returns retain explicit generic `advance` stages.
- The host supplies the callable synchronously; TypeScript checks it against
  the declared signature.

A `host type` declaration carries **no runtime member** on `<Handle>Host<B>` —
host types are erased at the JS boundary and impose no host-record entry
([`js.md` § Non-atomic host types](js.md#non-atomic-host-types)). A `role(...)`
annotation on a host type only governs the TypeScript type of values of that
type at the boundary (see § FFI surface > Atomic types); it installs no
callable and creates no selectable type entry. Every roleless declaration has
one exact entry in `<Handle>HostTypes`, and every signature indexes the selected
`B` at that declaration identity.

When host fns are present, the valid factory branch is
`create(host: <Handle>Host<B>)`; an annotated host lets TypeScript infer
`B`. When no host fn exists, the valid branch has no argument. If live roleless
slots exist in that hostless package, the host selects them explicitly with
`create<AppTypes>()`. A bare call is accepted only when there are no
live selectable slots. Every factory, Host, Handle, and public type-catalog
path rejects an inherited base slot, a partial selection, `any`, `unknown`,
`never`, a wrong constructor arity, or a constructor with no concrete result.
Selection also rejects a constructor whose result is `never` when probed
with the declared kind and arity.

## Deprecated host items

This section instantiates the cross-backend removal-side idiom in
[`README.md` § Deprecated host items](README.md#deprecated-host-items) and
[`../versioning.md` § Deprecated host items](../versioning.md#deprecated-host-items)
for the TypeScript backend.

The TypeScript backend inherits the JS backend's runtime **removal tolerance**
([`js.md` § Deprecated host items](js.md#deprecated-host-items)): the `.js`
factory validates and dispatches only the host fns the *current* package
declares. The `.d.ts` additionally preserves source typing for a representable
removed host fn. Its exact frozen signature remains on `<Handle>Host<B>` as an
optional readonly function property preceded by TypeScript's recognized
`/** @deprecated ... */` JSDoc tag. An unchanged object literal therefore
keeps contextual parameter and result typing under `--strict`, while a new
host omits the property.

If a module path contains only retained methods, that outer Host property is
also optional and deprecated. A path that still contains a live method remains
required and nondeprecated, with only its retained leaves optional. Exact
callable identity uses the live-dominant provenance join: when current source
and sealed history both reach the same module/name, the one property is live,
required, and nondeprecated.

A removed host type disappears from current binding validation. When a
representable frozen signature reaches it, `<Handle>HostTypes` retains its
module path and declaration leaf as optional deprecated properties. A current binding map need
not select either one; an older map that still supplies them continues to
specialize the retained method's exact signature. Every other declaration
emitted solely for that signature — nominal carrier, type-lambda witness,
alias, or catalogue entry — carries recognized `@deprecated` JSDoc as well.
If a declaration is also reachable from the live facade, live provenance wins:
it stays required where applicable and is not deprecated merely because
history reaches it too.

When an admitted frozen host signature names a public source alias, the
type catalogue can keep that name as a deprecated type-only entry. Its body
uses the alias declaration and imports from the frozen signature's origin.
A live alias keeps its own catalogue entry. If incompatible frozen aliases
need the same entry, the catalogue omits that historical name. Each retained
host signature still uses its exact frozen expansion.

### Incompatible retained declaration epochs are not source-stable on TypeScript

One TypeScript declaration path such as `Types<B>["api"]["Epoch"]` cannot
denote two incompatible exact payload declarations at once. If two retained
signatures require different frozen epochs of that identity, or a retained
epoch conflicts with the live declaration, the shared rule in
[`README.md` § Incompatible retained declaration epochs](README.md#incompatible-retained-declaration-epochs)
omits every affected retained root and its conflicting type closure. A union,
intersection, or widened carrier would change at least one exact signature.

A host written against an affected old artifact must delete or rewrite the
omitted optional function properties and replace any import or annotation that
names the superseded generated type. The JavaScript factory reads only
current host functions, so this source edit adds no runtime obligation.

The shared degradation site is
`PreparedBoundaryCallableSitesCollector::preflight_retained_nominal_conflicts`
in [`boundary_facade.rs`](../../kio-rs/src/backends/boundary_facade.rs); its
comment cites the shared rule's explicit backend fan-out to this subsection.

For compatible retained epochs, the root `B` parameter remains on Host,
Handle, Types, namespaces, and the factory even after the last live slot is
removed, so old explicit maps remain source-compatible. Retained host
declarations add no factory argument, binding validation, JavaScript
presence check, dispatch entry, package member, or body adapter.
As in [JavaScript](js.md#deprecated-host-items), retained signatures
can keep [tuple helpers](#tuple-views) available as module exports.
Adding a `host fn` adds a required `<Handle>Host` member and a runtime
presence check, so it is a breaking env change.

Under [`README.md` § Facade topology and execution
provenance](README.md#facade-topology-and-execution-provenance), the `.d.ts`
may describe a retained callable only through that optional deprecated
property. The shared JS runtime still dispatches only to current host
functions. Calling a retained property directly is ordinary host code calling
the host's own extra function; no package execution path can reach it.

## FFI surface

[`runtime_checks host_boundary`](README.md#checked-host-calls) uses the
[JavaScript checks](js.md#ffi-surface). For the same package, runtime
baseline and check setting, the JavaScript bytes are identical. The
setting leaves the declarations and type argument erasure unchanged.

Host values follow the shared
[declared-type responsibility](README.md#11-host-values-satisfy-their-declared-types).

How values cross the boundary, typed. The `.d.ts` types the **JS shape** every
value crosses in ([`js.md` § FFI surface](js.md#ffi-surface)) — the runtime is
the JS backend's, so the types describe exactly the JS plain-object / primitive
shapes the `.js` produces. Atomic role-typed values are TypeScript primitives;
structural values and payload-visible, nonexistential newtypes whose boundary
recursion has a finite structural spelling are TypeScript object / union types
retaining their generic relations. Member-hidden and existential newtypes, plus
payload-visible recursive cycles not cut by an atomic carrier, use private
nominal declarations matching the JS runtime carriers. A small set of
carve-outs (unit, function values, bottom) are TypeScript-native.

### Atomic types (governed by `role`)

A `role(...)` annotation on a `host type` makes that type a receiver for
literal tokens whose shape its role admits
([`specs/language.md` § Literals](../language.md#literals)). At the boundary the
TypeScript backend represents host types carrying these roles with the
TypeScript types of the JS value shapes
in [`js.md` § Atomic types](js.md#atomic-types-governed-by-role):

| Role                       | TypeScript type |
| -------------------------- | --------------- |
| `role(str)`                | `string`        |
| `role(bool)`               | `boolean`       |
| `role(i8)` … `role(i32)`   | `number`        |
| `role(u8)` … `role(u32)`   | `number`        |
| `role(i64)`, `role(i128)`  | `bigint`        |
| `role(u64)`, `role(u128)`  | `bigint`        |
| `role(f32)`, `role(f64)`   | `number`        |

The JS constructor preserves the [value selected by Kio](../language.md#literals).
An `f32` literal is represented by its exact binary32 value widened to
`number`, including signed zero and subnormals.

`number` and `bigint` are distinct in TypeScript and in JS arithmetic (`1 + 1n`
throws at runtime), so the wide-integer roles type as `bigint` exactly because
the JS `.js` carries them as `BigInt` ([`js.md` § Atomic types](js.md#atomic-types-governed-by-role)).
A host passing a value outside the JS backend's range for its declared host type gets the JS backend's
implementation-defined behavior; TypeScript's `number` type does not enforce
those host-supplied value ranges. Kio source literals are checked before emission.

### Non-atomic host types

A `host type Foo;` without a `role(...)` annotation is the direct slot
`B["<module>"]["Foo"]`. A declaration `host type Array[T];` is a positive-arity
slot constrained to `<Handle>TypeLambda<readonly [unknown]>`; `Array[A]` renders
as `<Handle>Apply<B["<module>"]["Array"], readonly [A]>`. Higher arities use
longer tuples, and a non-saturating prefix uses `<Handle>Bind`. These are
compile-time relations only: the JavaScript still carries the host's values by
reference with no type object or wrapper
([`js.md` § Non-atomic host types](js.md#non-atomic-host-types)). Two distinct
Kio declarations may deliberately select the same native type or witness; the
binding relation is declaration-keyed, not injective.

### Structural and nominal types

**Declaration files.** An application can export a value with an inferred
type and emit its own declarations. Every runtime export in the generated
declarations must exist in the JavaScript module. The type-only paths below
do not add JavaScript values.

For a nominal carrier or a recursive structural reference, the path starts
at `<Handle>Types`. Each module component contributes a title-cased namespace
and the final component is the word-cased Kio type name. For example,
`Wrapped[T]` in module `api` of package `exposure` has the instance type
`ExposureTypes.Api.Wrapped<B, T>`. A child module and a type can have the
same name. The type `ExposureTypes.Api.Other<B>` and the nested type
`ExposureTypes.Api.Other.Token<B>` remain distinct.

The type catalog `<Handle>Types<B>` is indexed by module and type. For a
generic newtype, the catalog entry names the type constructor. Its
standalone name starts at `<Handle>TypeLambda` and follows the same
module path. An exported type alias with a constructor witness exposes
that witness as `.Constructor` on the alias. These paths do not grant
access to a private constructor or projector.

Values of structural type (built from `&`, `|`) and newtypes eligible for
structural wrappers under the visibility, existential, and recursion rules below
cross as the JS plain-object shapes
([`js.md` § Structural and nominal types](js.md#structural-and-nominal-types)),
typed in the `.d.ts` as **anonymous TypeScript object / union types** with
binary `_0`/`_1` selectors. The representation preserves complete child types
under [generic substitution](README.md#generic-substitution-and-opaque-constructors),
including unknown right tails:

- `()` (unit) — `null`.
- `!` (bottom) — `never` (no inhabitants; never crosses).
- A `role(...)` type — its TypeScript primitive per the table above.
- An ordinary type variable (`[A]`-quantified) — the corresponding TypeScript
  generic `A`. A higher-kinded binder is a constrained structural witness;
  its applications use `Apply` / `Bind`.
- A function type — `<Handle>Callable<A, R>` (see § Carve-outs).
- A nonexistential `newtype` with payload `X` and both members public —
  `{ [k]: shape(X) }` where `[k]` is the newtype's FFI key (its type name)
  with source-component word casing. An uncut
  payload-visible recursive cycle is the exception (**Recursive newtypes**
  below).
- A public `newtype` with fewer than two public members, an existential, or a
  payload-visible recursive cycle not cut by an atomic carrier — a generated
  nominal class type with a declaration-private brand and no public instance
  members.
  The class and its constructor are private. Public signatures use a type-only
  alias for the instance. A host can name and return a package-produced
  value without gaining access to its payload or a way to forge it.
  Distinct Kio declarations have distinct TypeScript types even when their
  leaf names and payload shapes coincide. This types the JS backend's exact,
  declaration-specific hidden handle. The nominal type is shared by instances
  of the same loaded artifact with the same host selection and visible type
  arguments; it has no additional per-instance brand. The runtime storage
  identity follows [JavaScript](js.md#structural-and-nominal-types) and the
  shared [package isolation](README.md#4-package-isolation) contract.
- A product type `(A & B)` — `{ _0: shape(A); _1: shape(B) }`.
- A sum type `(A | B)` — a **discriminated union** `{ _0: shape(A) } | { _1:
  shape(B) }`, exactly one property set. Nested products, sums, and nominal
  wrappers remain complete children rather than adding enclosing fields.

**Recursive payload-visible newtypes.** Recursion is classified at the JS
boundary. A payload-visible cycle that reaches itself directly (`List : . |
(I32 & List)`) or only through other payload-visible newtypes has no finite
structural value walk, so it crosses as a declaration-specific nominal handle
([`js.md` § Structural and nominal types](js.md#structural-and-nominal-types)).
The `.d.ts` gives that carrier a declaration-private nominal type parameterized
invariantly by `B` and every universal parameter. The host can construct and
project it through the public members and round-trip it precisely, but cannot
inspect or forge the carrier. Existential carriers follow the same nominal
rule while omitting the hidden existential from their nominal parameters; the
projector reveals it only to its generic CPS continuation.

An already atomic boundary carrier, such as a public opaque or one-member
newtype, cuts that recursion walk. Therefore an enclosing payload-visible
wrapper such as `Root : Hidden[Root]` remains the structural
`{ Root: Hidden<Root> }` JS shape rather than becoming nominal. The `.d.ts`
uses a private structural interface only as a finite name for the recursive
reference; the interface has no brand and does not remove the host's ability
to construct the public object shape.

A visible nominal wrapper uses its word-cased type leaf (`Native_token` →
`NativeToken`). Its key does not replace an enclosing product or sum selector.
The declaration-private brand of a hidden nominal is independent of display
keys, preserving exact identity across same-leaf declarations.

Worked examples (assume `type { T1: I32; T2: Str; }` declares nominal
types `T1`, `T2`; `I32`, `Str` are role-typed host types):

| Kio type            | TypeScript type                         |
| ------------------- | --------------------------------------- |
| `T1`                | `{ T1: number }`                        |
| `T1 & T2`           | `{ _0: { T1: number }; _1: { T2: string } }` |
| `(I32 & Str)`       | `{ _0: number; _1: string }`            |
| `(T1 \| T2)`        | `{ _0: { T1: number } } \| { _1: { T2: string } }` |
| `(I32 \| Str)`      | `{ _0: number } \| { _1: string }`      |

A host narrows a sum by checking which property is present, exactly as on JS
(`"_0" in v ? … : …`), and the discriminated union lets TypeScript narrow the
type in each branch. TypeScript structural assignability can accept an object
with both properties, including under `--strict`. The host must supply exactly
one branch. Values follow the shared
[unchanged-data rule](README.md#10-shared-data-stays-unchanged) and
[JS conversion semantics](js.md#conversion-semantics); static annotations do
not promise fresh snapshots or make opaque host containers inspectable.

#### Tuple views

The declaration file gives the [JavaScript tuple views](js.md#tuple-views)
exact generic signatures. For a three-component product,
`asTuple3(value)` infers `[A, B, C]` from
`{ _0: A; _1: { _0: B; _1: C } }`. The inverse `fromTuple3(fields)`
accepts `readonly [A, B, C]` and returns that binary shape. A further
product in `C` stays one component. Each exposed width has its own pair
of exports. The runtime module and declaration file use matching
`@deprecated` tags for widths needed only by retained signatures.

#### Named product aliases

The declarations type the JavaScript
[named product alias adapters](js.md#named-product-aliases).
`fromFields` accepts an object with the declared fields and returns the
source alias's canonical type. `fields` accepts that canonical type and
returns a readonly record of the field views. Generic aliases expose their
type parameters on both operations. A direct public constructor determines the input
type of its field, and a direct public projector determines its view type. Fields
without those members use their canonical type in the corresponding direction.
Field types preserve written public aliases, including arguments to host
constructors and types reached through public nominal members. An indexed
access on the source row can identify an opaque field without exposing its
payload.

### Carve-outs

The following value interfaces mirror the JS carve-outs
([`js.md` § Carve-outs](js.md#carve-outs)):

- **Unit `()`** is `null`.
- **Function values** use `<Handle>Callable<A, R>`, synchronously callable as
  `(value: A) => R`, with one complete domain value. Direct Unit uses `null`;
  only named direct-Unit declaration views remain nullary. A host supplies an
  ordinary function with this signature.
- **Polymorphic values** use `<Handle>Poly<Advance>`, where `Advance` is the
  exact generic nullary function type for one binder. `[A] A -> A` therefore
  uses `<Handle>Poly<<A>() => <Handle>Callable<A, A>>`. A second binder adds a
  second `Poly` layer; captured outer types remain captured. `advance` is a
  function-valued property, retaining its generic relationship and strict
  parameter variance. Each call enters one stage, as in the
  [JS callable contract](js.md#carve-outs). A host supplies an object with this
  `advance` property directly. Named host-record functions remain ordinary
  native functions.
- **Bottom `!`** is `never`. A `fn` declared `-> !` is contractually obliged not
  to return normally; a `!`-typed return from package code is unreachable in
  well-typed programs.

These carve-outs are stable across implementations.

## Higher-kinded types

TypeScript is in the `typed-dynamic` family, whose HKT strategy is the
**natural-exact skin**
([`README.md` § Higher-kinded types](README.md#higher-kinded-types)). The
runtime remains the JS backend's byte-identical, type-erased `.js`: an
application `F[A]` adds no runtime representation or type witness
([`js.md` § Higher-kinded types](js.md#higher-kinded-types)). The `.d.ts`
preserves the constructor relation structurally; values still use the JS
backend's documented structural and nominal boundary representations:

```ts
export interface <Handle>TypeLambda<Args extends readonly unknown[]> {
  readonly arguments: Args;
  readonly __kio_type_lambda_variance?: (args: Args) => Args;
}
```

The base protocol deliberately has no `type` member. A native constructor
witness extends it at its exact arity and supplies a result through
`this["arguments"]`:

```ts
type NativeArray<A> = readonly A[];

interface ArrayK extends <Handle>TypeLambda<readonly [unknown]> {
  readonly type: NativeArray<this["arguments"][0]>;
}
```

Naming a positive-arity host type or higher-kinded binder by itself renders
its witness. Applying all arguments renders
`<Handle>Apply<F, readonly [A, ...]>`. A checked partial source application
carries the selected constructor, arguments supplied so far, and remaining
parameter kinds. It can serve directly as a higher-kinded argument. Hosts can
construct partial witnesses with `<Handle>Bind<F, readonly [A, ...]>`. Both
forms record the root and prefix structurally, so nested partials compose
across independently generated packages. Tuple recursion computes arity
without a fixed maximum, and each argument's constraint retains the Kio
kind's complete arrow-domain shape.

`Apply` is fail-closed. It returns a branded, invariant, uninhabited diagnostic
type for a bare base protocol, `any`, `unknown`, `never`, a non-witness, a
non-tuple or wrong-arity argument list, or a witness whose result is missing,
`any`, or `unknown`. An explicitly declared result of `never` produces
`never`, including when the result becomes empty after substituting type
arguments. This applies to host-authored witnesses and generated alias
witnesses. This includes public Kio signatures abstract over
`*F`: selecting the bare generated base protocol for `F` is diagnosed even
though factory binding validation does not govern a caller-chosen `F`.

Witnesses and partials use the same public structural property names in every
artifact. A host may therefore author a witness independently, reuse it across
packages, and deliberately select the same witness for distinct Kio
declarations. The generated `<Handle>Types<B>` catalogue makes reachable role
types, selected host types, public Kio newtype constructors, and public aliases
in bridged modules available by their readable declaration paths for generic
host-side composition. An alias without type parameters names its mapped
TypeScript type directly. A parameterized alias supplies a type-lambda witness
for `<Handle>Apply`. Each alias has its own catalogue entry even when several
aliases have the same expansion.
Live callable signatures and alias definitions use the public alias named
at the corresponding source occurrence, including inside structural values and
type arguments. A type's own declaration name is preferred in the emitted
signature. Native alias declarations occupy the module's type namespace and
use the shared allocation rule when a spelling is already in use. Hosts may
import these names with `import type`. An alias that uses the host binding
map takes `B` first, followed by its declared type arguments. An alias whose
definition and referenced types are independent of the binding map takes
only its declared type arguments. The associated type-lambda witness follows
the same binding rule.

**Polymorphic newtype payloads.** The dictionary pattern
(`pub type { Monad[*F]: [A][B](F[A] & (A -> F[B])) -> F[B]; }`) needs no special
HKT representation in the `.js`: bound types erase at runtime, but the stored
callable retains the application stages described in
[`README.md` § Polymorphic newtype payloads](README.md#polymorphic-newtype-payloads).
Every binder of this first-class value remains one explicit generic `advance`
stage. Computation at a stage precedes its returned value; construction,
storage, and projection do not enter the payload. With both members public,
the wrapper is `{ <ffi_key>: <payload type> }` (§ FFI surface). Each ordinary
and higher-kinded `forall` is a `Poly` layer, and constructor applications use
`Apply` / `Bind` without runtime type arguments.
Hiding either member instead selects the exact invariant nominal carrier; the
hidden payload remains the same stored closure.

## Item naming

Items appear on the `<Handle>Host<B>` type (`host.<NS>.<name>`) and on the
`<Handle<B>>` type under their declaring module's namespace, using the same
word-cased selectors and shared allocation rule as the JS backend
([`js.md` § Item naming](js.md#item-naming)). Host-input and returned-object
scopes allocate independently.

TypeScript uses [shared word casing](README.md#source-derived-public-names)
(`do_work` → `doWork`, `Native_token` → `NativeToken`).
Host-type binding maps and the type catalog retain `/` between word-cased
module components and use word-cased type leaves. The type catalog allocates
colliding module keys and same-module type keys using the
[shared public-name rule](README.md#public-name-allocation), with additional
trailing underscores as required to preserve earlier allocations.

TypeScript, like JS, permits reserved words at
property / member positions (`pkg.return`, `pkg.class`, `pkg.delete` are legal),
and these names appear only at property-access positions. A leaf name that is
not a legal bare TypeScript identifier (e.g. the step-2 qualified `.`-bearing
FFI key) is rendered as a quoted property key; quoting adds no further
name transformation.

## Worked example

Given a package `greeter` with:

```kio
// greeter.pkg.kio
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
```

```kio
// greeter.kio
mod greeter;

host type String role(str);
host fn print(s: String);
```

```kio
// greeter/main.kio
mod greeter/main;

import greeter {type String; fn print}

pub fn main() { print("hello from kio\n"[String]) }
```

`kio build ts` writes `out/ts/greeter.js` and `out/ts/greeter.d.ts`.
The following excerpt shows the public types in simplified form.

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

A TypeScript host invokes the package as:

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

### Structural values in action

Use the [JavaScript pair_swap package](js.md#structural-values-in-action)
with the [TypeScript build block](#output-layout) in place of its JS build
block. Run `kio build ts`. The host can then construct and inspect the same
binary products as typed objects.

```ts
import { create } from './out/ts/pair_swap.js';
const pkg = create();

const p: { _0: number; _1: string } = { _0: 42, _1: "hello" };
const q = pkg.pairSwap.main.pairSwap(p); // typed { _0: string; _1: number }
console.log(q._0, q._1);                      // "hello" 42
```

The host constructs and inspects values via the same key shape on both sides,
type-checked; the runtime conversion is the JS backend's, transparent.
